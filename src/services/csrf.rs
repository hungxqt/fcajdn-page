//! Cryptographic CSRF token issuance and constant-time verification, plus Origin/Referer checks.
//!
//! Two mutually isolated scopes exist:
//! - Session-bound token (`a.<ts>.<salt>.<mac>`): MAC over `"a:{session_pid}:{ts}:{salt}"`.
//! - Pre-authentication token (`p.<ts>.<salt>.<mac>`): MAC over `"p:{pre_id}:{ts}:{salt}"`,
//!   paired with an HttpOnly host-only pre-auth cookie.

use axum::http::HeaderMap;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, TryRngCore};
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    errors::AppError,
    settings::{canonical_origin_from_url, normalize_origin},
};

type HmacSha256 = Hmac<Sha256>;

pub const CSRF_HEADER_NAME: &str = "x-csrf-token";
const MAX_CSRF_TOKEN_LEN: usize = 256;
const FUTURE_CLOCK_SKEW_SECONDS: i64 = 60;

fn hmac_with_secret(secret: &str) -> HmacSha256 {
    HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length")
}

fn random_salt() -> String {
    let mut bytes = [0u8; 16];
    OsRng
        .try_fill_bytes(&mut bytes)
        .expect("operating system random number generator is unavailable");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn sign_token(secret: &str, scope: &str, binding_id: &str, now_ts: i64) -> String {
    let salt = random_salt();
    let payload = format!("{scope}:{binding_id}:{now_ts}:{salt}");
    let mut mac = hmac_with_secret(secret);
    mac.update(payload.as_bytes());
    let tag = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    format!("{scope}.{now_ts}.{salt}.{tag}")
}

fn verify_token(
    secret: &str,
    expected_scope: &str,
    binding_id: &str,
    token: &str,
    ttl_seconds: u64,
    now_ts: i64,
) -> Result<(), AppError> {
    if token.len() > MAX_CSRF_TOKEN_LEN {
        return Err(AppError::CsrfInvalid);
    }
    let mut parts = token.split('.');
    let Some(scope) = parts.next() else {
        return Err(AppError::CsrfInvalid);
    };
    let Some(ts_str) = parts.next() else {
        return Err(AppError::CsrfInvalid);
    };
    let Some(salt) = parts.next() else {
        return Err(AppError::CsrfInvalid);
    };
    let Some(tag_b64) = parts.next() else {
        return Err(AppError::CsrfInvalid);
    };
    if parts.next().is_some()
        || scope != expected_scope
        || salt.len() < 16
        || !salt
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::CsrfInvalid);
    }

    let ts = ts_str.parse::<i64>().map_err(|_| AppError::CsrfInvalid)?;
    let ttl = i64::try_from(ttl_seconds).unwrap_or(i64::MAX);
    if ts > now_ts.saturating_add(FUTURE_CLOCK_SKEW_SECONDS) || now_ts.saturating_sub(ts) > ttl {
        return Err(AppError::CsrfInvalid);
    }

    let tag = URL_SAFE_NO_PAD
        .decode(tag_b64)
        .map_err(|_| AppError::CsrfInvalid)?;
    let payload = format!("{scope}:{binding_id}:{ts}:{salt}");
    let mut mac = hmac_with_secret(secret);
    mac.update(payload.as_bytes());
    mac.verify_slice(&tag).map_err(|_| AppError::CsrfInvalid)
}

/// Issue a session-bound CSRF token.
#[must_use]
pub fn issue_session_token(secret: &str, session_pid: Uuid) -> String {
    sign_token(
        secret,
        "a",
        &session_pid.to_string(),
        Utc::now().timestamp(),
    )
}

/// Issue a pre-auth CSRF token bound to an HttpOnly pre-auth cookie id.
#[must_use]
pub fn issue_pre_auth_token(secret: &str, pre_id: &str) -> String {
    sign_token(secret, "p", pre_id, Utc::now().timestamp())
}

/// Verify a session-bound CSRF token against `session_pid`.
///
/// # Errors
/// `AppError::CsrfInvalid` if malformed, wrong scope, expired, or MAC mismatch.
pub fn verify_session_token(
    secret: &str,
    session_pid: Uuid,
    token: &str,
    ttl_seconds: u64,
) -> Result<(), AppError> {
    verify_token(
        secret,
        "a",
        &session_pid.to_string(),
        token,
        ttl_seconds,
        Utc::now().timestamp(),
    )
}

/// Verify a pre-auth CSRF token against the `pre_id` cookie value.
///
/// # Errors
/// `AppError::CsrfInvalid` if `pre_id` is weak/missing or token verification fails.
pub fn verify_pre_auth_token(
    secret: &str,
    pre_id: &str,
    token: &str,
    ttl_seconds: u64,
) -> Result<(), AppError> {
    if !is_valid_pre_auth_id(pre_id) {
        return Err(AppError::CsrfInvalid);
    }
    verify_token(
        secret,
        "p",
        pre_id,
        token,
        ttl_seconds,
        Utc::now().timestamp(),
    )
}

/// Check that a pre-auth CSRF cookie value looks like a genuine generated nonce (`>= 32` url-safe chars).
#[must_use]
pub fn is_valid_pre_auth_id(pre_id: &str) -> bool {
    (32..=128).contains(&pre_id.len())
        && pre_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validate an optional `X-Login-Attempt-Id` header (`16..=64` ASCII `[A-Za-z0-9_-]`) and return
/// its SHA-256 hex digest for session attempt correlation. Returns `None` if absent or malformed.
#[must_use]
pub fn parse_login_attempt_hash(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get("x-login-attempt-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    if !(16..=64).contains(&raw.len())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(crate::services::tokens::hash(raw))
}

/// Validate `Origin` / `Referer` against the configured set of trusted canonical origins.
///
/// Policy:
/// - If `Origin` header is present, it MUST parse as an explicit non-null `http(s)://host[:port]`
///   origin and appear in `trusted_origins` (`Referer` is not used to override a present `Origin`).
/// - Otherwise if `Referer` header is present, its canonical origin MUST appear in `trusted_origins`.
/// - If neither `Origin` nor `Referer` is present, fail closed with `AppError::CsrfOriginRejected`.
///
/// # Errors
/// `AppError::CsrfOriginRejected` when missing, malformed, `"null"`, or untrusted.
pub fn validate_origin_or_referer(
    headers: &HeaderMap,
    trusted_origins: &[String],
) -> Result<(), AppError> {
    if let Some(origin_val) = headers.get(axum::http::header::ORIGIN) {
        let Ok(raw) = origin_val.to_str() else {
            return Err(AppError::CsrfOriginRejected);
        };
        let Some(norm) = normalize_origin(raw) else {
            return Err(AppError::CsrfOriginRejected);
        };
        return if trusted_origins.iter().any(|allowed| allowed == &norm) {
            Ok(())
        } else {
            Err(AppError::CsrfOriginRejected)
        };
    }

    if let Some(referer_val) = headers.get(axum::http::header::REFERER) {
        let Ok(raw) = referer_val.to_str() else {
            return Err(AppError::CsrfOriginRejected);
        };
        let Some(norm) = canonical_origin_from_url(raw) else {
            return Err(AppError::CsrfOriginRejected);
        };
        return if trusted_origins.iter().any(|allowed| allowed == &norm) {
            Ok(())
        } else {
            Err(AppError::CsrfOriginRejected)
        };
    }

    Err(AppError::CsrfOriginRejected)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    const SECRET: &str = "unit-test-csrf-secret-0123456789abcdef";

    #[test]
    fn session_and_pre_auth_tokens_are_scope_isolated() {
        let sid = Uuid::new_v4();
        let pre = "AbCdEf0123456789_AbCdEf0123456789_AbCdEf0123";
        let s_tok = issue_session_token(SECRET, sid);
        let p_tok = issue_pre_auth_token(SECRET, pre);

        assert!(verify_session_token(SECRET, sid, &s_tok, 3600).is_ok());
        assert!(verify_pre_auth_token(SECRET, pre, &p_tok, 3600).is_ok());

        // Cross-scope and wrong-session rejection
        assert!(verify_session_token(SECRET, sid, &p_tok, 3600).is_err());
        assert!(verify_pre_auth_token(SECRET, pre, &s_tok, 3600).is_err());
        assert!(verify_session_token(SECRET, Uuid::new_v4(), &s_tok, 3600).is_err());
    }

    #[test]
    fn origin_and_referer_policy_enforces_exact_origins() {
        let trusted = vec!["https://app.example.com".to_string()];

        let mut h = HeaderMap::new();
        h.insert(
            "origin",
            HeaderValue::from_static("https://app.example.com"),
        );
        assert!(validate_origin_or_referer(&h, &trusted).is_ok());

        h.insert(
            "origin",
            HeaderValue::from_static("https://app.example.com:443"),
        );
        assert!(validate_origin_or_referer(&h, &trusted).is_ok());

        for bad in [
            "https://evil.example",
            "https://app.example.com.evil.example",
            "http://app.example.com",
            "null",
        ] {
            h.insert("origin", HeaderValue::from_static(bad));
            assert!(validate_origin_or_referer(&h, &trusted).is_err(), "{bad}");
        }

        // Absent Origin + valid Referer -> ok; absent both -> rejected.
        h.clear();
        assert!(validate_origin_or_referer(&h, &trusted).is_err());
        h.insert(
            "referer",
            HeaderValue::from_static("https://app.example.com/events/123"),
        );
        assert!(validate_origin_or_referer(&h, &trusted).is_ok());
        h.insert(
            "referer",
            HeaderValue::from_static("https://attacker.example/app.example.com"),
        );
        assert!(validate_origin_or_referer(&h, &trusted).is_err());
    }
}
