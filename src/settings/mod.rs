//! Application settings read from the `settings:` block of `config/<env>.yaml` (design 13.4).

mod auth_session;
mod notifications;
mod participation;
mod production_guard;
mod storage_assets;

use std::sync::Arc;

use loco_rs::{app::AppContext, config::Config, Error, Result};
use serde::Deserialize;

pub use auth_session::{
    canonical_origin_from_url, normalize_origin, AuthSessionSettings, CookieSameSite,
    DEFAULT_CSRF_COOKIE_NAME, DEFAULT_SESSION_COOKIE_NAME, MAX_SESSION_TTL_SECONDS,
    MIN_CSRF_SECRET_LEN, MIN_PRODUCTION_CSRF_SECRET_LEN,
};

pub use notifications::{
    AdminManualEmailSettings, FeedbackSettings, NotificationSettings,
    MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN, MIN_UNSUBSCRIBE_SECRET_LEN,
};
pub use participation::{
    ParticipationSettings, RegistrationSettings, MAX_APPLICATIONS_PER_EVENT_LIMIT,
};
pub use production_guard::{enforce_production, production_findings, production_storage_findings};
pub use storage_assets::{
    AvatarsSettings, EventBannersSettings, SubmissionFilesSettings, AVATAR_DECODE_MEMORY_CAP,
    AVATAR_MAX_BODY_BYTES_CAP, AVATAR_MAX_DIMENSION_CAP, AVATAR_MAX_PIXELS_CAP,
    AVATAR_MAX_SIZE_BYTES_CAP, AVATAR_MIN_DIMENSION_FLOOR, AVATAR_OBJECT_PREFIX,
    AVATAR_OUTPUT_MAX_DIMENSION_CAP, AVATAR_REQUEST_TIMEOUT_MS, EVENT_BANNER_MAX_BODY_BYTES_CAP,
    EVENT_BANNER_MAX_SIZE_BYTES_CAP,
};

#[derive(Debug, Clone, Deserialize)]
pub struct AppSettings {
    pub frontend_url: String,
    pub mail: MailSettings,
    pub auth: AuthSettings,
    pub auth_email: AuthEmailSettings,
    #[serde(default)]
    pub auth_session: AuthSessionSettings,
    #[serde(default)]
    pub notifications: NotificationSettings,
    #[serde(default)]
    pub submission_files: SubmissionFilesSettings,
    #[serde(default)]
    pub registration: RegistrationSettings,
    #[serde(default)]
    pub participation: ParticipationSettings,
    #[serde(default)]
    pub avatars: AvatarsSettings,
    #[serde(default)]
    pub event_banners: EventBannersSettings,
    #[serde(default)]
    pub account_verification: AccountVerificationSettings,
    #[serde(default)]
    pub feedback: FeedbackSettings,
    #[serde(default)]
    pub admin_manual_email: AdminManualEmailSettings,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MailSettings {
    pub from: String,
    pub domain: String,
    /// Where mails send people with questions (`CONTACT_URL`), the FCAJ Facebook group by default.
    #[serde(default = "default_contact_url")]
    pub contact_url: String,
}

fn default_contact_url() -> String {
    "https://www.facebook.com/groups/1829595901579920".to_string()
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

/// A secret string. `Debug` never prints the value, so settings can be logged safely.
#[derive(Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret text. Use only to key a MAC.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// `settings.account_verification` (design 13.6).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AccountVerificationSettings {
    pub manual_enabled: bool,
}

pub(super) fn positive(key: &str, ok: bool) -> std::result::Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!(
            "settings.notifications.{key} must be greater than 0"
        ))
    }
}

impl AppSettings {
    /// Deserialize `config.settings` and check all validated blocks (design 13.4).
    /// A missing block or key, or a violated constraint, is a boot error.
    ///
    /// # Errors
    /// Returns an error naming the offending key when the block does not deserialize or a
    /// constraint is violated.
    pub fn from_config(config: &Config) -> Result<Self> {
        let settings = config
            .settings::<Self>()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .auth_session
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .notifications
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .submission_files
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .registration
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .participation
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .avatars
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .event_banners
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .feedback
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .admin_manual_email
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        Ok(settings)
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
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100},
            "auth_session": {
                "csrf_secret": "test-only-csrf-secret-012345"
            }
        })
    }

    #[test]
    fn deserializes_with_notification_default() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.auth.login_max_failed_attempts, 5);
        assert_eq!(s.auth_email.priority, 100);
        assert_eq!(s.notifications.send_timeout_seconds, 30);
        assert_eq!(s.notifications.outbox_retention_days, 30);
        assert_eq!(s.notifications.email_retention_days, 180);
        assert_eq!(s.notifications.reminder_lead_hours, 24);
        assert_eq!(s.notifications.reminder_min_lead_minutes, 60);
        assert_eq!(s.registration.reason_min_length, 10);
        assert_eq!(s.registration.reason_max_length, 1000);
        assert_eq!(s.registration.review_note_max_length, 1000);
        assert_eq!(s.registration.max_applications_per_event, 5);
        assert_eq!(s.participation.pending_review_threshold_hours, 48);
        assert_eq!(s.participation.max_venue_capacity, 100_000);
        assert_eq!(s.feedback.window_days, 30);
        assert!(!s.admin_manual_email.test_allow_any_recipient);
    }
}
