//! Host-only HTTP cookie parsing and `Set-Cookie` builders.

use axum::{
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;

use crate::{
    errors::AppError,
    services::identity::LoginResult,
    settings::{AuthSessionSettings, CookieSameSite},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieReadError {
    Duplicate,
}

/// Extract a cookie by exact name from all `Cookie` request headers.
///
/// # Errors
/// Returns `CookieReadError::Duplicate` if the same cookie name appears multiple times in the
/// request (fails closed against cookie-tossing ambiguity).
pub fn read_cookie(
    headers: &HeaderMap,
    target_name: &str,
) -> Result<Option<String>, CookieReadError> {
    let mut found: Option<String> = None;
    for header_val in headers.get_all(header::COOKIE) {
        let Ok(raw) = header_val.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((raw_name, raw_value)) = trimmed.split_once('=') else {
                continue;
            };
            let name = raw_name.trim();
            if name != target_name {
                continue;
            }
            if found.is_some() {
                return Err(CookieReadError::Duplicate);
            }
            let val = raw_value.trim();
            let unquoted = val
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(val);
            found = Some(unquoted.to_string());
        }
    }
    Ok(found)
}

fn cookie_header_value(formatted: &str) -> Result<HeaderValue, AppError> {
    HeaderValue::from_str(formatted)
        .map_err(|e| AppError::Internal(format!("invalid Set-Cookie header: {e}")))
}

/// Build an HttpOnly host-only cookie header value (`Domain` is intentionally omitted).
///
/// # Errors
/// Returns `AppError::Internal` if header construction fails.
pub fn build_set_cookie(
    name: &str,
    value: &str,
    path: &str,
    secure: bool,
    same_site: CookieSameSite,
    max_age_seconds: u64,
) -> Result<HeaderValue, AppError> {
    let secure_attr = if secure { "; Secure" } else { "" };
    let formatted = format!(
        "{name}={value}; Path={path}; HttpOnly; SameSite={}; Max-Age={max_age_seconds}{secure_attr}",
        same_site.as_header_str()
    );
    cookie_header_value(&formatted)
}

/// Build a compatible `Set-Cookie` deletion header (`Max-Age=0; Expires=Thu, 01 Jan 1970 ...`).
///
/// # Errors
/// Returns `AppError::Internal` if header construction fails.
pub fn build_clear_cookie(
    name: &str,
    path: &str,
    secure: bool,
    same_site: CookieSameSite,
) -> Result<HeaderValue, AppError> {
    let secure_attr = if secure { "; Secure" } else { "" };
    let formatted = format!(
        "{name}=; Path={path}; HttpOnly; SameSite={}; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT{secure_attr}",
        same_site.as_header_str()
    );
    cookie_header_value(&formatted)
}

/// Build an HTTP 200 JSON response with `Cache-Control: no-store` and the HttpOnly session
/// `Set-Cookie` attached.
///
/// # Errors
/// Returns `AppError::Internal` if cookie header construction fails.
pub fn session_json_response<T: Serialize>(
    settings: &AuthSessionSettings,
    result: &LoginResult,
    body: &T,
) -> Result<Response, AppError> {
    let cookie = build_set_cookie(
        &settings.cookie_name,
        result.raw_session_token.expose(),
        &settings.cookie_path,
        settings.cookie_secure,
        settings.cookie_same_site,
        settings.ttl_seconds,
    )?;
    let mut response = (StatusCode::OK, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.append(header::SET_COOKIE, cookie);
    Ok(response)
}

/// Attach a `Set-Cookie` clearing the session cookie alongside `Cache-Control: no-store`.
///
/// # Errors
/// Returns `AppError::Internal` if cookie header construction fails.
pub fn attach_clear_session_cookie(
    response: &mut Response,
    settings: &AuthSessionSettings,
) -> Result<(), AppError> {
    let clear = build_clear_cookie(
        &settings.cookie_name,
        &settings.cookie_path,
        settings.cookie_secure,
        settings.cookie_same_site,
    )?;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.append(header::SET_COOKIE, clear);
    Ok(())
}

/// Clear a cookie on the response only if the client sent it on `req_headers`.
///
/// # Errors
/// Returns `AppError::Internal` if header construction fails.
pub fn attach_clear_cookie_if_present(
    response: &mut Response,
    req_headers: &HeaderMap,
    cookie_name: &str,
    settings: &AuthSessionSettings,
) -> Result<(), AppError> {
    if !matches!(read_cookie(req_headers, cookie_name), Ok(None)) {
        let clear = build_clear_cookie(
            cookie_name,
            &settings.cookie_path,
            settings.cookie_secure,
            settings.cookie_same_site,
        )?;
        response.headers_mut().append(header::SET_COOKIE, clear);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookies_and_rejects_duplicates() {
        let mut h = HeaderMap::new();
        h.append(
            header::COOKIE,
            HeaderValue::from_static("other=1; eh_session=abc_123; theme=dark"),
        );
        assert_eq!(
            read_cookie(&h, "eh_session"),
            Ok(Some("abc_123".to_string()))
        );
        assert_eq!(read_cookie(&h, "missing"), Ok(None));

        h.append(
            header::COOKIE,
            HeaderValue::from_static("eh_session=tossed"),
        );
        assert_eq!(
            read_cookie(&h, "eh_session"),
            Err(CookieReadError::Duplicate)
        );
    }

    #[test]
    fn builds_host_only_cookie_headers() {
        let set = build_set_cookie(
            "__Host-eh_session",
            "secret-val",
            "/",
            true,
            CookieSameSite::Lax,
            86400,
        )
        .unwrap();
        let s = set.to_str().unwrap();
        assert!(s.contains("__Host-eh_session=secret-val"));
        assert!(s.contains("Path=/"));
        assert!(s.contains("HttpOnly"));
        assert!(s.contains("SameSite=Lax"));
        assert!(s.contains("Secure"));
        assert!(s.contains("Max-Age=86400"));
        assert!(!s.contains("Domain="));

        let clr = build_clear_cookie("__Host-eh_session", "/", true, CookieSameSite::Lax).unwrap();
        let cs = clr.to_str().unwrap();
        assert!(cs.contains("__Host-eh_session=;"));
        assert!(cs.contains("Max-Age=0"));
        assert!(cs.contains("Expires=Thu, 01 Jan 1970 00:00:00 GMT"));
        assert!(cs.contains("Secure"));
        assert!(!cs.contains("Domain="));
    }
}
