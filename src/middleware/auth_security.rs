//! Credentialed CORS allowlist and CSRF protection middleware.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Router as AXRouter,
};
use loco_rs::{app::AppContext, controller::middleware::MiddlewareLayer, Result};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;

use crate::{
    authz::AccountStatus,
    errors::AppError,
    models::{
        _entities::{events, user_sessions, users},
        user_sessions as session_model,
    },
    services::{
        auth_metrics::{self, AccountContextMismatchMetric, CsrfFailureReason},
        cookies::{self, CookieReadError},
        csrf, tokens,
    },
    settings::{normalize_origin, AppSettings},
};

const PRE_AUTH_CSRF_PATHS: [&str; 16] = [
    "/api/v1/auth/register",
    "/api/v1/auth/verify-email",
    "/api/v1/auth/resend-verification",
    "/api/v1/auth/login",
    "/api/v1/auth/login/mfa",
    "/api/v1/auth/oauth/google/start",
    "/api/v1/auth/passkeys/login/options",
    "/api/v1/auth/passkeys/login/finish",
    "/api/v1/auth/forgot-password",
    "/api/v1/auth/reset-password",
    "/api/v1/notification-preferences/unsubscribe",
    "/api/v1/rsvp-reconfirmation/inspect",
    "/api/v1/rsvp-reconfirmation/respond",
    // Multi-account Switch: usable in chooser state (no active session) with a `p.*` token.
    "/api/v1/auth/accounts/switch",
    "/api/v1/auth/accounts/remove",
    "/api/v1/auth/accounts/logout-all",
];

const LOGOUT_PATH: &str = "/api/v1/auth/logout";
const LOGOUT_ALL_ACCOUNTS_PATH: &str = "/api/v1/auth/accounts/logout-all";
const EVENT_STREAM_PATH: &str = "/api/v1/events/stream";
const ACCOUNT_CONTEXT_HEADER: &str = "x-account-context";
const ACCOUNT_CONTEXT_QUERY_KEY: &str = "account_context";
const ACCOUNT_RESOLVED_HEADER: HeaderName = HeaderName::from_static("x-account-resolved");

/// Verified cookie session attached by CSRF middleware so `CurrentUser` avoids duplicate queries.
#[derive(Clone)]
pub struct AuthenticatedSession {
    pub session: user_sessions::Model,
    pub user: users::Model,
}

/// Request extension inserted once [`KioskSessionLockLayer`] has verified kiosk lock constraints.
#[derive(Clone, Copy)]
pub(crate) struct KioskLockChecked;

// Extractors flag an invalid cookie so middleware can clear it on the final response.
#[derive(Clone, Default)]
pub(crate) struct InvalidSessionCookie(Arc<AtomicBool>);

impl InvalidSessionCookie {
    pub(crate) fn mark(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn app_error_response(err: AppError) -> Response {
    loco_rs::Error::from(err).into_response()
}

fn reject_csrf(reason: CsrfFailureReason) -> Response {
    auth_metrics::record_csrf_failure(reason);
    app_error_response(AppError::CsrfInvalid)
}

fn is_safe_method(method: &Method) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    )
}

fn append_vary_header(headers: &mut HeaderMap, tokens_to_add: &[&str]) {
    let mut existing: Vec<String> = headers
        .get_all(header::VARY)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    for token in tokens_to_add {
        if !existing.iter().any(|e| e.eq_ignore_ascii_case(token)) {
            existing.push((*token).to_string());
        }
    }

    if let Ok(joined) = HeaderValue::from_str(&existing.join(", ")) {
        headers.insert(header::VARY, joined);
    }
}

/// Credentialed CORS layer driven strictly by `settings.auth_session` explicit origins (never `*`).
pub struct AuthCorsLayer {
    enabled: bool,
    ctx: Arc<AppContext>,
}

impl AuthCorsLayer {
    #[must_use]
    pub fn new(ctx: &AppContext) -> Self {
        let enabled = AppSettings::get(ctx)
            .map(|s| s.auth_session.allow_cross_origin_cors)
            .unwrap_or(false);
        Self {
            enabled,
            ctx: Arc::new(ctx.clone()),
        }
    }
}

/// Wrap a stateless `Router` with `AuthCorsLayer` CORS handling when explicitly enabled.
pub fn wrap_cors(ctx: &AppContext, router: AXRouter) -> AXRouter {
    let layer = AuthCorsLayer::new(ctx);
    if !layer.is_enabled() {
        return router;
    }
    router.layer(axum::middleware::from_fn_with_state(layer.ctx, handle_cors))
}

async fn handle_cors(State(ctx): State<Arc<AppContext>>, req: Request, next: Next) -> Response {
    let Ok(settings) = AppSettings::get(&ctx) else {
        return app_error_response(AppError::Internal("settings unavailable".to_string()));
    };
    if !settings.auth_session.allow_cross_origin_cors {
        return next.run(req).await;
    }

    let allowed = settings.auth_session.canonical_configured_origins();
    let origin_header = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(normalize_origin);
    let matched_origin = origin_header.filter(|o| allowed.iter().any(|a| a == o));

    let is_preflight = req.method() == Method::OPTIONS
        && req.headers().contains_key(header::ORIGIN)
        && req
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);

    if is_preflight {
        let mut resp = if let Some(origin) = matched_origin {
            let mut r = StatusCode::NO_CONTENT.into_response();
            if let Ok(origin_val) = HeaderValue::from_str(&origin) {
                r.headers_mut()
                    .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_val);
            }
            r.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
            r.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            );
            r.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static(
                    "Content-Type, X-CSRF-Token, X-Step-Up-Token, X-Login-Attempt-Id, X-Auth-Attempt, If-Match, If-None-Match, Upload-Attempt-ID, Last-Event-ID, X-Account-Context",
                ),
            );
            r.headers_mut().insert(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                HeaderValue::from_static("ETag, Retry-After, X-Account-Resolved"),
            );
            r.headers_mut().insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
            r
        } else {
            StatusCode::FORBIDDEN.into_response()
        };
        append_vary_header(
            resp.headers_mut(),
            &[
                "Origin",
                "Access-Control-Request-Method",
                "Access-Control-Request-Headers",
            ],
        );
        return resp;
    }

    let mut resp = next.run(req).await;
    append_vary_header(resp.headers_mut(), &["Origin"]);
    if let Some(origin) = matched_origin {
        if let Ok(origin_val) = HeaderValue::from_str(&origin) {
            resp.headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_val);
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                HeaderValue::from_static("ETag, Retry-After, X-Account-Resolved"),
            );
        }
    }
    resp
}

impl MiddlewareLayer for AuthCorsLayer {
    fn name(&self) -> &'static str {
        "cors"
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({ "enable": self.enabled }))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        Ok(app.layer(axum::middleware::from_fn_with_state(
            Arc::clone(&self.ctx),
            handle_cors,
        )))
    }
}

/// CSRF protection layer validating `Origin`/`Referer` and HMAC-bound `X-CSRF-Token`.
pub struct CsrfProtectionLayer {
    ctx: Arc<AppContext>,
}

impl CsrfProtectionLayer {
    #[must_use]
    pub fn new(ctx: &AppContext) -> Self {
        Self {
            ctx: Arc::new(ctx.clone()),
        }
    }
}

async fn verify_csrf(State(ctx): State<Arc<AppContext>>, mut req: Request, next: Next) -> Response {
    let invalid = req.headers().contains_key(header::COOKIE).then(|| {
        let invalid = InvalidSessionCookie::default();
        req.extensions_mut().insert(invalid.clone());
        invalid
    });
    let mut response = verify_csrf_request(&ctx, req, next, invalid.as_ref()).await;
    if invalid.is_some_and(|cookie| cookie.0.load(Ordering::Relaxed)) {
        let settings = match AppSettings::get(&ctx) {
            Ok(settings) => settings,
            Err(err) => return err.into_response(),
        };
        // A successful login may already have replaced the invalid session.
        let session_was_set = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok()?.split_once('='))
            .any(|(name, _)| name == settings.auth_session.cookie_name);
        if session_was_set {
            return response;
        }
        if let Err(err) =
            cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)
        {
            return app_error_response(err);
        }
    }
    response
}

async fn verify_csrf_request(
    ctx: &AppContext,
    mut req: Request,
    next: Next,
    invalid: Option<&InvalidSessionCookie>,
) -> Response {
    let mark_invalid = || {
        if let Some(cookie) = invalid {
            cookie.mark();
        }
    };
    if is_safe_method(req.method()) {
        return next.run(req).await;
    }

    let path = req.uri().path().to_string();
    // Server-to-server email webhooks verify via X-Webhook-Signature HMAC, never browser cookies.
    // RFC 8058 one-click unsubscribe is invoked directly by mail clients via a signed `?token=`
    // query parameter without browser session cookies, Origin, Referer, or CSRF tokens.
    if matches!(
        path.as_str(),
        "/api/v1/webhooks/email/delivery-events"
            | "/api/v1/notification-preferences/unsubscribe-one-click"
    ) {
        return next.run(req).await;
    }

    let Ok(settings) = AppSettings::get(ctx) else {
        return app_error_response(AppError::Internal("settings unavailable".to_string()));
    };

    let trusted_origins = settings
        .auth_session
        .effective_trusted_origins(&settings, &ctx.config);
    if let Err(err) = csrf::validate_origin_or_referer(req.headers(), &trusted_origins) {
        auth_metrics::record_csrf_failure(CsrfFailureReason::Origin);
        return app_error_response(err);
    }
    let csrf_header = req
        .headers()
        .get(csrf::CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .map(ToString::to_string);

    let session_cookie =
        match cookies::read_cookie(req.headers(), &settings.auth_session.cookie_name) {
            Ok(c) => c,
            Err(CookieReadError::Duplicate) => {
                mark_invalid();
                return app_error_response(AppError::Unauthorized);
            }
        };
    if session_cookie.as_deref() == Some("") {
        mark_invalid();
    }
    let pre_csrf_cookie =
        match cookies::read_cookie(req.headers(), &settings.auth_session.csrf_cookie_name) {
            Ok(c) => c,
            Err(CookieReadError::Duplicate) => return reject_csrf(CsrfFailureReason::Malformed),
        };

    let secret = settings.auth_session.csrf_secret.expose();
    let ttl = settings.auth_session.ttl_seconds;

    if path == LOGOUT_PATH {
        let Some(tok) = csrf_header.as_deref() else {
            return reject_csrf(CsrfFailureReason::MissingHeader);
        };
        if tok.starts_with("a.") {
            let Some(raw) = session_cookie.as_deref().filter(|v| !v.is_empty()) else {
                return reject_csrf(CsrfFailureReason::SessionBinding);
            };
            let hash = tokens::hash(raw);
            let row = match session_model::find_by_token_hash(&ctx.db, &hash).await {
                Ok(r) => r,
                Err(err) => return app_error_response(err),
            };
            let Some(row) = row else {
                mark_invalid();
                return reject_csrf(CsrfFailureReason::SessionBinding);
            };
            if csrf::verify_session_token(secret, row.pid, tok, ttl).is_err() {
                return reject_csrf(CsrfFailureReason::InvalidMac);
            }
        } else {
            let Some(pre_id) = pre_csrf_cookie.as_deref() else {
                return reject_csrf(CsrfFailureReason::MissingCookie);
            };
            if csrf::verify_pre_auth_token(secret, pre_id, tok, ttl).is_err() {
                return reject_csrf(CsrfFailureReason::InvalidMac);
            }
        }
        return next.run(req).await;
    }

    if PRE_AUTH_CSRF_PATHS.contains(&path.as_str()) {
        let Some(tok) = csrf_header.as_deref() else {
            return reject_csrf(CsrfFailureReason::MissingHeader);
        };
        if tok.starts_with("a.") {
            let Some(raw) = session_cookie.as_deref().filter(|v| !v.is_empty()) else {
                return reject_csrf(CsrfFailureReason::SessionBinding);
            };
            let hash = tokens::hash(raw);
            let active =
                match session_model::find_active_with_user_by_token_hash(&ctx.db, &hash).await {
                    Ok(r) => r,
                    Err(err) => return app_error_response(err),
                };
            let Some((session, user)) = active else {
                mark_invalid();
                return reject_csrf(CsrfFailureReason::SessionBinding);
            };
            if csrf::verify_session_token(secret, session.pid, tok, ttl).is_err() {
                return reject_csrf(CsrfFailureReason::InvalidMac);
            }
            req.extensions_mut()
                .insert(AuthenticatedSession { session, user });
        } else {
            let Some(pre_id) = pre_csrf_cookie.as_deref() else {
                return reject_csrf(CsrfFailureReason::MissingCookie);
            };
            if csrf::verify_pre_auth_token(secret, pre_id, tok, ttl).is_err() {
                return reject_csrf(CsrfFailureReason::InvalidMac);
            }
        }
        return next.run(req).await;
    }

    // Protected state-changing routes:
    match session_cookie.as_deref() {
        None => {
            // No auth cookie present -> fall through to `CurrentUser` / `RequireAdmin` (`401 unauthorized`).
            next.run(req).await
        }
        Some("") => app_error_response(AppError::Unauthorized),
        Some(raw) => {
            let Some(tok) = csrf_header.as_deref() else {
                return reject_csrf(CsrfFailureReason::MissingHeader);
            };
            let hash = tokens::hash(raw);
            let active =
                match session_model::find_active_with_user_by_token_hash(&ctx.db, &hash).await {
                    Ok(r) => r,
                    Err(err) => return app_error_response(err),
                };
            let Some((session, user)) = active else {
                mark_invalid();
                return app_error_response(AppError::Unauthorized);
            };
            if csrf::verify_session_token(secret, session.pid, tok, ttl).is_err() {
                return reject_csrf(CsrfFailureReason::InvalidMac);
            }
            req.extensions_mut()
                .insert(AuthenticatedSession { session, user });
            next.run(req).await
        }
    }
}

impl MiddlewareLayer for CsrfProtectionLayer {
    fn name(&self) -> &'static str {
        "csrf_protection"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({ "enable": true }))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        Ok(app.layer(axum::middleware::from_fn_with_state(
            Arc::clone(&self.ctx),
            verify_csrf,
        )))
    }
}

/// Server-side Kiosk session lock enforcement layer (`P3-F02-T02`).
///
/// When `session.kiosk_locked_event_id` is set on an active user's session, only the explicit
/// auth-lifecycle endpoints and kiosk/check-in routes strictly scoped to `locked_event_id` are
/// permitted across `/api/v1/*`. Every other `/api/v1/*` request fails uniformly with
/// `403 kiosk_session_locked`.
///
/// The same layer runs the account-context guard first (ADR-multi-account 3.6): a request whose
/// `X-Account-Context` (or the SSE `account_context` query parameter) differs from the identity
/// of its cookie session answers `409 account_context_mismatch`, and a request without one gets
/// `X-Account-Resolved: <user pid | anonymous>` on its response. Not behind the feature flag.
pub struct KioskSessionLockLayer {
    ctx: Arc<AppContext>,
}

impl KioskSessionLockLayer {
    #[must_use]
    pub fn new(ctx: &AppContext) -> Self {
        Self {
            ctx: Arc::new(ctx.clone()),
        }
    }
}

fn parse_distinct_single_uuid_param(raw_query: &str, target_key: &str) -> Option<Uuid> {
    let mut found_pid: Option<Uuid> = None;
    for pair in raw_query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == target_key {
            let parsed = Uuid::parse_str(value).ok()?;
            if parsed.is_nil() {
                return None;
            }
            if let Some(prev) = found_pid {
                if prev != parsed {
                    return None;
                }
            } else {
                found_pid = Some(parsed);
            }
        }
    }
    found_pid
}

fn has_key(raw_query: &str, target_key: &str) -> bool {
    raw_query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .any(|(k, _)| k == target_key)
}

fn has_valid_participation_id_query(query: Option<&str>) -> bool {
    let Some(raw_query) = query else {
        return false;
    };
    let has_part = has_key(raw_query, "participation_id");
    let has_check_in = has_key(raw_query, "check_in_id");
    if !has_part && !has_check_in {
        return false;
    }
    if has_part && parse_distinct_single_uuid_param(raw_query, "participation_id").is_none() {
        return false;
    }
    if has_check_in && parse_distinct_single_uuid_param(raw_query, "check_in_id").is_none() {
        return false;
    }
    true
}

fn extract_kiosk_allowlisted_event_pid(
    method: &Method,
    path: &str,
    query: Option<&str>,
) -> Option<Uuid> {
    let rest = path.strip_prefix("/api/v1/admin/events/")?;
    let (event_pid_str, tail) = rest.split_once('/')?;
    let event_pid = Uuid::parse_str(event_pid_str).ok()?;
    if event_pid.is_nil() {
        return None;
    }

    let allowed = matches!(
        (method, tail),
        (&Method::GET, "kiosk/config")
            | (&Method::POST, "kiosk/lock")
            | (&Method::POST, "kiosk/unlock")
            | (&Method::GET, "kiosk/lookup")
            | (&Method::POST, "check-ins")
            | (&Method::GET, "check-in-pack")
            | (&Method::POST, "check-ins/sync")
            | (&Method::GET, "check-ins/progress")
    ) || (*method == Method::GET
        && tail == "badges"
        && has_valid_participation_id_query(query))
        || (*method == Method::POST
            && tail
                .strip_prefix("check-in/participations/")
                .and_then(|pid| Uuid::parse_str(pid).ok())
                .is_some_and(|pid| !pid.is_nil()));

    allowed.then_some(event_pid)
}

/// Check whether a request targets an allowlisted endpoint for `locked_event_id`.
///
/// # Errors
/// Returns `AppError` on database lookup failures.
pub(crate) async fn is_kiosk_locked_request_allowed<C: sea_orm::ConnectionTrait>(
    db: &C,
    method: &Method,
    path: &str,
    query: Option<&str>,
    locked_event_id: i64,
) -> std::result::Result<bool, AppError> {
    if matches!(
        (method, path),
        (&Method::GET, "/api/v1/auth/bootstrap")
            | (&Method::GET, "/api/v1/auth/csrf")
            | (&Method::POST, "/api/v1/auth/logout")
            | (&Method::POST, "/api/v1/auth/renew")
            | (&Method::GET, "/api/v1/config/realtime")
            | (&Method::GET, "/api/v1/events/stream")
    ) {
        return Ok(true);
    }

    let Some(event_pid) = extract_kiosk_allowlisted_event_pid(method, path, query) else {
        return Ok(false);
    };

    let event_id: Option<i64> = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .select_only()
        .column(events::Column::Id)
        .into_tuple()
        .one(db)
        .await?;

    Ok(event_id == Some(locked_event_id))
}

/// Error response with `Cache-Control: no-store` (guard answers carry no account data).
fn no_store_error_response(err: AppError) -> Response {
    let mut resp = app_error_response(err);
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

/// The identity a tab declares with `X-Account-Context` (or the SSE `account_context` query
/// parameter), and the identity the session cookie resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccountContext {
    Anonymous,
    User(Uuid),
}

impl AccountContext {
    /// Exactly `anonymous` or a canonical lowercase hyphenated UUID.
    fn parse(raw: &str) -> Option<Self> {
        if raw == "anonymous" {
            return Some(Self::Anonymous);
        }
        let parsed = Uuid::parse_str(raw).ok()?;
        (parsed.hyphenated().to_string() == raw).then_some(Self::User(parsed))
    }

    fn header_value(self) -> Option<HeaderValue> {
        match self {
            Self::Anonymous => Some(HeaderValue::from_static("anonymous")),
            Self::User(pid) => HeaderValue::from_str(&pid.hyphenated().to_string()).ok(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContextMismatch {
    label: &'static str,
    metric: AccountContextMismatchMetric,
}

fn account_context_mismatch(
    declared: AccountContext,
    resolved: AccountContext,
) -> Option<ContextMismatch> {
    let (label, metric) = match (declared, resolved) {
        (AccountContext::User(a), AccountContext::User(b)) if a != b => (
            "identity_changed",
            AccountContextMismatchMetric::IdentityChanged,
        ),
        (AccountContext::Anonymous, AccountContext::User(_)) => {
            ("signed_in", AccountContextMismatchMetric::SignedIn)
        }
        (AccountContext::User(_), AccountContext::Anonymous) => {
            ("signed_out", AccountContextMismatchMetric::SignedOut)
        }
        _ => return None,
    };
    Some(ContextMismatch { label, metric })
}

/// Identity discovery routes answer whoever the cookie is; they are never compared.
fn is_account_context_exempt(method: &Method, path: &str) -> bool {
    *method == Method::GET && matches!(path, "/api/v1/auth/bootstrap" | "/api/v1/auth/csrf")
}

fn parse_account_context_header(
    headers: &HeaderMap,
) -> std::result::Result<Option<AccountContext>, AppError> {
    let mut values = headers.get_all(ACCOUNT_CONTEXT_HEADER).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(AppError::InvalidAccountContext);
    }
    first
        .to_str()
        .ok()
        .and_then(AccountContext::parse)
        .map(Some)
        .ok_or(AppError::InvalidAccountContext)
}

fn parse_account_context_query(
    query: Option<&str>,
) -> std::result::Result<Option<AccountContext>, AppError> {
    let Some(raw_query) = query else {
        return Ok(None);
    };
    let mut found = None;
    for pair in raw_query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key != ACCOUNT_CONTEXT_QUERY_KEY {
            continue;
        }
        if found.is_some() {
            return Err(AppError::InvalidAccountContext);
        }
        found = Some(AccountContext::parse(value).ok_or(AppError::InvalidAccountContext)?);
    }
    Ok(found)
}

/// The request's declared account context: the `account_context` query parameter on
/// `GET /api/v1/events/stream` (`EventSource` cannot set headers), else `X-Account-Context`.
fn parse_account_context(req: &Request) -> std::result::Result<Option<AccountContext>, AppError> {
    if *req.method() == Method::GET && req.uri().path() == EVENT_STREAM_PATH {
        parse_account_context_query(req.uri().query())
    } else {
        parse_account_context_header(req.headers())
    }
}

fn kiosk_locked_response() -> Response {
    let mut resp = app_error_response(AppError::KioskSessionLocked);
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

async fn enforce_session_guard(
    State(ctx): State<Arc<AppContext>>,
    mut req: Request,
    next: Next,
) -> Response {
    if !req.uri().path().starts_with("/api/v1/") || req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    let exempt = is_account_context_exempt(req.method(), req.uri().path());
    let declared = if exempt {
        None
    } else {
        match parse_account_context(&req) {
            Ok(declared) => declared,
            Err(err) => {
                auth_metrics::record_account_context_mismatch(
                    AccountContextMismatchMetric::Invalid,
                );
                tracing::debug!("rejected malformed account context");
                return no_store_error_response(err);
            }
        }
    };

    let session_user = if let Some(pre) = req.extensions().get::<AuthenticatedSession>().cloned() {
        Some((pre.session, pre.user))
    } else {
        let settings = match AppSettings::get(&ctx) {
            Ok(settings) => settings,
            Err(err) => return err.into_response(),
        };
        match cookies::read_cookie(req.headers(), &settings.auth_session.cookie_name) {
            Ok(Some(raw)) if !raw.is_empty() => {
                let hash = tokens::hash(&raw);
                match session_model::find_active_with_user_by_token_hash(&ctx.db, &hash).await {
                    Ok(found) => found,
                    Err(err) => return app_error_response(err),
                }
            }
            _ => None,
        }
    };

    // Account-context check (ADR-multi-account 3.6, INV-10), before the kiosk check.
    let resolved = session_user
        .as_ref()
        .map_or(AccountContext::Anonymous, |(_, user)| {
            AccountContext::User(user.pid)
        });
    if let Some(declared) = declared {
        if let Some(reason) = account_context_mismatch(declared, resolved) {
            let signing_out_ended_session = resolved == AccountContext::Anonymous
                && req.method() == Method::POST
                && matches!(req.uri().path(), LOGOUT_PATH | LOGOUT_ALL_ACCOUNTS_PATH);
            if !signing_out_ended_session {
                auth_metrics::record_account_context_mismatch(reason.metric);
                tracing::debug!(reason = reason.label, "account context mismatch");
                return no_store_error_response(AppError::AccountContextMismatch {
                    reason: reason.label,
                });
            }
        }
    }

    if let Some((session, user)) = session_user {
        let is_active = user
            .account_status()
            .is_ok_and(|status| status == AccountStatus::Active);
        if is_active {
            if let Some(locked_event_id) = session.kiosk_locked_event_id {
                match is_kiosk_locked_request_allowed(
                    &ctx.db,
                    req.method(),
                    req.uri().path(),
                    req.uri().query(),
                    locked_event_id,
                )
                .await
                {
                    Ok(true) => {}
                    Ok(false) => return kiosk_locked_response(),
                    Err(err) => return app_error_response(err),
                }
            }
        }
    }

    req.extensions_mut().insert(KioskLockChecked);
    let echo = if exempt || declared.is_some() {
        None
    } else {
        resolved.header_value()
    };
    let mut response = next.run(req).await;
    if let Some(value) = echo {
        response
            .headers_mut()
            .insert(ACCOUNT_RESOLVED_HEADER, value);
    }
    response
}

impl MiddlewareLayer for KioskSessionLockLayer {
    fn name(&self) -> &'static str {
        "kiosk_session_lock"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({ "enable": true }))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        Ok(app.layer(axum::middleware::from_fn_with_state(
            Arc::clone(&self.ctx),
            enforce_session_guard,
        )))
    }
}

#[cfg(test)]
mod kiosk_lock_route_tests {
    use super::*;

    #[test]
    fn participation_id_query_must_contain_valid_non_nil_uuid() {
        let valid = Uuid::new_v4();
        assert!(has_valid_participation_id_query(Some(&format!(
            "participation_id={valid}"
        ))));
        assert!(has_valid_participation_id_query(Some(&format!(
            "layout=thermal_100x62&participation_id={valid}"
        ))));
        assert!(!has_valid_participation_id_query(None));
        assert!(!has_valid_participation_id_query(Some("")));
        assert!(!has_valid_participation_id_query(Some("participation_id=")));
        assert!(!has_valid_participation_id_query(Some(
            "participation_id=not-a-uuid"
        )));
        assert!(!has_valid_participation_id_query(Some(&format!(
            "participation_id={}",
            Uuid::nil()
        ))));
        let second = Uuid::new_v4();
        assert!(!has_valid_participation_id_query(Some(&format!(
            "participation_id={valid}&participation_id={second}"
        ))));
    }

    #[test]
    fn allowlist_restricts_admin_and_batch_routes_under_kiosk_lock() {
        let ev_pid = Uuid::new_v4();
        let part_pid = Uuid::new_v4();
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::POST,
                &format!("/api/v1/admin/events/{ev_pid}/check-ins"),
                None,
            ),
            Some(ev_pid)
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::GET,
                &format!("/api/v1/admin/events/{ev_pid}/check-ins"),
                None,
            ),
            None
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::PUT,
                &format!("/api/v1/admin/events/{ev_pid}/kiosk/config"),
                None,
            ),
            None
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::GET,
                &format!("/api/v1/admin/events/{ev_pid}/badges"),
                None,
            ),
            None
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::GET,
                &format!("/api/v1/admin/events/{ev_pid}/badges"),
                Some(&format!("participation_id={part_pid}")),
            ),
            Some(ev_pid)
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::GET,
                &format!("/api/v1/admin/events/{ev_pid}/badges"),
                Some(&format!("check_in_id={part_pid}")),
            ),
            Some(ev_pid)
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::GET,
                &format!("/api/v1/admin/events/{ev_pid}/badges"),
                Some(&format!("check_in_id={}", Uuid::nil())),
            ),
            None
        );
        assert_eq!(
            extract_kiosk_allowlisted_event_pid(
                &Method::POST,
                &format!("/api/v1/admin/events/{ev_pid}/check-in/participations/{part_pid}"),
                None,
            ),
            Some(ev_pid)
        );
    }
}

#[cfg(test)]
mod account_context_tests {
    use axum::body::Body;

    use super::*;

    fn request(uri: &str, headers: &[&str]) -> Request {
        let mut builder = axum::http::Request::builder().method(Method::GET).uri(uri);
        for value in headers {
            builder = builder.header(ACCOUNT_CONTEXT_HEADER, *value);
        }
        builder.body(Body::empty()).unwrap()
    }

    fn is_invalid(result: std::result::Result<Option<AccountContext>, AppError>) -> bool {
        matches!(result, Err(AppError::InvalidAccountContext))
    }

    /// MA-T3-06: malformed shapes answer 400 `invalid_account_context`.
    #[test]
    fn ma_t3_06_malformed_account_context_headers_are_invalid() {
        let pid = Uuid::new_v4().hyphenated().to_string();
        let upper = pid.to_ascii_uppercase();
        let too_long = format!("{pid}0");
        assert_eq!(too_long.len(), 37);
        let braced = format!("{{{pid}}}");
        let simple = Uuid::parse_str(&pid).unwrap().simple().to_string();
        for bad in [
            "x",
            "",
            too_long.as_str(),
            upper.as_str(),
            braced.as_str(),
            simple.as_str(),
            "Anonymous",
            " anonymous",
        ] {
            assert!(
                is_invalid(parse_account_context(&request("/api/v1/me", &[bad]))),
                "{bad:?}"
            );
        }
        assert!(
            is_invalid(parse_account_context(&request(
                "/api/v1/me",
                &["anonymous", "anonymous"]
            ))),
            "two header values"
        );
    }

    #[test]
    fn ma_t3_06_valid_account_context_headers_parse() {
        let pid = Uuid::new_v4();
        assert_eq!(
            parse_account_context(&request("/api/v1/me", &[&pid.hyphenated().to_string()]))
                .unwrap(),
            Some(AccountContext::User(pid))
        );
        assert_eq!(
            parse_account_context(&request("/api/v1/me", &["anonymous"])).unwrap(),
            Some(AccountContext::Anonymous)
        );
        assert_eq!(
            parse_account_context(&request("/api/v1/me", &[])).unwrap(),
            None
        );
    }

    #[test]
    fn event_stream_reads_the_query_parameter_instead_of_the_header() {
        let pid = Uuid::new_v4();
        let uri = format!("/api/v1/events/stream?topics=x&account_context={pid}");
        assert_eq!(
            parse_account_context(&request(&uri, &["x"])).unwrap(),
            Some(AccountContext::User(pid)),
            "the header is ignored on the stream"
        );
        assert_eq!(
            parse_account_context(&request("/api/v1/events/stream", &[])).unwrap(),
            None
        );
        for bad in [
            format!("/api/v1/events/stream?account_context={pid}&account_context={pid}"),
            "/api/v1/events/stream?account_context=x".to_string(),
            "/api/v1/events/stream?account_context".to_string(),
            format!(
                "/api/v1/events/stream?account_context={}",
                pid.hyphenated().to_string().to_ascii_uppercase()
            ),
        ] {
            assert!(
                is_invalid(parse_account_context(&request(&bad, &[]))),
                "{bad}"
            );
        }
    }

    #[test]
    fn mismatch_reasons_follow_declared_and_resolved_identity() {
        let a = AccountContext::User(Uuid::new_v4());
        let b = AccountContext::User(Uuid::new_v4());
        let anon = AccountContext::Anonymous;
        assert_eq!(account_context_mismatch(a, a), None);
        assert_eq!(account_context_mismatch(anon, anon), None);
        assert_eq!(
            account_context_mismatch(a, b).map(|m| m.label),
            Some("identity_changed")
        );
        assert_eq!(
            account_context_mismatch(anon, a).map(|m| m.label),
            Some("signed_in")
        );
        assert_eq!(
            account_context_mismatch(a, anon).map(|m| m.label),
            Some("signed_out")
        );
    }

    #[test]
    fn only_bootstrap_and_csrf_gets_are_exempt() {
        assert!(is_account_context_exempt(
            &Method::GET,
            "/api/v1/auth/bootstrap"
        ));
        assert!(is_account_context_exempt(&Method::GET, "/api/v1/auth/csrf"));
        assert!(!is_account_context_exempt(
            &Method::POST,
            "/api/v1/auth/csrf"
        ));
        assert!(!is_account_context_exempt(&Method::GET, "/api/v1/me"));
    }
}
