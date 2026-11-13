//! In-process token bucket for notification emails (design 10.11, V17). One instance per
//! process lives in `AppContext::shared_store` (inserted by `Hooks::after_context`) and is shared
//! by every `SendEmailNotificationWorker` job. Auth emails never go through it.
//!
//! The bucket holds at most one token and refills at `max_sends_per_second`, so sends are spaced
//! evenly (at most `rate + 1` in any one-second window). A caller that has to wait reserves its
//! slot up front (the balance goes negative), so concurrent waiters queue in order instead of
//! all waking and retrying together. A caller that would wait longer than its budget returns
//! `false` without reserving anything.

use std::{sync::Arc, time::Duration};

use loco_rs::{app::AppContext, Error, Result};
use tokio::{sync::Mutex, time::Instant};

#[derive(Debug)]
struct State {
    /// Token balance. May be negative while waiters hold reservations.
    tokens: f64,
    last_refill: Instant,
}

#[derive(Debug)]
pub struct RateLimiter {
    rate_per_second: f64,
    state: Mutex<State>,
}

impl RateLimiter {
    /// A limiter allowing `max_sends_per_second` permits per second (at least 1). It starts with
    /// one token available.
    #[must_use]
    pub fn new(max_sends_per_second: u32) -> Self {
        Self {
            rate_per_second: f64::from(max_sends_per_second.max(1)),
            state: Mutex::new(State {
                tokens: 1.0,
                last_refill: Instant::now(),
            }),
        }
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

    /// Take one permit, waiting at most `max_wait`. Returns `true` when the caller may send now
    /// (after any wait), and `false` when no permit becomes available within `max_wait`; in that
    /// case nothing is consumed.
    pub async fn acquire_within(&self, max_wait: Duration) -> bool {
        let wait = {
            let mut st = self.state.lock().await;
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(st.last_refill).as_secs_f64();
            st.tokens = (st.tokens + elapsed * self.rate_per_second).min(1.0);
            st.last_refill = now;

            if st.tokens >= 1.0 {
                st.tokens -= 1.0;
                return true;
            }
            let wait = Duration::from_secs_f64((1.0 - st.tokens) / self.rate_per_second);
            if wait > max_wait {
                return false;
            }
            // Reserve the slot; the refill brings the balance back to zero when `wait` is over.
            st.tokens -= 1.0;
            wait
        };
        tokio::time::sleep(wait).await;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rate_is_roughly_right_for_one_task() {
        let limiter = RateLimiter::new(50);
        let start = Instant::now();
        // 1 token up front, then one every 20 ms: 26 permits take about 25 x 20 ms = 500 ms.
        for _ in 0..26 {
            assert!(limiter.acquire_within(Duration::from_secs(5)).await);
        }
        let elapsed = start.elapsed();
        eprintln!("rate_limiter single task: 26 permits at 50/s took {elapsed:?} (ideal 500ms)");
        assert!(
            elapsed >= Duration::from_millis(450),
            "too fast: {elapsed:?}"
        );
        assert!(
            elapsed <= Duration::from_millis(4000),
            "too slow: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn rate_is_shared_across_tasks() {
        let limiter = Arc::new(RateLimiter::new(50));
        let start = Instant::now();
        let mut handles = Vec::new();
        for _ in 0..5 {
            let l = Arc::clone(&limiter);
            handles.push(tokio::spawn(async move {
                let mut got = 0;
                for _ in 0..6 {
                    if l.acquire_within(Duration::from_secs(5)).await {
                        got += 1;
                    }
                }
                got
            }));
        }
        let mut total = 0;
        for h in handles {
            total += h.await.unwrap();
        }
        let elapsed = start.elapsed();
        eprintln!("rate_limiter 5 tasks: 30 permits at 50/s took {elapsed:?} (ideal 580ms)");
        assert_eq!(total, 30);
        // 30 permits at 50/s with one free: about 29 x 20 ms = 580 ms.
        assert!(
            elapsed >= Duration::from_millis(520),
            "too fast: {elapsed:?}"
        );
        assert!(
            elapsed <= Duration::from_millis(5000),
            "too slow: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn returns_false_after_the_budget_and_consumes_nothing() {
        let limiter = RateLimiter::new(1);
        // All timing is measured from the first acquire, which is when the next permit starts
        // its 1 s countdown; a stalled machine only makes the elapsed time longer.
        let first = Instant::now();
        assert!(
            limiter.acquire_within(Duration::ZERO).await,
            "first is free"
        );

        // The next permit is 1 s away; a 100 ms budget must refuse at once, not sleep.
        let refused_at = Instant::now();
        assert!(!limiter.acquire_within(Duration::from_millis(100)).await);
        assert!(
            refused_at.elapsed() < Duration::from_millis(900),
            "a refusal must not wait for the permit"
        );
        assert!(!limiter.acquire_within(Duration::ZERO).await);

        // The refusals reserved nothing: a patient caller gets the permit 1 s after the first.
        assert!(limiter.acquire_within(Duration::from_millis(1500)).await);
        let since_first = first.elapsed();
        assert!(
            since_first >= Duration::from_millis(900),
            "permit came after {since_first:?}"
        );
        // Had the refusals reserved slots, the permit would be 2 s or more after the first.
        assert!(
            since_first < Duration::from_millis(1950),
            "permit came after {since_first:?}"
        );
    }

    #[tokio::test]
    async fn waiters_queue_instead_of_all_waking_together() {
        let limiter = Arc::new(RateLimiter::new(20)); // 50 ms apart
        assert!(limiter.acquire_within(Duration::ZERO).await);
        let start = Instant::now();
        let mut handles = Vec::new();
        for _ in 0..4 {
            let l = Arc::clone(&limiter);
            handles.push(tokio::spawn(async move {
                assert!(l.acquire_within(Duration::from_secs(2)).await);
                Instant::now()
            }));
        }
        let mut done = Vec::new();
        for h in handles {
            done.push(h.await.unwrap().duration_since(start));
        }
        done.sort();
        // Permits come out about 50 ms apart: the last one is ~200 ms in, not all at ~50 ms.
        assert!(done[3] >= Duration::from_millis(170), "{done:?}");
        // The first waiter is still a full interval away, so it does not come out instantly.
        assert!(done[0] >= Duration::from_millis(30), "{done:?}");
    }

    #[tokio::test]
    async fn zero_rate_is_treated_as_one() {
        let limiter = RateLimiter::new(0);
        assert!(limiter.acquire_within(Duration::ZERO).await);
        assert!(!limiter.acquire_within(Duration::from_millis(10)).await);
    }
}
