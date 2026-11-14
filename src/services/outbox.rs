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
    models::outbox_events::EVENT_PUBLISHED,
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

/// Event types the worker knows how to fan out.
#[must_use]
pub fn is_known_event_type(event_type: &str) -> bool {
    event_type == EVENT_PUBLISHED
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
