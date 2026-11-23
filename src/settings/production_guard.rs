use loco_rs::{
    config::{Config, StorageConfig},
    environment::Environment,
    Error, Result,
};

use super::{
    metrics::MIN_PRODUCTION_METRICS_SCRAPE_TOKEN_LEN,
    notifications::MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN,
    storage_assets::{parse_endpoint_host_port, parse_origin},
    wipe_bytes, AppSettings, DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER, MFA_KEY_BYTES,
    MIN_PRODUCTION_WEBHOOK_SECRET_LEN, TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
};

/// Production minimum of the decoded `auth.jwt.secret` (design 11.2: 64 random bytes).
pub const MIN_PRODUCTION_JWT_SECRET_BYTES: usize = 64;

/// What is wrong with the production secrets and URLs (an empty list means all fine). The
/// messages never include the values.
#[must_use]
pub fn production_findings(
    jwt_secret: Option<&str>,
    unsubscribe_secret: &str,
    mfa_encryption_key: &str,
    frontend_url: &str,
    cors_origins: &[String],
) -> Vec<&'static str> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let mut findings = Vec::new();
    let decoded_jwt = jwt_secret.map(|s| STANDARD.decode(s.trim()));
    match &decoded_jwt {
        Some(Ok(bytes)) if bytes.len() >= MIN_PRODUCTION_JWT_SECRET_BYTES => {}
        Some(Ok(_)) => findings.push("JWT_SECRET decodes to fewer than 64 bytes"),
        Some(Err(_)) => findings.push("JWT_SECRET is not valid base64"),
        None => findings.push("JWT_SECRET is not configured"),
    }
    if unsubscribe_secret.len() < MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN {
        findings.push("UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes");
    }
    let mfa_trimmed = mfa_encryption_key.trim();
    if mfa_trimmed.is_empty() {
        findings.push("MFA_ENCRYPTION_KEY is not configured");
    } else {
        match STANDARD.decode(mfa_trimmed) {
            Ok(mut mfa_bytes) if mfa_bytes.len() == MFA_KEY_BYTES => {
                let dev_bytes = STANDARD.decode(DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER).ok();
                let test_bytes = STANDARD.decode(TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER).ok();
                if mfa_trimmed == DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER
                    || mfa_trimmed == TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER
                    || dev_bytes.as_deref() == Some(mfa_bytes.as_slice())
                    || test_bytes.as_deref() == Some(mfa_bytes.as_slice())
                {
                    findings.push("MFA_ENCRYPTION_KEY uses a known dev or test placeholder key");
                }
                let shares_jwt = jwt_secret.is_some_and(|raw_jwt| {
                    let jwt_trimmed = raw_jwt.trim();
                    jwt_trimmed == mfa_trimmed
                        || jwt_trimmed.as_bytes() == mfa_bytes.as_slice()
                        || matches!(
                            &decoded_jwt,
                            Some(Ok(jwt_bytes))
                                if jwt_bytes.as_slice() == mfa_bytes.as_slice()
                                    || (jwt_bytes.len() >= MFA_KEY_BYTES
                                        && jwt_bytes[..MFA_KEY_BYTES] == mfa_bytes[..])
                        )
                });
                if shares_jwt {
                    findings.push("MFA_ENCRYPTION_KEY shares key material with JWT_SECRET");
                }
                let unsub_trimmed = unsubscribe_secret.trim();
                let unsub_decoded = STANDARD.decode(unsub_trimmed).ok();
                let shares_unsub = unsub_trimmed == mfa_trimmed
                    || unsubscribe_secret.as_bytes() == mfa_bytes.as_slice()
                    || (unsubscribe_secret.len() >= MFA_KEY_BYTES
                        && unsubscribe_secret.as_bytes()[..MFA_KEY_BYTES] == mfa_bytes[..])
                    || unsub_decoded.as_ref().is_some_and(|ub| {
                        ub.as_slice() == mfa_bytes.as_slice()
                            || (ub.len() >= MFA_KEY_BYTES && ub[..MFA_KEY_BYTES] == mfa_bytes[..])
                    });
                if shares_unsub {
                    findings.push(
                        "MFA_ENCRYPTION_KEY shares key material with UNSUBSCRIBE_TOKEN_SECRET",
                    );
                }
                wipe_bytes(&mut mfa_bytes);
            }
            Ok(mut mfa_bytes) => {
                wipe_bytes(&mut mfa_bytes);
                findings.push("MFA_ENCRYPTION_KEY does not decode to 32 bytes");
            }
            Err(_) => {
                findings.push("MFA_ENCRYPTION_KEY is not valid base64");
            }
        }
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

/// Check storage configuration and public origin for production (design 13.4.2).
#[must_use]
pub fn production_storage_findings(
    storage: &StorageConfig,
    public_origin: &str,
) -> Vec<&'static str> {
    let mut findings = Vec::new();
    match storage {
        StorageConfig::Aws(aws) => {
            if aws.bucket.trim().is_empty() {
                findings.push("STORAGE_BUCKET is empty");
            }
            if aws.region.trim().is_empty() {
                findings.push("STORAGE_REGION is empty");
            }
            if aws
                .access_key_id
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                findings.push("STORAGE_ACCESS_KEY_ID is not configured");
            }
            if aws
                .secret_access_key
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                findings.push("STORAGE_SECRET_ACCESS_KEY is not configured");
            }
            let parsed_origin = parse_origin(public_origin);
            if parsed_origin.is_none_or(|(scheme, _, _)| scheme != "https") {
                findings.push("STORAGE_PUBLIC_ORIGIN must be an https:// origin without path");
            } else if let (Some((_, origin_host, origin_port)), Some(ep)) = (
                parsed_origin,
                aws.endpoint
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) {
                match parse_endpoint_host_port(ep) {
                    Some((ep_host, ep_port))
                        if origin_host.eq_ignore_ascii_case(ep_host) && origin_port == ep_port => {}
                    _ => {
                        findings.push("STORAGE_PUBLIC_ORIGIN does not match STORAGE_ENDPOINT host")
                    }
                }
            }
        }
        _ => findings.push("storage.kind must be Aws in production"),
    }
    findings
}

/// Refuse to boot in production on weak secrets or non-HTTPS URLs (design 11.2, 11.9, 11.12, 13.4.2).
/// Other environments are not checked.
///
/// # Errors
/// When `environment` is production and production findings are not empty.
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
    let mut findings = production_findings(
        config.get_jwt_config().ok().map(|j| j.secret.as_str()),
        settings.notifications.unsubscribe_token_secret.expose(),
        settings.auth.mfa_encryption_key.expose(),
        &settings.frontend_url,
        &cors_origins,
    );
    if config
        .server
        .middlewares
        .cors
        .as_ref()
        .is_some_and(|c| c.enable)
    {
        findings.push("server.middlewares.cors must be disabled in production");
    }
    if config
        .server
        .middlewares
        .static_assets
        .as_ref()
        .is_some_and(|s| s.enable)
        && config
            .server
            .middlewares
            .fallback
            .as_ref()
            .is_none_or(|f| f.enable)
    {
        findings.push("server.middlewares.fallback must be disabled when static is enabled");
    }
    findings.extend(production_storage_findings(
        &config.storage,
        &settings.submission_files.storage_public_origin,
    ));
    let scrape_token = settings.metrics.scrape_token.expose().trim();
    if !scrape_token.is_empty() && scrape_token.len() < MIN_PRODUCTION_METRICS_SCRAPE_TOKEN_LEN {
        findings.push("METRICS_SCRAPE_TOKEN is shorter than 32 bytes");
    }
    if settings.mail.webhook_enabled
        && settings.mail.webhook_secret.expose().trim().len() < MIN_PRODUCTION_WEBHOOK_SECRET_LEN
    {
        findings.push("MAIL_WEBHOOK_SECRET is shorter than 32 bytes");
    }
    if findings.is_empty() {
        return Ok(());
    }
    Err(Error::string(&format!(
        "refusing to boot in production with weak settings: {}",
        findings.join("; ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Secret;

    const GOOD_JWT: &str = "dGVzdC1vbmx5LWZha2Utand0LXNlY3JldC1mb3ItdW5pdC10ZXN0cy0wMTIzNDU2Nzg5LWFiY2RlZmdoaWprbG1ub3Bxcg==";
    const GOOD_UNSUB: &str = "test-only-fake-unsubscribe-secret-0123456789";
    const GOOD_MFA_KEY: &str = "cHJvZC10ZXN0LW9ubHktbWZhLWFlczI1NmdjbS1rZXk=";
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
        production_findings(jwt, unsub, GOOD_MFA_KEY, url, origins)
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
    fn production_refuses_weak_or_shared_mfa_encryption_key() {
        use base64::{engine::general_purpose::STANDARD, Engine};

        let f = production_findings(Some(GOOD_JWT), GOOD_UNSUB, "", GOOD_URL, &good_origins());
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY is not configured"]);

        let f = production_findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            "not base64 !!",
            GOOD_URL,
            &good_origins(),
        );
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY is not valid base64"]);

        let f = production_findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            "c2hvcnQ=",
            GOOD_URL,
            &good_origins(),
        );
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY does not decode to 32 bytes"]);

        for placeholder in [
            DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER,
            TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
        ] {
            let f = production_findings(
                Some(GOOD_JWT),
                GOOD_UNSUB,
                placeholder,
                GOOD_URL,
                &good_origins(),
            );
            assert_eq!(
                f,
                vec!["MFA_ENCRYPTION_KEY uses a known dev or test placeholder key"]
            );
        }

        let jwt_prefix_32 = STANDARD.encode(&STANDARD.decode(GOOD_JWT).unwrap()[..32]);
        let f = production_findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            &jwt_prefix_32,
            GOOD_URL,
            &good_origins(),
        );
        assert_eq!(
            f,
            vec!["MFA_ENCRYPTION_KEY shares key material with JWT_SECRET"]
        );

        let unsub_prefix_32 = STANDARD.encode(&GOOD_UNSUB.as_bytes()[..32]);
        let f = production_findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            &unsub_prefix_32,
            GOOD_URL,
            &good_origins(),
        );
        assert_eq!(
            f,
            vec!["MFA_ENCRYPTION_KEY shares key material with UNSUBSCRIBE_TOKEN_SECRET"]
        );
    }

    #[test]
    fn findings_never_echo_the_values() {
        let f = production_findings(
            Some("c2VjcmV0LXZhbHVl"),
            "hunter2-secret",
            "bWZhLWxlYWstdmFsdWU=",
            "http://leak.example.com",
            &["http://leak.example.com".to_string()],
        );
        assert_eq!(f.len(), 5);
        let all = f.join(" ");
        for needle in [
            "c2VjcmV0LXZhbHVl",
            "hunter2",
            "bWZhLWxlYWstdmFsdWU",
            "leak.example.com",
        ] {
            assert!(!all.contains(needle), "{all}");
        }
    }

    #[test]
    #[serial_test::serial]
    fn weak_settings_are_refused_in_production_and_accepted_elsewhere() {
        let mut cfg = Environment::Test.load().expect("load test config");
        let settings = AppSettings::from_config(&cfg).expect("test settings");
        let err = enforce_production(&Environment::Production, &cfg, &settings)
            .expect_err("weak settings must be refused in production")
            .to_string();
        assert!(err.contains("refusing to boot in production"), "{err}");
        assert!(err.contains("FRONTEND_URL"), "{err}");
        assert!(!err.contains("localhost:3000"), "{err}");
        assert!(enforce_production(&Environment::Test, &cfg, &settings).is_ok());
        assert!(enforce_production(&Environment::Development, &cfg, &settings).is_ok());

        cfg.auth
            .as_mut()
            .and_then(|a| a.jwt.as_mut())
            .expect("test jwt config")
            .secret = GOOD_JWT.to_string();
        cfg.storage = StorageConfig::Aws(loco_rs::config::AwsStorageConfig {
            bucket: "event-platform-files".to_string(),
            region: "us-east-1".to_string(),
            endpoint: Some("https://storage.example.com".to_string()),
            access_key_id: Some("key-id".to_string()),
            secret_access_key: Some("secret-key".to_string()),
            session_token: None,
        });
        let mut strong = settings;
        strong.frontend_url = GOOD_URL.to_string();
        strong.notifications.unsubscribe_token_secret = Secret::new(GOOD_UNSUB);
        strong.auth.mfa_encryption_key = Secret::new(GOOD_MFA_KEY);
        strong.submission_files.storage_public_origin = "https://storage.example.com".to_string();
        cfg.server.middlewares.cors = None;
        assert!(enforce_production(&Environment::Production, &cfg, &strong).is_ok());

        cfg.server.middlewares.cors = Some(loco_rs::controller::middleware::cors::Cors {
            enable: true,
            allow_origins: vec!["https://events.example.com".to_string()],
            ..Default::default()
        });
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("enabled cors must be refused in production")
            .to_string();
        assert!(err.contains("cors must be disabled"), "{err}");
        cfg.server.middlewares.cors = None;

        cfg.server.middlewares.static_assets = Some(
            loco_rs::controller::middleware::static_assets::StaticAssets {
                enable: true,
                ..Default::default()
            },
        );
        cfg.server.middlewares.fallback = None;
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("fallback must be disabled when static is enabled")
            .to_string();
        assert!(err.contains("fallback must be disabled"), "{err}");
        cfg.server.middlewares.static_assets = None;

        strong.metrics.scrape_token = Secret::new("too-short-metrics-token");
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("short metrics scrape token must be refused")
            .to_string();
        assert!(err.contains("METRICS_SCRAPE_TOKEN"), "{err}");
        assert!(!err.contains("too-short-metrics-token"), "{err}");
    }
}
