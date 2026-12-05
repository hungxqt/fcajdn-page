//! ChatOps delivery queue & audit history domain model (`chatops_deliveries`, `P3-F03`).

use std::str::FromStr;

use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement, Value};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::chatops_deliveries::{self, ActiveModel, Column, Entity, Model};

pub type ChatopsDeliveries = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

/// Lifecycle state of a `chatops_deliveries` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChatopsDeliveryStatus {
    Pending,
    Delivering,
    Sent,
    Failed,
}

impl ChatopsDeliveryStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Delivering => "delivering",
            Self::Sent => "sent",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for ChatopsDeliveryStatus {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "delivering" => Ok(Self::Delivering),
            "sent" => Ok(Self::Sent),
            "failed" => Ok(Self::Failed),
            _ => Err("unknown chatops delivery status"),
        }
    }
}

/// Delivery row claimed by `ChatOpsDispatchWorker` under a fencing `lease_token`.
#[derive(Debug, Clone)]
pub struct ClaimedDelivery {
    pub id: i64,
    pub pid: Uuid,
    pub endpoint_id: i64,
    pub event_id: Option<i64>,
    pub trigger_type: String,
    pub payload_json: serde_json::Value,
    pub attempt_count: i16,
    pub max_attempts: i16,
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// Insert a new delivery row if `dedupe_key` is unused (`ON CONFLICT (dedupe_key) DO NOTHING`).
/// Returns `Some(delivery_id)` when inserted, `None` when deduplicated.
///
/// # Errors
/// Returns `DbErr` on insert failure.
pub async fn enqueue_deduped<C: ConnectionTrait>(
    db: &C,
    endpoint_id: i64,
    event_id: Option<i64>,
    trigger_type: &str,
    dedupe_key: &str,
    payload_json: serde_json::Value,
    max_attempts: i16,
) -> Result<Option<(i64, Uuid)>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"INSERT INTO chatops_deliveries (
                endpoint_id, event_id, trigger_type, dedupe_key, payload_json, max_attempts
            )
            VALUES ($1::bigint, $2::bigint, $3::varchar, $4::varchar, $5::jsonb, $6::smallint)
            ON CONFLICT (dedupe_key) DO NOTHING
            RETURNING id, pid",
            vec![
                endpoint_id.into(),
                Value::BigInt(event_id),
                trigger_type.into(),
                dedupe_key.into(),
                Value::Json(Some(Box::new(payload_json))),
                max_attempts.into(),
            ],
        ))
        .await?;
    row.map(|r| Ok((r.try_get("", "id")?, r.try_get("", "pid")?)))
        .transpose()
}

/// Stamp `last_enqueued_at = now()` after enqueuing onto `pg_loco_queue` so `chatops_sweep`
/// does not immediately re-enqueue an active job before its delay/run window.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn mark_enqueued<C: ConnectionTrait>(db: &C, delivery_id: i64) -> Result<(), DbErr> {
    db.execute_raw(stmt(
        r"UPDATE chatops_deliveries
             SET last_enqueued_at = now(),
                 updated_at = now()
           WHERE id = $1::bigint",
        vec![delivery_id.into()],
    ))
    .await?;
    Ok(())
}

/// Atomically claim a due pending row (or expired-lease delivering row) with `lease_token`.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn claim<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
    lease_token: Uuid,
    lease_seconds: u64,
) -> Result<Option<ClaimedDelivery>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'delivering',
                     lease_token = $1::uuid,
                     lease_expires_at = now() + make_interval(secs => $2::double precision),
                     attempt_count = attempt_count + 1,
                     last_enqueued_at = NULL,
                     updated_at = now()
               WHERE id = $3::bigint
                 AND attempt_count < max_attempts
                 AND (   (status = 'pending'    AND next_attempt_at <= now())
                      OR (status = 'delivering' AND lease_expires_at <= now()))
             RETURNING id, pid, endpoint_id, event_id, trigger_type, payload_json, attempt_count, max_attempts",
            vec![
                lease_token.into(),
                (lease_seconds as f64).into(),
                delivery_id.into(),
            ],
        ))
        .await?;
    row.map(|r| {
        Ok(ClaimedDelivery {
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            endpoint_id: r.try_get("", "endpoint_id")?,
            event_id: r.try_get("", "event_id")?,
            trigger_type: r.try_get("", "trigger_type")?,
            payload_json: r.try_get("", "payload_json")?,
            attempt_count: r.try_get("", "attempt_count")?,
            max_attempts: r.try_get("", "max_attempts")?,
        })
    })
    .transpose()
}

/// Defer a pending due row for per-endpoint pacing without incrementing `attempt_count`.
/// Returns `true` if a pending row was deferred.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn defer_for_pacing<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
    delay_ms: i64,
) -> Result<bool, DbErr> {
    let res = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET next_attempt_at = GREATEST(
                       next_attempt_at,
                       now() + ($2::bigint * interval '1 millisecond')
                     ),
                     last_enqueued_at = now(),
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'pending'
                 AND next_attempt_at <= now()",
            vec![delivery_id.into(), delay_ms.max(100).into()],
        ))
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Fail a pending delivery cleanly when its endpoint has already been disabled or deleted.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn fail_if_endpoint_disabled<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
) -> Result<bool, DbErr> {
    let res = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'failed',
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     last_enqueued_at = NULL,
                     error_code = 'endpoint_disabled',
                     error_summary = 'Endpoint was disabled before delivery attempt',
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status IN ('pending', 'delivering')",
            vec![delivery_id.into()],
        ))
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Mark a leased delivery row as `sent`. Returns `true` iff our lease was still valid.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn mark_sent<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
    lease_token: Uuid,
    http_status: i16,
) -> Result<bool, DbErr> {
    let res = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'sent',
                     http_status = $3::smallint,
                     error_code = NULL,
                     error_summary = NULL,
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     sent_at = now(),
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'delivering'
                 AND lease_token = $2::uuid",
            vec![delivery_id.into(), lease_token.into(), http_status.into()],
        ))
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Record a transient delivery failure under our `lease_token`.
/// Transitions to `'pending'` with `next_attempt_at` if attempts remain (`Ok(Some(true))`),
/// or transitions to `'failed'` once `attempt_count >= max_attempts` (`Ok(Some(false))`).
/// Returns `Ok(None)` if the lease was lost.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn mark_transient_outcome<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
    lease_token: Uuid,
    delay_seconds: u64,
    http_status: Option<i16>,
    error_code: &str,
    error_summary: &str,
) -> Result<Option<bool>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = CASE
                       WHEN attempt_count < max_attempts THEN 'pending'
                       ELSE 'failed'
                     END,
                     next_attempt_at = CASE
                       WHEN attempt_count < max_attempts
                         THEN now() + make_interval(secs => $3::double precision)
                       ELSE next_attempt_at
                     END,
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     last_enqueued_at = CASE
                       WHEN attempt_count < max_attempts THEN now()
                       ELSE NULL
                     END,
                     http_status = $4::smallint,
                     error_code = $5::varchar,
                     error_summary = $6::varchar,
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'delivering'
                 AND lease_token = $2::uuid
             RETURNING (status = 'pending') AS will_retry",
            vec![
                delivery_id.into(),
                lease_token.into(),
                (delay_seconds as f64).into(),
                Value::SmallInt(http_status),
                error_code.into(),
                error_summary.into(),
            ],
        ))
        .await?;
    row.map(|r| r.try_get("", "will_retry")).transpose()
}

/// Record an immediate permanent failure (`4xx` or `egress_blocked`) under our `lease_token`.
/// Returns `true` iff our lease was still valid.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn mark_permanent_failure<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
    lease_token: Uuid,
    http_status: Option<i16>,
    error_code: &str,
    error_summary: &str,
) -> Result<bool, DbErr> {
    let res = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'failed',
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     last_enqueued_at = NULL,
                     http_status = $3::smallint,
                     error_code = $4::varchar,
                     error_summary = $5::varchar,
                     updated_at = now()
               WHERE id = $1::bigint
                 AND status = 'delivering'
                 AND lease_token = $2::uuid",
            vec![
                delivery_id.into(),
                lease_token.into(),
                Value::SmallInt(http_status),
                error_code.into(),
                error_summary.into(),
            ],
        ))
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Reclaim expired `'delivering'` leases (failing rows that exhausted `max_attempts` and moving
/// recoverable rows back to `'pending'`), then claim up to `batch_limit` due pending deliveries
/// whose endpoints are enabled and stamp `last_enqueued_at = now()` so workers can pick them up.
///
/// # Errors
/// Returns `DbErr` on SQL failure.
pub async fn reclaim_and_select_due_ids<C: ConnectionTrait>(
    db: &C,
    batch_limit: u64,
    requeue_after_seconds: u64,
) -> Result<(u64, Vec<i64>), DbErr> {
    let exhausted = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'failed',
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     last_enqueued_at = NULL,
                     error_code = COALESCE(error_code, 'lease_exhausted'),
                     error_summary = COALESCE(error_summary, 'Delivery worker lease expired at max attempts'),
                     updated_at = now()
               WHERE status = 'delivering'
                 AND lease_expires_at <= now()
                 AND attempt_count >= max_attempts",
            vec![],
        ))
        .await?
        .rows_affected();

    let reclaimed = db
        .execute_raw(stmt(
            r"UPDATE chatops_deliveries
                 SET status = 'pending',
                     next_attempt_at = now(),
                     lease_token = NULL,
                     lease_expires_at = NULL,
                     last_enqueued_at = NULL,
                     updated_at = now()
               WHERE status = 'delivering'
                 AND lease_expires_at <= now()
                 AND attempt_count < max_attempts",
            vec![],
        ))
        .await?
        .rows_affected();

    let rows = db
        .query_all_raw(stmt(
            r"WITH due AS (
                  SELECT cd.id
                    FROM chatops_deliveries cd
                    JOIN chatops_endpoints ce ON ce.id = cd.endpoint_id
                   WHERE ce.is_enabled = true
                     AND cd.status = 'pending'
                     AND cd.next_attempt_at <= now()
                     AND cd.attempt_count < cd.max_attempts
                     AND (
                       cd.last_enqueued_at IS NULL
                       OR cd.last_enqueued_at <= now() - make_interval(secs => $1::double precision)
                     )
                   ORDER BY cd.next_attempt_at ASC, cd.id ASC
                   LIMIT $2::bigint
              )
              UPDATE chatops_deliveries cd
                 SET last_enqueued_at = now(),
                     updated_at = now()
                FROM due
               WHERE cd.id = due.id
             RETURNING cd.id",
            vec![
                (requeue_after_seconds as f64).into(),
                (batch_limit as i64).into(),
            ],
        ))
        .await?;

    let mut ids = Vec::with_capacity(rows.len());
    for r in rows {
        ids.push(r.try_get("", "id")?);
    }

    Ok((exhausted + reclaimed, ids))
}

/// Delete aged finished (`sent` or `failed`) deliveries older than `retention_days` in one batch.
///
/// # Errors
/// Returns `DbErr` on delete failure.
pub async fn purge_expired_batch<C: ConnectionTrait>(
    db: &C,
    retention_days: u64,
    batch_size: u64,
) -> Result<u64, DbErr> {
    let res = db
        .execute_raw(stmt(
            r"WITH doomed AS (
                  SELECT id
                    FROM chatops_deliveries
                   WHERE status IN ('sent', 'failed')
                     AND created_at < now() - make_interval(days => $1::integer)
                   ORDER BY created_at ASC, id ASC
                   LIMIT $2::bigint
              )
              DELETE FROM chatops_deliveries cd
               USING doomed
               WHERE cd.id = doomed.id",
            vec![(retention_days as i32).into(), (batch_size as i64).into()],
        ))
        .await?;
    Ok(res.rows_affected())
}
