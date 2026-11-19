use crate::{
    errors::AppError,
    models::email_notifications::{Entity, Model},
    services::email_notifications::{enqueue, stmt, WRITE_PAUSES},
    settings::NotificationSettings,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DbErr, EntityTrait};
use std::{future::Future, time::Duration};
use uuid::Uuid;

/// The `write()` wrapper of the pseudocode (10.4.5): run `statement` until it succeeds, pausing
/// as `WRITE_PAUSES` says between tries. The last error is returned.
///
/// # Errors
/// The database error of the last try.
pub async fn write<F, Fut>(statement: F) -> Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<u64, DbErr>>,
{
    write_with(&WRITE_PAUSES, statement).await
}

/// `write` with explicit pauses (one try more than there are pauses).
///
/// # Errors
/// The database error of the last try.
pub async fn write_with<F, Fut>(pauses: &[Duration], mut statement: F) -> Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<u64, DbErr>>,
{
    let mut tries = 0;
    loop {
        match statement().await {
            Ok(rows) => return Ok(rows),
            Err(err) => {
                if tries >= pauses.len() {
                    return Err(err);
                }
                tokio::time::sleep(pauses[tries]).await;
                tries += 1;
            }
        }
    }
}

/// (a0) Postpone a row whose send permit could not be had in time. No claim, no attempt counted.
/// Returns the rows written (0: the row has an owner or is finished; nothing to do).
///
/// # Errors
/// A database error.
pub async fn defer<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET available_at = CASE WHEN status = 'pending'
                           THEN GREATEST(available_at,
                                         now() + make_interval(secs => $2::double precision))
                           ELSE available_at END,
       queued_at = NULL, updated_at = now()
 WHERE id = $1::bigint
   AND (status = 'pending' OR (status = 'sending' AND lease_expires_at <= now()))",
            vec![id.into(), (s.rate_limit_defer_seconds as f64).into()],
        ))
        .await?
        .rows_affected())
}

/// A claimed row (the `RETURNING` list of (a)).
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: i64,
    pub pid: Uuid,
    pub user_id: i64,
    pub event_id: Option<i64>,
    pub attempts: i32,
    pub message_id: Option<String>,
    /// Set when an earlier run started SMTP and never wrote the result: this send may be a
    /// duplicate.
    pub send_started_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
}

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
            r"UPDATE email_notifications
   SET status = 'sending', lease_token = $1::uuid,
       lease_expires_at = now() + make_interval(secs => $2::double precision),
       attempts = attempts + 1, queued_at = NULL, updated_at = now()
 WHERE id = $3::bigint
   AND attempts < $4::integer
   AND (   (status = 'pending' AND available_at     <= now())
        OR (status = 'sending' AND lease_expires_at <= now()))
RETURNING id, pid, user_id, event_id, attempts, message_id, send_started_at",
            vec![
                token.into(),
                (s.email_claim_lease_seconds as f64).into(),
                id.into(),
                s.email_max_attempts.into(),
            ],
        ))
        .await?;
    row.map(|r| {
        Ok(Claimed {
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            user_id: r.try_get("", "user_id")?,
            event_id: r.try_get("", "event_id")?,
            attempts: r.try_get("", "attempts")?,
            message_id: r.try_get("", "message_id")?,
            send_started_at: r.try_get("", "send_started_at")?,
        })
    })
    .transpose()
}

/// (b) Confirm the lease right before SMTP and extend it to cover the send and the result write
/// (`send_timeout + email_persist_margin`). `message_id` (the same on every attempt) is stored
/// in the same statement. `false`: the lease is lost, **do not send**.
///
/// # Errors
/// A database error.
pub async fn revalidate<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
    message_id: &str,
) -> Result<bool, DbErr> {
    let window = (s.send_timeout_seconds + s.email_persist_margin_seconds) as f64;
    Ok(db
        .query_one_raw(stmt(
            r"UPDATE email_notifications
   SET lease_expires_at = now() + make_interval(secs => $1::double precision),
       send_started_at = now(), message_id = $4::text, updated_at = now()
 WHERE id = $2::bigint AND status = 'sending' AND lease_token = $3::uuid
RETURNING lease_expires_at",
            vec![window.into(), id.into(), token.into(), message_id.into()],
        ))
        .await?
        .is_some())
}

/// (c) SMTP accepted. Returns the rows written (0: lease lost, `email_lease_lost_after_send`).
///
/// # Errors
/// A database error.
pub async fn mark_sent<C: ConnectionTrait>(db: &C, id: i64, token: Uuid) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'sent', sent_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = NULL, last_error = NULL, updated_at = now()
 WHERE id = $1::bigint AND lease_token = $2::uuid",
            vec![id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// (d) No longer eligible (before SMTP). Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn skip<C: ConnectionTrait>(
    db: &C,
    id: i64,
    token: Uuid,
    reason: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'skipped', skipped_reason = $1::text, lease_token = NULL,
       lease_expires_at = NULL, updated_at = now()
 WHERE id = $2::bigint AND lease_token = $3::uuid",
            vec![reason.into(), id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// (e) Transient failure: back to `pending` with backoff, or `failed` when out of attempts.
/// `outcome_unknown` keeps `send_started_at` (the provider may have accepted the message).
/// Returns the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_transient<C: ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
    code: &str,
    error: &str,
    outcome_unknown: bool,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status          = CASE WHEN attempts >= $1::integer THEN 'failed' ELSE 'pending' END,
       failed_at       = CASE WHEN attempts >= $1::integer THEN now() END,
       available_at    = now() + make_interval(
                             secs => LEAST($2::double precision * power(2, attempts - 1),
                                           $3::double precision)),
       send_started_at = CASE WHEN $4::boolean THEN send_started_at ELSE NULL END,
       lease_token = NULL, lease_expires_at = NULL, queued_at = NULL,
       last_error_code = $5::text, last_error = $6::text, updated_at = now()
 WHERE id = $7::bigint AND lease_token = $8::uuid",
            vec![
                s.email_max_attempts.into(),
                (s.email_retry_base_seconds as f64).into(),
                (s.email_retry_max_seconds as f64).into(),
                outcome_unknown.into(),
                code.into(),
                error.into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?
        .rows_affected())
}

/// (f) Permanent failure (SMTP 5xx, bad address, render error): the outcome is known. Returns
/// the rows written (0: lease lost).
///
/// # Errors
/// A database error.
pub async fn fail_permanent<C: ConnectionTrait>(
    db: &C,
    id: i64,
    token: Uuid,
    code: &str,
    error: &str,
) -> Result<u64, DbErr> {
    Ok(db
        .execute_raw(stmt(
            r"UPDATE email_notifications
   SET status = 'failed', failed_at = now(), send_started_at = NULL,
       lease_token = NULL, lease_expires_at = NULL,
       last_error_code = $1::text, last_error = $2::text, updated_at = now()
 WHERE id = $3::bigint AND lease_token = $4::uuid",
            vec![code.into(), error.into(), id.into(), token.into()],
        ))
        .await?
        .rows_affected())
}

/// Admin retry of a `failed` row (design 10.9): resets attempts, makes the row due now and
/// clears the error, then enqueues the worker best-effort.
///
/// # Errors
/// `NotFound`, `InvalidStateTransition`, or a database error.
pub async fn admin_retry(ctx: &AppContext, pid: Uuid) -> Result<Model, AppError> {
    let updated = Entity::find()
        .from_raw_sql(stmt(
            r"UPDATE email_notifications
   SET status = 'pending', attempts = 0, available_at = now(), queued_at = now(),
       failed_at = NULL, last_error_code = NULL, last_error = NULL,
       lease_token = NULL, lease_expires_at = NULL, updated_at = now()
 WHERE pid = $1::uuid AND status = 'failed'
RETURNING *",
            vec![pid.into()],
        ))
        .one(&ctx.db)
        .await?;
    let Some(row) = updated else {
        return match Model::find_by_pid(&ctx.db, pid).await? {
            None => Err(AppError::NotFound),
            Some(current) => Err(AppError::InvalidStateTransition {
                from: current.status,
                to: "pending".to_string(),
            }),
        };
    };
    if let Err(err) = enqueue(ctx, row.id).await {
        tracing::warn!(
            email_notification_id = row.id,
            error = %err,
            "enqueue after admin retry failed; email_notification_sweep will pick the row up"
        );
    }
    Ok(row)
}
