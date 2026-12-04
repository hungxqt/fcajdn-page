//! Keyset batch fan-out for `event.post_event_followup` (`outbox_events` -> `email_notifications`).
//!
//! Selects at most one row per `(event_id, user_id)` via `ON CONFLICT (dedupe_key) DO NOTHING`
//! for users who hold either:
//! - an active confirmed registration (`attendee` / `registered`) with a recorded check-in
//!   (`event_check_ins`), OR
//! - an approved primary speaker or active approved co-speaker participation.
//!
//! Excludes suspended/deactivated users, unverified emails, unproven email ownership when policy
//! requires it, suppressed email addresses, revoked/restricted users, and users who opted out of
//! `post_event_followup`.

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

struct FollowupLeaseState {
    aggregate_id: i64,
    fanout_cursor: i64,
    fanout_upper_bound: i64,
}

async fn renew_followup_lease(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<Option<FollowupLeaseState>, DbErr> {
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
                 AND event_type = 'event.post_event_followup'
              RETURNING aggregate_id, fanout_cursor, COALESCE(fanout_upper_bound, 0) AS fanout_upper_bound",
            vec![outbox_id.into(), lease_secs.into(), token.into()],
        ))
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    Ok(Some(FollowupLeaseState {
        aggregate_id: row.try_get("", "aggregate_id")?,
        fanout_cursor: row.try_get("", "fanout_cursor")?,
        fanout_upper_bound: row.try_get("", "fanout_upper_bound")?,
    }))
}

/// Process one keyset batch over `event_participations.id` inside `tx`.
///
/// # Errors
/// Propagates database errors for `classify_fan_out_error`.
pub async fn fan_out_post_event_followup_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let Some(st) = renew_followup_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };

    let event_row = tx
        .query_one_raw(stmt(
            "SELECT status FROM events WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(event_row) = event_row else {
        return Ok(BatchStep::Done);
    };
    let status: String = event_row.try_get("", "status")?;
    if status != "completed" {
        return Ok(BatchStep::Done);
    }

    if st.fanout_cursor >= st.fanout_upper_bound {
        return Ok(BatchStep::Done);
    }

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
eligible_users AS (
    SELECT DISTINCT ep.user_id
      FROM page p
      JOIN event_participations ep ON ep.id = p.ep_id
      JOIN users u ON u.id = ep.user_id
     WHERE u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND ($5::boolean = false OR u.email_ownership_verified_at IS NOT NULL)
       AND NOT EXISTS (
         SELECT 1 FROM email_suppressions es
          WHERE es.email_normalized = lower(btrim(u.email))
            AND es.lifted_at IS NULL
       )
       AND NOT EXISTS (
         SELECT 1 FROM notification_preferences np
          WHERE np.user_id = u.id
            AND np.notification_type = 'post_event_followup'
            AND np.series_id IS NULL
            AND np.topic_tag IS NULL
            AND np.email_enabled = false
       )
       AND NOT EXISTS (
         SELECT 1 FROM event_participation_restrictions epr
          WHERE epr.event_id = $1::bigint
            AND epr.user_id = u.id
            AND epr.status = 'active'
       )
       AND (
         (ep.participation_type = 'attendee'
          AND ep.status = 'registered'
          AND EXISTS (
            SELECT 1 FROM event_check_ins ci
             WHERE ci.event_id = $1::bigint
               AND ci.user_id = u.id
          ))
         OR
         (ep.participation_type = 'speaker'
          AND ep.status = 'approved'
          AND EXISTS (
            SELECT 1 FROM speaker_submissions ss
             WHERE ss.participation_id = ep.id
          ))
         OR
         (ep.participation_type = 'co_speaker'
          AND ep.status = 'approved'
          AND EXISTS (
            SELECT 1
              FROM speaker_submission_co_speakers cs
              JOIN speaker_submissions ss ON ss.id = cs.submission_id
              JOIN event_participations sp ON sp.id = ss.participation_id
             WHERE cs.event_id = $1::bigint
               AND cs.user_id = u.id
               AND cs.status = 'accepted'
               AND sp.event_id = $1::bigint
               AND sp.participation_type = 'speaker'
               AND sp.status = 'approved'
          ))
       )
),
inserted AS (
    INSERT INTO email_notifications
      (pid, notification_type, user_id, event_id, outbox_event_id,
       recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(),
           'post_event_followup',
           eu.user_id,
           $1::bigint,
           $6::bigint,
           u.email,
           'post_event_followup:' || $1::bigint::text || ':' || eu.user_id::text,
           'pending',
           now(),
           now()
      FROM eligible_users eu
      JOIN users u ON u.id = eu.user_id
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
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("followup fan-out batch CTE returned no row".into()))?;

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

/// Commit or roll back one post-event follow-up batch.
///
/// # Errors
/// Propagates database transaction or commit errors.
pub async fn fan_out_post_event_followup_batch(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let tx = db.begin().await?;
    let step = fan_out_post_event_followup_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
        return Ok(BatchStep::LeaseLost);
    }
    tx.commit().await?;
    Ok(step)
}

/// Fan out `event.post_event_followup` emails across `event_participations.id` batches.
pub async fn fan_out_post_event_followup(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_post_event_followup_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
