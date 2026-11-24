//! Cookie-based session, CSRF, and origin/CORS settings (`settings.auth_session`).

use std::collections::HashSet;

use loco_rs::config::Config;
use serde::Deserialize;

use super::{
    storage_assets::{parse_authority, parse_origin, split_http_scheme},
    AppSettings, Secret,
};

pub const MIN_CSRF_SECRET_LEN: usize = 16;
pub const MIN_PRODUCTION_CSRF_SECRET_LEN: usize = 32;
pub const MAX_SESSION_TTL_SECONDS: u64 = 30 * 86_400;
pub const MAX_SESSION_LIFETIME_SECONDS: u64 = 90 * 86_400;
pub const DEFAULT_MAX_SESSION_LIFETIME_SECONDS: u64 = 7 * 86_400;
pub const DEFAULT_SLIDING_RENEWAL_THRESHOLD_SECONDS: u64 = 21_600;
pub const DEFAULT_WEBAUTHN_RP_NAME: &str = "FCAJ Da Nang";
pub const DEFAULT_WEBAUTHN_CHALLENGE_TTL_SECONDS: i64 = 300;
pub const DEFAULT_SESSION_COOKIE_NAME: &str = "eh_session";
pub const DEFAULT_CSRF_COOKIE_NAME: &str = "eh_csrf_pre";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CookieSameSite {
    Lax,
    Strict,
    None,
}

impl CookieSameSite {
    #[must_use]
    pub const fn as_header_str(self) -> &'static str {
        match self {
            Self::Lax => "Lax",
            Self::Strict => "Strict",
            Self::None => "None",
        }
    }
}

const fn default_max_lifetime_seconds() -> u64 {
    DEFAULT_MAX_SESSION_LIFETIME_SECONDS
}

const fn default_sliding_renewal_threshold_seconds() -> u64 {
    DEFAULT_SLIDING_RENEWAL_THRESHOLD_SECONDS
}

fn default_webauthn_rp_name() -> String {
    DEFAULT_WEBAUTHN_RP_NAME.to_string()
}

const fn default_webauthn_challenge_ttl_seconds() -> i64 {
    DEFAULT_WEBAUTHN_CHALLENGE_TTL_SECONDS
}

/// `settings.auth_session` (HttpOnly cookie session + CSRF + credentialed CORS allowlist).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AuthSessionSettings {
    pub cookie_name: String,
    pub csrf_cookie_name: String,
    pub cookie_secure: bool,
    pub cookie_same_site: CookieSameSite,
    pub cookie_path: String,
    pub ttl_seconds: u64,
    #[serde(default = "default_max_lifetime_seconds")]
    pub max_lifetime_seconds: u64,
    #[serde(default = "default_sliding_renewal_threshold_seconds")]
    pub sliding_renewal_threshold_seconds: u64,
    pub cleanup_retention_days: i64,
    pub csrf_secret: Secret,
    pub allowed_origins: Vec<String>,
    pub allow_cross_origin_cors: bool,
    /// Optional comma-separated origins populated from `CORS_ALLOW_ORIGINS` env var.
    #[serde(default, deserialize_with = "deserialize_null_string")]
    pub cors_allow_origins_env: String,
    /// Explicit WebAuthn Relying Party ID (empty defaults to host of `frontend_url`).
    #[serde(default, deserialize_with = "deserialize_null_string")]
    pub webauthn_rp_id: String,
    #[serde(default = "default_webauthn_rp_name")]
    pub webauthn_rp_name: String,
    #[serde(default)]
    pub webauthn_allowed_origins: Vec<String>,
    #[serde(default = "default_webauthn_challenge_ttl_seconds")]
    pub webauthn_challenge_ttl_seconds: i64,
}

fn deserialize_null_string<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

impl Default for AuthSessionSettings {
    fn default() -> Self {
        Self {
            cookie_name: DEFAULT_SESSION_COOKIE_NAME.to_string(),
            csrf_cookie_name: DEFAULT_CSRF_COOKIE_NAME.to_string(),
            cookie_secure: false,
            cookie_same_site: CookieSameSite::Lax,
            cookie_path: "/".to_string(),
            ttl_seconds: 86_400,
            max_lifetime_seconds: DEFAULT_MAX_SESSION_LIFETIME_SECONDS,
            sliding_renewal_threshold_seconds: DEFAULT_SLIDING_RENEWAL_THRESHOLD_SECONDS,
            cleanup_retention_days: 7,
            csrf_secret: Secret::default(),
            allowed_origins: Vec::new(),
            allow_cross_origin_cors: false,
            cors_allow_origins_env: String::new(),
            webauthn_rp_id: String::new(),
            webauthn_rp_name: default_webauthn_rp_name(),
            webauthn_allowed_origins: Vec::new(),
            webauthn_challenge_ttl_seconds: DEFAULT_WEBAUTHN_CHALLENGE_TTL_SECONDS,
        }
    }
}

/// RFC 6265 cookie-name token validation.
fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn format_canonical_origin(scheme: &str, host: &str, port: u16) -> String {
    let host_lower = host.to_ascii_lowercase();
    let host_part = if host_lower.contains(':') && !host_lower.starts_with('[') {
        format!("[{host_lower}]")
    } else {
        host_lower
    };
    let is_default_port = (scheme == "http" && port == 80) || (scheme == "https" && port == 443);
    if is_default_port {
        format!("{scheme}://{host_part}")
    } else {
        format!("{scheme}://{host_part}:{port}")
    }
}

/// Normalize a strict `Origin` header or configured origin (`scheme://host[:port]`).
#[must_use]
pub fn normalize_origin(raw: &str) -> Option<String> {
    let (scheme, host, port) = parse_origin(raw)?;
    Some(format_canonical_origin(scheme, host, port))
}

/// Extract and canonicalize the origin from a full HTTP(S) URL (`frontend_url`, `server.host`, or `Referer`).
#[must_use]
pub fn canonical_origin_from_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let (scheme, rest, default_port) = split_http_scheme(trimmed)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let (host, port) = parse_authority(authority, default_port)?;
    Some(format_canonical_origin(scheme, host, port))
}

fn parse_env_origins(csv: &str) -> impl Iterator<Item = &str> {
    csv.split(',').map(str::trim).filter(|s| !s.is_empty())
}

impl AuthSessionSettings {
    /// Returns all explicitly declared origins from `allowed_origins` and `cors_allow_origins_env`.
    #[must_use]
    pub fn configured_origin_entries(&self) -> Vec<String> {
        let mut out = self.allowed_origins.clone();
        for item in parse_env_origins(&self.cors_allow_origins_env) {
            out.push(item.to_string());
        }
        out
    }

    /// Returns canonicalized explicitly configured origins (for CORS + CSRF allowlist).
    #[must_use]
    pub fn canonical_configured_origins(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for entry in self.configured_origin_entries() {
            if let Some(norm) = normalize_origin(&entry) {
                if seen.insert(norm.clone()) {
                    out.push(norm);
                }
            }
        }
        out
    }

    /// Returns all trusted same-origin and explicitly configured origins accepted for CSRF validation.
    #[must_use]
    pub fn effective_trusted_origins(
        &self,
        settings: &AppSettings,
        config: &Config,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut origins = Vec::new();
        let mut push = |origin: String| {
            if seen.insert(origin.clone()) {
                origins.push(origin);
            }
        };

        if let Some(frontend_origin) = canonical_origin_from_url(&settings.frontend_url) {
            push(frontend_origin);
        }
        let host_raw = config.server.host.as_str();
        if let Some(host_origin) = canonical_origin_from_url(host_raw) {
            push(host_origin.clone());
            // In local dev/test, `server.host` may omit `:5150` while `server.port` is `5150`.
            if let (Some((scheme, host, _default_port)), Ok(port_u16)) = (
                parse_origin(&host_origin),
                u16::try_from(config.server.port),
            ) {
                if scheme == "http" && port_u16 > 0 && !host_raw.contains(&format!(":{port_u16}")) {
                    push(format_canonical_origin(scheme, host, port_u16));
                }
            }
        }
        for origin in self.canonical_configured_origins() {
            push(origin);
        }
        origins
    }

    /// Effective WebAuthn RP ID (`webauthn_rp_id` when configured, otherwise the host of `frontend_url`).
    #[must_use]
    pub fn effective_webauthn_rp_id(&self, settings: &AppSettings) -> String {
        let trimmed = self.webauthn_rp_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_ascii_lowercase();
        }
        canonical_origin_from_url(&settings.frontend_url)
            .and_then(|o| parse_origin(&o).map(|(_, host, _)| host.to_ascii_lowercase()))
            .unwrap_or_else(|| "localhost".to_string())
    }

    /// Effective allowed origins for WebAuthn ceremonies (`webauthn_allowed_origins`, or
    /// `effective_trusted_origins` when empty).
    #[must_use]
    pub fn effective_webauthn_origins(
        &self,
        settings: &AppSettings,
        config: &Config,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for raw in &self.webauthn_allowed_origins {
            if let Some(norm) = normalize_origin(raw) {
                if seen.insert(norm.clone()) {
                    out.push(norm);
                }
            }
        }
        if out.is_empty() {
            return self.effective_trusted_origins(settings, config);
        }
        out
    }

    /// Validate `settings.auth_session` bounds and cookie invariants.
    ///
    /// # Errors
    /// A message naming `settings.auth_session.<key>` for any invalid field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !is_valid_cookie_name(&self.cookie_name) {
            return Err(
                "settings.auth_session.cookie_name must be a non-empty valid HTTP cookie name"
                    .to_string(),
            );
        }
        if !is_valid_cookie_name(&self.csrf_cookie_name) {
            return Err(
                "settings.auth_session.csrf_cookie_name must be a non-empty valid HTTP cookie name"
                    .to_string(),
            );
        }
        if self.cookie_name == self.csrf_cookie_name {
            return Err(
                "settings.auth_session.csrf_cookie_name must differ from cookie_name".to_string(),
            );
        }
        if !self.cookie_path.starts_with('/') || self.cookie_path.contains(';') {
            return Err(
                "settings.auth_session.cookie_path must start with '/' and contain no ';'"
                    .to_string(),
            );
        }
        if self.cookie_same_site == CookieSameSite::None && !self.cookie_secure {
            return Err(
                "settings.auth_session.cookie_same_site = 'none' requires cookie_secure = true"
                    .to_string(),
            );
        }
        if (self.cookie_name.starts_with("__Host-") || self.csrf_cookie_name.starts_with("__Host-"))
            && (!self.cookie_secure || self.cookie_path != "/")
        {
            return Err(
                "settings.auth_session `__Host-` cookies require cookie_secure = true and cookie_path = '/'"
                    .to_string(),
            );
        }
        if self.ttl_seconds == 0 || self.ttl_seconds > MAX_SESSION_TTL_SECONDS {
            return Err(format!(
                "settings.auth_session.ttl_seconds must be between 1 and {MAX_SESSION_TTL_SECONDS}"
            ));
        }
        if self.max_lifetime_seconds < self.ttl_seconds
            || self.max_lifetime_seconds > MAX_SESSION_LIFETIME_SECONDS
        {
            return Err(format!(
                "settings.auth_session.max_lifetime_seconds must be between ttl_seconds and {MAX_SESSION_LIFETIME_SECONDS}"
            ));
        }
        if self.sliding_renewal_threshold_seconds < 60
            || self.sliding_renewal_threshold_seconds > self.ttl_seconds
        {
            return Err(
                "settings.auth_session.sliding_renewal_threshold_seconds must be between 60 and ttl_seconds"
                    .to_string(),
            );
        }
        if !(0..=3650).contains(&self.cleanup_retention_days) {
            return Err(
                "settings.auth_session.cleanup_retention_days must be between 0 and 3650"
                    .to_string(),
            );
        }
        if self.csrf_secret.expose().len() < MIN_CSRF_SECRET_LEN {
            return Err(format!(
                "settings.auth_session.csrf_secret must be set (at least {MIN_CSRF_SECRET_LEN} characters)"
            ));
        }
        for entry in self.configured_origin_entries() {
            if entry.trim() == "*" || normalize_origin(&entry).is_none() {
                return Err(
                    "settings.auth_session.allowed_origins entries must be explicit http(s)://host[:port] origins without '*'"
                        .to_string(),
                );
            }
        }
        if self.allow_cross_origin_cors && self.canonical_configured_origins().is_empty() {
            return Err(
                "settings.auth_session.allow_cross_origin_cors requires at least one explicit entry in allowed_origins"
                    .to_string(),
            );
        }
        let rp_id = self.webauthn_rp_id.trim();
        if !rp_id.is_empty()
            && (rp_id.len() > 253
                || !rp_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
        {
            return Err(
                "settings.auth_session.webauthn_rp_id must be a valid DNS hostname".to_string(),
            );
        }
        let rp_name = self.webauthn_rp_name.trim();
        if rp_name.is_empty() || rp_name.chars().count() > 80 {
            return Err(
                "settings.auth_session.webauthn_rp_name must be between 1 and 80 characters"
                    .to_string(),
            );
        }
        if !(60..=900).contains(&self.webauthn_challenge_ttl_seconds) {
            return Err(
                "settings.auth_session.webauthn_challenge_ttl_seconds must be between 60 and 900"
                    .to_string(),
            );
        }
        for entry in &self.webauthn_allowed_origins {
            if entry.trim() == "*" || normalize_origin(entry).is_none() {
                return Err(
                    "settings.auth_session.webauthn_allowed_origins entries must be explicit http(s)://host[:port] origins"
                        .to_string(),
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_origins_and_referers_safely() {
        assert_eq!(
            normalize_origin("HTTPS://App.Example.COM:443"),
            Some("https://app.example.com".to_string())
        );
        assert_eq!(
            normalize_origin("http://localhost:5173"),
            Some("http://localhost:5173".to_string())
        );
        assert_eq!(normalize_origin("https://app.example.com/path"), None);
        assert_eq!(normalize_origin("null"), None);
        assert_eq!(normalize_origin("*"), None);

        assert_eq!(
            canonical_origin_from_url("https://app.example.com:443/reset-password?token=secret"),
            Some("https://app.example.com".to_string())
        );
        assert_eq!(
            canonical_origin_from_url("https://user@app.example.com/path"),
            None
        );
    }

    #[test]
    fn validates_host_prefix_and_samesite_constraints() {
        let mut s = AuthSessionSettings {
            csrf_secret: Secret::new("test-csrf-secret-012345"),
            ..Default::default()
        };
        assert!(s.validate().is_ok());

        s.cookie_name = "__Host-eh_session".to_string();
        assert!(s.validate().is_err());

        s.cookie_secure = true;
        assert!(s.validate().is_ok());

        s.cookie_path = "/api".to_string();
        assert!(s.validate().is_err());

        s.cookie_path = "/".to_string();
        s.allowed_origins = vec!["*".to_string()];
        assert!(s.validate().is_err());
    }
}
