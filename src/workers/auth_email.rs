//! Auth email job: payload types and the enqueue helper (design 10.4.6).
//!
//! The payload carries no secret: only `user_id`, `kind` and the request `generation`. The
//! token is issued by the worker right before sending and never persisted in the queue.

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, config::WorkerMode, Error, Result};
use serde::{Deserialize, Serialize};

use crate::settings::AppSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthEmailKind {
    Verification,
    PasswordReset,
}

impl AuthEmailKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verification => "verification",
            Self::PasswordReset => "password_reset",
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

    // Workstream C replaces this stub with the real issue-and-send logic.
    async fn perform(&self, args: AuthEmailArgs) -> Result<()> {
        tracing::info!(
            user_id = args.user_id,
            kind = args.kind.as_str(),
            generation = args.generation,
            "auth email worker stub"
        );
        Ok(())
    }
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
