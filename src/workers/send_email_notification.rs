//! `SendEmailNotificationWorker` (design 10.4.5): one notification email per run. The worker
//! only composes `services::email_notifications` in the order of the pseudocode:
//!
//! rate limiter (before claim) -> claim -> recheck + render -> revalidate -> SMTP -> fenced write.
//!
//! The DB owns the retry schedule, so Loco's own retry stays off (`max_retries() == 0`).

use std::{
    future::Future,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, Error, Result};
use sea_orm::DbErr;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    mailers::event_notifications::message_id,
    services::{
        email_notifications::{self as svc, Claimed, Prepared, SendResult},
        rate_limiter::RateLimiter,
    },
    settings::{AppSettings, NotificationSettings},
};

/// Job payload: the internal id only (design 10.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendEmailArgs {
    pub email_notification_id: i64,
}

impl SendEmailArgs {
    /// Queue unique key, `email:<id>`.
    #[must_use]
    pub fn unique_key(&self) -> String {
        format!("email:{}", self.email_notification_id)
    }
}

pub struct SendEmailNotificationWorker {
    pub ctx: AppContext,
}

/// What the per-run `info` line (design 10.10, N13) reports.
struct Report {
    id: i64,
    /// The stored or computed `Message-ID`, once known (logged with a lost result, 10.4.5).
    message_id: Option<String>,
    attempt: i32,
    event_id: Option<i64>,
    /// `sent`, `retry`, `failed`, `skipped`, `noop`, `deferred`, plus `lease_lost` and `error`.
    outcome: &'static str,
    error_code: Option<String>,
}

impl Report {
    const fn new(id: i64) -> Self {
        Self {
            id,
            message_id: None,
            attempt: 0,
            event_id: None,
            outcome: "noop",
            error_code: None,
        }
    }

    fn set(&mut self, outcome: &'static str, code: Option<&str>) {
        self.outcome = outcome;
        self.error_code = code.map(str::to_string);
    }
}

#[async_trait]
impl BackgroundWorker<SendEmailArgs> for SendEmailNotificationWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // `max_retries()` is deliberately not overridden: the DB owns the retry schedule (default 0).

    /// Returns `Err` only when a database step fails in a way the lease can absorb: the claim,
    /// the recheck or the result write failed. The row then keeps its lease (or was never
    /// claimed) and `email_notification_sweep` recovers it. Everything else, including every
    /// SMTP outcome, is `Ok`.
    async fn perform(&self, args: SendEmailArgs) -> Result<()> {
        let started = Instant::now();
        let id = args.email_notification_id;
        let mut report = Report::new(id);
        let result = run(&self.ctx, id, &mut report).await;
        tracing::info!(
            worker = "SendEmailNotificationWorker",
            email_notification_id = id,
            event_id = report.event_id.unwrap_or(0),
            attempt = report.attempt,
            outcome = report.outcome,
            duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            error_code = report.error_code.as_deref().unwrap_or(""),
            "email notification run finished"
        );
        result
    }
}

fn db_error(step: &str, err: &DbErr) -> (String, Error) {
    let code = svc::error_code(err);
    (
        code.clone(),
        Error::Message(format!("email_{step}_failed:{code}")),
    )
}

/// A fenced result write with the retry wrapper. `Ok(true)`: written; `Ok(false)`: 0 rows, the
/// lease was lost (the warn is logged here; `after_send` picks its name).
async fn write_result<F, Fut>(
    id: i64,
    attempt: i32,
    after_send: bool,
    statement: F,
) -> std::result::Result<bool, DbErr>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<u64, DbErr>>,
{
    let rows = svc::write(statement).await?;
    if rows == 0 {
        if after_send {
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                attempt,
                "email_lease_lost_after_send"
            );
        } else {
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                attempt,
                "email_lease_lost_before_send"
            );
        }
    }
    Ok(rows > 0)
}

/// Turn the result of a fenced write into the run's outcome.
fn finish_write(
    report: &mut Report,
    written: std::result::Result<bool, DbErr>,
    outcome: &'static str,
    code: Option<&str>,
) -> Result<()> {
    match written {
        Ok(true) => {
            report.set(outcome, code);
            Ok(())
        }
        Ok(false) => {
            report.set("lease_lost", code);
            Ok(())
        }
        Err(err) => {
            let (db_code, e) = db_error("write", &err);
            tracing::error!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = report.id,
                message_id = report.message_id.as_deref().unwrap_or(""),
                attempt = report.attempt,
                error_code = db_code.as_str(),
                "email result not written; the lease will expire and the sweep retries"
            );
            report.set("error", Some(&db_code));
            Err(e)
        }
    }
}

/// The pseudocode of 10.4.5.
async fn run(ctx: &AppContext, id: i64, report: &mut Report) -> Result<()> {
    let app_settings = AppSettings::get(ctx)?;
    let s: &NotificationSettings = &app_settings.notifications;
    let db = &ctx.db;

    // 1. Send permit: wait a bounded time, before the claim, holding no lease.
    let limiter = RateLimiter::get(ctx)?;
    if !limiter
        .acquire_within(Duration::from_secs(s.rate_limit_max_wait_seconds))
        .await
    {
        return match svc::write(|| svc::defer(db, s, id)).await {
            Ok(_) => {
                report.set("deferred", None);
                Ok(())
            }
            Err(err) => {
                let (code, e) = db_error("defer", &err);
                report.set("error", Some(&code));
                Err(e)
            }
        };
    }

    // 2. Claim with a short lease.
    let token = Uuid::new_v4();
    let claimed: Claimed = match svc::claim(db, s, id, token).await {
        Ok(Some(row)) => row,
        Ok(None) => return Ok(()), // not due, owned, finished or out of attempts: no-op
        Err(err) => {
            let (code, e) = db_error("claim", &err);
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                error_code = code.as_str(),
                "email claim failed"
            );
            report.set("error", Some(&code));
            return Err(e);
        }
    };
    let attempt = claimed.attempts;
    report.attempt = attempt;
    report.event_id = claimed.event_id;
    report.message_id.clone_from(&claimed.message_id);
    if claimed.send_started_at.is_some() {
        tracing::warn!(
            worker = "SendEmailNotificationWorker",
            email_notification_id = id,
            attempt,
            message_id = claimed.message_id.as_deref().unwrap_or(""),
            "email_outcome_unknown_resend"
        );
    }

    // 3. Recheck and render within a deadline.
    let prepare = tokio::time::timeout(
        Duration::from_secs(s.email_prepare_timeout_seconds),
        svc::recheck_and_render(db, &app_settings, &claimed),
    )
    .await;
    let email = match prepare {
        Err(_elapsed) => {
            let written = write_result(id, attempt, false, || {
                svc::fail_transient(
                    db,
                    s,
                    id,
                    token,
                    "prepare_timeout",
                    "recheck and render exceeded its deadline",
                    false,
                )
            })
            .await;
            return finish_write(report, written, "retry", Some("prepare_timeout"));
        }
        Ok(Err(err)) => {
            // The row keeps its lease; it expires and the sweep re-enqueues it.
            let (code, e) = db_error("recheck", &err);
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                attempt,
                error_code = code.as_str(),
                "email recheck failed; the lease will expire"
            );
            report.set("error", Some(&code));
            return Err(e);
        }
        Ok(Ok(Prepared::Skip(reason))) => {
            let written =
                write_result(id, attempt, false, || svc::skip(db, id, token, reason)).await;
            return finish_write(report, written, "skipped", Some(reason));
        }
        Ok(Ok(Prepared::Permanent(code))) => {
            let written = write_result(id, attempt, false, || {
                svc::fail_permanent(db, id, token, code, code)
            })
            .await;
            return finish_write(report, written, "failed", Some(code));
        }
        Ok(Ok(Prepared::Ready(email))) => email,
    };

    // 4. Confirm the lease right before the side effect.
    // The stored id wins (stable across attempts even if `mail.domain` changed).
    let mid = claimed
        .message_id
        .clone()
        .unwrap_or_else(|| message_id(&app_settings, claimed.pid));
    report.message_id = Some(mid.clone());
    match svc::revalidate(db, s, id, token, &mid).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                attempt,
                "email_lease_lost_before_send"
            );
            report.set("lease_lost", None);
            return Ok(());
        }
        Err(err) => {
            let (code, e) = db_error("revalidate", &err);
            tracing::warn!(
                worker = "SendEmailNotificationWorker",
                email_notification_id = id,
                attempt,
                error_code = code.as_str(),
                "email revalidate failed; nothing was sent and the lease will expire"
            );
            report.set("error", Some(&code));
            return Err(e);
        }
    }

    // 5. SMTP (bounded by send_timeout), then 6. the fenced result.
    let sent = svc::send(ctx, s, id, &email).await;
    drop(email);
    match sent {
        SendResult::Sent => {
            let written = write_result(id, attempt, true, || svc::mark_sent(db, id, token)).await;
            finish_write(report, written, "sent", None)
        }
        SendResult::Transient {
            code,
            outcome_unknown,
        } => {
            let written = write_result(id, attempt, true, || {
                svc::fail_transient(db, s, id, token, code, code, outcome_unknown)
            })
            .await;
            finish_write(report, written, "retry", Some(code))
        }
        SendResult::Permanent(code) => {
            let written = write_result(id, attempt, true, || {
                svc::fail_permanent(db, id, token, code, code)
            })
            .await;
            finish_write(report, written, "failed", Some(code))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loco_retry_is_off() {
        assert_eq!(SendEmailNotificationWorker::max_retries(), 0);
    }

    #[test]
    fn payload_is_only_the_id() {
        let args = SendEmailArgs {
            email_notification_id: 5,
        };
        assert_eq!(
            serde_json::to_string(&args).unwrap(),
            r#"{"email_notification_id":5}"#
        );
        assert_eq!(args.unique_key(), "email:5");
    }
}
