//! Outbox processing (design 10.4.4, 10.5): claim, lease renewal, keyset fan-out, completion,
//! failure and sweep. The SQL is the design's reference SQL, statement for statement; every time
//! comparison uses Postgres `now()`. `OutboxDispatchWorker` composes these functions, and tests
//! call them one by one to stop "in the middle" (design 15.4.1) without hooks in production code.
//!
//! Fencing: every write after the claim carries `lease_token = $token`. A write that matches no
//! row means the lease was lost; the caller must stop. Every release (complete, transient,
//! permanent, sweep close) clears both `lease_token` and `lease_expires_at`.

use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, DbErr, Statement,
    TransactionTrait, Value,
};
use uuid::Uuid;

use crate::{
    errors::db_sqlstate,
    models::{
        email_notifications::{
            self as email_model, ApplicationDecision, TYPE_ATTENDEE_APPLICATION_RECEIVED,
            TYPE_ATTENDEE_APPLICATION_REVIEWED, TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
            TYPE_WAITLIST_JOINED, TYPE_WAITLIST_PROMOTED,
        },
        outbox_events::{
            self as outbox_model, AGGREGATE_ATTENDEE_APPLICATION,
            AGGREGATE_SPEAKER_SUBMISSION_FALLBACK, ATTENDEE_APPLICATION_RECEIVED,
            ATTENDEE_APPLICATION_REVIEWED, EVENT_PUBLISHED, SPEAKER_FALLBACK_UNAVAILABLE,
            WAITLIST_JOINED, WAITLIST_PROMOTED,
        },
    },
    services::email_ownership_policies,
    settings::NotificationSettings,
    workers::{
        outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
        send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    },
};

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// A claimed outbox row (the `RETURNING` list of (a)).
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: i64,
    pub event_type: String,
    pub aggregate_id: i64,
    pub attempts: i32,
    pub fanout_cursor: i64,
    pub fanout_upper_bound: Option<i64>,
}

/// What (b) returns: the checkpoint under a valid lease.
#[derive(Debug, Clone, Copy)]
pub struct Renewed {
    pub aggregate_id: i64,
    pub fanout_cursor: i64,
    pub fanout_upper_bound: i64,
}

/// Result of one fan-out batch transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchStep {
    /// (b) matched no row: the lease is gone. Nothing was written.
    LeaseLost,
    /// The event is no longer `published`, or the batch was empty: the outbox row can complete.
    Done,
    /// A non-empty batch was committed (rows inserted, checkpoint moved).
    Progress(Progress),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Rows the batch SELECTed (the cursor advances from these).
    pub selected_count: i64,
    /// Highest `user_id` of the selected rows: the new `fanout_cursor`.
    pub batch_last_user_id: i64,
    /// `email_notifications.id` of the rows this batch actually inserted.
    pub inserted_ids: Vec<i64>,
}

/// Final result of a whole fan-out run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FanOutResult {
    Done,
    LeaseLost,
    /// A database error inside a batch (lock timeout, connection loss, statement timeout).
    Transient(String),
    Permanent(String),
}

/// A short, value-free description of a database error for `last_error` and logs: a database
/// error text can carry row values.
#[must_use]
pub fn error_code(err: &DbErr) -> String {
    match db_sqlstate(err) {
        Some(state) => format!("db_error:{state}"),
        None => match err {
            DbErr::Custom(text) if text.starts_with("outbox:") => text.clone(),
            _ => "db_error".to_string(),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// (a) claim, (b) renew
// ---------------------------------------------------------------------------------------------

/// (a) Claim the row if it is due (or its lease expired) and has attempts left. `None`: not yet
/// due, a valid owner exists, already finished, or out of attempts.
///
/// # Errors
/// A database error.
pub async fn claim<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<Claimed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE outbox_events
   SET status = 'processing',
       lease_token = $1::uuid,
       lease_expires_at = now() + make_interval(secs => $2::double precision),
       attempts = attempts + 1,
       queued_at = NULL,
       updated_at = now()
 WHERE id = $3::bigint
   AND attempts < $4::integer
   AND (   (status = 'pending'    AND available_at     <= now())
        OR (status = 'processing' AND lease_expires_at <= now()))
RETURNING id, event_type, aggregate_id, attempts, fanout_cursor, fanout_upper_bound",
            vec![
                token.into(),
                (s.outbox_lease_seconds as f64).into(),
                id.into(),
                s.outbox_max_attempts.into(),
            ],
        ))
        .await?;
    row.map(|r| {
        Ok(Claimed {
            id: r.try_get("", "id")?,
            event_type: r.try_get("", "event_type")?,
            aggregate_id: r.try_get("", "aggregate_id")?,
            attempts: r.try_get("", "attempts")?,
            fanout_cursor: r.try_get("", "fanout_cursor")?,
            fanout_upper_bound: r.try_get("", "fanout_upper_bound")?,
        })
    })
    .transpose()
}

/// (b) Extend the lease and read the checkpoint. `None`: the lease is lost.
///
/// # Errors
/// A database error, or a row without `fanout_upper_bound`.
pub async fn renew_lease<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<Renewed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE outbox_events
   SET lease_expires_at = now() + make_interval(secs => $1::double precision), updated_at = now()
 WHERE id = $2::bigint AND status = 'processing' AND lease_token = $3::uuid
RETURNING aggregate_id, fanout_cursor, fanout_upper_bound",
            vec![
                (s.outbox_lease_seconds as f64).into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?;
    let Some(r) = row else { return Ok(None) };
    let upper: Option<i64> = r.try_get("", "fanout_upper_bound")?;
    Ok(Some(Renewed {
        aggregate_id: r.try_get("", "aggregate_id")?,
        fanout_cursor: r.try_get("", "fanout_cursor")?,
        fanout_upper_bound: upper
            .ok_or_else(|| DbErr::Custom("outbox:fanout_upper_bound_missing".to_string()))?,
    }))
}

// ---------------------------------------------------------------------------------------------
// fan-out batch (10.5.2)
// ---------------------------------------------------------------------------------------------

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
    let status = tx
        .query_one_raw(stmt(
            "SELECT status FROM events WHERE id = $1::bigint",
            vec![st.aggregate_id.into()],
        ))
        .await?
        .map(|r| r.try_get::<String>("", "status"))
        .transpose()?;
    if status.as_deref() != Some("published") {
        return Ok(BatchStep::Done);
    }

    let policy = email_ownership_policies::load_effective_policy(tx).await?;

    // 3. select the batch and insert its rows in one statement (V15: data-modifying CTE)
    let row = tx
        .query_one_raw(stmt(
            r"WITH batch AS (
    SELECT p.user_id, u.email
      FROM notification_preferences p
      JOIN users u ON u.id = p.user_id
     WHERE p.notification_type = 'event_published'
       AND p.email_enabled
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND (NOT $6::boolean OR u.email_ownership_verified_at IS NOT NULL)
       AND p.user_id >  $1::bigint
       AND p.user_id <= $2::bigint
     ORDER BY p.user_id ASC
     LIMIT $3::bigint
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), 'event_published', b.user_id, $4::bigint, $5::bigint,
           b.email, 'event_published:' || $4::bigint::text || ':' || b.user_id::text,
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

/// A database error inside a batch is transient (lock timeout, connection loss, statement
/// timeout: retrying can help). An `outbox:` error is a row that can never succeed (no bound, no
/// cursor, a selection that returned nothing): permanent, since retrying the same row six times
/// only delays the `failed` state. (The DDL `ck_outbox_events_fanout_bound` makes a NULL bound
/// unreachable; this is the defence in depth.)
#[must_use]
pub fn classify_fan_out_error(err: &DbErr) -> FanOutResult {
    let code = error_code(err);
    if code.starts_with("outbox:") {
        FanOutResult::Permanent(code)
    } else {
        FanOutResult::Transient(code)
    }
}

/// `perform_all_later(SendEmailNotificationWorker, ids)`; a failure is only logged.
async fn enqueue_emails(ctx: &AppContext, outbox_id: i64, ids: &[i64]) {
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

// ---------------------------------------------------------------------------------------------
// (d)-(f) results
// ---------------------------------------------------------------------------------------------

/// (d) Mark processed. Returns the number of rows written: 0 means the lease was lost.
///
/// # Errors
/// A database error.
pub async fn complete<C: ConnectionTrait>(db: &C, id: i64, token: Uuid) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE outbox_events
   SET status = 'processed', processed_at = now(),
       lease_token = NULL, lease_expires_at = NULL, last_error = NULL, updated_at = now()
 WHERE id = $1::bigint AND status = 'processing' AND lease_token = $2::uuid",
            vec![id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// (e) Transient failure: back to `pending` with backoff, or `failed` when out of attempts.
/// Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_transient<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
    error: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE outbox_events
   SET status       = CASE WHEN attempts >= $1::integer THEN 'failed' ELSE 'pending' END,
       failed_at    = CASE WHEN attempts >= $1::integer THEN now() END,
       available_at = now() + make_interval(
                          secs => LEAST($2::double precision * power(2, attempts - 1),
                                        $3::double precision)),
       lease_token = NULL, lease_expires_at = NULL, queued_at = NULL,
       last_error = $4::text, updated_at = now()
 WHERE id = $5::bigint AND lease_token = $6::uuid",
            vec![
                s.outbox_max_attempts.into(),
                (s.outbox_retry_base_seconds as f64).into(),
                (s.outbox_retry_max_seconds as f64).into(),
                error.into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?
        .rows_affected())
}

/// (f) Permanent failure. Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_permanent<C: ConnectionTrait>(
    db: &C,
    id: i64,
    token: Uuid,
    error: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE outbox_events
   SET status = 'failed', failed_at = now(),
       lease_token = NULL, lease_expires_at = NULL, last_error = $1::text, updated_at = now()
 WHERE id = $2::bigint AND lease_token = $3::uuid",
            vec![error.into(), id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

// ---------------------------------------------------------------------------------------------
// sweep (g), (h), (i)
// ---------------------------------------------------------------------------------------------

/// (g) close abandoned rows that are out of attempts, then (h) mark and return the rows to
/// enqueue. Returns their ids; (i) is [`sweep_and_enqueue`].
///
/// # Errors
/// A database error.
pub async fn sweep<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
) -> Result<Vec<i64>, DbErr> {
    // (g)
    db.execute_raw(stmt(
        r"UPDATE outbox_events
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error = 'lease_expired_after_max_attempts', updated_at = now()
 WHERE status = 'processing' AND lease_expires_at <= now() AND attempts >= $1::integer",
        vec![s.outbox_max_attempts.into()],
    ))
    .await?;
    // (h)
    let rows = db
        .query_all_raw(stmt(
            r"UPDATE outbox_events SET queued_at = now(), updated_at = now()
 WHERE id IN (
     SELECT id FROM outbox_events
      WHERE attempts < $1::integer
        AND (   (status = 'pending'    AND available_at     <= now())
             OR (status = 'processing' AND lease_expires_at <= now()))
        AND (queued_at IS NULL
             OR queued_at <= now() - make_interval(secs => $2::double precision))
      ORDER BY id
      LIMIT $3::bigint
      FOR UPDATE SKIP LOCKED)
RETURNING id",
            vec![
                s.outbox_max_attempts.into(),
                (s.requeue_after_seconds as f64).into(),
                s.sweep_batch_size.into(),
            ],
        ))
        .await?;
    let mut ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    Ok(ids)
}

/// Queue key of an outbox job.
#[must_use]
pub fn unique_key(outbox_id: i64) -> String {
    format!("outbox:{outbox_id}")
}

/// Enqueue `OutboxDispatchWorker` for one outbox row (unique per row).
///
/// # Errors
/// The queue's error (in `ForegroundBlocking`, also the job's own error).
pub async fn enqueue(ctx: &AppContext, outbox_id: i64) -> loco_rs::Result<()> {
    OutboxDispatchWorker::perform_later_unique(
        ctx,
        OutboxDispatchArgs {
            outbox_event_id: outbox_id,
        },
        unique_key(outbox_id),
    )
    .await?;
    Ok(())
}

/// Outcome of one sweep run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepReport {
    /// Ids returned by (h).
    pub marked: Vec<i64>,
    /// How many of them could not be enqueued (logged; they carry `queued_at`, so they come back
    /// after `requeue_after_seconds`).
    pub enqueue_failures: usize,
}

/// Steps (g), (h), (i) of the `outbox_sweep` task.
///
/// # Errors
/// A database error from (g) or (h). Enqueue failures are counted, not raised.
pub async fn sweep_and_enqueue(
    ctx: &AppContext,
    s: &NotificationSettings,
) -> Result<SweepReport, DbErr> {
    let marked = sweep(&ctx.db, s).await?;
    let mut enqueue_failures = 0;
    for id in &marked {
        if let Err(err) = enqueue(ctx, *id).await {
            enqueue_failures += 1;
            tracing::warn!(outbox_event_id = *id, error = %err, "outbox_sweep: enqueue failed");
        }
    }
    tracing::info!(
        task = "outbox_sweep",
        marked = marked.len(),
        enqueue_failures,
        "outbox_sweep finished"
    );
    Ok(SweepReport {
        marked,
        enqueue_failures,
    })
}

/// Best-effort post-commit enqueue of `OutboxDispatchWorker`; a failure is logged only and the
/// outbox row remains `pending` for `outbox_sweep` to pick up.
pub async fn enqueue_after_commit(ctx: &AppContext, outbox_id: i64) {
    if let Err(err) = enqueue(ctx, outbox_id).await {
        tracing::warn!(
            outbox_event_id = outbox_id,
            error = %err,
            "outbox post-commit enqueue failed; outbox_sweep will recover"
        );
    }
}

/// Insert an `attendee_application.received` outbox row inside the caller's transaction.
///
/// The payload carries only `{ "application_id": <i64> }` (no `reason`, `review_note`, or
/// `online_url`).
///
/// # Errors
/// A database error.
pub async fn insert_attendee_application_received<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key = outbox_model::attendee_application_received_dedupe_key(application_id);
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            ATTENDEE_APPLICATION_RECEIVED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            dedupe_key.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert an `attendee_application.reviewed` outbox row inside the caller's transaction.
///
/// The payload carries only `{ "application_id": <i64>, "decision": "approved"|"rejected" }`.
///
/// # Errors
/// A database error.
pub async fn insert_attendee_application_reviewed<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    decision: ApplicationDecision,
) -> Result<Option<i64>, DbErr> {
    let dedupe_key =
        outbox_model::attendee_application_reviewed_dedupe_key(application_id, decision.as_str());
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'decision', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            ATTENDEE_APPLICATION_REVIEWED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            dedupe_key.into(),
            decision.as_str().into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `waitlist.joined` outbox row inside the caller's transaction (design 10.18).
///
/// The payload carries only `{ "application_id": <i64>, "source_type": "direct" |
/// "speaker_fallback" }` (no `reason`, `online_url` or other private text).
///
/// # Errors
/// A database error.
pub async fn insert_waitlist_joined<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    source_type: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'source_type', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            WAITLIST_JOINED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            outbox_model::waitlist_joined_dedupe_key(application_id).into(),
            source_type.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `waitlist.promoted` outbox row inside the caller's transaction (design 10.18).
///
/// The payload carries only `{ "application_id": <i64>, "promoted_mode": "auto_fifo" |
/// "admin_fifo" | "admin_override" }`; an override reason never reaches it.
///
/// # Errors
/// A database error.
pub async fn insert_waitlist_promoted<C: ConnectionTrait>(
    db: &C,
    application_id: i64,
    promoted_mode: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('application_id', $3::bigint, 'promoted_mode', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            WAITLIST_PROMOTED.into(),
            AGGREGATE_ATTENDEE_APPLICATION.into(),
            application_id.into(),
            outbox_model::waitlist_promoted_dedupe_key(application_id).into(),
            promoted_mode.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

/// Insert a `speaker_fallback.unavailable` outbox row inside the caller's transaction (design
/// 10.18). The aggregate is the fallback row.
///
/// The payload carries only `{ "fallback_id": <i64>, "outcome_reason": "<enum code>" }`.
///
/// # Errors
/// A database error.
pub async fn insert_speaker_fallback_unavailable<C: ConnectionTrait>(
    db: &C,
    fallback_id: i64,
    outcome_reason: &str,
) -> Result<Option<i64>, DbErr> {
    db.query_one_raw(stmt(
        r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
VALUES ($1::text, $2::text, $3::bigint, $4::text,
        jsonb_build_object('fallback_id', $3::bigint, 'outcome_reason', $5::text))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
        vec![
            SPEAKER_FALLBACK_UNAVAILABLE.into(),
            AGGREGATE_SPEAKER_SUBMISSION_FALLBACK.into(),
            fallback_id.into(),
            outbox_model::speaker_fallback_unavailable_dedupe_key(fallback_id).into(),
            outcome_reason.into(),
        ],
    ))
    .await?
    .map(|row| row.try_get::<i64>("", "id"))
    .transpose()
}

// ---------------------------------------------------------------------------------------------
// single-recipient dispatch (10.15, 10.18: attendee_application.*, waitlist.*,
// speaker_fallback.unavailable)
// ---------------------------------------------------------------------------------------------

/// Result of one single-recipient dispatch transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleRecipientStep {
    /// The lease was lost; nothing was committed.
    LeaseLost,
    /// Transaction committed (`inserted_id` is `None` when `dedupe_key` already existed).
    Done { inserted_id: Option<i64> },
}

struct SingleRecipientRenewed {
    event_type: String,
    aggregate_id: i64,
    decision: Option<String>,
}

async fn renew_single_recipient_lease<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<SingleRecipientRenewed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE outbox_events
   SET lease_expires_at = now() + make_interval(secs => $1::double precision), updated_at = now()
 WHERE id = $2::bigint AND status = 'processing' AND lease_token = $3::uuid
RETURNING event_type, aggregate_id, payload ->> 'decision' AS decision",
            vec![
                (s.outbox_lease_seconds as f64).into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(SingleRecipientRenewed {
        event_type: r.try_get("", "event_type")?,
        aggregate_id: r.try_get("", "aggregate_id")?,
        decision: r.try_get("", "decision")?,
    }))
}

fn single_recipient_spec(st: &SingleRecipientRenewed) -> Result<(&'static str, String), DbErr> {
    match st.event_type.as_str() {
        ATTENDEE_APPLICATION_RECEIVED => Ok((
            TYPE_ATTENDEE_APPLICATION_RECEIVED,
            email_model::attendee_application_received_dedupe_key(st.aggregate_id),
        )),
        ATTENDEE_APPLICATION_REVIEWED => {
            let decision = st
                .decision
                .as_deref()
                .ok_or_else(|| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?
                .parse::<ApplicationDecision>()
                .map_err(|_| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?;
            Ok((
                TYPE_ATTENDEE_APPLICATION_REVIEWED,
                email_model::attendee_application_reviewed_dedupe_key(st.aggregate_id, decision),
            ))
        }
        WAITLIST_JOINED => Ok((
            TYPE_WAITLIST_JOINED,
            email_model::waitlist_joined_dedupe_key(st.aggregate_id),
        )),
        WAITLIST_PROMOTED => Ok((
            TYPE_WAITLIST_PROMOTED,
            email_model::waitlist_promoted_dedupe_key(st.aggregate_id),
        )),
        SPEAKER_FALLBACK_UNAVAILABLE => Ok((
            TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
            email_model::speaker_fallback_unavailable_dedupe_key(st.aggregate_id),
        )),
        _ => Err(DbErr::Custom("outbox:unknown_event_type".to_string())),
    }
}

/// The recipient lookup of an attendee-application-based outbox row: the aggregate is an
/// `attendee_applications.id`.
const TARGET_FROM_APPLICATION: &str = r"SELECT p.user_id, p.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM attendee_applications a
      JOIN event_participations p ON p.id = a.participation_id
      JOIN users u ON u.id = p.user_id
     WHERE a.id = $1::bigint";

/// The recipient lookup of a `speaker_fallback.unavailable` row: the aggregate is a
/// `speaker_submission_fallbacks.id`; the event comes from the speaker participation.
const TARGET_FROM_FALLBACK: &str = r"SELECT p.user_id, p.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM speaker_submission_fallbacks f
      JOIN speaker_submissions s ON s.id = f.submission_id
      JOIN event_participations p ON p.id = s.participation_id
      JOIN users u ON u.id = p.user_id
     WHERE f.id = $1::bigint";

/// Single-recipient dispatch inside an open transaction: renew lease, look up the application's
/// `(user_id, event_id, email)`, insert into `email_notifications` (`ON CONFLICT DO NOTHING`),
/// and bump `recipients_created` under lease fencing.
///
/// **Test seam: production code must call [`create_single_recipient`]**, which configures
/// `lock_timeout` and `statement_timeout`.
///
/// # Errors
/// A database error or `outbox:*` permanent payload error.
#[doc(hidden)]
pub async fn create_single_recipient_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<SingleRecipientStep, DbErr> {
    let Some(st) = renew_single_recipient_lease(tx, s, outbox_id, token).await? else {
        return Ok(SingleRecipientStep::LeaseLost);
    };
    let (notification_type, email_dedupe_key) = single_recipient_spec(&st)?;
    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let target_sql = if st.event_type == SPEAKER_FALLBACK_UNAVAILABLE {
        TARGET_FROM_FALLBACK
    } else {
        TARGET_FROM_APPLICATION
    };

    let row = tx
        .query_one_raw(stmt(
            &format!(
                r"WITH target AS (
    {target_sql}
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $2::text, t.user_id, t.event_id, $3::bigint,
           t.email, $4::text, 'pending', now(), now()
      FROM target t
     WHERE t.eligible
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*) FROM target) AS target_count,
       (SELECT id FROM ins LIMIT 1) AS inserted_id"
            ),
            vec![
                st.aggregate_id.into(),
                notification_type.into(),
                outbox_id.into(),
                email_dedupe_key.into(),
                policy.require_email_ownership_for_event_emails.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:single_recipient_select_returned_no_row".into()))?;

    let target_count: i64 = row.try_get("", "target_count")?;
    if target_count == 0 {
        return Err(DbErr::Custom("outbox:application_not_found".to_string()));
    }
    let inserted_id: Option<i64> = row.try_get("", "inserted_id")?;
    if inserted_id.is_some() {
        let updated = tx
            .execute_raw(stmt(
                r"UPDATE outbox_events
   SET recipients_created = recipients_created + 1,
       updated_at = now()
 WHERE id = $1::bigint AND lease_token = $2::uuid",
                vec![outbox_id.into(), token.into()],
            ))
            .await?
            .rows_affected();
        if updated == 0 {
            return Ok(SingleRecipientStep::LeaseLost);
        }
    }
    Ok(SingleRecipientStep::Done { inserted_id })
}

/// Dispatch one single-recipient outbox row in its own timeout-bounded transaction.
///
/// # Errors
/// A database error or `outbox:*` permanent error; the transaction is rolled back.
pub async fn create_single_recipient(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<SingleRecipientStep, DbErr> {
    let tx = db.begin().await?;
    tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
        .await?;
    tx.execute_unprepared(&format!(
        "SET LOCAL statement_timeout = '{}s'",
        s.fanout_statement_timeout_seconds
    ))
    .await?;
    let step = create_single_recipient_in_tx(&tx, s, outbox_id, token).await?;
    if step == SingleRecipientStep::LeaseLost {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(step)
}

/// Dispatch a transactional single-recipient outbox row (`attendee_application.*`,
/// `waitlist.*`, `speaker_fallback.unavailable`) and enqueue the created email row (best-effort
/// after commit).
pub async fn dispatch_attendee_application(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    match create_single_recipient(&ctx.db, s, outbox_id, token).await {
        Ok(SingleRecipientStep::LeaseLost) => FanOutResult::LeaseLost,
        Ok(SingleRecipientStep::Done { inserted_id }) => {
            if let Some(email_id) = inserted_id {
                enqueue_emails(ctx, outbox_id, &[email_id]).await;
            }
            FanOutResult::Done
        }
        Err(err) => classify_fan_out_error(&err),
    }
}

/// Event types the worker knows how to dispatch.
#[must_use]
pub fn is_known_event_type(event_type: &str) -> bool {
    matches!(
        event_type,
        EVENT_PUBLISHED
            | ATTENDEE_APPLICATION_RECEIVED
            | ATTENDEE_APPLICATION_REVIEWED
            | WAITLIST_JOINED
            | WAITLIST_PROMOTED
            | SPEAKER_FALLBACK_UNAVAILABLE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_bound_or_cursor_is_permanent_and_a_database_error_is_transient() {
        for custom in [
            "outbox:fanout_upper_bound_missing",
            "outbox:fanout_cursor_missing",
        ] {
            assert_eq!(
                classify_fan_out_error(&DbErr::Custom(custom.to_string())),
                FanOutResult::Permanent(custom.to_string())
            );
        }
        assert_eq!(
            classify_fan_out_error(&DbErr::Custom("connection reset".to_string())),
            FanOutResult::Transient("db_error".to_string())
        );
    }
}
