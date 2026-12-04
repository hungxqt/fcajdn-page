//! Keyset batch fan-out for `event.rsvp_reconfirmation_open` (`outbox_events` ->
//! `event_participations` + `user_notifications` + `email_notifications`).
//!
//! For each `registered` attendee whose `reconfirmation_status = 'not_requested'` and who has not
//! checked in:
//! 1. Atomically transitions `reconfirmation_status = 'pending'` and `reconfirmation_requested_at = now()`.
//! 2. Inserts in-app `user_notifications` (`rsvp_reconfirmation_request`) for verified active users.
//! 3. Inserts deduplicated `email_notifications` (`rsvp_reconfirmation_request`,
//!    `dedupe_key = rsvp_reconfirmation:<event_id>:<schedule_revision>:<user_id>`) gated by email
//!    ownership policy and active email suppressions.

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr, TransactionTrait};
use uuid::Uuid;

use crate::{
    services::{
        email_ownership_policies,
        outbox::{classify_fan_out_error, enqueue_emails, stmt, BatchStep, FanOutResult, Progress},
    },
    settings::NotificationSettings,
};

struct ReconfirmationLeaseState {
    aggregate_id: i64,
    fanout_cursor: i64,
    fanout_upper_bound: i64,
    schedule_revision: Option<i32>,
}

async fn renew_reconfirmation_lease(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<Option<ReconfirmationLeaseState>, DbErr> {
    let lease_secs = i64::try_from(s.outbox_lease_seconds).unwrap_or(120);
    let row = tx
        .query_one_raw(stmt(
            r"UPDATE outbox_events
                 SET lease_expires_at = now() + ($2::bigint * interval '1 second'),
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'processing'
                 AND lease_token = $3::uuid
                 AND lease_expires_at > now()
                 AND event_type = 'event.rsvp_reconfirmation_open'
              RETURNING aggregate_id,
                        fanout_cursor,
                        COALESCE(fanout_upper_bound, 0) AS fanout_upper_bound,
                        (payload ->> 'schedule_revision')::integer AS schedule_revision",
            vec![outbox_id.into(), lease_secs.into(), token.into()],
        ))
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    Ok(Some(ReconfirmationLeaseState {
        aggregate_id: row.try_get("", "aggregate_id")?,
        fanout_cursor: row.try_get("", "fanout_cursor")?,
        fanout_upper_bound: row.try_get("", "fanout_upper_bound")?,
        schedule_revision: row.try_get("", "schedule_revision")?,
    }))
}

/// Process one keyset batch over `event_participations.id` inside `tx`.
///
/// # Errors
/// Propagates database errors for `classify_fan_out_error`.
pub async fn fan_out_rsvp_reconfirmation_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let Some(st) = renew_reconfirmation_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };

    let event_row = tx
        .query_one_raw(stmt(
            r"SELECT status,
                     pid,
                     title,
                     schedule_revision,
                     rsvp_reconfirmation_enabled,
                     (starts_at <= now()) AS already_started
                FROM events
               WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(ev) = event_row else {
        return Ok(BatchStep::Done);
    };
    let status: String = ev.try_get("", "status")?;
    let enabled: bool = ev.try_get("", "rsvp_reconfirmation_enabled")?;
    let already_started: bool = ev.try_get("", "already_started")?;
    let current_rev: i32 = ev.try_get("", "schedule_revision")?;
    let expected_rev = st.schedule_revision.unwrap_or(current_rev);
    if status != "published" || !enabled || already_started || current_rev != expected_rev {
        return Ok(BatchStep::Done);
    }

    if st.fanout_cursor >= st.fanout_upper_bound {
        return Ok(BatchStep::Done);
    }

    let event_pid: Uuid = ev.try_get("", "pid")?;
    let event_title: String = ev.try_get("", "title")?;
    let safe_title: String = event_title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect();
    let in_app_title = "Please confirm your RSVP";
    let in_app_body = if safe_title.is_empty() {
        "Are you still coming? Please confirm your seat or release it so another member can attend."
            .to_string()
    } else {
        format!(
            "Are you still coming to {safe_title}? Please confirm your seat or release it early."
        )
    };
    let in_app_target_path = format!("/events/{event_pid}");

    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let batch_size = i32::try_from(s.fanout_batch_size.max(1)).unwrap_or(500);

    let row = tx
        .query_one_raw(stmt(
            r"WITH page AS (
    SELECT ep.id AS ep_id
      FROM event_participations ep
     WHERE ep.event_id = $1::bigint
       AND ep.id > $2::bigint
       AND ep.id <= $3::bigint
     ORDER BY ep.id ASC
     LIMIT $4::integer
),
bounds AS (
    SELECT count(*)::bigint AS scanned,
           COALESCE(max(ep_id), $2::bigint) AS next_cursor
      FROM page
),
eligible AS (
    SELECT ep.id AS part_id,
           ep.user_id,
           u.email,
           (u.email_ownership_verified_at IS NOT NULL) AS ownership_verified
      FROM page p
      JOIN event_participations ep ON ep.id = p.ep_id
      JOIN users u ON u.id = ep.user_id
     WHERE ep.participation_type = 'attendee'
       AND ep.status = 'registered'
       AND ep.reconfirmation_status = 'not_requested'
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND NOT EXISTS (
           SELECT 1
             FROM event_check_ins ci
            WHERE ci.event_id = $1::bigint
              AND ci.user_id = ep.user_id
       )
),
marked AS (
    UPDATE event_participations ep
       SET reconfirmation_status = 'pending',
           reconfirmation_requested_at = now(),
           updated_at = now()
      FROM eligible e
     WHERE ep.id = e.part_id
       AND ep.status = 'registered'
       AND ep.reconfirmation_status = 'not_requested'
    RETURNING ep.id AS part_id, ep.user_id
),
ins_in_app AS (
    INSERT INTO user_notifications
      (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
       title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(),
           m.user_id,
           $1::bigint,
           $6::bigint,
           'rsvp_reconfirmation_request',
           'rsvp_reconfirmation:' || $1::bigint::text || ':' || $7::integer::text || ':' || m.user_id::text,
           $8::text,
           $9::text,
           $10::text,
           now(),
           now()
      FROM marked m
    ON CONFLICT (dedupe_key) DO NOTHING
),
inserted AS (
    INSERT INTO email_notifications
      (pid, notification_type, user_id, event_id, outbox_event_id,
       recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(),
           'rsvp_reconfirmation_request',
           e.user_id,
           $1::bigint,
           $6::bigint,
           e.email,
           'rsvp_reconfirmation:' || $1::bigint::text || ':' || $7::integer::text || ':' || e.user_id::text,
           'pending',
           now(),
           now()
      FROM marked m
      JOIN eligible e ON e.part_id = m.part_id
     WHERE ($5::boolean = false OR e.ownership_verified)
       AND NOT EXISTS (
           SELECT 1
             FROM email_suppressions es
            WHERE es.email_normalized = lower(btrim(e.email))
              AND es.active = true
       )
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT b.scanned,
       b.next_cursor,
       COALESCE((SELECT array_agg(id) FROM inserted), '{}'::bigint[]) AS inserted_ids
  FROM bounds b",
            vec![
                st.aggregate_id.into(),
                st.fanout_cursor.into(),
                st.fanout_upper_bound.into(),
                batch_size.into(),
                policy.require_email_ownership_for_event_emails.into(),
                outbox_id.into(),
                expected_rev.into(),
                in_app_title.into(),
                in_app_body.into(),
                in_app_target_path.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("reconfirmation fan-out batch CTE returned no row".into()))?;

    let scanned: i64 = row.try_get("", "scanned")?;
    let next_cursor: i64 = row.try_get("", "next_cursor")?;
    let inserted_ids: Vec<i64> = row.try_get("", "inserted_ids")?;
    if scanned == 0 {
        return Ok(BatchStep::Done);
    }

    let created_count = i32::try_from(inserted_ids.len()).unwrap_or(i32::MAX);
    let updated = tx
        .query_one_raw(stmt(
            r"UPDATE outbox_events
                 SET fanout_cursor = GREATEST(fanout_cursor, $3::bigint),
                     recipients_created = recipients_created + $4::integer,
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'processing'
                 AND lease_token = $2::uuid
              RETURNING id",
            vec![
                outbox_id.into(),
                token.into(),
                next_cursor.into(),
                created_count.into(),
            ],
        ))
        .await?;
    if updated.is_none() {
        return Ok(BatchStep::LeaseLost);
    }

    Ok(BatchStep::Progress(Progress {
        selected_count: scanned,
        batch_last_user_id: next_cursor,
        inserted_ids,
    }))
}

/// Commit or roll back one RSVP reconfirmation fan-out batch.
pub async fn fan_out_rsvp_reconfirmation_batch(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let tx = db.begin().await?;
    tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
        .await?;
    tx.execute_unprepared(&format!(
        "SET LOCAL statement_timeout = '{}s'",
        s.fanout_statement_timeout_seconds
    ))
    .await?;
    let step = fan_out_rsvp_reconfirmation_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
        return Ok(BatchStep::LeaseLost);
    }
    tx.commit().await?;
    Ok(step)
}

/// Fan out `event.rsvp_reconfirmation_open` across `event_participations.id` batches.
pub async fn fan_out_rsvp_reconfirmation(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_rsvp_reconfirmation_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
