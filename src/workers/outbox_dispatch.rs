//! `OutboxDispatchWorker` (design 10.4.4, 10.5): claim one outbox row under a lease, fan out in
//! keyset batches, record the result with fencing. The DB owns the retry schedule, so Loco's own
//! retry stays off (`max_retries() == 0`).

use std::{future::Future, time::Duration};

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, Error, Result};
use sea_orm::DbErr;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    services::outbox::{self, FanOutResult},
    settings::AppSettings,
};

/// Job payload: the internal id only (design 10.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxDispatchArgs {
    pub outbox_event_id: i64,
}

pub struct OutboxDispatchWorker {
    pub ctx: AppContext,
}

/// Pauses between the 3 tries of `write` (design 10.4.4).
const WRITE_PAUSES: [Duration; 2] = [Duration::from_millis(200), Duration::from_secs(1)];

/// The `write()` wrapper of the pseudocode: up to 3 tries with 200 ms and 1 s pauses.
async fn write<F, Fut>(statement: F) -> std::result::Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<u64, DbErr>>,
{
    write_with(&WRITE_PAUSES, statement).await
}

/// `write` with explicit pauses (one try more than there are pauses).
async fn write_with<F, Fut>(
    pauses: &[Duration],
    mut statement: F,
) -> std::result::Result<u64, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<u64, DbErr>>,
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

enum Outcome {
    Complete,
    Transient(String),
    Permanent(String),
    LeaseLost,
}

fn log_run(
    id: i64,
    event_id: Option<i64>,
    attempt: i32,
    outcome: &str,
    error_code: Option<&str>,
    started: std::time::Instant,
) {
    tracing::info!(
        worker = "OutboxDispatchWorker",
        outbox_event_id = id,
        event_id = event_id.unwrap_or(0),
        attempt,
        outcome,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        error_code = error_code.unwrap_or(""),
        "outbox dispatch finished"
    );
}

#[async_trait]
impl BackgroundWorker<OutboxDispatchArgs> for OutboxDispatchWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // `max_retries()` is deliberately not overridden (default 0): retry lives in `outbox_events`.

    /// Claim, fan out, record. Returns `Err` only when the result cannot be written after 3
    /// tries (the row then keeps its lease and the sweep re-enqueues it once it expires) or the
    /// claim itself fails.
    async fn perform(&self, args: OutboxDispatchArgs) -> Result<()> {
        let started = std::time::Instant::now();
        let id = args.outbox_event_id;
        let app_settings = AppSettings::get(&self.ctx)?;
        let s = &app_settings.notifications;
        let token = Uuid::new_v4();

        let claimed = match outbox::claim(&self.ctx.db, s, id, token).await {
            Ok(Some(row)) => row,
            Ok(None) => {
                log_run(id, None, 0, "noop", None, started);
                return Ok(());
            }
            Err(err) => {
                let code = outbox::error_code(&err);
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    error_code = code.as_str(),
                    "outbox claim failed"
                );
                log_run(id, None, 0, "error", Some(&code), started);
                return Err(Error::Message(format!("outbox_claim_failed:{code}")));
            }
        };
        let attempt = claimed.attempts;
        let event_id = Some(claimed.aggregate_id);

        let outcome = if outbox::is_known_event_type(&claimed.event_type) {
            match outbox::fan_out_event_published(&self.ctx, s, id, token).await {
                FanOutResult::Done => Outcome::Complete,
                FanOutResult::LeaseLost => Outcome::LeaseLost,
                FanOutResult::Transient(e) => Outcome::Transient(e),
                FanOutResult::Permanent(e) => Outcome::Permanent(e),
            }
        } else {
            Outcome::Permanent("unknown_event_type".to_string())
        };

        let db = &self.ctx.db;
        let (label, error, written) = match &outcome {
            Outcome::LeaseLost => {
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    "outbox_lease_lost"
                );
                log_run(id, event_id, attempt, "lease_lost", None, started);
                return Ok(());
            }
            Outcome::Complete => (
                "processed",
                None,
                write(|| outbox::complete(db, id, token)).await,
            ),
            Outcome::Transient(e) => (
                "retry",
                Some(e.as_str()),
                write(|| outbox::fail_transient(db, s, id, token, e)).await,
            ),
            Outcome::Permanent(e) => (
                "failed",
                Some(e.as_str()),
                write(|| outbox::fail_permanent(db, id, token, e)).await,
            ),
        };
        match written {
            Ok(0) => {
                tracing::warn!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    "outbox_lease_lost"
                );
                log_run(id, event_id, attempt, "lease_lost", error, started);
                Ok(())
            }
            Ok(_) => {
                log_run(id, event_id, attempt, label, error, started);
                Ok(())
            }
            Err(err) => {
                let code = outbox::error_code(&err);
                tracing::error!(
                    worker = "OutboxDispatchWorker",
                    outbox_event_id = id,
                    attempt,
                    error_code = code.as_str(),
                    "outbox result not written; the lease will expire and the sweep retries"
                );
                log_run(id, event_id, attempt, "error", Some(&code), started);
                Err(Error::Message(format!("outbox_write_failed:{code}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const TEST_PAUSES: [Duration; 2] = [Duration::from_millis(1), Duration::from_millis(1)];

    #[test]
    fn loco_retry_is_off() {
        assert_eq!(OutboxDispatchWorker::max_retries(), 0);
    }

    #[test]
    fn write_pauses_are_200ms_then_1s() {
        assert_eq!(
            WRITE_PAUSES,
            [Duration::from_millis(200), Duration::from_secs(1)]
        );
    }

    #[test]
    fn payload_is_only_the_id() {
        assert_eq!(
            serde_json::to_string(&OutboxDispatchArgs { outbox_event_id: 9 }).unwrap(),
            r#"{"outbox_event_id":9}"#
        );
        assert_eq!(outbox::unique_key(9), "outbox:9");
    }

    #[tokio::test]
    async fn write_retries_three_times_then_gives_up() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<u64, _>(DbErr::Custom("down".into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn write_stops_at_the_first_success() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(DbErr::Custom("blip".into()))
                } else {
                    Ok(1)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
