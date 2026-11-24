use std::collections::BTreeMap;

pub use super::_entities::http_rate_limits::{ActiveModel, Entity, Model};
use crate::errors::AppError;
use sea_orm::{entity::prelude::*, ConnectionTrait, DbBackend, Statement};
pub type HttpRateLimits = Entity;

pub const MAX_BUCKET_KEY_LEN: usize = 160;
const METRIC_TOTAL_PREFIX: &str = "metric:rl_429:";
const METRIC_5M_PREFIX: &str = "metric:rl_429_5m:";

/// Result of peeking or consuming one HTTP token-bucket permit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RateLimitDecision {
    Allowed { remaining_tokens: f64 },
    Rejected { retry_after_seconds: u64 },
}

/// Aggregated UNLOGGED HTTP rate-limiter observability counters for `/_metrics` & `ops_report`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpRateLimitMetrics {
    pub active_buckets: i64,
    pub rejected_1h: i64,
    pub rejected_by_scope: BTreeMap<String, u64>,
}

fn validate_bucket_key(bucket_key: &str) -> Result<(), AppError> {
    if bucket_key.is_empty() || bucket_key.len() > MAX_BUCKET_KEY_LEN {
        return Err(AppError::Internal(format!(
            "http_rate_limits bucket_key length {} out of bounds (1..={MAX_BUCKET_KEY_LEN})",
            bucket_key.len()
        )));
    }
    Ok(())
}

fn sanitize_rate_and_burst(rate_per_second: f64, burst: f64) -> (f64, f64) {
    let rate = if rate_per_second.is_finite() {
        rate_per_second.clamp(1e-6, 1e6)
    } else {
        1.0
    };
    let burst = if burst.is_finite() {
        burst.clamp(1.0, 1e6)
    } else {
        1.0
    };
    (rate, burst)
}

#[must_use]
pub fn compute_retry_after_seconds(avail_before: f64, rate_per_second: f64) -> u64 {
    let rate = if rate_per_second.is_finite() && rate_per_second > 0.0 {
        rate_per_second
    } else {
        1.0
    };
    let clamped_avail = if avail_before.is_finite() {
        avail_before.clamp(0.0, 0.999_999)
    } else {
        0.0
    };
    let deficit = (1.0 - clamped_avail).max(0.0);
    let secs = ((deficit / rate) - 1e-9).ceil();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = if secs.is_finite() && secs >= 1.0 {
        secs.min(86_400.0) as u64
    } else {
        1
    };
    rounded.max(1)
}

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

impl Model {
    /// Atomically evaluate and consume 1 token from `bucket_key` in `UNLOGGED TABLE http_rate_limits`.
    ///
    /// Never writes a row or updates `tokens` when `avail < 1.0`, preventing dead-tuple bloat
    /// during active brute-force / denial-of-service floods.
    ///
    /// # Errors
    /// Propagates database errors via [`AppError`].
    pub async fn check_and_consume<C: ConnectionTrait>(
        db: &C,
        bucket_key: &str,
        rate_per_second: f64,
        burst: f64,
        ttl_seconds: i64,
    ) -> Result<RateLimitDecision, AppError> {
        validate_bucket_key(bucket_key)?;
        let (rate, burst) = sanitize_rate_and_burst(rate_per_second, burst);
        let ttl = ttl_seconds.clamp(60, 86_400);

        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"WITH cur AS (
                    SELECT tokens, updated_at, expires_at
                      FROM http_rate_limits
                     WHERE bucket_key = $1
                  ),
                  effective AS (
                    SELECT CASE
                             WHEN expires_at <= clock_timestamp() THEN $3::double precision
                             ELSE LEAST(
                               $3::double precision,
                               tokens + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - updated_at))::double precision)
                                 * $2::double precision
                             )
                           END AS avail
                      FROM cur
                  ),
                  upserted AS (
                    INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at)
                    SELECT $1,
                           COALESCE((SELECT avail FROM effective), $3::double precision) - 1.0::double precision,
                           clock_timestamp(),
                           clock_timestamp() + ($4::bigint * interval '1 second')
                     WHERE COALESCE((SELECT avail FROM effective), $3::double precision) >= 1.0::double precision
                    ON CONFLICT (bucket_key) DO UPDATE
                       SET tokens = CASE
                             WHEN http_rate_limits.expires_at <= clock_timestamp()
                               THEN $3::double precision - 1.0::double precision
                             ELSE LEAST(
                               $3::double precision,
                               http_rate_limits.tokens
                                 + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - http_rate_limits.updated_at))::double precision)
                                   * $2::double precision
                             ) - 1.0::double precision
                           END,
                           updated_at = clock_timestamp(),
                           expires_at = EXCLUDED.expires_at
                     WHERE (
                             CASE
                               WHEN http_rate_limits.expires_at <= clock_timestamp() THEN $3::double precision
                               ELSE LEAST(
                                 $3::double precision,
                                 http_rate_limits.tokens
                                   + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - http_rate_limits.updated_at))::double precision)
                                     * $2::double precision
                               )
                             END
                           ) >= 1.0::double precision
                    RETURNING tokens
                  )
                  SELECT
                    (SELECT tokens FROM upserted) AS remaining_tokens,
                    COALESCE((SELECT avail FROM effective), $3::double precision) AS avail_before",
                vec![bucket_key.into(), rate.into(), burst.into(), ttl.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("http_rate_limits check returned no row".into()))?;

        let remaining: Option<f64> = row.try_get("", "remaining_tokens")?;
        if let Some(tokens) = remaining {
            return Ok(RateLimitDecision::Allowed {
                remaining_tokens: tokens.max(0.0),
            });
        }
        let avail_before: f64 = row.try_get("", "avail_before")?;
        // If `avail_before >= 1.0` yet `upserted` returned None, a concurrent winner consumed the
        // last available token during `ON CONFLICT DO UPDATE` EvalPlanQual recheck.
        let effective_avail = if avail_before >= 1.0 {
            0.0
        } else {
            avail_before
        };
        Ok(RateLimitDecision::Rejected {
            retry_after_seconds: compute_retry_after_seconds(effective_avail, rate),
        })
    }

    /// Inspect `bucket_key` without mutating or inserting a row (for `API-71` invalid-scan gating).
    ///
    /// # Errors
    /// Propagates database errors via [`AppError`].
    pub async fn peek_bucket<C: ConnectionTrait>(
        db: &C,
        bucket_key: &str,
        rate_per_second: f64,
        burst: f64,
    ) -> Result<RateLimitDecision, AppError> {
        validate_bucket_key(bucket_key)?;
        let (rate, burst) = sanitize_rate_and_burst(rate_per_second, burst);

        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT CASE
                           WHEN expires_at <= clock_timestamp() THEN $2::double precision
                           ELSE LEAST(
                             $2::double precision,
                             tokens + GREATEST(0.0::double precision, EXTRACT(EPOCH FROM (clock_timestamp() - updated_at))::double precision)
                               * $1::double precision
                           )
                         END AS avail
                    FROM http_rate_limits
                   WHERE bucket_key = $3",
                vec![rate.into(), burst.into(), bucket_key.into()],
            ))
            .await?;

        let Some(row) = row else {
            return Ok(RateLimitDecision::Allowed {
                remaining_tokens: burst,
            });
        };
        let avail: f64 = row.try_get("", "avail")?;
        if avail >= 1.0 {
            Ok(RateLimitDecision::Allowed {
                remaining_tokens: avail,
            })
        } else {
            Ok(RateLimitDecision::Rejected {
                retry_after_seconds: compute_retry_after_seconds(avail, rate),
            })
        }
    }

    /// Increment durable multi-replica HTTP 429 counters (total per scope + 5-minute rolling bin).
    ///
    /// # Errors
    /// Propagates database errors via [`AppError`].
    pub async fn record_rejection_metric<C: ConnectionTrait>(
        db: &C,
        scope_name: &str,
    ) -> Result<(), AppError> {
        let total_key = format!("{METRIC_TOTAL_PREFIX}{scope_name}");
        validate_bucket_key(&total_key)?;
        let bin = chrono::Utc::now().timestamp().div_euclid(300);
        let bin_key = format!("{METRIC_5M_PREFIX}{bin}");
        validate_bucket_key(&bin_key)?;

        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at)
              VALUES ($1, 1.0::double precision, clock_timestamp(), 'infinity'::timestamptz)
              ON CONFLICT (bucket_key) DO UPDATE
                 SET tokens = http_rate_limits.tokens + 1.0::double precision,
                     updated_at = clock_timestamp()",
            vec![total_key.into()],
        ))
        .await?;

        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at)
              VALUES ($1, 1.0::double precision, clock_timestamp(), clock_timestamp() + interval '65 minutes')
              ON CONFLICT (bucket_key) DO UPDATE
                 SET tokens = CASE
                       WHEN http_rate_limits.expires_at <= clock_timestamp() THEN 1.0::double precision
                       ELSE http_rate_limits.tokens + 1.0::double precision
                     END,
                     updated_at = clock_timestamp(),
                     expires_at = EXCLUDED.expires_at",
            vec![bin_key.into()],
        ))
        .await?;

        Ok(())
    }

    /// Purge up to `batch_size` expired token-bucket / rolling-metric rows in one statement.
    ///
    /// # Errors
    /// Propagates database errors via [`AppError`].
    pub async fn purge_expired<C: ConnectionTrait>(
        db: &C,
        batch_size: i64,
    ) -> Result<u64, AppError> {
        let limit = batch_size.clamp(1, 100_000);
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"WITH doomed AS (
                    SELECT bucket_key
                      FROM http_rate_limits
                     WHERE expires_at <= clock_timestamp()
                       AND bucket_key NOT LIKE 'metric:rl_429:%'
                     LIMIT $1
                  )
                  DELETE FROM http_rate_limits h
                  USING doomed d
                  WHERE h.bucket_key = d.bucket_key",
                vec![limit.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Collect active bucket count, trailing 1h rejections, and per-scope cumulative totals.
    ///
    /// # Errors
    /// Propagates database errors via [`AppError`].
    pub async fn collect_metrics<C: ConnectionTrait>(
        db: &C,
    ) -> Result<HttpRateLimitMetrics, AppError> {
        let summary = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                r"SELECT
                    COUNT(*) FILTER (
                      WHERE expires_at > clock_timestamp()
                        AND bucket_key NOT LIKE 'metric:%'
                    )::bigint AS active_buckets,
                    COALESCE(SUM(tokens) FILTER (
                      WHERE bucket_key LIKE 'metric:rl_429_5m:%'
                        AND updated_at > clock_timestamp() - interval '1 hour'
                        AND expires_at > clock_timestamp()
                    ), 0.0::double precision)::bigint AS rejected_1h
                  FROM http_rate_limits"
                    .to_string(),
            ))
            .await?
            .ok_or_else(|| {
                AppError::Internal("http_rate_limits metrics query returned no row".into())
            })?;

        let active_buckets: i64 = summary.try_get("", "active_buckets")?;
        let rejected_1h: i64 = summary.try_get("", "rejected_1h")?;

        let scope_rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT SUBSTRING(bucket_key FROM $1) AS scope,
                         GREATEST(0::bigint, tokens::bigint) AS rejected_total
                    FROM http_rate_limits
                   WHERE bucket_key LIKE 'metric:rl_429:%'
                   ORDER BY bucket_key ASC",
                vec![i32::try_from(METRIC_TOTAL_PREFIX.len() + 1)
                    .unwrap_or(15)
                    .into()],
            ))
            .await?;

        let mut rejected_by_scope = BTreeMap::new();
        for row in scope_rows {
            let scope: String = row.try_get("", "scope")?;
            let total: i64 = row.try_get("", "rejected_total")?;
            if let Ok(total_u64) = u64::try_from(total) {
                rejected_by_scope.insert(scope, total_u64);
            }
        }

        Ok(HttpRateLimitMetrics {
            active_buckets,
            rejected_1h,
            rejected_by_scope,
        })
    }
}

impl ActiveModel {}
impl Entity {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_handles_float_boundaries_and_minimum() {
        assert_eq!(compute_retry_after_seconds(0.0, 5.0 / 60.0), 12);
        assert_eq!(compute_retry_after_seconds(0.5, 5.0 / 60.0), 6);
        assert_eq!(compute_retry_after_seconds(0.999, 1.0), 1);
        assert_eq!(compute_retry_after_seconds(f64::NAN, f64::NAN), 1);
    }
}
