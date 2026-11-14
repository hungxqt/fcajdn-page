//! `SendEmailNotificationWorker` (design 10.4.5). WS-B ships only the payload and a placeholder
//! body so the outbox fan-out can enqueue and compile; WS-C replaces `perform`.

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, Result};
use serde::{Deserialize, Serialize};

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

#[async_trait]
impl BackgroundWorker<SendEmailArgs> for SendEmailNotificationWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // `max_retries()` is deliberately not overridden: the DB owns the retry schedule (default 0).

    async fn perform(&self, _args: SendEmailArgs) -> Result<()> {
        let _ = &self.ctx;
        // WS-C: claim, recheck, render, send, record the result.
        Ok(())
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
