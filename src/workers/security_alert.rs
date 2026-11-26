//! Out-of-band security alert emails (Google linked/unlinked, password set/removed).
//!
//! Payloads carry only `user_id` and `kind` (never email addresses, tokens, or PII).

use std::time::Duration;

use async_trait::async_trait;
use loco_rs::{
    app::AppContext, bgworker::BackgroundWorker, config::WorkerMode, mailer::Mailer, Error, Result,
};
use sea_orm::EntityTrait;
use serde::{Deserialize, Serialize};

use crate::{
    mailers::auth::{AuthMailer, SecurityAlertKind},
    models::_entities::users,
    services::rate_limiter::RateLimiter,
    settings::AppSettings,
    workers::auth_email::{classify_send, SendOutcome},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityAlertArgs {
    pub user_id: i64,
    pub kind: SecurityAlertKind,
}

pub struct SecurityAlertWorker {
    pub ctx: AppContext,
}

#[async_trait]
impl BackgroundWorker<SecurityAlertArgs> for SecurityAlertWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    async fn perform(&self, args: SecurityAlertArgs) -> Result<()> {
        let settings = AppSettings::get(&self.ctx)?;
        let Some(user) = users::Entity::find_by_id(args.user_id)
            .one(&self.ctx.db)
            .await
            .map_err(|e| Error::Message(format!("security alert lookup failed: {e}")))?
        else {
            return Ok(());
        };
        if user.status != "active" || user.email_verified_at.is_none() {
            return Ok(());
        }

        let limiter = RateLimiter::get(&self.ctx)?;
        let rate_wait = Duration::from_secs(settings.notifications.rate_limit_max_wait_seconds);
        match limiter.acquire_within(&self.ctx.db, rate_wait).await {
            Ok(true) => {}
            Ok(false) => {
                return Err(Error::Message("security_alert_retry:rate_limited".into()));
            }
            Err(_) => {
                return Err(Error::Message(
                    "security_alert_retry:rate_limit_db_error".into(),
                ));
            }
        }

        let email = AuthMailer::build_security_alert(&settings, args.kind, &user.email, &user.name)
            .map_err(|e| Error::Message(format!("security_alert_render:{}", e.code())))?;
        let timeout = Duration::from_secs(settings.notifications.send_timeout_seconds);
        let result =
            tokio::time::timeout(timeout, AuthMailer::deliver_now(&self.ctx, &email)).await;
        match classify_send(result) {
            SendOutcome::Sent | SendOutcome::Permanent(_) => Ok(()),
            SendOutcome::Transient(reason) => {
                Err(Error::Message(format!("security_alert_retry:{reason}")))
            }
        }
    }
}

/// Enqueue a credential/identity security alert email (best-effort durable job).
pub async fn enqueue_security_alert(
    ctx: &AppContext,
    user_id: i64,
    kind: SecurityAlertKind,
) -> Result<()> {
    let args = SecurityAlertArgs { user_id, kind };
    if matches!(ctx.config.workers.mode, WorkerMode::BackgroundQueue) {
        SecurityAlertWorker::perform_later(ctx, args).await?;
    } else if let Err(err) = SecurityAlertWorker::perform_later(ctx, args).await {
        tracing::warn!(
            user_id,
            kind = kind.as_str(),
            error = %err,
            "inline security alert email failed"
        );
    }
    Ok(())
}
