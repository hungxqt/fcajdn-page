//! Auth email job: payload types and the enqueue helper (design 10.4.6).
//!
//! The payload carries no secret: only `user_id`, `kind` and the request `generation`. The
//! token is issued by the worker right before sending and never persisted in the queue.

use std::time::Duration;

use async_trait::async_trait;
use loco_rs::{
    app::AppContext, bgworker::BackgroundWorker, config::WorkerMode, mailer::Mailer, Error, Result,
};
use serde::{Deserialize, Serialize};

use crate::{
    mailers::auth::AuthMailer,
    services::{
        auth_email::{self, IssueOutcome},
        email_notifications,
        rate_limiter::RateLimiter,
    },
    settings::AppSettings,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthEmailKind {
    Verification,
    PasswordReset,
    EmailOwnership,
    EmailChangeConfirm,
    EmailChangeNotice,
}

impl AuthEmailKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verification => "verification",
            Self::PasswordReset => "password_reset",
            Self::EmailOwnership => "email_ownership",
            Self::EmailChangeConfirm => "email_change_confirm",
            Self::EmailChangeNotice => "email_change_notice",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthEmailArgs {
    pub user_id: i64,
    pub kind: AuthEmailKind,
    pub generation: i32,
}

impl AuthEmailArgs {
    /// Queue unique key. It contains the generation, so jobs of different requests never
    /// collapse into each other (design F25, V16).
    #[must_use]
    pub fn unique_key(&self) -> String {
        format!(
            "auth:{}:{}:{}",
            self.kind.as_str(),
            self.user_id,
            self.generation
        )
    }
}

pub struct AuthEmailWorker {
    pub ctx: AppContext,
}

#[async_trait]
impl BackgroundWorker<AuthEmailArgs> for AuthEmailWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // Retry policy is applied from settings at registration (`register_with_retry_policy`),
    // so `max_retries()` / `retry_backoff()` are deliberately not overridden.

    /// Issue a token if this job is still the current request, then send it (design 10.4.6).
    ///
    /// Returns `Err` only for transient failures, so Loco retries (30 s, 60 s, 120 s); a retry
    /// re-checks the generation under the row lock and issues a fresh token. Stale jobs and
    /// permanent failures return `Ok`. Nothing here logs the token, the link or the address.
    async fn perform(&self, args: AuthEmailArgs) -> Result<()> {
        let settings = AppSettings::get(&self.ctx)?;
        let kind = args.kind.as_str();

        // 1. Read-only staleness check BEFORE acquiring a shared SMTP permit.
        match auth_email::check_eligible_readonly(&self.ctx, &args).await {
            Ok(Some((user_pid, reason))) => {
                tracing::info!(
                    worker = "AuthEmailWorker",
                    user_pid = user_pid.map(|p| p.to_string()).as_deref().unwrap_or("none"),
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "stale_or_ineligible",
                    reason = reason.as_str(),
                    "auth email job finished"
                );
                return Ok(());
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "retry",
                    reason = err.code(),
                    "auth email job failed before sending"
                );
                return Err(Error::Message(format!("auth_email_retry:{}", err.code())));
            }
        }

        // 2. Acquire PostgreSQL-coordinated SMTP permit BEFORE `issue_token` so deferred retries
        // leave `*_sent_at` NULL and do not stamp an unsent token hash.
        let limiter = RateLimiter::get(&self.ctx)?;
        let rate_wait = Duration::from_secs(settings.notifications.rate_limit_max_wait_seconds);
        match limiter.acquire_within(&self.ctx.db, rate_wait).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "retry",
                    reason = "rate_limited",
                    "auth email job rate limited"
                );
                return Err(Error::Message("auth_email_retry:rate_limited".into()));
            }
            Err(err) => {
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "retry",
                    reason = "rate_limit_db_error",
                    error_code = email_notifications::error_code(&err),
                    "auth email rate limit check failed"
                );
                return Err(Error::Message(
                    "auth_email_retry:rate_limit_db_error".into(),
                ));
            }
        }

        // 3. Re-check eligibility under row lock and mint the fresh token right before SMTP.
        let issued = match auth_email::issue_token(&self.ctx, &args).await {
            Ok(IssueOutcome::Issued(issued)) => issued,
            Ok(IssueOutcome::Stale { user_pid, reason }) => {
                tracing::info!(
                    worker = "AuthEmailWorker",
                    user_pid = user_pid.map(|p| p.to_string()).as_deref().unwrap_or("none"),
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "stale_or_ineligible",
                    reason = reason.as_str(),
                    "auth email job finished"
                );
                return Ok(());
            }
            Err(err) => {
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_id = args.user_id,
                    kind,
                    generation = args.generation,
                    outcome = "retry",
                    reason = err.code(),
                    "auth email job failed before sending"
                );
                return Err(Error::Message(format!("auth_email_retry:{}", err.code())));
            }
        };
        let user_pid = issued.user_pid.to_string();
        let recipient_email = issued.email.clone();
        // Latency from request acceptance to the start of this attempt (queue wait + retries).
        let queue_wait_ms = issued.requested_at.map_or(-1, |t| {
            (chrono::Utc::now().fixed_offset() - t).num_milliseconds()
        });

        let email = match AuthMailer::build_email(
            &settings,
            issued.kind,
            &issued.email,
            &issued.name,
            issued
                .raw_token
                .as_ref()
                .map(crate::services::tokens::RawToken::expose),
        ) {
            Ok(email) => email,
            Err(err) => {
                tracing::error!(
                    worker = "AuthEmailWorker",
                    user_pid,
                    kind,
                    generation = args.generation,
                    outcome = "permanent_failure",
                    reason = err.code(),
                    "auth email render failed"
                );
                return Ok(());
            }
        };
        // The raw token now lives only inside `email`.
        drop(issued);

        let timeout = Duration::from_secs(settings.notifications.send_timeout_seconds);
        let started = std::time::Instant::now();
        let result =
            tokio::time::timeout(timeout, AuthMailer::deliver_now(&self.ctx, &email)).await;
        drop(email);
        let smtp_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);

        match classify_send_with_diagnostic(result) {
            (SendOutcome::Sent, _) => {
                tracing::info!(
                    worker = "AuthEmailWorker",
                    user_pid,
                    kind,
                    generation = args.generation,
                    outcome = "sent",
                    queue_wait_ms,
                    smtp_ms,
                    "auth email accepted by SMTP (not proof of mailbox delivery)"
                );
                Ok(())
            }
            (SendOutcome::Transient(reason), _) => {
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_pid,
                    kind,
                    generation = args.generation,
                    outcome = "retry",
                    reason,
                    queue_wait_ms,
                    smtp_ms,
                    "auth email send failed, will retry"
                );
                Err(Error::Message(format!("auth_email_retry:{reason}")))
            }
            (SendOutcome::Permanent(reason), diag) => {
                if matches!(reason, "smtp_permanent" | "invalid_address") {
                    let event_key = format!("auth:{user_pid}:{kind}:{}", args.generation);
                    if let Err(rec_err) =
                        crate::services::email_deliverability::record_smtp_permanent_bounce(
                            &self.ctx.db,
                            &recipient_email,
                            None,
                            None,
                            diag.as_deref().or(Some(reason)),
                            &event_key,
                        )
                        .await
                    {
                        tracing::warn!(
                            worker = "AuthEmailWorker",
                            user_pid,
                            kind,
                            error = %rec_err,
                            "failed to record synchronous SMTP permanent bounce"
                        );
                    }
                }
                tracing::warn!(
                    worker = "AuthEmailWorker",
                    user_pid,
                    kind,
                    generation = args.generation,
                    outcome = "permanent_failure",
                    reason,
                    queue_wait_ms,
                    smtp_ms,
                    "auth email send failed permanently"
                );
                Ok(())
            }
        }
    }
}

/// Result of one send attempt (design 10.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Sent,
    /// Worth retrying: SMTP 4xx, connection, TLS, timeout, unknown.
    Transient(&'static str),
    /// Retrying cannot help: SMTP 5xx, bad address, message build error, no mailer.
    Permanent(&'static str),
}

/// Loco 1.3.1 wraps lettre's SMTP failure as `Error::Smtp(lettre::transport::smtp::Error)`,
/// which exposes `is_permanent`, `is_transient`, `is_timeout` and `is_tls`.
#[must_use]
pub fn classify_send_with_diagnostic(
    result: std::result::Result<Result<()>, tokio::time::error::Elapsed>,
) -> (SendOutcome, Option<String>) {
    match result {
        Err(_elapsed) => (SendOutcome::Transient("timeout"), None),
        Ok(Ok(())) => (SendOutcome::Sent, None),
        Ok(Err(err)) => match err {
            Error::Smtp(e) if e.is_permanent() => (
                SendOutcome::Permanent("smtp_permanent"),
                Some(e.to_string()),
            ),
            Error::Smtp(e) if e.is_transient() => {
                (SendOutcome::Transient("smtp_transient"), None)
            }
            Error::Smtp(e) if e.is_timeout() => (SendOutcome::Transient("smtp_timeout"), None),
            Error::Smtp(e) if e.is_tls() => (SendOutcome::Transient("smtp_tls"), None),
            Error::Smtp(_) => (SendOutcome::Transient("smtp_connection"), None),
            Error::ParseAddress(e) => (
                SendOutcome::Permanent("invalid_address"),
                Some(e.to_string()),
            ),
            Error::EmailSender(_) => (SendOutcome::Permanent("message_build_error"), None),
            Error::Message(m) if m.contains("no email sender configured") => {
                (SendOutcome::Permanent("mailer_not_configured"), None)
            }
            _ => (SendOutcome::Transient("mailer_error"), None),
        },
    }
}

/// Loco 1.3.1 wraps lettre's SMTP failure classification without diagnostic text.
#[must_use]
pub fn classify_send(
    result: std::result::Result<Result<()>, tokio::time::error::Elapsed>,
) -> SendOutcome {
    classify_send_with_diagnostic(result).0
}

/// Enqueue an auth email job.
///
/// `BackgroundQueue`: `Queue::enqueue_unique` with priority from settings (100), because the
/// worker's `perform_later_unique` passes no priority. Other modes: `perform_later`, which runs
/// the job inline in `ForegroundBlocking` (design F22).
///
/// # Errors
/// Returns `QueueProviderMissing` in `BackgroundQueue` mode without a provider, the provider's
/// enqueue error, or (in `ForegroundBlocking`) the job's own error.
pub async fn enqueue_auth_email(ctx: &AppContext, args: AuthEmailArgs) -> Result<()> {
    if matches!(ctx.config.workers.mode, WorkerMode::BackgroundQueue) {
        let settings = AppSettings::get(ctx)?;
        let Some(queue) = &ctx.queue_provider else {
            return Err(Error::QueueProviderMissing);
        };
        let key = args.unique_key();
        queue
            .enqueue_unique(
                AuthEmailWorker::class_name(),
                AuthEmailWorker::queue(),
                args,
                None,
                Some(settings.auth_email.priority),
                key,
            )
            .await?;
        Ok(())
    } else {
        AuthEmailWorker::perform_later(ctx, args).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_key_contains_kind_user_and_generation() {
        let args = AuthEmailArgs {
            user_id: 42,
            kind: AuthEmailKind::PasswordReset,
            generation: 3,
        };
        assert_eq!(args.unique_key(), "auth:password_reset:42:3");
        let args = AuthEmailArgs {
            user_id: 7,
            kind: AuthEmailKind::Verification,
            generation: 1,
        };
        assert_eq!(args.unique_key(), "auth:verification:7:1");
        let args = AuthEmailArgs {
            user_id: 11,
            kind: AuthEmailKind::EmailOwnership,
            generation: 4,
        };
        assert_eq!(args.unique_key(), "auth:email_ownership:11:4");
        let args = AuthEmailArgs {
            user_id: 12,
            kind: AuthEmailKind::EmailChangeConfirm,
            generation: 2,
        };
        assert_eq!(args.unique_key(), "auth:email_change_confirm:12:2");
        let args = AuthEmailArgs {
            user_id: 12,
            kind: AuthEmailKind::EmailChangeNotice,
            generation: 2,
        };
        assert_eq!(args.unique_key(), "auth:email_change_notice:12:2");
    }

    #[test]
    fn payload_is_exactly_user_id_kind_generation() {
        let args = AuthEmailArgs {
            user_id: 7,
            kind: AuthEmailKind::Verification,
            generation: 1,
        };
        assert_eq!(
            serde_json::to_string(&args).unwrap(),
            r#"{"user_id":7,"kind":"verification","generation":1}"#
        );
        let back: AuthEmailArgs =
            serde_json::from_str(r#"{"user_id":9,"kind":"password_reset","generation":2}"#)
                .unwrap();
        assert_eq!(back.kind, AuthEmailKind::PasswordReset);
        assert_eq!(back.generation, 2);
    }

    #[test]
    fn class_name_is_stable() {
        assert_eq!(AuthEmailWorker::class_name(), "AuthEmailWorker");
    }
}
