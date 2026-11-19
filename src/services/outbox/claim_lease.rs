use crate::{
    services::outbox::{stmt, Claimed, Renewed},
    settings::NotificationSettings,
};
use sea_orm::{ConnectionTrait, DbErr};
use uuid::Uuid;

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
