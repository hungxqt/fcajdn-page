use base64::{engine::general_purpose::STANDARD, Engine};
use loco_rs::{
    config::{Config, StorageConfig},
    environment::Environment,
    Error, Result,
};
use reqwest::Url;

use super::{
    auth_session::{CookieSameSite, MIN_PRODUCTION_CSRF_SECRET_LEN},
    decode_chatops_key_raw,
    http_rate_limit::MIN_PRODUCTION_RATE_LIMIT_KEY_SECRET_LEN,
    metrics::MIN_PRODUCTION_METRICS_SCRAPE_TOKEN_LEN,
    notifications::MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN,
    storage_assets::{parse_endpoint_host_port, parse_origin},
    wipe_bytes, AppSettings, AuthSessionSettings, ChatopsKeyParseError,
    DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER, DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER,
    GOOGLE_DISCOVERY_URL, GOOGLE_ISSUER_URL, MFA_KEY_BYTES, MIN_PRODUCTION_WEBHOOK_SECRET_LEN,
    TEST_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER, TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
    TEST_OAUTH_CLIENT_SECRET_PLACEHOLDER, TEST_OAUTH_STATE_KEY_PLACEHOLDER,
};

/// What is wrong with production secrets, cookie security, and URLs (empty means all fine).
/// Error messages never include secret or URL values.
#[must_use]
pub fn production_findings(
    auth_session: &AuthSessionSettings,
    unsubscribe_secret: &str,
    mfa_encryption_key: &str,
    frontend_url: &str,
    cors_origins: &[String],
) -> Vec<&'static str> {
    let mut findings = Vec::new();
    if auth_session.csrf_secret.expose().len() < MIN_PRODUCTION_CSRF_SECRET_LEN {
        findings.push("CSRF_SECRET is shorter than 32 bytes");
    }
    if !auth_session.cookie_secure {
        findings.push("auth_session.cookie_secure must be true in production");
    }
    if auth_session.cookie_path != "/" {
        findings.push("auth_session.cookie_path must be '/' in production");
    }
    if !auth_session.cookie_name.starts_with("__Host-")
        || !auth_session.csrf_cookie_name.starts_with("__Host-")
    {
        findings.push("auth_session cookies must use the '__Host-' prefix in production");
    }
    if !auth_session
        .effective_group_cookie_name()
        .starts_with("__Host-")
    {
        findings.push("auth_session group cookie must use the __Host- prefix in production");
    }
    if auth_session.cookie_same_site == CookieSameSite::None {
        findings.push("auth_session.cookie_same_site must not be 'none' in production");
    }
    if !auth_session.webauthn_allowed_origins.is_empty()
        && auth_session
            .webauthn_allowed_origins
            .iter()
            .any(|o| !o.trim().starts_with("https://"))
    {
        findings.push("auth_session.webauthn_allowed_origins must use https:// in production");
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
                let csrf_trimmed = auth_session.csrf_secret.expose().trim();
                let csrf_decoded = STANDARD.decode(csrf_trimmed).ok();
                let shares_csrf = csrf_trimmed == mfa_trimmed
                    || csrf_trimmed.as_bytes() == mfa_bytes.as_slice()
                    || (csrf_trimmed.len() >= MFA_KEY_BYTES
                        && csrf_trimmed.as_bytes()[..MFA_KEY_BYTES] == mfa_bytes[..])
                    || csrf_decoded.as_ref().is_some_and(|cb| {
                        cb.as_slice() == mfa_bytes.as_slice()
                            || (cb.len() >= MFA_KEY_BYTES && cb[..MFA_KEY_BYTES] == mfa_bytes[..])
                    });
                if shares_csrf {
                    findings.push("MFA_ENCRYPTION_KEY shares key material with CSRF_SECRET");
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

    let configured_entries = auth_session.configured_origin_entries();
    if cors_origins.iter().any(|o| o.trim() == "*")
        || configured_entries.iter().any(|o| o.trim() == "*")
    {
        findings.push("a CORS allow-origin is the wildcard *");
    } else if cors_origins.iter().any(|o| !o.starts_with("https://"))
        || configured_entries
            .iter()
            .any(|o| !o.starts_with("https://"))
    {
        findings.push("a CORS allow-origin (CORS_ALLOW_ORIGINS) does not start with https://");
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

/// Refuse to boot in production on weak secrets, insecure cookie attributes, or non-HTTPS URLs.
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
        &settings.auth_session,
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
    if !settings.http_rate_limit.enabled {
        findings.push("http_rate_limit.enabled must be true in production");
    }
    let rl_key_secret = settings.http_rate_limit.key_secret.expose().trim();
    if !rl_key_secret.is_empty() && rl_key_secret.len() < MIN_PRODUCTION_RATE_LIMIT_KEY_SECRET_LEN {
        findings.push("RATE_LIMIT_KEY_SECRET is shorter than 32 bytes");
    }
    findings.extend(production_google_oauth_findings(settings));
    findings.extend(production_chatops_findings(settings));
    if settings.feedback.min_responses_for_speaker_comments < 3 {
        findings
            .push("feedback.min_responses_for_speaker_comments must be at least 3 in production");
    }
    if findings.is_empty() {
        return Ok(());
    }
    Err(Error::string(&format!(
        "refusing to boot in production with weak settings: {}",
        findings.join("; ")
    )))
}

/// Validate ChatOps encryption configuration when `settings.chatops.enabled` is true.
/// Error messages never reveal secret bytes.
#[must_use]
pub fn production_chatops_findings(settings: &AppSettings) -> Vec<&'static str> {
    if !settings.chatops.enabled {
        return Vec::new();
    }
    let mut findings = Vec::new();
    let trimmed = settings.chatops.encryption_key.expose().trim();
    match decode_chatops_key_raw(trimmed) {
        Err(ChatopsKeyParseError::Empty) => {
            findings.push("CHATOPS_ENCRYPTION_KEY is not configured");
        }
        Err(ChatopsKeyParseError::InvalidFormat) => {
            findings.push("CHATOPS_ENCRYPTION_KEY must be a 64-hex or 32-byte base64 key");
        }
        Err(ChatopsKeyParseError::WrongLength) => {
            findings.push("CHATOPS_ENCRYPTION_KEY does not decode to 32 bytes");
        }
        Ok(mut key) => {
            if [
                DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER,
                TEST_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER,
                DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER,
                TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
                TEST_OAUTH_STATE_KEY_PLACEHOLDER,
            ]
            .into_iter()
            .filter_map(|p| decode_chatops_key_raw(p).ok())
            .any(|mut placeholder| {
                let matched = placeholder == key;
                wipe_bytes(&mut placeholder);
                matched
            }) {
                findings.push("CHATOPS_ENCRYPTION_KEY uses a known dev or test placeholder key");
            }
            if key.iter().all(|&b| b == key[0]) {
                findings.push("CHATOPS_ENCRYPTION_KEY uses a trivial repeated-byte key");
            }
            if let Ok(mut mfa_key) = settings.auth.mfa_encryption_key_bytes() {
                if mfa_key == key {
                    findings
                        .push("CHATOPS_ENCRYPTION_KEY shares key material with MFA_ENCRYPTION_KEY");
                }
                wipe_bytes(&mut mfa_key);
            }
            let csrf_raw = settings.auth_session.csrf_secret.expose().trim();
            let csrf_decoded = STANDARD.decode(csrf_raw).ok();
            if csrf_raw.as_bytes() == key.as_slice()
                || csrf_decoded.as_deref() == Some(key.as_slice())
            {
                findings.push("CHATOPS_ENCRYPTION_KEY shares key material with CSRF_SECRET");
            }
            if let Some(mut v) = csrf_decoded {
                wipe_bytes(&mut v);
            }
            let unsub_raw = settings
                .notifications
                .unsubscribe_token_secret
                .expose()
                .trim();
            let unsub_decoded = STANDARD.decode(unsub_raw).ok();
            if unsub_raw.as_bytes() == key.as_slice()
                || unsub_decoded.as_deref() == Some(key.as_slice())
            {
                findings.push(
                    "CHATOPS_ENCRYPTION_KEY shares key material with UNSUBSCRIBE_TOKEN_SECRET",
                );
            }
            if let Some(mut v) = unsub_decoded {
                wipe_bytes(&mut v);
            }
            wipe_bytes(&mut key);
        }
    }
    findings
}

/// Validate Google OAuth / OIDC settings for production safety (never echoes secrets).
#[must_use]
pub fn production_google_oauth_findings(settings: &AppSettings) -> Vec<&'static str> {
    let mut findings = Vec::new();
    let oauth = &settings.google_oauth;
    if oauth.allow_insecure_http_endpoints {
        findings.push("google_oauth.allow_insecure_http_endpoints must be false in production");
    }
    if oauth.jwks_url.is_some() || oauth.auth_endpoint.is_some() || oauth.token_endpoint.is_some() {
        findings.push("google_oauth test endpoint overrides must not be set in production");
    }
    if oauth.issuer_url.trim() != GOOGLE_ISSUER_URL {
        findings
            .push("google_oauth.issuer_url must equal https://accounts.google.com in production");
    }
    if oauth.discovery_url.trim() != GOOGLE_DISCOVERY_URL {
        findings.push("google_oauth.discovery_url must equal Google production discovery URL");
    }
    if !oauth.enabled {
        return findings;
    }
    if oauth.client_id.expose().trim().is_empty()
        || oauth.client_id.expose().trim().starts_with("test-")
    {
        findings.push("GOOGLE_OAUTH_CLIENT_ID is missing or uses a test placeholder");
    }
    let secret = oauth.client_secret.expose().trim();
    if secret.len() < 16 || secret == TEST_OAUTH_CLIENT_SECRET_PLACEHOLDER {
        findings.push("GOOGLE_OAUTH_CLIENT_SECRET is missing, short, or uses a test placeholder");
    }
    let key = oauth.state_encryption_key.expose().trim();
    if key.is_empty() || key == TEST_OAUTH_STATE_KEY_PLACEHOLDER {
        findings.push("GOOGLE_OAUTH_STATE_ENCRYPTION_KEY is missing or uses a test placeholder");
    } else if let Ok(mut bytes) = BASE64_STANDARD_DECODE_OR_ERR(key) {
        if bytes.len() != 32 {
            findings.push("GOOGLE_OAUTH_STATE_ENCRYPTION_KEY does not decode to 32 bytes");
        }
        let mfa_raw = settings.auth.mfa_encryption_key.expose().trim();
        let csrf_raw = settings.auth_session.csrf_secret.expose().trim();
        let unsub_raw = settings
            .notifications
            .unsubscribe_token_secret
            .expose()
            .trim();
        let test_placeholder_bytes =
            BASE64_STANDARD_DECODE_OR_ERR(TEST_OAUTH_STATE_KEY_PLACEHOLDER).ok();
        let mfa_bytes = BASE64_STANDARD_DECODE_OR_ERR(mfa_raw).ok();
        let csrf_bytes = BASE64_STANDARD_DECODE_OR_ERR(csrf_raw).ok();
        let unsub_bytes = BASE64_STANDARD_DECODE_OR_ERR(unsub_raw).ok();

        if test_placeholder_bytes.as_deref() == Some(bytes.as_slice()) {
            findings.push("GOOGLE_OAUTH_STATE_ENCRYPTION_KEY uses a test placeholder");
        }
        if key == mfa_raw
            || key == csrf_raw
            || key == unsub_raw
            || mfa_bytes.as_deref() == Some(bytes.as_slice())
            || csrf_raw.as_bytes() == bytes.as_slice()
            || csrf_bytes.as_deref() == Some(bytes.as_slice())
            || unsub_raw.as_bytes() == bytes.as_slice()
            || unsub_bytes.as_deref() == Some(bytes.as_slice())
        {
            findings.push(
                "GOOGLE_OAUTH_STATE_ENCRYPTION_KEY must be distinct from other application secrets",
            );
        }
        if let Some(mut v) = mfa_bytes {
            wipe_bytes(&mut v);
        }
        if let Some(mut v) = csrf_bytes {
            wipe_bytes(&mut v);
        }
        if let Some(mut v) = unsub_bytes {
            wipe_bytes(&mut v);
        }
        wipe_bytes(&mut bytes);
    } else {
        findings.push("GOOGLE_OAUTH_STATE_ENCRYPTION_KEY is not valid base64");
    }
    let redirect = oauth.redirect_uri.trim();
    if !redirect.starts_with("https://") {
        findings.push("GOOGLE_OAUTH_REDIRECT_URI must use https:// in production");
    } else {
        match (
            Url::parse(redirect),
            parse_origin(settings.frontend_url.trim()),
            Url::parse(settings.frontend_url.trim()),
        ) {
            (Ok(r_url), Some((fs, fh, fp)), Ok(f_url))
                if r_url.scheme() == "https"
                    && fs == "https"
                    && r_url.username().is_empty()
                    && r_url.password().is_none()
                    && r_url.path() == "/api/v1/auth/oauth/google/callback"
                    && r_url.query().is_none()
                    && r_url.fragment().is_none()
                    && r_url.host_str().is_some_and(|rh| {
                        rh.eq_ignore_ascii_case(fh)
                            && r_url.port_or_known_default() == Some(fp)
                            && r_url.origin() == f_url.origin()
                    }) => {}
            _ => {
                findings.push("GOOGLE_OAUTH_REDIRECT_URI must match FRONTEND_URL origin");
            }
        }
    }
    if !oauth
        .effective_bind_cookie_name(settings.auth_session.cookie_secure)
        .starts_with("__Host-")
        || !oauth
            .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure)
            .starts_with("__Host-")
        || !oauth
            .effective_step_up_cookie_name(settings.auth_session.cookie_secure)
            .starts_with("__Host-")
    {
        findings.push("google_oauth cookies must use '__Host-' prefix in production");
    }
    findings
}

#[allow(non_snake_case)]
fn BASE64_STANDARD_DECODE_OR_ERR(raw: &str) -> std::result::Result<Vec<u8>, base64::DecodeError> {
    STANDARD.decode(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Secret;

    const GOOD_CSRF: &str = "test-only-fake-csrf-secret-0123456789abcdef";
    const GOOD_UNSUB: &str = "test-only-fake-unsubscribe-secret-0123456789";
    const GOOD_MFA_KEY: &str = "cHJvZC10ZXN0LW9ubHktbWZhLWFlczI1NmdjbS1rZXk=";
    const GOOD_URL: &str = "https://events.example.com";

    fn good_auth_session() -> AuthSessionSettings {
        AuthSessionSettings {
            cookie_name: "__Host-eh_session".to_string(),
            csrf_cookie_name: "__Host-eh_csrf_pre".to_string(),
            cookie_secure: true,
            cookie_same_site: CookieSameSite::Lax,
            cookie_path: "/".to_string(),
            ttl_seconds: 86_400,
            cleanup_retention_days: 7,
            csrf_secret: Secret::new(GOOD_CSRF),
            allowed_origins: vec!["https://events.example.com".to_string()],
            allow_cross_origin_cors: false,
            cors_allow_origins_env: String::new(),
            ..Default::default()
        }
    }

    fn good_origins() -> Vec<String> {
        vec!["https://events.example.com".to_string()]
    }

    fn findings(
        auth_session: &AuthSessionSettings,
        unsub: &str,
        url: &str,
        origins: &[String],
    ) -> Vec<&'static str> {
        production_findings(auth_session, unsub, GOOD_MFA_KEY, url, origins)
    }

    #[test]
    fn production_findings_accept_strong_settings() {
        assert!(findings(&good_auth_session(), GOOD_UNSUB, GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_short_csrf_secret_and_insecure_cookies() {
        let mut bad = good_auth_session();
        bad.csrf_secret = Secret::new("too-short-csrf-secret");
        assert_eq!(
            findings(&bad, GOOD_UNSUB, GOOD_URL, &good_origins()),
            vec!["CSRF_SECRET is shorter than 32 bytes"]
        );

        let mut insecure = good_auth_session();
        insecure.cookie_secure = false;
        assert!(findings(&insecure, GOOD_UNSUB, GOOD_URL, &good_origins())
            .contains(&"auth_session.cookie_secure must be true in production"));

        let mut no_prefix = good_auth_session();
        no_prefix.cookie_name = "eh_session".to_string();
        assert!(findings(&no_prefix, GOOD_UNSUB, GOOD_URL, &good_origins())
            .contains(&"auth_session cookies must use the '__Host-' prefix in production"));

        let mut samesite_none = good_auth_session();
        samesite_none.cookie_same_site = CookieSameSite::None;
        assert!(
            findings(&samesite_none, GOOD_UNSUB, GOOD_URL, &good_origins())
                .contains(&"auth_session.cookie_same_site must not be 'none' in production")
        );
    }

    /// MA-T1-08 (part 1): a production group cookie without `__Host-` is refused.
    #[test]
    fn ma_t1_08_production_refuses_a_group_cookie_without_host_prefix() {
        let s = good_auth_session();
        assert_eq!(s.effective_group_cookie_name(), "__Host-eh_session_group");
        assert!(findings(&s, GOOD_UNSUB, GOOD_URL, &good_origins()).is_empty());

        let mut plain = good_auth_session();
        plain.group_cookie_name = "eh_session_group".to_string();
        assert_eq!(
            findings(&plain, GOOD_UNSUB, GOOD_URL, &good_origins()),
            vec!["auth_session group cookie must use the __Host- prefix in production"]
        );
    }

    #[test]
    fn production_refuses_a_short_unsubscribe_secret() {
        let s = good_auth_session();
        let f = findings(&s, &"x".repeat(31), GOOD_URL, &good_origins());
        assert_eq!(f, vec!["UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes"]);
        assert!(findings(&s, &"x".repeat(32), GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_a_non_https_frontend_url() {
        let f = findings(
            &good_auth_session(),
            GOOD_UNSUB,
            "http://events.example.com",
            &good_origins(),
        );
        assert_eq!(f, vec!["FRONTEND_URL does not start with https://"]);
    }

    #[test]
    fn production_refuses_wildcard_and_non_https_cors_origins() {
        let s = good_auth_session();
        let f = findings(&s, GOOD_UNSUB, GOOD_URL, &["*".to_string()]);
        assert_eq!(f, vec!["a CORS allow-origin is the wildcard *"]);
        let f = findings(
            &s,
            GOOD_UNSUB,
            GOOD_URL,
            &["http://events.example.com".to_string()],
        );
        assert_eq!(
            f,
            vec!["a CORS allow-origin (CORS_ALLOW_ORIGINS) does not start with https://"]
        );

        let mut s_http = good_auth_session();
        s_http.allowed_origins = vec!["http://app.example.com".to_string()];
        let f = findings(&s_http, GOOD_UNSUB, GOOD_URL, &[]);
        assert_eq!(
            f,
            vec!["a CORS allow-origin (CORS_ALLOW_ORIGINS) does not start with https://"]
        );
    }

    #[test]
    fn production_refuses_weak_or_shared_mfa_encryption_key() {
        let s = good_auth_session();
        let f = production_findings(&s, GOOD_UNSUB, "", GOOD_URL, &good_origins());
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY is not configured"]);

        let f = production_findings(&s, GOOD_UNSUB, "not base64 !!", GOOD_URL, &good_origins());
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY is not valid base64"]);

        let f = production_findings(&s, GOOD_UNSUB, "c2hvcnQ=", GOOD_URL, &good_origins());
        assert_eq!(f, vec!["MFA_ENCRYPTION_KEY does not decode to 32 bytes"]);

        for placeholder in [
            DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER,
            TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
        ] {
            let f = production_findings(&s, GOOD_UNSUB, placeholder, GOOD_URL, &good_origins());
            assert_eq!(
                f,
                vec!["MFA_ENCRYPTION_KEY uses a known dev or test placeholder key"]
            );
        }

        let csrf_prefix_32 = STANDARD.encode(&GOOD_CSRF.as_bytes()[..32]);
        let f = production_findings(&s, GOOD_UNSUB, &csrf_prefix_32, GOOD_URL, &good_origins());
        assert_eq!(
            f,
            vec!["MFA_ENCRYPTION_KEY shares key material with CSRF_SECRET"]
        );

        let unsub_prefix_32 = STANDARD.encode(&GOOD_UNSUB.as_bytes()[..32]);
        let f = production_findings(&s, GOOD_UNSUB, &unsub_prefix_32, GOOD_URL, &good_origins());
        assert_eq!(
            f,
            vec!["MFA_ENCRYPTION_KEY shares key material with UNSUBSCRIBE_TOKEN_SECRET"]
        );
    }

    #[test]
    fn findings_never_echo_the_values() {
        let mut s = good_auth_session();
        s.csrf_secret = Secret::new("tiny-csrf-hunter");
        let f = production_findings(
            &s,
            "hunter2-secret",
            "bWZhLWxlYWstdmFsdWU=",
            "http://leak.example.com",
            &["http://leak.example.com".to_string()],
        );
        assert_eq!(f.len(), 5);
        let all = f.join(" ");
        for needle in [
            "tiny-csrf-hunter",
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
        strong.auth_session = good_auth_session();
        strong.submission_files.storage_public_origin = "https://storage.example.com".to_string();
        strong.google_oauth.allow_insecure_http_endpoints = false;
        strong.chatops.enabled = false;
        strong.feedback.min_responses_for_speaker_comments = 3;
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
        strong.metrics.scrape_token = Secret::default();

        strong.http_rate_limit.key_secret = Secret::new("short-rl-key");
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("short RATE_LIMIT_KEY_SECRET must be refused")
            .to_string();
        assert!(err.contains("RATE_LIMIT_KEY_SECRET"), "{err}");
        assert!(!err.contains("short-rl-key"), "{err}");
        strong.http_rate_limit.key_secret = Secret::default();

        strong.http_rate_limit.enabled = false;
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("disabled http_rate_limit must be refused in production")
            .to_string();
        assert!(err.contains("http_rate_limit.enabled"), "{err}");
        strong.http_rate_limit.enabled = true;

        strong.feedback.min_responses_for_speaker_comments = 2;
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("k-anonymity threshold < 3 must be refused in production")
            .to_string();
        assert!(
            err.contains("feedback.min_responses_for_speaker_comments"),
            "{err}"
        );
    }

    #[test]
    #[serial_test::serial]
    fn production_google_oauth_validates_callback_origin_and_secrets() {
        let cfg = Environment::Test.load().expect("load test config");
        let mut settings = AppSettings::from_config(&cfg).expect("test settings");
        settings.frontend_url = GOOD_URL.to_string();
        settings.auth.mfa_encryption_key = Secret::new(GOOD_MFA_KEY);
        settings.auth_session = good_auth_session();
        settings.notifications.unsubscribe_token_secret = Secret::new(GOOD_UNSUB);
        settings.google_oauth.allow_insecure_http_endpoints = false;
        settings.google_oauth.enabled = true;
        settings.google_oauth.client_id =
            Secret::new("115864552847-example.apps.googleusercontent.com");
        settings.google_oauth.client_secret = Secret::new("prod-oauth-client-secret-0123456789");
        settings.google_oauth.redirect_uri =
            "https://events.example.com/api/v1/auth/oauth/google/callback".to_string();
        // base64("oauth-prod-state-encryption-key2"), 32 bytes distinct from MFA/CSRF/UNSUB
        settings.google_oauth.state_encryption_key =
            Secret::new("b2F1dGgtcHJvZC1zdGF0ZS1lbmNyeXB0aW9uLWtleTI=");

        assert!(
            production_google_oauth_findings(&settings).is_empty(),
            "valid https callback matching FRONTEND_URL origin must pass: {:?}",
            production_google_oauth_findings(&settings)
        );

        let mut case_and_port = settings.clone();
        case_and_port.google_oauth.redirect_uri =
            "https://EVENTS.EXAMPLE.COM:443/api/v1/auth/oauth/google/callback".to_string();
        assert!(production_google_oauth_findings(&case_and_port).is_empty());

        for bad_redirect in [
            "https://other.example.com/api/v1/auth/oauth/google/callback",
            "https://events.example.com/wrong/path",
            "https://user@events.example.com/api/v1/auth/oauth/google/callback",
            "https://events.example.com/api/v1/auth/oauth/google/callback?extra=1",
        ] {
            let mut bad = settings.clone();
            bad.google_oauth.redirect_uri = bad_redirect.to_string();
            assert_eq!(
                production_google_oauth_findings(&bad),
                vec!["GOOGLE_OAUTH_REDIRECT_URI must match FRONTEND_URL origin"],
                "expected origin/callback failure for `{bad_redirect}`"
            );
        }

        let mut http_redirect = settings.clone();
        http_redirect.google_oauth.redirect_uri =
            "http://events.example.com/api/v1/auth/oauth/google/callback".to_string();
        assert_eq!(
            production_google_oauth_findings(&http_redirect),
            vec!["GOOGLE_OAUTH_REDIRECT_URI must use https:// in production"]
        );

        let mut shared_key = settings;
        shared_key.google_oauth.state_encryption_key = Secret::new(GOOD_MFA_KEY);
        assert!(production_google_oauth_findings(&shared_key).contains(
            &"GOOGLE_OAUTH_STATE_ENCRYPTION_KEY must be distinct from other application secrets"
        ));
    }

    #[test]
    #[serial_test::serial]
    fn production_chatops_requires_strong_distinct_key_when_enabled() {
        let cfg = Environment::Test.load().expect("load test config");
        let mut settings = AppSettings::from_config(&cfg).expect("test settings");
        settings.frontend_url = GOOD_URL.to_string();
        settings.auth.mfa_encryption_key = Secret::new(GOOD_MFA_KEY);
        settings.auth_session = good_auth_session();
        settings.notifications.unsubscribe_token_secret = Secret::new(GOOD_UNSUB);

        settings.chatops.enabled = false;
        settings.chatops.encryption_key = Secret::default();
        assert!(production_chatops_findings(&settings).is_empty());

        settings.chatops.enabled = true;
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY is not configured"]
        );

        settings.chatops.encryption_key = Secret::new("not-valid-key!!!");
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY must be a 64-hex or 32-byte base64 key"]
        );

        settings.chatops.encryption_key = Secret::new("c2hvcnQ=");
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY does not decode to 32 bytes"]
        );

        settings.chatops.encryption_key = Secret::new(DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER);
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY uses a known dev or test placeholder key"]
        );

        settings.chatops.encryption_key = Secret::new(TEST_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER);
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY uses a known dev or test placeholder key"]
        );

        settings.chatops.encryption_key = Secret::new("aa".repeat(32));
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY uses a trivial repeated-byte key"]
        );

        settings.chatops.encryption_key = Secret::new(GOOD_MFA_KEY);
        assert_eq!(
            production_chatops_findings(&settings),
            vec!["CHATOPS_ENCRYPTION_KEY shares key material with MFA_ENCRYPTION_KEY"]
        );

        // Distinct 32-byte key in 64-hex format must pass cleanly.
        settings.chatops.encryption_key =
            Secret::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08");
        assert!(production_chatops_findings(&settings).is_empty());
    }
}
