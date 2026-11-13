//! Application settings read from the `settings:` block of `config/<env>.yaml` (design 13.4).

use std::sync::Arc;

use loco_rs::{app::AppContext, config::Config, Error, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct AppSettings {
    pub frontend_url: String,
    pub mail: MailSettings,
    pub auth: AuthSettings,
    pub auth_email: AuthEmailSettings,
    #[serde(default)]
    pub notifications: NotificationSettings,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MailSettings {
    pub from: String,
    pub domain: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthSettings {
    pub login_max_failed_attempts: i32,
    pub login_lockout_minutes: i64,
    pub email_verification_ttl_hours: i64,
    pub password_reset_ttl_minutes: i64,
    /// Compared with `*_requested_at`, not `*_sent_at`.
    pub email_resend_cooldown_seconds: i64,
    pub auth_request_max_age_minutes: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthEmailSettings {
    pub max_retries: u32,
    pub retry_backoff_seconds: u64,
    pub priority: i32,
}

/// Phase 1 uses only `send_timeout_seconds`; Phase 5 adds the rest of design 13.4.
#[derive(Debug, Clone, Deserialize)]
pub struct NotificationSettings {
    #[serde(default = "default_send_timeout_seconds")]
    pub send_timeout_seconds: u64,
}

const fn default_send_timeout_seconds() -> u64 {
    30
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            send_timeout_seconds: default_send_timeout_seconds(),
        }
    }
}

impl AppSettings {
    /// Deserialize `config.settings`. A missing block or key is a boot error.
    ///
    /// # Errors
    /// Returns an error naming the offending key when the block does not deserialize.
    pub fn from_config(config: &Config) -> Result<Self> {
        config
            .settings::<Self>()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))
    }

    /// Settings stored by `Hooks::after_context`, falling back to the config.
    ///
    /// # Errors
    /// Returns an error when the shared store is empty and the config is invalid.
    pub fn get(ctx: &AppContext) -> Result<Arc<Self>> {
        match ctx.shared_store.get::<Arc<Self>>() {
            Some(settings) => Ok(settings),
            None => Self::from_config(&ctx.config).map(Arc::new),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> serde_json::Value {
        serde_json::json!({
            "frontend_url": "http://localhost:3000",
            "mail": {"from": "Event Platform <no-reply@localhost>", "domain": "localhost"},
            "auth": {
                "login_max_failed_attempts": 5,
                "login_lockout_minutes": 15,
                "email_verification_ttl_hours": 24,
                "password_reset_ttl_minutes": 30,
                "email_resend_cooldown_seconds": 60,
                "auth_request_max_age_minutes": 60
            },
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100}
        })
    }

    #[test]
    fn deserializes_with_notification_default() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.auth.login_max_failed_attempts, 5);
        assert_eq!(s.auth_email.priority, 100);
        assert_eq!(s.notifications.send_timeout_seconds, 30);
    }

    #[test]
    fn missing_key_is_an_error() {
        let mut v = full();
        v["auth"]
            .as_object_mut()
            .unwrap()
            .remove("login_lockout_minutes");
        assert!(serde_json::from_value::<AppSettings>(v).is_err());
    }
}
