use crate::{
    models::outbox_events,
    services::{
        email_ownership_policies,
        outbox::{classify_fan_out_error, renew_lease, stmt, BatchStep, FanOutResult, Progress},
    },
    settings::NotificationSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr, TransactionTrait, Value,
};
use uuid::Uuid;

/// One batch inside an open transaction: renew (b), event status check, select + insert CTE,
/// checkpoint (c). Does not commit and sets no timeouts, so a test can drop the transaction to
/// simulate a crash before the commit.
///
/// A `LeaseLost` step must be followed by a rollback; `Done` and `Progress` by a commit.
///
/// **Test seam: production code must call [`fan_out_batch`]**, which sets `lock_timeout` and
/// `statement_timeout` before taking the outbox row lock. This function sets neither.
///
/// # Errors
/// A database error (the caller rolls back).
#[doc(hidden)]
pub async fn fan_out_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    // 1. renew + read the checkpoint
    let Some(st) = renew_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };

    // 2. cancelled (or otherwise unpublished) event: the run is over
    let ev_row = tx
        .query_one_raw(stmt(
            "SELECT status, pid, title, series_id, topic_tags FROM events WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(ev_row) = ev_row else {
        return Ok(BatchStep::Done);
    };
    let status: String = ev_row.try_get("", "status")?;
    if status != "published" {
        return Ok(BatchStep::Done);
    }
    let event_pid: Uuid = ev_row.try_get("", "pid")?;
    let event_title: String = ev_row.try_get("", "title")?;
    let event_series_id: Option<i64> = ev_row.try_get("", "series_id")?;
    let event_topic_tags: Vec<String> = ev_row.try_get("", "topic_tags")?;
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
    let in_app_body = if safe_title.is_empty() {
        "A new event is now open for registration.".to_string()
    } else {
        format!("{safe_title} is now open for registration.")
    };
    let in_app_target_path = format!("/events/{event_pid}");

    let policy = email_ownership_policies::load_effective_policy(tx).await?;

    // 3. select the batch and materialize both in-app notifications (all active verified opted-in
    // users, bridging v1.6 ownership skips & F24 suppressions) and email rows (gated).
    let row = tx
        .query_one_raw(stmt(
            r"WITH batch AS (
    SELECT DISTINCT ON (p.user_id)
           p.user_id,
           u.email,
           (u.email_ownership_verified_at IS NOT NULL) AS ownership_verified
      FROM notification_preferences p
      JOIN users u ON u.id = p.user_id
     WHERE p.notification_type = 'event_published'
       AND p.email_enabled
       AND (
           (p.series_id IS NULL AND p.topic_tag IS NULL)
           OR ($9::bigint IS NOT NULL AND p.series_id = $9::bigint)
           OR (p.topic_tag IS NOT NULL AND p.topic_tag = ANY($10::text[]))
       )
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND p.user_id >  $1::bigint
       AND p.user_id <= $2::bigint
     ORDER BY p.user_id ASC, p.id ASC
     LIMIT $3::bigint
),
ins_in_app AS (
    INSERT INTO user_notifications
           (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
            title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(), b.user_id, $4::bigint, $5::bigint, 'event_published',
           'event_published:' || $4::bigint::text || ':' || b.user_id::text,
           'New event published', $7::text, $8::text, now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), 'event_published', b.user_id, $4::bigint, $5::bigint,
           b.email, 'event_published:' || $4::bigint::text || ':' || b.user_id::text,
           'pending', now(), now()
      FROM batch b
     WHERE (NOT $6::boolean OR b.ownership_verified)
       AND NOT EXISTS (
           SELECT 1
             FROM email_suppressions es
            WHERE es.email_normalized = lower(btrim(b.email))
              AND es.active = true
       )
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(user_id) FROM batch) AS batch_last_user_id,
       (SELECT coalesce(array_agg(id), '{}') FROM ins) AS inserted_ids",
            vec![
                st.fanout_cursor.into(),
                st.fanout_upper_bound.into(),
                s.fanout_batch_size.into(),
                st.aggregate_id.into(),
                outbox_id.into(),
                policy.require_email_ownership_for_event_emails.into(),
                in_app_body.into(),
                in_app_target_path.into(),
                event_series_id.into(),
                Value::from(event_topic_tags),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_select_returned_no_row".to_string()))?;
    let selected_count: i64 = row.try_get("", "selected_count")?;
    // 4. an empty selection ends the run
    if selected_count == 0 {
        return Ok(BatchStep::Done);
    }
    let batch_last_user_id: i64 = row
        .try_get::<Option<i64>>("", "batch_last_user_id")?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_cursor_missing".to_string()))?;
    let inserted_ids: Vec<i64> = row.try_get("", "inserted_ids")?;

    // (c) checkpoint from the SELECTED batch, atomic with the inserts
    let updated = tx
        .execute_raw(stmt(
            r"UPDATE outbox_events
   SET fanout_cursor = $1::bigint,
       recipients_created = recipients_created + $2::integer,
       updated_at = now()
 WHERE id = $3::bigint AND lease_token = $4::uuid",
            vec![
                batch_last_user_id.into(),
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
        return Ok(BatchStep::LeaseLost);
    }
    Ok(BatchStep::Progress(Progress {
        selected_count,
        batch_last_user_id,
        inserted_ids,
    }))
}

/// One batch in its own transaction (`lock_timeout` 3 s, `statement_timeout` from settings),
/// committed unless the lease is lost. Enqueueing the inserted ids is the caller's job (after
/// the commit).
///
/// # Errors
/// A database error; the transaction is rolled back.
pub async fn fan_out_batch(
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
    let step = fan_out_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(step)
}

/// The whole `event.published` fan-out (pseudocode of 10.5.2): batches until `Done`, enqueueing
/// each batch's inserted ids after its commit (errors are logged and ignored; the rows carry
/// `queued_at = now()` and `email_notification_sweep` recovers them).
pub async fn fan_out_event_published(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                tracing::debug!(
                    outbox_event_id = outbox_id,
                    selected = p.selected_count,
                    inserted = p.inserted_ids.len(),
                    cursor = p.batch_last_user_id,
                    "outbox fan-out batch committed"
                );
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}

/// `perform_all_later(SendEmailNotificationWorker, ids)`; a failure is only logged.
pub async fn enqueue_emails(ctx: &AppContext, outbox_id: i64, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    let jobs: Vec<SendEmailArgs> = ids
        .iter()
        .map(|id| SendEmailArgs {
            email_notification_id: *id,
        })
        .collect();
    if let Err(err) = SendEmailNotificationWorker::perform_all_later(ctx, jobs).await {
        tracing::warn!(
            outbox_event_id = outbox_id,
            count = ids.len(),
            error = %err,
            "enqueue of email notifications failed; the sweep will recover them"
        );
    }
}

struct TypedFanoutRenewed {
    event_type: String,
    aggregate_id: i64,
    fanout_cursor: i64,
    fanout_upper_bound: i64,
    schedule_revision: Option<i32>,
}

async fn renew_typed_fanout_lease<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<TypedFanoutRenewed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE outbox_events
   SET lease_expires_at = now() + make_interval(secs => $1::double precision), updated_at = now()
 WHERE id = $2::bigint AND status = 'processing' AND lease_token = $3::uuid
RETURNING event_type,
          aggregate_id,
          fanout_cursor,
          fanout_upper_bound,
          (payload ->> 'schedule_revision')::integer AS schedule_revision",
            vec![
                (s.outbox_lease_seconds as f64).into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?;
    let Some(r) = row else { return Ok(None) };
    let upper: Option<i64> = r.try_get("", "fanout_upper_bound")?;
    Ok(Some(TypedFanoutRenewed {
        event_type: r.try_get("", "event_type")?,
        aggregate_id: r.try_get("", "aggregate_id")?,
        fanout_cursor: r.try_get("", "fanout_cursor")?,
        fanout_upper_bound: upper
            .ok_or_else(|| DbErr::Custom("outbox:fanout_upper_bound_missing".to_string()))?,
        schedule_revision: r.try_get("", "schedule_revision")?,
    }))
}

async fn fan_out_event_participants_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let Some(st) = renew_typed_fanout_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };

    let event_row = tx
        .query_one_raw(stmt(
            "SELECT status, (starts_at <= now()) AS already_started, pid, title FROM events WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(ev) = event_row else {
        return Ok(BatchStep::Done);
    };
    let status: String = ev.try_get("", "status")?;
    let already_started: bool = ev.try_get("", "already_started")?;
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
        .take(140)
        .collect();
    let display_title = if safe_title.is_empty() {
        "This event"
    } else {
        safe_title.as_str()
    };
    let in_app_target_path = format!("/events/{event_pid}");

    let (notif_type, status_filter, dedupe_sql, in_app_title, in_app_body, extra_param): (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        String,
        Option<i32>,
    ) = match st.event_type.as_str() {
        outbox_events::EVENT_CANCELLED => {
            if status != "cancelled" {
                return Ok(BatchStep::Done);
            }
            (
                "event_cancelled",
                "((ep.participation_type = 'attendee' AND ep.status IN ('registered', 'pending')) OR (ep.participation_type = 'speaker' AND ep.status = 'approved'))",
                "$7::text || ':' || $4::bigint::text || ':' || b.user_id::text",
                "Event cancelled",
                format!("{display_title} has been cancelled."),
                None,
            )
        }
        outbox_events::EVENT_SCHEDULE_CHANGED => {
            if status != "published" || already_started {
                return Ok(BatchStep::Done);
            }
            let rev = st.schedule_revision.ok_or_else(|| {
                DbErr::Custom("outbox:invalid_schedule_revision_payload".to_string())
            })?;
            (
                "event_schedule_changed",
                "((ep.participation_type = 'attendee' AND ep.status = 'registered') OR (ep.participation_type = 'speaker' AND ep.status = 'approved'))",
                "'event_schedule_changed:' || $4::bigint::text || ':' || $11::integer::text || ':' || b.user_id::text",
                "Event schedule updated",
                format!("{display_title} schedule or location was updated. Check the event page for details."),
                Some(rev),
            )
        }
        outbox_events::EVENT_REMINDER_24H => {
            if status != "published" || already_started {
                return Ok(BatchStep::Done);
            }
            (
                "event_reminder_24h",
                "((ep.participation_type = 'attendee' AND ep.status = 'registered') OR (ep.participation_type = 'speaker' AND ep.status = 'approved'))",
                "$7::text || ':' || $4::bigint::text || ':' || b.user_id::text",
                "Event reminder",
                format!("{display_title} starts soon."),
                None,
            )
        }
        _ => return Err(DbErr::Custom("outbox:unknown_event_type".to_string())),
    };

    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let sql = format!(
        r"WITH batch AS (
    SELECT ep.id AS part_id,
           ep.user_id,
           u.email,
           (u.email_ownership_verified_at IS NOT NULL) AS ownership_verified
      FROM event_participations ep
      JOIN users u ON u.id = ep.user_id
     WHERE ep.event_id = $4::bigint
       AND {status_filter}
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND ep.id >  $1::bigint
       AND ep.id <= $2::bigint
     ORDER BY ep.id ASC
     LIMIT $3::bigint
),
ins_in_app AS (
    INSERT INTO user_notifications
           (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
            title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(), b.user_id, $4::bigint, $5::bigint, $7::text,
           {dedupe_sql},
           $8::text, $9::text, $10::text, now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $7::text, b.user_id, $4::bigint, $5::bigint,
           b.email, {dedupe_sql},
           'pending', now(), now()
      FROM batch b
     WHERE (NOT $6::boolean OR b.ownership_verified)
       AND NOT EXISTS (
           SELECT 1
             FROM email_suppressions es
            WHERE es.email_normalized = lower(btrim(b.email))
              AND es.active = true
       )
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(part_id) FROM batch) AS batch_last_cursor,
       (SELECT coalesce(array_agg(id), '{{}}') FROM ins) AS inserted_ids"
    );
    let mut params = vec![
        st.fanout_cursor.into(),
        st.fanout_upper_bound.into(),
        s.fanout_batch_size.into(),
        st.aggregate_id.into(),
        outbox_id.into(),
        policy.require_email_ownership_for_event_emails.into(),
        notif_type.into(),
        in_app_title.into(),
        in_app_body.into(),
        in_app_target_path.into(),
    ];
    if let Some(rev) = extra_param {
        params.push(rev.into());
    }

    let row = tx
        .query_one_raw(stmt(&sql, params))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_select_returned_no_row".to_string()))?;
    let selected_count: i64 = row.try_get("", "selected_count")?;
    if selected_count == 0 {
        return Ok(BatchStep::Done);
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
        return Ok(BatchStep::LeaseLost);
    }
    Ok(BatchStep::Progress(Progress {
        selected_count,
        batch_last_user_id: batch_last_cursor,
        inserted_ids,
    }))
}

async fn fan_out_event_participants_batch(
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
    let step = fan_out_event_participants_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(step)
}

/// Fan out transactional event lifecycle emails (`event.cancelled`, `event.schedule_changed`,
/// `event.reminder_24h`) to eligible participants in keyset batches over `event_participations.id`.
pub async fn fan_out_event_participants(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_event_participants_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}

async fn fan_out_admin_finalize_batch_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<BatchStep, DbErr> {
    let Some(st) = renew_typed_fanout_lease(tx, s, outbox_id, token).await? else {
        return Ok(BatchStep::LeaseLost);
    };
    let event_row = tx
        .query_one_raw(stmt(
            "SELECT status, finalized_at, registration_closes_at FROM events WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?;
    let Some(ev) = event_row else {
        return Ok(BatchStep::Done);
    };
    let status: String = ev.try_get("", "status")?;
    if status != "published" {
        return Ok(BatchStep::Done);
    }
    if ev
        .try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>("", "finalized_at")?
        .is_some()
        || ev
            .try_get::<Option<sea_orm::prelude::DateTimeWithTimeZone>>(
                "",
                "registration_closes_at",
            )?
            .is_none_or(|d| d > chrono::Utc::now().fixed_offset())
    {
        return Ok(BatchStep::Done);
    }

    let row = tx.query_one_raw(stmt("SELECT count(*) AS n FROM event_participations WHERE event_id = $1::bigint AND participation_type = 'attendee' AND status = 'pending'", vec![st.aggregate_id.into()])).await?;
    let pending = row
        .map(|r| r.try_get::<i64>("", "n"))
        .transpose()?
        .unwrap_or(0);
    if pending <= 0 {
        return Ok(BatchStep::Done);
    }

    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let row = tx
        .query_one_raw(stmt(
            r"WITH batch AS (
    SELECT u.id AS user_id, u.email
      FROM users u
     WHERE u.role = 'admin'
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND (NOT $6::boolean OR u.email_ownership_verified_at IS NOT NULL)
       AND NOT EXISTS (
           SELECT 1
             FROM email_suppressions es
            WHERE es.email_normalized = lower(btrim(u.email))
              AND es.active = true
       )
       AND u.id >  $1::bigint
       AND u.id <= $2::bigint
     ORDER BY u.id ASC
     LIMIT $3::bigint
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $7::text, b.user_id, $4::bigint, $5::bigint,
           b.email,
           $8::text || b.user_id::text,
           'pending', now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(user_id) FROM batch) AS batch_last_user_id,
       (SELECT coalesce(array_agg(id), '{}') FROM ins) AS inserted_ids",
            vec![
                st.fanout_cursor.into(),
                st.fanout_upper_bound.into(),
                s.fanout_batch_size.into(),
                st.aggregate_id.into(),
                outbox_id.into(),
                policy.require_email_ownership_for_event_emails.into(),
                "admin_finalize_reminder".into(),
                format!("admin.finalize_reminder:{}:", st.aggregate_id).into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:fanout_select_returned_no_row".to_string()))?;
    let selected_count: i64 = row.try_get("", "selected_count")?;
    if selected_count == 0 {
        return Ok(BatchStep::Done);
    }
    let batch_last_user_id: i64 = row
        .try_get::<Option<i64>>("", "batch_last_user_id")?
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
                batch_last_user_id.into(),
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
        return Ok(BatchStep::LeaseLost);
    }
    Ok(BatchStep::Progress(Progress {
        selected_count,
        batch_last_user_id,
        inserted_ids,
    }))
}

async fn fan_out_admin_finalize_batch(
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
    let step = fan_out_admin_finalize_batch_in_tx(&tx, s, outbox_id, token).await?;
    if step == BatchStep::LeaseLost {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(step)
}

/// Fan out `admin.finalize_reminder` to active verified admins in keyset batches.
pub async fn fan_out_admin_finalize_reminder(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    loop {
        match fan_out_admin_finalize_batch(&ctx.db, s, outbox_id, token).await {
            Ok(BatchStep::Done) => return FanOutResult::Done,
            Ok(BatchStep::LeaseLost) => return FanOutResult::LeaseLost,
            Ok(BatchStep::Progress(p)) => {
                enqueue_emails(ctx, outbox_id, &p.inserted_ids).await;
            }
            Err(err) => return classify_fan_out_error(&err),
        }
    }
}
