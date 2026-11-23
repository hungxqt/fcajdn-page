//! Outbox keyset fan-out for organizer event announcements (`event.announcement`, Finding 15).

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr};
use uuid::Uuid;

use super::{claim_lease::renew_lease, classify_fan_out_error, enqueue_emails, stmt, FanOutResult};
use crate::{
    models::{
        email_notifications::TYPE_EVENT_ANNOUNCEMENT, event_announcements::AnnouncementAudience,
    },
    services::{begin_locking_tx, email_ownership_policies},
    settings::NotificationSettings,
};

/// Single-batch result for `event.announcement` keyset fan-out.
#[derive(Debug)]
pub enum AnnouncementBatchStep {
    LeaseLost,
    Batch {
        inserted_ids: Vec<i64>,
        has_more: bool,
    },
}

/// Fan out one batch of `event_announcement` rows inside `tx`.
pub async fn fan_out_announcement_batch_in_tx(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<AnnouncementBatchStep, DbErr> {
    let tx = begin_locking_tx(db)
        .await
        .map_err(|e| DbErr::Custom(e.to_string()))?;
    tx.execute_unprepared(&format!(
        "SET LOCAL statement_timeout = '{}s'",
        s.fanout_statement_timeout_seconds
    ))
    .await?;

    let Some(renewed) = renew_lease(&tx, s, outbox_id, token).await? else {
        tx.rollback().await?;
        return Ok(AnnouncementBatchStep::LeaseLost);
    };

    let announcement_id = renewed.aggregate_id;
    let upper_bound = renewed.fanout_upper_bound;
    let cursor = renewed.fanout_cursor;

    let ann_row = tx
        .query_one_raw(stmt(
            r"SELECT a.event_id, a.audience, a.subject AS announcement_subject,
       e.status AS event_status, e.pid AS event_pid, e.title AS event_title
FROM event_announcements a
JOIN events e ON e.id = a.event_id
WHERE a.id = $1::bigint",
            vec![announcement_id.into()],
        ))
        .await?;

    let Some(ann_row) = ann_row else {
        tx.commit().await?;
        return Ok(AnnouncementBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    };

    let event_id: i64 = ann_row.try_get("", "event_id")?;
    let audience_raw: String = ann_row.try_get("", "audience")?;
    let announcement_subject: String = ann_row.try_get("", "announcement_subject")?;
    let event_status: String = ann_row.try_get("", "event_status")?;
    let event_pid: Uuid = ann_row.try_get("", "event_pid")?;
    let event_title: String = ann_row.try_get("", "event_title")?;

    let safe_subject: String = announcement_subject
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    let in_app_title = if safe_subject.is_empty() {
        "Event announcement".to_string()
    } else {
        safe_subject
    };
    let safe_event_title: String = event_title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(140)
        .collect();
    let in_app_body = if safe_event_title.is_empty() {
        "A new organizer announcement was posted.".to_string()
    } else {
        format!("New organizer announcement for {safe_event_title}.")
    };
    let in_app_target_path = format!("/events/{event_pid}");

    if !matches!(event_status.as_str(), "published" | "completed") {
        tx.commit().await?;
        return Ok(AnnouncementBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    }

    let audience: AnnouncementAudience = audience_raw
        .parse()
        .map_err(|()| DbErr::Custom("outbox:invalid_announcement_audience".into()))?;

    if cursor >= upper_bound {
        tx.commit().await?;
        return Ok(AnnouncementBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    }

    let policy = email_ownership_policies::load_effective_policy(&tx).await?;
    let batch_size = s.fanout_batch_size.max(1);

    let batch_row = tx
        .query_one_raw(stmt(
            r"WITH batch AS (
    SELECT
        ep.id AS ep_id,
        ep.user_id,
        ep.participation_type AS part_type,
        ep.status AS part_status,
        u.email,
        u.status AS user_status,
        u.email_verified_at,
        u.email_ownership_verified_at
    FROM event_participations ep
    JOIN users u ON u.id = ep.user_id
    WHERE ep.event_id = $1::bigint
      AND ep.id > $2::bigint
      AND ep.id <= $3::bigint
    ORDER BY ep.id ASC
    LIMIT $4::bigint
),
ins_in_app AS (
    INSERT INTO user_notifications (
        pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
        title, body, target_path, created_at, updated_at
    )
    SELECT
        gen_random_uuid(),
        b.user_id,
        $1::bigint,
        $6::bigint,
        $5,
        'event_announcement:' || $7::bigint || ':' || b.user_id,
        $10::text,
        $11::text,
        $12::text,
        now(),
        now()
    FROM batch b
    WHERE b.user_status = 'active'
      AND b.email_verified_at IS NOT NULL
      AND (
          ($9 = 'all_confirmed' AND (
              (b.part_type = 'attendee' AND b.part_status = 'registered')
              OR (b.part_type = 'speaker' AND b.part_status = 'approved')
          ))
          OR ($9 = 'confirmed_attendees' AND b.part_type = 'attendee' AND b.part_status = 'registered')
          OR ($9 = 'approved_speakers' AND b.part_type = 'speaker' AND b.part_status = 'approved')
      )
    ON CONFLICT (dedupe_key) DO NOTHING
),
inserted AS (
    INSERT INTO email_notifications (
        pid, notification_type, user_id, event_id, outbox_event_id,
        recipient_email, dedupe_key, status, available_at, queued_at
    )
    SELECT
        gen_random_uuid(),
        $5,
        b.user_id,
        $1::bigint,
        $6::bigint,
        b.email,
        'event_announcement:' || $7::bigint || ':' || b.user_id,
        'pending',
        now(),
        now()
    FROM batch b
    WHERE b.user_status = 'active'
      AND b.email_verified_at IS NOT NULL
      AND (NOT $8::boolean OR b.email_ownership_verified_at IS NOT NULL)
      AND NOT EXISTS (
          SELECT 1
            FROM email_suppressions es
           WHERE es.email_normalized = lower(btrim(b.email))
             AND es.active = true
      )
      AND (
          ($9 = 'all_confirmed' AND (
              (b.part_type = 'attendee' AND b.part_status = 'registered')
              OR (b.part_type = 'speaker' AND b.part_status = 'approved')
          ))
          OR ($9 = 'confirmed_attendees' AND b.part_type = 'attendee' AND b.part_status = 'registered')
          OR ($9 = 'approved_speakers' AND b.part_type = 'speaker' AND b.part_status = 'approved')
      )
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT
    (SELECT count(*)::bigint FROM batch) AS scanned_count,
    (SELECT max(ep_id)::bigint FROM batch) AS next_cursor,
    COALESCE((SELECT array_agg(id) FROM inserted), '{}'::bigint[]) AS inserted_ids",
            vec![
                event_id.into(),
                cursor.into(),
                upper_bound.into(),
                batch_size.into(),
                TYPE_EVENT_ANNOUNCEMENT.into(),
                outbox_id.into(),
                announcement_id.into(),
                policy.require_email_ownership_for_event_emails.into(),
                audience.as_str().into(),
                in_app_title.into(),
                in_app_body.into(),
                in_app_target_path.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("announcement fanout CTE returned no row".into()))?;

    let scanned_count: i64 = batch_row.try_get("", "scanned_count")?;
    let next_cursor: Option<i64> = batch_row.try_get("", "next_cursor")?;
    let inserted_ids: Vec<i64> = batch_row.try_get("", "inserted_ids")?;

    let has_more = match next_cursor {
        Some(nc) if nc > cursor => {
            let added = i32::try_from(inserted_ids.len())
                .map_err(|_| DbErr::Custom("outbox:batch_too_large".to_string()))?;
            let updated = tx
                .execute_raw(stmt(
                    r"UPDATE outbox_events
   SET fanout_cursor = $1::bigint,
       recipients_created = recipients_created + $2::integer,
       updated_at = now()
 WHERE id = $3::bigint AND status = 'processing' AND lease_token = $4::uuid",
                    vec![nc.into(), added.into(), outbox_id.into(), token.into()],
                ))
                .await?
                .rows_affected();
            if updated == 0 {
                tx.rollback().await?;
                return Ok(AnnouncementBatchStep::LeaseLost);
            }
            scanned_count >= batch_size && nc < upper_bound
        }
        _ => false,
    };

    tx.commit().await?;
    Ok(AnnouncementBatchStep::Batch {
        inserted_ids,
        has_more,
    })
}

/// Drive batched keyset fan-out for one `event.announcement` outbox row.
pub async fn fan_out_event_announcement(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_announcement_batch_in_tx(&ctx.db, s, outbox_id, token).await {
            Ok(AnnouncementBatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(AnnouncementBatchStep::Batch {
                inserted_ids,
                has_more,
            }) => {
                if !inserted_ids.is_empty() {
                    enqueue_emails(ctx, outbox_id, &inserted_ids).await;
                }
                if !has_more {
                    return FanOutResult::Done;
                }
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
