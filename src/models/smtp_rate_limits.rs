use std::time::Duration;

pub use super::_entities::smtp_rate_limits::{ActiveModel, Entity, Model};
use sea_orm::{entity::prelude::*, ConnectionTrait, DbBackend, Statement};
pub type SmtpRateLimits = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

// implement your read-oriented logic here
impl Model {
    /// Atomically acquire a single SMTP send permit from the PostgreSQL singleton bucket (`id = 1`).
    ///
    /// Returns `Ok(Some(wait))` when the caller reserved a permit and should sleep `wait` (outside
    /// any DB transaction or row lock) before sending, or `Ok(None)` when the next permit would
    /// require waiting longer than `max_wait` (no tokens consumed, zero dead tuples written).
    ///
    /// Self-healing: if row `id = 1` was missing, inserts `(1, burst - 1.0, clock_timestamp())`
    /// and grants an immediate zero-wait permit in one statement.
    ///
    /// # Errors
    /// Propagates database connectivity or query execution errors via `DbErr`.
    pub async fn try_acquire_permit<C: ConnectionTrait>(
        db: &C,
        rate_per_second: f64,
        burst: f64,
        max_wait: Duration,
    ) -> std::result::Result<Option<Duration>, DbErr> {
        let rate = if rate_per_second.is_finite() {
            rate_per_second.max(1.0)
        } else {
            1.0
        };
        let burst = if burst.is_finite() {
            burst.max(1.0)
        } else {
            1.0
        };
        let max_wait_secs = max_wait.as_secs_f64().max(0.0);

        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"INSERT INTO smtp_rate_limits (id, tokens, updated_at)
VALUES (1, $2::double precision - 1.0::double precision, clock_timestamp())
ON CONFLICT (id) DO UPDATE
   SET tokens = LEAST(
           $2::double precision,
           smtp_rate_limits.tokens
             + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - smtp_rate_limits.updated_at))::double precision)
               * $1::double precision
       ) - 1.0::double precision,
       updated_at = clock_timestamp()
 WHERE (
           1.0::double precision - LEAST(
               $2::double precision,
               smtp_rate_limits.tokens
                 + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - smtp_rate_limits.updated_at))::double precision)
                   * $1::double precision
           )
       ) <= ($3::double precision * $1::double precision)
RETURNING GREATEST(0.0::double precision, -tokens / $1::double precision) AS wait_secs",
                vec![rate.into(), burst.into(), max_wait_secs.into()],
            ))
            .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let wait_secs: f64 = row.try_get("", "wait_secs")?;
        Ok(Some(clamp_wait_duration(wait_secs, max_wait)))
    }

    /// Reset the singleton bucket state (`id = 1`) using `INSERT ... ON CONFLICT DO UPDATE`
    /// without issuing `DELETE` (compatible with `REVOKE DELETE ... FROM app_runtime`).
    ///
    /// # Errors
    /// Propagates database errors via `DbErr`.
    pub async fn reset_singleton<C: ConnectionTrait>(
        db: &C,
        initial_tokens: f64,
    ) -> std::result::Result<(), DbErr> {
        let tokens = if initial_tokens.is_finite() {
            initial_tokens.max(0.0)
        } else {
            1.0
        };
        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"INSERT INTO smtp_rate_limits (id, tokens, updated_at)
VALUES (1, $1::double precision, clock_timestamp())
ON CONFLICT (id) DO UPDATE
   SET tokens = EXCLUDED.tokens,
       updated_at = EXCLUDED.updated_at",
            vec![tokens.into()],
        ))
        .await?;
        Ok(())
    }
}

/// Sanitize and bound the PostgreSQL-computed wait interval so IEEE-754 rounding or `-0.0`
/// can never produce a panic or violate `max_wait`.
#[must_use]
pub fn clamp_wait_duration(wait_secs: f64, max_wait: Duration) -> Duration {
    if !wait_secs.is_finite() || wait_secs <= 0.0 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(wait_secs.min(max_wait.as_secs_f64()))
    }
}

// implement your write-oriented logic here
impl ActiveModel {}

// implement your custom finders, selectors oriented logic here
impl Entity {}
