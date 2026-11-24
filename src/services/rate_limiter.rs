//! PostgreSQL-coordinated token bucket for outbound SMTP emails (ADR-009, Q16).
//!
//! One `RateLimiter` configuration handle lives in `AppContext::shared_store` (inserted by
//! `Hooks::after_context`), while the shared token state lives in the `smtp_rate_limits (id = 1)`
//! singleton table so every API, worker, and test instance enforces a single global SMTP budget.
//!
//! Calls `smtp_rate_limits::Model::try_acquire_permit` in a single atomic SQL statement (`INSERT`
//! `ON CONFLICT DO UPDATE ... RETURNING`), releases the DB connection immediately, and sleeps the
//! reserved wait outside any database lock or transaction.

use std::{sync::Arc, time::Duration};

use loco_rs::{app::AppContext, Error, Result};
use sea_orm::{ConnectionTrait, DbErr};

use crate::models::smtp_rate_limits::Model as SmtpRateLimit;

#[derive(Debug, Clone, Copy)]
pub struct RateLimiter {
    rate_per_second: f64,
    burst: f64,
}

impl RateLimiter {
    /// A limiter allowing `max_sends_per_second` permits per second (at least 1) and up to `burst`
    /// accumulated permits (at least 1).
    #[must_use]
    pub fn new(max_sends_per_second: u32, burst: u32) -> Self {
        Self {
            rate_per_second: f64::from(max_sends_per_second.max(1)),
            burst: f64::from(burst.max(1)),
        }
    }

    #[must_use]
    pub const fn rate_per_second(&self) -> f64 {
        self.rate_per_second
    }

    #[must_use]
    pub const fn burst(&self) -> f64 {
        self.burst
    }

    /// The limiter stored in the shared store by `Hooks::after_context`.
    ///
    /// # Errors
    /// An error when the app was built without running `after_context`.
    pub fn get(ctx: &AppContext) -> Result<Arc<Self>> {
        ctx.shared_store
            .get::<Arc<Self>>()
            .ok_or_else(|| Error::Message("notification rate limiter is not initialised".into()))
    }

    /// Take one permit from the PostgreSQL singleton bucket, waiting at most `max_wait`.
    ///
    /// Returns `Ok(true)` when the caller may send now (after any non-locking Tokio sleep), and
    /// `Ok(false)` when no permit becomes available within `max_wait` (nothing consumed).
    ///
    /// # Errors
    /// Propagates PostgreSQL connectivity or query errors via `DbErr`.
    pub async fn acquire_within<C: ConnectionTrait>(
        &self,
        db: &C,
        max_wait: Duration,
    ) -> std::result::Result<bool, DbErr> {
        let Some(wait) =
            SmtpRateLimit::try_acquire_permit(db, self.rate_per_second, self.burst, max_wait)
                .await?
        else {
            return Ok(false);
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::smtp_rate_limits::clamp_wait_duration;

    #[test]
    fn new_clamps_zero_rate_and_burst_to_one() {
        let limiter = RateLimiter::new(0, 0);
        assert!((limiter.rate_per_second() - 1.0).abs() < f64::EPSILON);
        assert!((limiter.burst() - 1.0).abs() < f64::EPSILON);

        let custom = RateLimiter::new(25, 5);
        assert!((custom.rate_per_second() - 25.0).abs() < f64::EPSILON);
        assert!((custom.burst() - 5.0).abs() < f64::EPSILON);
    }

    #[test]
    fn clamp_wait_handles_negative_zero_nan_and_rounding() {
        let budget = Duration::from_millis(250);
        assert_eq!(clamp_wait_duration(-0.0, budget), Duration::ZERO);
        assert_eq!(clamp_wait_duration(f64::NAN, budget), Duration::ZERO);
        assert_eq!(clamp_wait_duration(f64::INFINITY, budget), Duration::ZERO);
        assert_eq!(
            clamp_wait_duration(0.250_000_000_1, budget),
            Duration::from_millis(250)
        );
        assert_eq!(clamp_wait_duration(0.05, budget), Duration::from_millis(50));
    }
}
