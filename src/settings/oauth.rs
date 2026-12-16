//! Google OAuth 2.0 / OIDC and unified step-up authentication settings
//! (`settings.google_oauth`, `settings.step_up`).

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};
use reqwest::Url;
use serde::Deserialize;

use super::Secret;

pub const GOOGLE_ISSUER_URL: &str = "https://accounts.google.com";
pub const GOOGLE_DISCOVERY_URL: &str =
    "https://accounts.google.com/.well-known/openid-configuration";
pub const DEFAULT_OAUTH_BIND_COOKIE_NAME: &str = "eh_oauth_bind";
pub const DEFAULT_MFA_PENDING_COOKIE_NAME: &str = "eh_mfa_pending";
pub const DEFAULT_STEP_UP_COOKIE_NAME: &str = "eh_step_up";
pub const MIN_STATE_KEY_BYTES: usize = 32;
pub const TEST_OAUTH_STATE_KEY_PLACEHOLDER: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
pub const TEST_OAUTH_CLIENT_SECRET_PLACEHOLDER: &str = "test-only-google-oauth-client-secret-01234";

const fn default_oauth_bind_cookie_name() -> String {
    String::new()
}

fn default_issuer_url() -> String {
    GOOGLE_ISSUER_URL.to_string()
}

fn default_discovery_url() -> String {
    GOOGLE_DISCOVERY_URL.to_string()
}

fn default_allowed_scopes() -> Vec<String> {
    vec![
        "openid".to_string(),
        "email".to_string(),
        "profile".to_string(),
    ]
}

const fn default_transaction_ttl_seconds() -> i64 {
    600
}

const fn default_jwks_cache_ttl_seconds() -> u64 {
    3600
}

const fn default_http_timeout_seconds() -> u64 {
    8
}

const fn default_clock_skew_seconds() -> u64 {
    60
}

const fn default_step_up_max_age_seconds() -> i64 {
    300
}

const fn default_true() -> bool {
    true
}

const fn default_proof_ttl_seconds() -> i64 {
    300
}

const fn default_challenge_ttl_seconds() -> i64 {
    300
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct GoogleOAuthSettings {
    pub enabled: bool,
    pub client_id: Secret,
    pub client_secret: Secret,
    pub redirect_uri: String,
    pub state_encryption_key: Secret,
    #[serde(default = "default_issuer_url")]
    pub issuer_url: String,
    #[serde(default = "default_discovery_url")]
    pub discovery_url: String,
    pub jwks_url: Option<String>,
    pub auth_endpoint: Option<String>,
    pub token_endpoint: Option<String>,
    #[serde(default = "default_allowed_scopes")]
    pub allowed_scopes: Vec<String>,
    #[serde(default = "default_transaction_ttl_seconds")]
    pub transaction_ttl_seconds: i64,
    #[serde(default = "default_jwks_cache_ttl_seconds")]
    pub jwks_cache_ttl_seconds: u64,
    #[serde(default = "default_http_timeout_seconds")]
    pub http_timeout_seconds: u64,
    #[serde(default = "default_clock_skew_seconds")]
    pub clock_skew_seconds: u64,
    #[serde(default = "default_step_up_max_age_seconds")]
    pub step_up_max_age_seconds: i64,
    #[serde(default = "default_oauth_bind_cookie_name")]
    pub bind_cookie_name: String,
    #[serde(default)]
    pub mfa_pending_cookie_name: String,
    #[serde(default)]
    pub step_up_cookie_name: String,
    /// Explicit opt-in only for local non-production automated tests running a localhost HTTP mock OIDC IdP.
    #[serde(default)]
    pub allow_insecure_http_endpoints: bool,
}

impl Default for GoogleOAuthSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            client_id: Secret::default(),
            client_secret: Secret::default(),
            redirect_uri: String::new(),
            state_encryption_key: Secret::default(),
            issuer_url: default_issuer_url(),
            discovery_url: default_discovery_url(),
            jwks_url: None,
            auth_endpoint: None,
            token_endpoint: None,
            allowed_scopes: default_allowed_scopes(),
            transaction_ttl_seconds: default_transaction_ttl_seconds(),
            jwks_cache_ttl_seconds: default_jwks_cache_ttl_seconds(),
            http_timeout_seconds: default_http_timeout_seconds(),
            clock_skew_seconds: default_clock_skew_seconds(),
            step_up_max_age_seconds: default_step_up_max_age_seconds(),
            bind_cookie_name: DEFAULT_OAUTH_BIND_COOKIE_NAME.to_string(),
            mfa_pending_cookie_name: DEFAULT_MFA_PENDING_COOKIE_NAME.to_string(),
            step_up_cookie_name: DEFAULT_STEP_UP_COOKIE_NAME.to_string(),
            allow_insecure_http_endpoints: false,
        }
    }
}

impl GoogleOAuthSettings {
    /// Cookie name used to bind OAuth browser callbacks cleanly (honoring `__Host-` prefix when secure).
    #[must_use]
    pub fn effective_bind_cookie_name(&self, cookie_secure: bool) -> &str {
        let name = self.bind_cookie_name.trim();
        if !name.is_empty() {
            name
        } else if cookie_secure {
            "__Host-eh_oauth_bind"
        } else {
            DEFAULT_OAUTH_BIND_COOKIE_NAME
        }
    }

    #[must_use]
    pub fn effective_mfa_pending_cookie_name(&self, cookie_secure: bool) -> &str {
        let name = self.mfa_pending_cookie_name.trim();
        if !name.is_empty() {
            name
        } else if cookie_secure {
            "__Host-eh_mfa_pending"
        } else {
            DEFAULT_MFA_PENDING_COOKIE_NAME
        }
    }

    #[must_use]
    pub fn effective_step_up_cookie_name(&self, cookie_secure: bool) -> &str {
        let name = self.step_up_cookie_name.trim();
        if !name.is_empty() {
            name
        } else if cookie_secure {
            "__Host-eh_step_up"
        } else {
            DEFAULT_STEP_UP_COOKIE_NAME
        }
    }

    /// Decode `settings.google_oauth.state_encryption_key` from standard base64 into 32 AES-256-GCM bytes.
    ///
    /// # Errors
    /// Returns a descriptive config error naming `settings.google_oauth.state_encryption_key`.
    pub fn state_encryption_key_bytes(&self) -> Result<[u8; MIN_STATE_KEY_BYTES], String> {
        let raw = self.state_encryption_key.expose().trim();
        let decoded = BASE64_STANDARD.decode(raw).map_err(|_| {
            "settings.google_oauth.state_encryption_key must be valid base64 encoding 32 bytes"
                .to_string()
        })?;
        decoded.try_into().map_err(|_| {
            "settings.google_oauth.state_encryption_key must decode to exactly 32 bytes".to_string()
        })
    }

    /// Validate structural configuration invariants regardless of environment.
    ///
    /// # Errors
    /// Returns an error naming `settings.google_oauth.<key>` on invalid config.
    pub fn validate(&self) -> Result<(), String> {
        if !(60..=900).contains(&self.transaction_ttl_seconds) {
            return Err(
                "settings.google_oauth.transaction_ttl_seconds must be between 60 and 900"
                    .to_string(),
            );
        }
        if !(60..=86_400).contains(&self.jwks_cache_ttl_seconds) {
            return Err(
                "settings.google_oauth.jwks_cache_ttl_seconds must be between 60 and 86400"
                    .to_string(),
            );
        }
        if !(1..=30).contains(&self.http_timeout_seconds) {
            return Err(
                "settings.google_oauth.http_timeout_seconds must be between 1 and 30".to_string(),
            );
        }
        if self.clock_skew_seconds > 300 {
            return Err(
                "settings.google_oauth.clock_skew_seconds must be between 0 and 300".to_string(),
            );
        }
        if !(30..=900).contains(&self.step_up_max_age_seconds) {
            return Err(
                "settings.google_oauth.step_up_max_age_seconds must be between 30 and 900"
                    .to_string(),
            );
        }
        for scope in &self.allowed_scopes {
            if !matches!(scope.as_str(), "openid" | "email" | "profile") {
                return Err(format!(
                    "settings.google_oauth.allowed_scopes contains disallowed scope `{scope}` (only openid, email, profile allowed)"
                ));
            }
        }
        if !self.allowed_scopes.iter().any(|s| s == "openid")
            || !self.allowed_scopes.iter().any(|s| s == "email")
        {
            return Err(
                "settings.google_oauth.allowed_scopes must include both `openid` and `email`"
                    .to_string(),
            );
        }
        for (name, val) in [
            ("bind_cookie_name", self.bind_cookie_name.as_str()),
            (
                "mfa_pending_cookie_name",
                self.mfa_pending_cookie_name.as_str(),
            ),
            ("step_up_cookie_name", self.step_up_cookie_name.as_str()),
        ] {
            if !val.is_empty() && !is_valid_cookie_token(val) {
                return Err(format!(
                    "settings.google_oauth.{name} is not a valid HTTP cookie token"
                ));
            }
        }
        if !self.enabled {
            return Ok(());
        }
        if self.client_id.expose().trim().is_empty() {
            return Err(
                "settings.google_oauth.client_id must be non-empty when enabled".to_string(),
            );
        }
        if self.client_secret.expose().trim().is_empty() {
            return Err(
                "settings.google_oauth.client_secret must be non-empty when enabled".to_string(),
            );
        }
        let redirect = Url::parse(self.redirect_uri.trim()).map_err(|_| {
            "settings.google_oauth.redirect_uri must be a valid URL when enabled".to_string()
        })?;
        if !matches!(redirect.scheme(), "http" | "https")
            || redirect.host_str().is_none()
            || !redirect.username().is_empty()
            || redirect.password().is_some()
        {
            return Err(
                "settings.google_oauth.redirect_uri must use http or https with a host and no userinfo"
                    .to_string(),
            );
        }
        if redirect.path() != "/api/v1/auth/oauth/google/callback"
            || redirect.query().is_some()
            || redirect.fragment().is_some()
        {
            return Err(
                "settings.google_oauth.redirect_uri path must be exact `/api/v1/auth/oauth/google/callback` without query or fragment"
                    .to_string(),
            );
        }
        self.state_encryption_key_bytes()?;
        validate_endpoint_url(
            "issuer_url",
            &self.issuer_url,
            self.allow_insecure_http_endpoints,
        )?;
        validate_endpoint_url(
            "discovery_url",
            &self.discovery_url,
            self.allow_insecure_http_endpoints,
        )?;
        if let Some(ref u) = self.jwks_url {
            validate_endpoint_url("jwks_url", u, self.allow_insecure_http_endpoints)?;
        }
        if let Some(ref u) = self.auth_endpoint {
            validate_endpoint_url("auth_endpoint", u, self.allow_insecure_http_endpoints)?;
        }
        if let Some(ref u) = self.token_endpoint {
            validate_endpoint_url("token_endpoint", u, self.allow_insecure_http_endpoints)?;
        }
        Ok(())
    }
}

fn validate_endpoint_url(field: &str, raw: &str, allow_http: bool) -> Result<(), String> {
    let parsed = Url::parse(raw.trim())
        .map_err(|_| format!("settings.google_oauth.{field} must be a valid URL"))?;
    let scheme_ok = parsed.scheme() == "https" || (allow_http && parsed.scheme() == "http");
    if !scheme_ok || parsed.host_str().is_none() {
        return Err(format!(
            "settings.google_oauth.{field} must use https:// (or allowed test http://)"
        ));
    }
    Ok(())
}

fn is_valid_cookie_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct StepUpSettings {
    #[serde(default = "default_proof_ttl_seconds")]
    pub proof_ttl_seconds: i64,
    #[serde(default = "default_challenge_ttl_seconds")]
    pub challenge_ttl_seconds: i64,
    #[serde(default = "default_true")]
    pub require_step_up_for_sensitive_actions: bool,
}

impl Default for StepUpSettings {
    fn default() -> Self {
        Self {
            proof_ttl_seconds: default_proof_ttl_seconds(),
            challenge_ttl_seconds: default_challenge_ttl_seconds(),
            require_step_up_for_sensitive_actions: true,
        }
    }
}

impl StepUpSettings {
    /// Validate step-up bounds.
    ///
    /// # Errors
    /// Returns an error naming `settings.step_up.<key>`.
    pub fn validate(&self) -> Result<(), String> {
        if !(60..=900).contains(&self.proof_ttl_seconds) {
            return Err(
                "settings.step_up.proof_ttl_seconds must be between 60 and 900".to_string(),
            );
        }
        if !(60..=900).contains(&self.challenge_ttl_seconds) {
            return Err(
                "settings.step_up.challenge_ttl_seconds must be between 60 and 900".to_string(),
            );
        }
        Ok(())
    }
}

/// Decode a path segment for validation without giving URL parsing a chance to normalize it.
fn decode_redirect_segment(segment: &str) -> Option<String> {
    let mut bytes = segment.bytes();
    let mut decoded = Vec::with_capacity(segment.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut value = [0];
            hex::decode_to_slice([bytes.next()?, bytes.next()?], &mut value).ok()?;
            decoded.push(value[0]);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

/// Sanitize and strictly validate post-authentication SPA redirect targets.
/// Rejects protocol-relative URLs, unsafe path segments, fragments, and query tokens.
#[must_use]
pub fn validate_safe_redirect_path(raw: Option<&str>, default_path: &str) -> String {
    let fallback = || default_path.to_owned();
    let Some(candidate) = raw else {
        return fallback();
    };
    if candidate.len() > 256
        || candidate.bytes().any(|b| b.is_ascii_control())
        || !candidate.starts_with('/')
        || candidate.starts_with("//")
        || candidate.contains(['\\', '@', '#'])
        || candidate.contains("://")
    {
        return fallback();
    }

    let (path, query) = candidate.split_once('?').unwrap_or((candidate, ""));
    if path.ends_with(' ') {
        return fallback();
    }
    let mut segments = path[1..].split('/').peekable();
    let mut decoded_path = String::with_capacity(path.len());
    while let Some(segment) = segments.next() {
        let Some(decoded) = decode_redirect_segment(segment) else {
            return fallback();
        };
        if (decoded.is_empty() && segments.peek().is_some())
            || matches!(decoded.as_str(), "." | "..")
            || decoded.contains(['/', '%', '\\', '?', '#', '@'])
            || decoded.bytes().any(|b| b.is_ascii_control())
        {
            return fallback();
        }
        decoded_path.push('/');
        decoded_path.push_str(&decoded);
    }
    if matches!(
        decoded_path
            .trim_end_matches('/')
            .to_ascii_lowercase()
            .as_str(),
        "/me/email-change" | "/me/email-ownership"
    ) {
        return fallback();
    }

    // Keep this allowlist in sync with safeReturnPath in frontend/src/lib/redirect.ts.
    let exact = matches!(
        path,
        "/" | "/events"
            | "/calendar"
            | "/resources"
            | "/topics"
            | "/speaker-apply"
            | "/my/events"
            | "/my/registrations"
            | "/my/submissions"
            | "/my/engagement"
            | "/me"
            | "/notifications"
            | "/settings/notifications"
            | "/privacy"
            | "/terms"
            | "/admin"
            | "/series"
            | "/topic-bank"
    );
    let legacy_prefix = ["/events/", "/me/", "/admin/", "/my/"]
        .iter()
        .any(|prefix| path.starts_with(prefix));
    let detail = path[1..].split_once('/').is_some_and(|(root, id)| {
        matches!(root, "series" | "topic-bank" | "speakers" | "certificates")
            && !id.is_empty()
            && !id.contains('/')
    });
    if !(exact || legacy_prefix || detail) {
        return fallback();
    }

    // URL query_pairs decodes keys with the same form rules as URLSearchParams in the browser.
    if !query.is_empty() {
        let mut url = Url::parse("https://same-origin.invalid").expect("constant origin");
        url.set_query(Some(query));
        if url.query_pairs().any(|(key, _)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "token" | "code" | "state" | "oauth_error" | "mfa_challenge_token"
            )
        }) {
            return fallback();
        }
    }
    candidate.to_owned()
}

/// Determine whether a verified Google OIDC claim set is authoritative for local mailbox ownership.
///
/// Only verified Google consumer domains (`gmail.com`, `googlemail.com`) or verified Google Workspace
/// accounts whose `hd` claim matches the email's domain satisfy continuous mailbox ownership.
/// Third-party emails attached to Google accounts remain unowned until proven via email link.
#[must_use]
pub fn is_google_authoritative_email_ownership(
    normalized_email: &str,
    email_verified: bool,
    hosted_domain: Option<&str>,
) -> bool {
    if !email_verified {
        return false;
    }
    let Some((_, domain)) = normalized_email.split_once('@') else {
        return false;
    };
    if matches!(domain, "gmail.com" | "googlemail.com") {
        return true;
    }
    hosted_domain
        .map(|hd| hd.trim().to_ascii_lowercase())
        .filter(|hd| !hd.is_empty() && !matches!(hd.as_str(), "gmail.com" | "googlemail.com"))
        .is_some_and(|hd| hd == domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_path_allowlist_blocks_open_redirects_and_sensitive_params() {
        assert_eq!(validate_safe_redirect_path(None, "/events"), "/events");
        assert_eq!(
            validate_safe_redirect_path(Some("/settings/notifications"), "/events"),
            "/settings/notifications"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("/me/events/abc?tab=feedback"), "/events"),
            "/me/events/abc?tab=feedback"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("https://evil.example"), "/events"),
            "/events"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("//evil.example"), "/events"),
            "/events"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("/\\evil.example"), "/events"),
            "/events"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("/events?token=abc"), "/events"),
            "/events"
        );
        assert_eq!(
            validate_safe_redirect_path(Some("/login"), "/events"),
            "/events"
        );
    }

    #[test]
    fn ux5_redirect_routes_match_the_login_return_allowlist() {
        let fallback = "/settings/notifications";
        for valid in [
            "/series",
            "/series/abc?view=events",
            "/topic-bank",
            "/topic-bank/topic-1?view=all",
            "/speakers/speaker-1",
            "/certificates/cert-1",
            "/me/participations/p-1/certificate",
            "/events/event-1?apply=1",
        ] {
            assert_eq!(validate_safe_redirect_path(Some(valid), fallback), valid);
        }

        for invalid in [
            "https://outside.test/series",
            "//outside.test/series",
            "/\\outside.test",
            "/series/a\nb",
            "/series//abc",
            "/series/abc/extra",
            "/series-fake/abc",
            "/topic-bank-fake",
            "/speakers",
            "/certificates",
            "/adminish",
            "/series/..",
            "/series/%2e%2E",
            "/series/abc/../xyz",
            "/events/%2Fabc",
            "/series/abc%5Cdef",
            "/series/abc%252fdef",
            "/series/%00abc",
            "/series/%FF",
            "/me/%65mail-change",
            "/me/email-change ",
            "/topic-bank#fragment",
        ] {
            assert_eq!(
                validate_safe_redirect_path(Some(invalid), fallback),
                fallback,
                "{invalid:?}"
            );
        }

        for key in [
            "token",
            "code",
            "state",
            "oauth_error",
            "mfa_challenge_token",
            "%74oken",
            "%63ode",
            "%73tate",
            "oauth%5ferror",
            "%6Dfa_challenge_token",
        ] {
            let path = format!("/topic-bank/topic-1?view=all&{key}=secret");
            assert_eq!(
                validate_safe_redirect_path(Some(&path), fallback),
                fallback,
                "{key}"
            );
        }
    }

    #[test]
    fn google_authoritative_ownership_distinguishes_gmail_workspace_and_third_party() {
        assert!(is_google_authoritative_email_ownership(
            "alice@gmail.com",
            true,
            None
        ));
        assert!(is_google_authoritative_email_ownership(
            "alice@googlemail.com",
            true,
            None
        ));
        assert!(is_google_authoritative_email_ownership(
            "alice@acme.org",
            true,
            Some("ACME.ORG")
        ));
        assert!(!is_google_authoritative_email_ownership(
            "alice@yahoo.com",
            true,
            None
        ));
        assert!(!is_google_authoritative_email_ownership(
            "alice@acme.org",
            true,
            Some("other.org")
        ));
        assert!(!is_google_authoritative_email_ownership(
            "alice@gmail.com",
            false,
            None
        ));
    }
}
