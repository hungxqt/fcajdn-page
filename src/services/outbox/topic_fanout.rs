//! Keyset batch fan-out for `topic_request.status_changed` (`P4-F03`).
//!
//! Fans out both in-app (`user_notifications`) and email (`email_notifications`) updates to the
//! topic author, upvoters, and interested speakers when a topic enters `accepted_for_cfp` or
//! `scheduled`. Deduplicates recipients across all three roles via `UNION` and enforces
//! active/verified/suppression/preference guards in SQL.

use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr, TransactionTrait};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    services::{
        email_ownership_policies,
        outbox::{classify_fan_out_error, enqueue_emails, stmt, BatchStep, FanOutResult, Progress},
    },
    settings::NotificationSettings,
};

struct TopicLeaseState {
    aggregate_id: i64,
    fanout_cursor: i64,
    fanout_upper_bound: i64,
    payload: Value,
}

async fn renew_topic_lease(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<Option<TopicLeaseState>, DbErr> {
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
                 AND event_type = 'topic_request.status_changed'
              RETURNING aggregate_id, fanout_cursor, COALESCE(fanout_upper_bound, 0) AS fanout_upper_bound, payload",
            vec![outbox_id.into(), lease_secs.into(), token.into()],
        ))
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    Ok(Some(TopicLeaseState {
        aggregate_id: row.try_get("", "aggregate_id")?,
        fanout_cursor: row.try_get("", "fanout_cursor")?,
        fanout_upper_bound: row.try_get("", "fanout_upper_bound")?,
        payload: row.try_get("", "payload")?,
    }))
}

fn sanitize_inline_title(title: &str) -> String {
    let compact: String = title
        .chars()
        .map(|c| {
            if matches!(c, '\r' | '\n' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = compact.trim();
    if trimmed.is_empty() {
        return "Community topic".to_string();
    }
    trimmed.chars().take(140).collect()
}

/// Process one keyset batch over deduplicated recipient `user_id` values inside `tx`.
pub async fn fan_out_topic_request_status_changed_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let Some(st) = renew_topic_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };

    let topic_row = tx
        .query_one_raw(stmt(
            "SELECT pid, title, status, target_event_id
               FROM community_topic_requests
              WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(topic_row) = topic_row else {
        return Ok(BatchStep::Done);
    };
    let topic_pid: Uuid = topic_row.try_get("", "pid")?;
    let topic_title: String = topic_row.try_get("", "title")?;
    let current_status: String = topic_row.try_get("", "status")?;
    let current_event_id: Option<i64> = topic_row.try_get("", "target_event_id")?;

    if !matches!(current_status.as_str(), "accepted_for_cfp" | "scheduled") {
        return Ok(BatchStep::Done);
    }
    if st.fanout_cursor >= st.fanout_upper_bound {
        return Ok(BatchStep::Done);
    }

    let to_status = st
        .payload
        .get("to_status")
        .and_then(|v| v.as_str())
        .unwrap_or(current_status.as_str());
    let target_event_id = st
        .payload
        .get("target_event_id")
        .and_then(|v| v.as_i64())
        .or(current_event_id);

    let safe_title = sanitize_inline_title(&topic_title);
    let (in_app_title, in_app_body) = if to_status == "scheduled" {
        (
            "Topic scheduled for an event",
            format!("Topic \"{safe_title}\" is now scheduled for an upcoming event."),
        )
    } else {
        (
            "Topic open for CFP",
            format!("Topic \"{safe_title}\" is now open for speaker proposals."),
        )
    };
    let target_path = format!("/topic-bank/{topic_pid}");

    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let batch_size = i32::try_from(s.fanout_batch_size.max(1)).unwrap_or(500);

    let row = tx
        .query_one_raw(stmt(
            r"WITH recipient_ids AS (
    SELECT ctr.author_user_id AS user_id
      FROM community_topic_requests ctr
     WHERE ctr.id = $1::bigint
    UNION
    SELECT v.user_id
      FROM community_topic_votes v
     WHERE v.topic_request_id = $1::bigint
    UNION
    SELECT si.user_id
      FROM community_topic_speaker_interests si
     WHERE si.topic_request_id = $1::bigint
),
page AS (
    SELECT r.user_id
      FROM recipient_ids r
     WHERE r.user_id > $2::bigint
       AND r.user_id <= $3::bigint
     ORDER BY r.user_id ASC
     LIMIT $4::integer
),
bounds AS (
    SELECT count(*)::bigint AS scanned,
           COALESCE(max(user_id), $2::bigint) AS next_cursor
      FROM page
),
active_users AS (
    SELECT u.id AS user_id,
           u.email,
           u.email_verified_at,
           u.email_ownership_verified_at
      FROM page p
      JOIN users u ON u.id = p.user_id
     WHERE u.status = 'active'
),
ins_in_app AS (
    INSERT INTO user_notifications
      (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
       title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(),
           au.user_id,
           $5::bigint,
           $6::bigint,
           'topic_request_status_changed',
           'topic_request_status_changed:' || $6::bigint::text || ':' || au.user_id::text,
           $7::text,
           $8::text,
           $9::text,
           now(),
           now()
      FROM active_users au
    ON CONFLICT (dedupe_key) DO NOTHING
),
email_eligible AS (
    SELECT au.user_id, au.email
      FROM active_users au
     WHERE au.email_verified_at IS NOT NULL
       AND ($10::boolean = false OR au.email_ownership_verified_at IS NOT NULL)
       AND NOT EXISTS (
         SELECT 1 FROM email_suppressions es
          WHERE es.email_normalized = lower(btrim(au.email))
            AND es.lifted_at IS NULL
       )
       AND NOT EXISTS (
         SELECT 1 FROM notification_preferences np
          WHERE np.user_id = au.user_id
            AND np.notification_type = 'topic_request_status_changed'
            AND np.series_id IS NULL
            AND np.topic_tag IS NULL
            AND np.email_enabled = false
       )
),
inserted AS (
    INSERT INTO email_notifications
      (pid, notification_type, user_id, event_id, outbox_event_id,
       recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(),
           'topic_request_status_changed',
           ee.user_id,
           $5::bigint,
           $6::bigint,
           ee.email,
           'topic_request_status_changed:' || $6::bigint::text || ':' || ee.user_id::text,
           'pending',
           now(),
           now()
      FROM email_eligible ee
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
                target_event_id.into(),
                outbox_id.into(),
                in_app_title.into(),
                in_app_body.into(),
                target_path.into(),
                policy.require_email_ownership_for_event_emails.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("topic fan-out batch CTE returned no row".into()))?;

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

/// Commit or roll back one topic-status fan-out batch.
pub async fn fan_out_topic_request_status_changed_batch(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let tx = db.begin().await?;
    let step = fan_out_topic_request_status_changed_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
        return Ok(BatchStep::LeaseLost);
    }
    tx.commit().await?;
    Ok(step)
}

/// Fan out `topic_request.status_changed` notifications across keyset user batches.
pub async fn fan_out_topic_request_status_changed(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_topic_request_status_changed_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
