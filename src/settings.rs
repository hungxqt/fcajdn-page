//! Application settings read from the `settings:` block of `config/<env>.yaml` (design 13.4).

use std::sync::Arc;

use loco_rs::{app::AppContext, config::Config, environment::Environment, Error, Result};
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

/// Minimum length of `unsubscribe_token_secret` (bytes) in every environment: a sanity floor
/// that catches an empty or placeholder value in dev and test.
pub const MIN_UNSUBSCRIBE_SECRET_LEN: usize = 16;

/// Production minimum of `unsubscribe_token_secret` (bytes). The HMAC-SHA256 key should carry
/// at least 256 bits of entropy; `deploy/.env.prod.example` asks for the same (SEC-07).
pub const MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN: usize = 32;

/// Production minimum of the decoded `auth.jwt.secret` (design 11.2: 64 random bytes).
pub const MIN_PRODUCTION_JWT_SECRET_BYTES: usize = 64;

/// `settings.notifications` (design 13.4, 10.4.7). Defaults are the 13.4 values, except
/// `unsubscribe_token_secret`, which has none: an empty secret fails the boot.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    /// HMAC key of the unsubscribe links (design 10.6). Rotating it invalidates every link.
    pub unsubscribe_token_secret: Secret,
    pub outbox_max_attempts: i32,
    pub outbox_retry_base_seconds: u64,
    pub outbox_retry_max_seconds: u64,
    pub outbox_lease_seconds: u64,
    pub fanout_batch_size: i64,
    pub fanout_statement_timeout_seconds: u64,
    pub email_max_attempts: i32,
    pub email_retry_base_seconds: u64,
    pub email_retry_max_seconds: u64,
    pub email_claim_lease_seconds: u64,
    pub email_prepare_timeout_seconds: u64,
    /// Also used by `AuthEmailWorker`.
    pub send_timeout_seconds: u64,
    pub email_persist_margin_seconds: u64,
    pub rate_limit_max_wait_seconds: u64,
    pub rate_limit_defer_seconds: u64,
    pub requeue_after_seconds: u64,
    pub sweep_batch_size: i64,
    pub max_sends_per_second: u32,
    pub outbox_retention_days: i64,
    pub email_retention_days: i64,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            unsubscribe_token_secret: Secret::default(),
            outbox_max_attempts: 6,
            outbox_retry_base_seconds: 60,
            outbox_retry_max_seconds: 1800,
            outbox_lease_seconds: 300,
            fanout_batch_size: 1000,
            fanout_statement_timeout_seconds: 60,
            email_max_attempts: 5,
            email_retry_base_seconds: 60,
            email_retry_max_seconds: 3600,
            email_claim_lease_seconds: 60,
            email_prepare_timeout_seconds: 10,
            send_timeout_seconds: 30,
            email_persist_margin_seconds: 30,
            rate_limit_max_wait_seconds: 5,
            rate_limit_defer_seconds: 30,
            requeue_after_seconds: 300,
            sweep_batch_size: 500,
            max_sends_per_second: 10,
            outbox_retention_days: 30,
            email_retention_days: 180,
        }
    }
}

fn positive(key: &str, ok: bool) -> std::result::Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!(
            "settings.notifications.{key} must be greater than 0"
        ))
    }
}

impl NotificationSettings {
    /// Check the constraints of design 10.4.7 / 13.4 plus basic sanity (positive values).
    ///
    /// # Errors
    /// A message that contains `settings.notifications.<key>` of the offending key, so the boot
    /// failure names it.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.unsubscribe_token_secret.expose().len() < MIN_UNSUBSCRIBE_SECRET_LEN {
            return Err(format!(
                "settings.notifications.unsubscribe_token_secret must be set \
                 (at least {MIN_UNSUBSCRIBE_SECRET_LEN} characters)"
            ));
        }
        for (key, value) in [
            ("outbox_max_attempts", self.outbox_max_attempts),
            ("email_max_attempts", self.email_max_attempts),
        ] {
            if value < 1 {
                return Err(format!("settings.notifications.{key} must be at least 1"));
            }
        }
        positive(
            "outbox_retry_base_seconds",
            self.outbox_retry_base_seconds > 0,
        )?;
        positive(
            "email_retry_base_seconds",
            self.email_retry_base_seconds > 0,
        )?;
        positive("fanout_batch_size", self.fanout_batch_size > 0)?;
        positive("sweep_batch_size", self.sweep_batch_size > 0)?;
        positive(
            "fanout_statement_timeout_seconds",
            self.fanout_statement_timeout_seconds > 0,
        )?;
        positive(
            "email_prepare_timeout_seconds",
            self.email_prepare_timeout_seconds > 0,
        )?;
        positive("send_timeout_seconds", self.send_timeout_seconds > 0)?;
        positive("max_sends_per_second", self.max_sends_per_second > 0)?;
        positive("outbox_retention_days", self.outbox_retention_days > 0)?;
        positive("email_retention_days", self.email_retention_days > 0)?;
        if self.outbox_retry_max_seconds < self.outbox_retry_base_seconds {
            return Err(
                "settings.notifications.outbox_retry_max_seconds must be >= \
                        outbox_retry_base_seconds"
                    .to_string(),
            );
        }
        if self.email_retry_max_seconds < self.email_retry_base_seconds {
            return Err("settings.notifications.email_retry_max_seconds must be >= \
                        email_retry_base_seconds"
                .to_string());
        }
        if self.outbox_lease_seconds <= 2 * self.fanout_statement_timeout_seconds {
            return Err(format!(
                "settings.notifications.outbox_lease_seconds ({}) must be greater than \
                 2 x fanout_statement_timeout_seconds ({})",
                self.outbox_lease_seconds, self.fanout_statement_timeout_seconds
            ));
        }
        if self.email_claim_lease_seconds < self.email_prepare_timeout_seconds + 10 {
            return Err(format!(
                "settings.notifications.email_claim_lease_seconds ({}) must be at least \
                 email_prepare_timeout_seconds ({}) + 10",
                self.email_claim_lease_seconds, self.email_prepare_timeout_seconds
            ));
        }
        if self.email_persist_margin_seconds < 10 {
            return Err(
                "settings.notifications.email_persist_margin_seconds must be at least 10"
                    .to_string(),
            );
        }
        if self.rate_limit_max_wait_seconds > 10 {
            return Err(
                "settings.notifications.rate_limit_max_wait_seconds must be at most 10".to_string(),
            );
        }
        Ok(())
    }
}

/// What is wrong with the production secrets and URLs (an empty list means all fine). The
/// messages never include the values.
#[must_use]
pub fn production_findings(
    jwt_secret: Option<&str>,
    unsubscribe_secret: &str,
    frontend_url: &str,
    cors_origins: &[String],
) -> Vec<&'static str> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let mut findings = Vec::new();
    match jwt_secret.map(|s| STANDARD.decode(s.trim())) {
        Some(Ok(bytes)) if bytes.len() >= MIN_PRODUCTION_JWT_SECRET_BYTES => {}
        Some(Ok(_)) => findings.push("JWT_SECRET decodes to fewer than 64 bytes"),
        Some(Err(_)) => findings.push("JWT_SECRET is not valid base64"),
        None => findings.push("JWT_SECRET is not configured"),
    }
    if unsubscribe_secret.len() < MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN {
        findings.push("UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes");
    }
    if !frontend_url.starts_with("https://") {
        findings.push("FRONTEND_URL does not start with https://");
    }
    if cors_origins.iter().any(|o| o.trim() == "*") {
        findings.push("a CORS allow-origin is the wildcard *");
    } else if cors_origins.iter().any(|o| !o.starts_with("https://")) {
        findings.push("a CORS allow-origin (FRONTEND_ORIGIN) does not start with https://");
    }
    findings
}

/// Refuse to boot in production on weak secrets or non-HTTPS URLs (design 11.2, 11.9, 11.12).
/// Other environments are not checked.
///
/// # Errors
/// When `environment` is production and [`production_findings`] is not empty.
pub fn enforce_production(
    environment: &Environment,
    config: &Config,
    settings: &AppSettings,
) -> Result<()> {
    if *environment != Environment::Production {
        return Ok(());
    }
    let cors_origins: Vec<String> = config
        .server
        .middlewares
        .cors
        .as_ref()
        .filter(|c| c.enable)
        .map(|c| c.allow_origins.clone())
        .unwrap_or_default();
    let findings = production_findings(
        config.get_jwt_config().ok().map(|j| j.secret.as_str()),
        settings.notifications.unsubscribe_token_secret.expose(),
        &settings.frontend_url,
        &cors_origins,
    );
    if findings.is_empty() {
        return Ok(());
    }
    Err(Error::string(&format!(
        "refusing to boot in production with weak settings: {}",
        findings.join("; ")
    )))
}

impl AppSettings {
    /// Deserialize `config.settings` and check the `notifications` constraints (design 13.4).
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
            .notifications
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
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100}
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
    }

    const GOOD_JWT: &str =
        "dGVzdC1vbmx5LWZha2Utand0LXNlY3JldC1mb3ItdW5pdC10ZXN0cy0wMTIzNDU2Nzg5LWFiY2RlZmdoaWprbG1ub3Bxcg==";
    const GOOD_UNSUB: &str = "test-only-fake-unsubscribe-secret-0123456789";
    const GOOD_URL: &str = "https://events.example.com";

    fn good_origins() -> Vec<String> {
        vec!["https://events.example.com".to_string()]
    }

    fn findings(
        jwt: Option<&str>,
        unsub: &str,
        url: &str,
        origins: &[String],
    ) -> Vec<&'static str> {
        production_findings(jwt, unsub, url, origins)
    }

    #[test]
    fn production_findings_accept_strong_settings() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        assert!(
            STANDARD.decode(GOOD_JWT).unwrap().len() >= 64,
            "fixture too short"
        );
        assert!(findings(Some(GOOD_JWT), GOOD_UNSUB, GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_a_short_jwt_secret() {
        // 48 bytes of base64
        let short = "c2hvcnQtc2VjcmV0LXNob3J0LXNlY3JldC1zaG9ydC1zZWNyZXQtc2hvcnQtc2U=";
        let f = findings(Some(short), GOOD_UNSUB, GOOD_URL, &good_origins());
        assert_eq!(f, vec!["JWT_SECRET decodes to fewer than 64 bytes"]);
        let f = findings(Some("not base64 !!"), GOOD_UNSUB, GOOD_URL, &good_origins());
        assert_eq!(f, vec!["JWT_SECRET is not valid base64"]);
        assert_eq!(
            findings(None, GOOD_UNSUB, GOOD_URL, &good_origins()).len(),
            1
        );
    }

    #[test]
    fn production_refuses_a_short_unsubscribe_secret() {
        let f = findings(Some(GOOD_JWT), &"x".repeat(31), GOOD_URL, &good_origins());
        assert_eq!(f, vec!["UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes"]);
        assert!(findings(Some(GOOD_JWT), &"x".repeat(32), GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_a_non_https_frontend_url() {
        let f = findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            "http://events.example.com",
            &good_origins(),
        );
        assert_eq!(f, vec!["FRONTEND_URL does not start with https://"]);
    }

    #[test]
    fn production_refuses_wildcard_and_non_https_cors_origins() {
        let f = findings(Some(GOOD_JWT), GOOD_UNSUB, GOOD_URL, &["*".to_string()]);
        assert_eq!(f, vec!["a CORS allow-origin is the wildcard *"]);
        let f = findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            GOOD_URL,
            &["http://events.example.com".to_string()],
        );
        assert_eq!(
            f,
            vec!["a CORS allow-origin (FRONTEND_ORIGIN) does not start with https://"]
        );
    }

    #[test]
    fn findings_never_echo_the_values() {
        let f = findings(
            Some("c2VjcmV0LXZhbHVl"),
            "hunter2-secret",
            "http://leak.example.com",
            &["http://leak.example.com".to_string()],
        );
        assert_eq!(f.len(), 4);
        let all = f.join(" ");
        for needle in ["c2VjcmV0LXZhbHVl", "hunter2", "leak.example.com"] {
            assert!(!all.contains(needle), "{all}");
        }
    }

    #[test]
    #[serial_test::serial]
    fn weak_settings_are_refused_in_production_and_accepted_elsewhere() {
        let mut cfg = Environment::Test.load().expect("load test config");
        // Test config: short fake JWT secret, http frontend url. Not production-grade.
        let settings = AppSettings::from_config(&cfg).expect("test settings");
        let err = enforce_production(&Environment::Production, &cfg, &settings)
            .expect_err("weak settings must be refused in production")
            .to_string();
        assert!(err.contains("refusing to boot in production"), "{err}");
        assert!(err.contains("FRONTEND_URL"), "{err}");
        assert!(!err.contains("localhost:3000"), "{err}");
        assert!(enforce_production(&Environment::Test, &cfg, &settings).is_ok());
        assert!(enforce_production(&Environment::Development, &cfg, &settings).is_ok());

        // Strong values pass in production.
        cfg.auth
            .as_mut()
            .and_then(|a| a.jwt.as_mut())
            .expect("test jwt config")
            .secret = GOOD_JWT.to_string();
        let mut strong = settings;
        strong.frontend_url = GOOD_URL.to_string();
        strong.notifications.unsubscribe_token_secret = Secret::new(GOOD_UNSUB);
        cfg.server.middlewares.cors = None;
        assert!(enforce_production(&Environment::Production, &cfg, &strong).is_ok());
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

    fn valid() -> NotificationSettings {
        NotificationSettings {
            unsubscribe_token_secret: Secret::new("a-test-secret-of-sufficient-length"),
            ..NotificationSettings::default()
        }
    }

    /// Assert that `validate` fails and that the message names `key`.
    fn rejects(mutate: impl FnOnce(&mut NotificationSettings), key: &str) {
        let mut s = valid();
        mutate(&mut s);
        let err = s.validate().expect_err("settings must be rejected");
        assert!(
            err.contains(&format!("settings.notifications.{key}")),
            "message `{err}` should name {key}"
        );
    }

    #[test]
    fn defaults_with_a_secret_are_valid() {
        valid().validate().unwrap();
    }

    #[test]
    fn missing_or_short_secret_is_rejected() {
        let err = NotificationSettings::default().validate().unwrap_err();
        assert!(err.contains("unsubscribe_token_secret"));
        rejects(
            |s| s.unsubscribe_token_secret = Secret::new("short"),
            "unsubscribe_token_secret",
        );
    }

    #[test]
    fn secret_debug_is_redacted() {
        let s = valid();
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("sufficient-length"));
        assert!(dbg.contains("Secret(***)"));
    }

    #[test]
    fn max_attempts_must_be_at_least_one() {
        rejects(|s| s.outbox_max_attempts = 0, "outbox_max_attempts");
        rejects(|s| s.email_max_attempts = 0, "email_max_attempts");
        let mut s = valid();
        s.outbox_max_attempts = 1;
        s.email_max_attempts = 1;
        s.validate().unwrap();
    }

    #[test]
    fn outbox_lease_must_exceed_twice_the_statement_timeout() {
        // 120 is the boundary: not strictly greater than 2 x 60.
        rejects(|s| s.outbox_lease_seconds = 120, "outbox_lease_seconds");
        rejects(
            |s| s.fanout_statement_timeout_seconds = 150,
            "outbox_lease_seconds",
        );
        let mut s = valid();
        s.outbox_lease_seconds = 121;
        s.validate().unwrap();
    }

    #[test]
    fn email_claim_lease_must_cover_prepare_plus_ten() {
        rejects(
            |s| s.email_claim_lease_seconds = 19,
            "email_claim_lease_seconds",
        );
        rejects(
            |s| s.email_prepare_timeout_seconds = 51,
            "email_claim_lease_seconds",
        );
        let mut s = valid();
        s.email_claim_lease_seconds = 20;
        s.email_prepare_timeout_seconds = 10;
        s.validate().unwrap();
    }

    #[test]
    fn persist_margin_must_be_at_least_ten() {
        rejects(
            |s| s.email_persist_margin_seconds = 9,
            "email_persist_margin_seconds",
        );
        let mut s = valid();
        s.email_persist_margin_seconds = 10;
        s.validate().unwrap();
    }

    #[test]
    fn rate_limit_wait_is_capped_at_ten() {
        rejects(
            |s| s.rate_limit_max_wait_seconds = 11,
            "rate_limit_max_wait_seconds",
        );
        let mut s = valid();
        s.rate_limit_max_wait_seconds = 10;
        s.validate().unwrap();
    }

    #[test]
    fn retry_caps_and_positive_values() {
        rejects(
            |s| s.outbox_retry_max_seconds = 59,
            "outbox_retry_max_seconds",
        );
        rejects(
            |s| s.email_retry_max_seconds = 59,
            "email_retry_max_seconds",
        );
        rejects(
            |s| s.outbox_retry_base_seconds = 0,
            "outbox_retry_base_seconds",
        );
        rejects(
            |s| s.email_retry_base_seconds = 0,
            "email_retry_base_seconds",
        );
        rejects(|s| s.fanout_batch_size = 0, "fanout_batch_size");
        rejects(|s| s.sweep_batch_size = 0, "sweep_batch_size");
        rejects(|s| s.max_sends_per_second = 0, "max_sends_per_second");
        rejects(|s| s.send_timeout_seconds = 0, "send_timeout_seconds");
        rejects(|s| s.outbox_retention_days = 0, "outbox_retention_days");
        rejects(|s| s.email_retention_days = 0, "email_retention_days");
        rejects(
            |s| s.email_prepare_timeout_seconds = 0,
            "email_prepare_timeout_seconds",
        );
        rejects(
            |s| s.fanout_statement_timeout_seconds = 0,
            "fanout_statement_timeout_seconds",
        );
    }

    #[test]
    fn partial_block_keeps_defaults_for_the_rest() {
        let mut v = full();
        v["notifications"] = serde_json::json!({
            "unsubscribe_token_secret": "yet-another-long-enough-secret",
            "email_max_attempts": 3
        });
        let s: AppSettings = serde_json::from_value(v).unwrap();
        assert_eq!(s.notifications.email_max_attempts, 3);
        assert_eq!(s.notifications.outbox_max_attempts, 6);
        assert_eq!(s.notifications.max_sends_per_second, 10);
        s.notifications.validate().unwrap();
    }
}
