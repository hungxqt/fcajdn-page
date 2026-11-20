//! Boot-time transport check for production (design 11.14).
//!
//! The Postgres TLS mode lives only in the connection URL (`?sslmode=`) and the SMTP mode in
//! `mailer.smtp.tls`. A URL without `sslmode` gets sqlx's opportunistic `prefer`, and
//! `MAILER_TLS=none` is cleartext. In production both are refused at boot unless
//! `ALLOW_INSECURE_LOCAL_TRANSPORT=true` is set. Only the local Compose env file sets it.

use loco_rs::{
    app::AppContext,
    config::{MailerTls, QueueConfig},
    environment::Environment,
    Error, Result,
};

/// Name of the escape hatch variable.
pub const ALLOW_ENV: &str = "ALLOW_INSECURE_LOCAL_TRANSPORT";

/// True when the URL asks for an encrypted Postgres connection.
fn sslmode_is_secure(uri: &str) -> bool {
    let Some((_, query)) = uri.split_once('?') else {
        return false;
    };
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .any(|(k, v)| k == "sslmode" && matches!(v, "require" | "verify-ca" | "verify-full"))
}

/// What is wrong with the transport settings (an empty list means all secure). Never includes
/// the URLs themselves: they hold passwords.
#[must_use]
pub fn insecure_findings(
    db_uri: &str,
    queue_uri: Option<&str>,
    mailer_tls: Option<MailerTls>,
) -> Vec<&'static str> {
    let mut findings = Vec::new();
    if !sslmode_is_secure(db_uri) {
        findings.push("DATABASE_URL lacks sslmode=require|verify-ca|verify-full");
    }
    if queue_uri.is_some_and(|uri| !sslmode_is_secure(uri)) {
        findings.push("QUEUE_URL lacks sslmode=require|verify-ca|verify-full");
    }
    if mailer_tls == Some(MailerTls::None) {
        findings.push("MAILER_TLS=none sends mail in cleartext");
    }
    findings
}

/// Apply the policy: `Err` for insecure production settings, unless `allow` is set, in which case
/// they are logged as warnings.
///
/// # Errors
/// When `production` is true, `allow` is false and at least one finding exists.
pub fn enforce(production: bool, allow: bool, findings: &[&'static str]) -> Result<()> {
    if !production || findings.is_empty() {
        return Ok(());
    }
    if allow {
        for finding in findings {
            tracing::warn!(
                finding = *finding,
                "INSECURE TRANSPORT ALLOWED by {ALLOW_ENV}: local use only, never in production"
            );
        }
        return Ok(());
    }
    Err(Error::string(&format!(
        "refusing to boot in production with insecure transport: {}. Fix the settings; \
         {ALLOW_ENV}=true is for the local stack only",
        findings.join("; ")
    )))
}

/// Check a loaded `config` for the given `environment`.
///
/// # Errors
/// See [`enforce`].
pub fn check_config(
    environment: &Environment,
    config: &loco_rs::config::Config,
    allow: bool,
) -> Result<()> {
    let queue_uri = match &config.queue {
        Some(QueueConfig::Postgres(q)) => Some(q.uri.as_str()),
        _ => None,
    };
    let tls = config
        .mailer
        .as_ref()
        .and_then(|m| m.smtp.as_ref())
        .filter(|s| s.enable)
        .map(loco_rs::config::SmtpMailer::tls_mode);
    let mut findings = insecure_findings(&config.database.uri, queue_uri, tls);
    if let loco_rs::config::StorageConfig::Aws(aws) = &config.storage {
        if let Some(ep) = aws
            .endpoint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !ep.starts_with("https://") {
                findings.push("STORAGE_ENDPOINT does not use https://");
            }
        }
    }
    enforce(*environment == Environment::Production, allow, &findings)
}

/// Check the loaded config of `ctx`.
///
/// # Errors
/// See [`enforce`].
pub fn check(ctx: &AppContext) -> Result<()> {
    let allow = std::env::var(ALLOW_ENV).is_ok_and(|v| v == "true");
    check_config(&ctx.environment, &ctx.config, allow)
}

#[cfg(test)]
mod tests {
    use loco_rs::config::{Mailer, PostgresQueueConfig, SmtpMailer};

    use super::*;

    const SECURE: &str = "postgres://u:p@h:5432/db?sslmode=require";

    fn base_test_config() -> loco_rs::config::Config {
        let mut cfg = Environment::Test.load().expect("load test config");
        cfg.database.uri = SECURE.to_string();
        cfg.queue = Some(QueueConfig::Postgres(PostgresQueueConfig {
            uri: SECURE.to_string(),
            dangerously_flush: false,
            enable_logging: false,
            max_connections: 2,
            min_connections: 1,
            connect_timeout: 2000,
            idle_timeout: 60000,
            poll_interval_sec: 1,
            num_workers: 1,
            reaper: None,
            retention: None,
        }));
        cfg.mailer = Some(Mailer {
            smtp: Some(SmtpMailer {
                enable: true,
                host: "smtp.example.com".to_string(),
                port: 587,
                secure: true,
                tls: Some(MailerTls::Starttls),
                auth: None,
                hello_name: None,
            }),
            stub: false,
        });
        cfg
    }

    #[test]
    fn sslmode_values() {
        for ok in ["require", "verify-ca", "verify-full"] {
            assert!(sslmode_is_secure(&format!(
                "postgres://u:p@h/db?sslmode={ok}"
            )));
        }
        assert!(sslmode_is_secure(
            "postgres://u:p@h/db?application_name=x&sslmode=require"
        ));
        for bad in ["disable", "allow", "prefer"] {
            assert!(!sslmode_is_secure(&format!(
                "postgres://u:p@h/db?sslmode={bad}"
            )));
        }
        assert!(!sslmode_is_secure("postgres://u:p@h/db"));
        assert!(!sslmode_is_secure("postgres://u:p@h/db?x=sslmode=require"));
    }

    #[test]
    fn secure_settings_have_no_findings() {
        assert!(insecure_findings(SECURE, Some(SECURE), Some(MailerTls::Starttls)).is_empty());
        assert!(insecure_findings(SECURE, None, Some(MailerTls::Implicit)).is_empty());
    }

    #[test]
    fn each_weak_setting_is_reported_without_echoing_urls() {
        let weak = "postgres://u:secretpw@h/db?sslmode=disable";
        let f = insecure_findings(
            weak,
            Some("postgres://u:secretpw@h/db"),
            Some(MailerTls::None),
        );
        assert_eq!(f.len(), 3);
        assert!(f.iter().all(|m| !m.contains("secretpw")));
    }

    #[test]
    fn production_refuses_unless_allowed() {
        let f = insecure_findings("postgres://h/db", None, None);
        let err = enforce(true, false, &f).unwrap_err().to_string();
        assert!(err.contains("refusing to boot"), "{err}");
        assert!(enforce(true, true, &f).is_ok());
        assert!(
            enforce(false, false, &f).is_ok(),
            "other environments are not checked"
        );
        assert!(enforce(true, false, &[]).is_ok());
    }

    #[test]
    #[serial_test::serial]
    fn check_config_accepts_secure_production_and_rejects_each_insecure_field() {
        let mut cfg = base_test_config();
        cfg.storage = loco_rs::config::StorageConfig::Null;
        assert!(check_config(&Environment::Production, &cfg, false).is_ok());

        // Insecure DATABASE_URL
        cfg.database.uri = "postgres://u:p@h:5432/db?sslmode=prefer".to_string();
        let err = check_config(&Environment::Production, &cfg, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("DATABASE_URL"), "{err}");
        cfg.database.uri = SECURE.to_string();

        // Insecure QUEUE_URL
        if let Some(QueueConfig::Postgres(ref mut q)) = cfg.queue {
            q.uri = "postgres://u:p@h:5432/db".to_string();
        }
        let err = check_config(&Environment::Production, &cfg, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("QUEUE_URL"), "{err}");
        if let Some(QueueConfig::Postgres(ref mut q)) = cfg.queue {
            q.uri = SECURE.to_string();
        }

        // Insecure MAILER_TLS=none (explicit) and implicit via tls=None, secure=false
        if let Some(ref mut m) = cfg.mailer {
            if let Some(ref mut s) = m.smtp {
                s.tls = Some(MailerTls::None);
            }
        }
        let err = check_config(&Environment::Production, &cfg, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("MAILER_TLS=none"), "{err}");

        if let Some(ref mut m) = cfg.mailer {
            if let Some(ref mut s) = m.smtp {
                s.tls = None;
                s.secure = false;
            }
        }
        let err = check_config(&Environment::Production, &cfg, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("MAILER_TLS=none"), "{err}");

        // Escape hatch allows in production; non-production always passes; disabled SMTP ignored.
        assert!(check_config(&Environment::Production, &cfg, true).is_ok());
        assert!(check_config(&Environment::Development, &cfg, false).is_ok());
        assert!(check_config(&Environment::Test, &cfg, false).is_ok());

        if let Some(ref mut m) = cfg.mailer {
            if let Some(ref mut s) = m.smtp {
                s.enable = false;
            }
        }
        assert!(check_config(&Environment::Production, &cfg, false).is_ok());

        // Insecure http:// STORAGE_ENDPOINT
        cfg.storage = loco_rs::config::StorageConfig::Aws(loco_rs::config::AwsStorageConfig {
            bucket: "b".to_string(),
            region: "us-east-1".to_string(),
            endpoint: Some("http://localhost:9000".to_string()),
            access_key_id: Some("ak".to_string()),
            secret_access_key: Some("sk".to_string()),
            session_token: None,
        });
        let err = check_config(&Environment::Production, &cfg, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("STORAGE_ENDPOINT"), "{err}");
        assert!(check_config(&Environment::Production, &cfg, true).is_ok());
    }

    struct EnvGuard {
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl EnvGuard {
        fn set(pairs: &[(&'static str, &str)]) -> Self {
            let mut saved = Vec::with_capacity(pairs.len());
            for (k, v) in pairs {
                saved.push((*k, std::env::var(k).ok()));
                std::env::set_var(k, v);
            }
            Self { saved }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (k, prev) in self.saved.drain(..).rev() {
                match prev {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }

    #[test]
    #[serial_test::serial]
    fn production_yaml_enforces_json_logging_and_safe_flags() {
        let _guard = EnvGuard::set(&[
            ("DATABASE_URL", SECURE),
            ("QUEUE_URL", SECURE),
            (
                "JWT_SECRET",
                "dGVzdC1vbmx5LWZha2Utand0LXNlY3JldC1mb3ItdW5pdC10ZXN0cy0wMTIzNDU2Nzg5LWFiY2RlZmdoaWprbG1ub3Bxcg==",
            ),
            (
                "UNSUBSCRIBE_TOKEN_SECRET",
                "test-only-fake-unsubscribe-secret-0123456789",
            ),
            (
                "MFA_ENCRYPTION_KEY",
                "cHJvZC10ZXN0LW9ubHktbWZhLWFlczI1NmdjbS1rZXk=",
            ),
            ("HOST", "https://events.example.com"),
            ("FRONTEND_URL", "https://events.example.com"),
            ("MAILER_HOST", "email-smtp.ap-southeast-1.amazonaws.com"),
            ("MAILER_USER", "smtp-user"),
            ("MAILER_PASSWORD", "smtp-pass"),
            ("MAIL_FROM", "Event Platform <no-reply@example.com>"),
            ("MAIL_DOMAIN", "example.com"),
            ("STORAGE_BUCKET", "event-platform-files"),
            ("STORAGE_REGION", "us-east-1"),
            ("STORAGE_ENDPOINT", "https://storage.example.com"),
            ("STORAGE_ACCESS_KEY_ID", "test-access-key"),
            ("STORAGE_SECRET_ACCESS_KEY", "test-secret-key"),
            ("STORAGE_PUBLIC_ORIGIN", "https://storage.example.com"),
        ]);
        let cfg = Environment::Production
            .load()
            .expect("load config/production.yaml");

        assert!(cfg.logger.enable, "production logger must be enabled");
        assert!(
            matches!(cfg.logger.format, loco_rs::logger::Format::Json),
            "production logger format must be JSON"
        );
        assert!(
            !cfg.logger.pretty_backtrace,
            "production pretty_backtrace must be false"
        );
        assert!(
            cfg.logger.file_appender.is_none(),
            "production must log to stdout only (no file_appender)"
        );
        assert!(
            !cfg.database.enable_logging,
            "production database.enable_logging must be false"
        );
        assert!(
            !cfg.database.auto_migrate,
            "production database.auto_migrate must be false"
        );
        assert!(!cfg.database.dangerously_truncate);
        assert!(!cfg.database.dangerously_recreate);
        assert_eq!(cfg.server.ident.as_deref(), Some(""));
        assert!(matches!(
            cfg.queue,
            Some(QueueConfig::Postgres(ref q)) if !q.dangerously_flush
        ));
        assert!(loco_rs::doctor::check_production_safety(&cfg).valid());
        assert!(check_config(&Environment::Production, &cfg, false).is_ok());

        // SEC-07: the same fake values pass the production secret and URL checks.
        let settings = crate::settings::AppSettings::from_config(&cfg).expect("settings");
        crate::settings::enforce_production(&Environment::Production, &cfg, &settings)
            .expect("production settings are strong");
    }

    /// SEC-01: the real `config/production.yaml` secure-header overrides, applied by Loco's own
    /// `SecureHeaders` layer on a live socket.
    #[tokio::test]
    #[serial_test::serial]
    async fn production_secure_headers_are_strict() {
        use loco_rs::controller::middleware::secure_headers::SecureHeaders;

        let _guard = EnvGuard::set(&[
            ("DATABASE_URL", SECURE),
            ("QUEUE_URL", SECURE),
            (
                "JWT_SECRET",
                "dGVzdC1vbmx5LWZha2Utand0LXNlY3JldC1mb3ItdW5pdC10ZXN0cy0wMTIzNDU2Nzg5LWFiY2RlZmdoaWprbG1ub3Bxcg==",
            ),
            (
                "UNSUBSCRIBE_TOKEN_SECRET",
                "test-only-fake-unsubscribe-secret-0123456789",
            ),
            (
                "MFA_ENCRYPTION_KEY",
                "cHJvZC10ZXN0LW9ubHktbWZhLWFlczI1NmdjbS1rZXk=",
            ),
            ("HOST", "https://events.example.com"),
            ("FRONTEND_URL", "https://events.example.com"),
            ("MAILER_HOST", "email-smtp.ap-southeast-1.amazonaws.com"),
            ("MAILER_USER", "smtp-user"),
            ("MAILER_PASSWORD", "smtp-pass"),
            ("MAIL_FROM", "Event Platform <no-reply@example.com>"),
            ("MAIL_DOMAIN", "example.com"),
            ("STORAGE_BUCKET", "event-platform-files"),
            ("STORAGE_REGION", "us-east-1"),
            ("STORAGE_ENDPOINT", "https://storage.example.com"),
            ("STORAGE_ACCESS_KEY_ID", "test-access-key"),
            ("STORAGE_SECRET_ACCESS_KEY", "test-secret-key"),
            ("STORAGE_PUBLIC_ORIGIN", "https://storage.example.com"),
        ]);
        let cfg = Environment::Production
            .load()
            .expect("load config/production.yaml");
        let sh = cfg
            .server
            .middlewares
            .secure_headers
            .expect("production secure_headers block");
        assert!(sh.enable);

        let app = axum::Router::new()
            .route("/", axum::routing::get(|| async { "ok" }))
            .layer(SecureHeaders::new(&sh).expect("secure headers layer"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        let response = reqwest::get(format!("http://{addr}/")).await.unwrap();
        server.abort();
        let h = response.headers();
        let get = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");

        let csp = get("content-security-policy");
        for directive in [
            "default-src 'self'",
            "script-src 'self'",
            "worker-src 'self' blob:",
            "connect-src 'self' https://storage.example.com",
            "img-src 'self' blob:",
            "style-src 'self'",
            "font-src 'self'",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(
                csp.split("; ").any(|d| d == directive),
                "CSP lacks `{directive}`: {csp}"
            );
        }
        assert!(
            !csp.split_whitespace()
                .any(|tok| matches!(tok.trim_end_matches(';'), "https:" | "http:")),
            "no bare https: source: {csp}"
        );
        assert!(
            !csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"),
            "{csp}"
        );
        assert_eq!(get("permissions-policy"), "camera=(self), microphone=()");
        assert_eq!(get("referrer-policy"), "no-referrer");
        assert_eq!(get("x-frame-options"), "DENY");
        assert_eq!(get("cross-origin-opener-policy"), "same-origin");
        assert_eq!(get("x-content-type-options"), "nosniff");
        assert!(get("strict-transport-security").starts_with("max-age="));
    }
}
