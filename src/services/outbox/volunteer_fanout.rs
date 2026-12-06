//! Outbox keyset fan-out for volunteer 24h reminders (`volunteer.reminder`, `P4-F04`).

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr};
use uuid::Uuid;

use super::{claim_lease::renew_lease, classify_fan_out_error, enqueue_emails, stmt, FanOutResult};
use crate::{
    models::{
        email_notifications::TYPE_VOLUNTEER_REMINDER,
        notification_preferences::NotificationType,
    },
    services::{begin_locking_tx, email_ownership_policies},
    settings::NotificationSettings,
};

/// Single-batch result for `volunteer.reminder` keyset fan-out over `event_volunteer_assignments.id`.
#[derive(Debug, PartialEq, Eq)]
pub enum VolunteerReminderBatchStep {
    LeaseLost,
    Batch {
        inserted_ids: Vec<i64>,
        has_more: bool,
    },
}

/// Fan out one batch of `volunteer_reminder` notifications inside a locking transaction.
pub async fn fan_out_volunteer_reminder_batch_in_tx(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<VolunteerReminderBatchStep, DbErr> {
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
        return Ok(VolunteerReminderBatchStep::LeaseLost);
    };

    let event_id = renewed.aggregate_id;
    let upper_bound = renewed.fanout_upper_bound;
    let cursor = renewed.fanout_cursor;

    let ev_row = tx
        .query_one_raw(stmt(
            r"SELECT status, pid, title, (starts_at <= now()) AS already_started
                FROM events
               WHERE id = $1::bigint",
            vec![event_id.into()],
        ))
        .await?;

    let Some(ev_row) = ev_row else {
        tx.commit().await?;
        return Ok(VolunteerReminderBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    };

    let status: String = ev_row.try_get("", "status")?;
    let event_pid: Uuid = ev_row.try_get("", "pid")?;
    let event_title: String = ev_row.try_get("", "title")?;
    let already_started: bool = ev_row.try_get("", "already_started")?;

    if status != "published" || already_started || cursor >= upper_bound {
        tx.commit().await?;
        return Ok(VolunteerReminderBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    }

    let safe_title: String = event_title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(140)
        .collect();
    let display_title = if safe_title.is_empty() {
        "this event"
    } else {
        &safe_title
    };
    let in_app_title = "Volunteer shift reminder".to_string();
    let in_app_body = format!("Reminder: your volunteer shift for {display_title} is coming up.");
    let target_path = format!("/me/events/{event_pid}");

    let policy = email_ownership_policies::load_effective_policy(&tx).await?;
    let pref_type = NotificationType::VolunteerUpdates.as_str();

    let row = tx
        .query_one_raw(stmt(
            r"WITH batch AS (
    SELECT eva.id AS assign_id,
           eva.user_id,
           u.email,
           (u.email_ownership_verified_at IS NOT NULL) AS ownership_verified,
           NOT EXISTS (
               SELECT 1
                 FROM notification_preferences p
                WHERE p.user_id = eva.user_id
                  AND p.notification_type = $11::text
                  AND p.series_id IS NULL
                  AND p.topic_tag IS NULL
                  AND p.email_enabled = false
           ) AS pref_enabled,
           NOT EXISTS (
               SELECT 1
                 FROM email_suppressions es
                WHERE es.email_normalized = lower(btrim(u.email))
                  AND es.active = true
           ) AS not_suppressed
      FROM event_volunteer_assignments eva
      JOIN users u ON u.id = eva.user_id
     WHERE eva.event_id = $4::bigint
       AND eva.status = 'approved'
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND eva.id >  $1::bigint
       AND eva.id <= $2::bigint
     ORDER BY eva.id ASC
     LIMIT $3::bigint
),
ins_in_app AS (
    INSERT INTO user_notifications
           (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
            title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(), b.user_id, $4::bigint, $5::bigint, $7::text,
           $7::text || ':' || $4::bigint::text || ':' || b.user_id::text,
           $8::text, $9::text, $10::text, now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $7::text, b.user_id, $4::bigint, $5::bigint,
           b.email,
           $7::text || ':' || $4::bigint::text || ':' || b.user_id::text,
           'pending', now(), now()
      FROM batch b
     WHERE b.pref_enabled
       AND b.not_suppressed
       AND (NOT $6::boolean OR b.ownership_verified)
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*) FROM batch) AS selected_count,
       (SELECT max(assign_id) FROM batch) AS batch_last_cursor,
       (SELECT coalesce(array_agg(id), '{}') FROM ins) AS inserted_ids",
            vec![
                cursor.into(),
                upper_bound.into(),
                s.fanout_batch_size.into(),
                event_id.into(),
                outbox_id.into(),
                policy.require_email_ownership_for_event_emails.into(),
                TYPE_VOLUNTEER_REMINDER.into(),
                in_app_title.into(),
                in_app_body.into(),
                target_path.into(),
                pref_type.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_select_returned_no_row".to_string()))?;

    let selected_count: i64 = row.try_get("", "selected_count")?;
    if selected_count == 0 {
        tx.commit().await?;
        return Ok(VolunteerReminderBatchStep::Batch {
            inserted_ids: Vec::new(),
            has_more: false,
        });
    }

    let batch_last_cursor: i64 = row
        .try_get::<Option<i64>>("", "batch_last_cursor")?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_cursor_missing".to_string()))?;
    let inserted_ids: Vec<i64> = row.try_get("", "inserted_ids")?;

    let updated = tx
        .execute_raw(stmt(
            r"UPDATE outbox_events
   SET fanout_cursor = $1::bigint,
       recipients_created = recipients_created + $2::integer,
       updated_at = now()
 WHERE id = $3::bigint AND lease_token = $4::uuid",
            vec![
                batch_last_cursor.into(),
                i32::try_from(inserted_ids.len())
                    .map_err(|_| DbErr::Custom("outbox:batch_too_large".to_string()))?
                    .into(),
                outbox_id.into(),
                token.into(),
            ],
        ))
        .await?
        .rows_affected();

    if updated == 0 {
        tx.rollback().await?;
        return Ok(VolunteerReminderBatchStep::LeaseLost);
    }

    tx.commit().await?;
    Ok(VolunteerReminderBatchStep::Batch {
        inserted_ids,
        has_more: batch_last_cursor < upper_bound && selected_count >= s.fanout_batch_size,
    })
}

/// Dispatch all batches for one `volunteer.reminder` outbox row.
pub async fn fan_out_volunteer_reminder(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_volunteer_reminder_batch_in_tx(&ctx.db, s, outbox_id, token).await {
            Ok(VolunteerReminderBatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(VolunteerReminderBatchStep::Batch {
                inserted_ids,
                has_more,
            }) => {
                enqueue_emails(ctx, outbox_id, &inserted_ids).await;
                if !has_more {
                    return FanOutResult::Done;
                }
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
