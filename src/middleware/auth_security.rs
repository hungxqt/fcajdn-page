//! Credentialed CORS allowlist and CSRF protection middleware.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Router as AXRouter,
};
use loco_rs::{app::AppContext, controller::middleware::MiddlewareLayer, Result};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use crate::{
    errors::AppError,
    models::{
        _entities::{user_sessions, users},
        user_sessions as session_model,
    },
    services::{
        auth_metrics::{self, CsrfFailureReason},
        cookies::{self, CookieReadError},
        csrf, tokens,
    },
    settings::{normalize_origin, AppSettings},
};

const PRE_AUTH_CSRF_PATHS: [&str; 13] = [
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
];

const LOGOUT_PATH: &str = "/api/v1/auth/logout";

/// Verified cookie session attached by CSRF middleware so `CurrentUser` avoids duplicate queries.
#[derive(Clone)]
pub struct AuthenticatedSession {
    pub session: user_sessions::Model,
    pub user: users::Model,
}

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
                    "Content-Type, X-CSRF-Token, X-Step-Up-Token, X-Login-Attempt-Id, X-Auth-Attempt, If-Match, If-None-Match, Upload-Attempt-ID",
                ),
            );
            r.headers_mut().insert(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                HeaderValue::from_static("ETag, Retry-After"),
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
                HeaderValue::from_static("ETag, Retry-After"),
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
