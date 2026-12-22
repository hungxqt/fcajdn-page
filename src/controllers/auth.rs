//! Authentication endpoints #1 to #7 (design 8.3). Handlers parse, call `services::identity`
//! and render; no business rules live here.

use std::time::Instant;

use axum::{
    extract::Extension,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    Json as AxumJson,
};
use loco_rs::{
    controller::middleware::{remote_ip::RemoteIP, request_id::LocoRequestId},
    prelude::*,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{normalized_email, ValidJson},
    },
    models::{
        _entities::events,
        user_sessions,
        users::{RegisterParams, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    },
    services::{
        account_sessions::{self, AuditContext, AuthIntent},
        auth_metrics::{
            self, BootstrapMetricOutcome, LoginMetricOutcome, RetryEndpointMetric,
            SessionRecoveryOutcome,
        },
        cookies::{self, CookieReadError},
        csrf,
        http_rate_limit::{self, RateLimitScope},
        identity::{self, LoginOutcome},
        moderation::extract_request_id,
        tokens, totp_mfa,
    },
    settings::AppSettings,
    views::auth::{
        AuthBootstrapResponse, CsrfTokenResponse, LoginOutcomeResponse, LoginResponse,
        MessageResponse, SessionRenewResponse,
    },
    views::common::rfc3339,
    views::users::UserView,
};

const REGISTER_MESSAGE: &str =
    "If the email is valid, verification instructions have been sent to the inbox.";
const RESEND_MESSAGE: &str =
    "If the account exists and is unverified, a verification email has been sent.";
const FORGOT_MESSAGE: &str =
    "If the account exists, password reset instructions have been sent to the inbox.";

#[derive(Deserialize, Validate)]
pub struct VerifyEmailParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "The email address is invalid."), length(max = 254))]
    pub email: String,
}

/// No `Debug` derive: holds a password. Unknown fields stay accepted (today's contract, A14).
#[derive(Deserialize, Validate)]
pub struct LoginParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(length(min = 1, max = 254))]
    pub email: String,
    #[validate(length(min = 1, max = 128))]
    pub password: String,
    /// `login` (default) or `add_account` (Multi-account Switch, ADR-multi-account 3.5.1).
    #[serde(default)]
    #[validate(length(min = 1, max = 32))]
    pub intent: Option<String>,
    /// Member to re-authenticate; only with `intent = add_account`.
    #[serde(default)]
    pub reauth_account_id: Option<Uuid>,
}

/// No `Debug` derive: holds an MFA login challenge token and second-factor secret.
#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginMfaParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub mfa_challenge_token: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub recovery_code: Option<String>,
    /// `login` (default) or `add_account`, repeated from step 1 (ADR-multi-account 3.5.1).
    #[serde(default)]
    #[validate(length(min = 1, max = 32))]
    pub intent: Option<String>,
    /// Member to re-authenticate; only with `intent = add_account`.
    #[serde(default)]
    pub reauth_account_id: Option<Uuid>,
}

/// No `Debug` derive: holds a password.
#[derive(Deserialize, Validate)]
pub struct ResetParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
    #[validate(length(
        min = PASSWORD_MIN_LENGTH,
        max = PASSWORD_MAX_LENGTH,
        message = "The password must be between 12 and 128 characters."
    ))]
    pub password: String,
}

fn accepted(message: &str) -> Result<Response> {
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(MessageResponse::new(message)),
    )
        .into_response())
}

/// `POST /api/v1/auth/register` (#1). Same `202` whether or not the email is registered.
#[debug_handler]
async fn register(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<RegisterParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_scoped_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthRegisterIp,
        RateLimitScope::AuthRegisterEmail,
    )
    .await?
    {
        return Ok(resp);
    }
    identity::register(&ctx, &params).await?;
    accepted(REGISTER_MESSAGE)
}

/// `POST /api/v1/auth/verify-email` (#2).
#[debug_handler]
async fn verify_email(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<VerifyEmailParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_scoped_ip_and_token(&ctx, ip, RateLimitScope::AuthForgotPasswordIp)
            .await?
    {
        return Ok(resp);
    }
    identity::verify_email(&ctx, &params.token).await?;
    format::json(MessageResponse::new("email_verified"))
}

/// `POST /api/v1/auth/resend-verification` (#3). Always `202`.
#[debug_handler]
async fn resend_verification(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<EmailParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_scoped_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthRegisterIp,
        RateLimitScope::AuthResendVerificationEmail,
    )
    .await?
    {
        return Ok(resp);
    }
    identity::request_verification_resend(&ctx, &params.email).await?;
    accepted(RESEND_MESSAGE)
}

fn resolve_or_issue_pre_auth_csrf(
    headers: &HeaderMap,
    auth_session: &crate::settings::AuthSessionSettings,
) -> Result<(String, Option<HeaderValue>)> {
    let existing_pre = match cookies::read_cookie(headers, &auth_session.csrf_cookie_name) {
        Ok(Some(v)) if csrf::is_valid_pre_auth_id(&v) => Some(v),
        Ok(_) | Err(CookieReadError::Duplicate) => None,
    };

    let (pre_id, set_pre_cookie) = match existing_pre {
        Some(existing) => (existing, None),
        None => {
            let (raw, _) = tokens::generate();
            let raw_str = raw.expose().to_string();
            let cookie = cookies::build_set_cookie(
                &auth_session.csrf_cookie_name,
                &raw_str,
                &auth_session.cookie_path,
                auth_session.cookie_secure,
                auth_session.cookie_same_site,
                auth_session.ttl_seconds,
            )?;
            (raw_str, Some(cookie))
        }
    };

    let csrf_token = csrf::issue_pre_auth_token(auth_session.csrf_secret.expose(), &pre_id);
    Ok((csrf_token, set_pre_cookie))
}

/// `Cache-Control: no-store`, `Pragma: no-cache` and `Vary: Cookie` (auth and account endpoints).
pub(crate) fn attach_no_store_vary_cookie(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
}

fn record_bootstrap_error(started: Instant, recovery_attempt: bool) {
    auth_metrics::record_bootstrap(started.elapsed(), BootstrapMetricOutcome::Error);
    if recovery_attempt {
        auth_metrics::record_session_recovery(SessionRecoveryOutcome::Error);
    }
}

/// `GET /api/v1/auth/bootstrap`: single-flight startup endpoint consolidating session resolution
/// and CSRF initialization/cookie reuse. Never masks DB/infrastructure errors as guest state.
#[debug_handler]
async fn bootstrap(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
) -> Result<Response> {
    let started = Instant::now();
    if auth_metrics::is_retry_attempt_header(&headers) {
        auth_metrics::record_retry(RetryEndpointMetric::Bootstrap);
    }
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthInitIp).await?
    {
        return Ok(resp);
    }

    let settings = AppSettings::get(&ctx)?;
    let secret = settings.auth_session.csrf_secret.expose();
    let attempt_hash = csrf::parse_login_attempt_hash(&headers);
    let mut should_clear_stale_session = false;

    match cookies::read_cookie(&headers, &settings.auth_session.cookie_name) {
        Ok(Some(raw_session)) if !raw_session.is_empty() => {
            let hash = tokens::hash(&raw_session);
            match user_sessions::find_active_with_user_by_token_hash(&ctx.db, &hash).await {
                Ok(Some((session, user))) => {
                    let is_active = user
                        .account_status()
                        .map(|s| identity::ensure_active_status(s).is_ok())
                        .unwrap_or(false);
                    if is_active {
                        match identity::build_authenticated_user_view(
                            &ctx.db,
                            &user,
                            settings.auth.email_verification_ttl_hours,
                        )
                        .await
                        {
                            Ok(view) => {
                                let kiosk_locked_event_id = match session.kiosk_locked_event_id {
                                    Some(event_id) => {
                                        match events::Entity::find_by_id(event_id)
                                            .one(&ctx.db)
                                            .await
                                        {
                                            Ok(ev) => ev.map(|e| e.pid),
                                            Err(err) => {
                                                auth_metrics::record_bootstrap(
                                                    started.elapsed(),
                                                    BootstrapMetricOutcome::Error,
                                                );
                                                if attempt_hash.is_some() {
                                                    auth_metrics::record_session_recovery(
                                                        SessionRecoveryOutcome::Error,
                                                    );
                                                }
                                                return Err(AppError::from(err).into());
                                            }
                                        }
                                    }
                                    None => None,
                                };
                                let csrf_token = csrf::issue_session_token(secret, session.pid);
                                let multi_account = match account_sessions::bootstrap_view(
                                    &ctx,
                                    &headers,
                                    Some(&session),
                                )
                                .await
                                {
                                    Ok(block) => block,
                                    Err(err) => {
                                        record_bootstrap_error(started, attempt_hash.is_some());
                                        return Err(err.into());
                                    }
                                };
                                let mfa_cookie_name =
                                    settings.google_oauth.effective_mfa_pending_cookie_name(
                                        settings.auth_session.cookie_secure,
                                    );
                                // With the flag on, a valid MFA-pending cookie belongs to an
                                // Add Account flow in progress and is kept (ADR 3.7).
                                let mut keep_mfa_pending = false;
                                if multi_account.enabled {
                                    if let Ok(Some(raw_mfa)) =
                                        cookies::read_cookie(&headers, mfa_cookie_name)
                                    {
                                        if !raw_mfa.trim().is_empty() {
                                            match totp_mfa::inspect_pending_mfa_cookie(
                                                &ctx.db, &raw_mfa,
                                            )
                                            .await
                                            {
                                                Ok(valid) => keep_mfa_pending = valid,
                                                Err(err) => {
                                                    record_bootstrap_error(
                                                        started,
                                                        attempt_hash.is_some(),
                                                    );
                                                    return Err(err.into());
                                                }
                                            }
                                        }
                                    }
                                }
                                let session_expires_in = u64::try_from(
                                    (session.expires_at - chrono::Utc::now().fixed_offset())
                                        .num_seconds()
                                        .max(0),
                                )
                                .unwrap_or(0);
                                let attempt_matched = attempt_hash.as_deref().map(|ah| {
                                    let matched = session.login_attempt_hash.as_deref() == Some(ah);
                                    auth_metrics::record_session_recovery(if matched {
                                        SessionRecoveryOutcome::Matched
                                    } else {
                                        SessionRecoveryOutcome::Unmatched
                                    });
                                    matched
                                });
                                auth_metrics::record_bootstrap(
                                    started.elapsed(),
                                    BootstrapMetricOutcome::Authenticated,
                                );
                                let mut response = AxumJson(AuthBootstrapResponse {
                                    authenticated: true,
                                    user: Some(view),
                                    csrf_token,
                                    google_oauth_enabled: settings.google_oauth.enabled,
                                    attempt_matched,
                                    mfa_pending: keep_mfa_pending.then_some(true),
                                    kiosk_locked_event_id,
                                    multi_account,
                                    session_expires_in: Some(session_expires_in),
                                })
                                .into_response();
                                attach_no_store_vary_cookie(response.headers_mut());
                                if !keep_mfa_pending {
                                    cookies::attach_clear_cookie_if_present(
                                        &mut response,
                                        &headers,
                                        mfa_cookie_name,
                                        &settings.auth_session,
                                    )?;
                                }
                                return Ok(response);
                            }
                            Err(err) => {
                                auth_metrics::record_bootstrap(
                                    started.elapsed(),
                                    BootstrapMetricOutcome::Error,
                                );
                                if attempt_hash.is_some() {
                                    auth_metrics::record_session_recovery(
                                        SessionRecoveryOutcome::Error,
                                    );
                                }
                                return Err(err.into());
                            }
                        }
                    }
                    should_clear_stale_session = true;
                }
                Ok(None) => {
                    should_clear_stale_session = true;
                }
                Err(err) => {
                    auth_metrics::record_bootstrap(
                        started.elapsed(),
                        BootstrapMetricOutcome::Error,
                    );
                    if attempt_hash.is_some() {
                        auth_metrics::record_session_recovery(SessionRecoveryOutcome::Error);
                    }
                    return Err(err.into());
                }
            }
        }
        Ok(Some(_)) | Err(CookieReadError::Duplicate) => {
            should_clear_stale_session = true;
        }
        Ok(None) => {}
    }

    let (csrf_token, set_pre_cookie) =
        resolve_or_issue_pre_auth_csrf(&headers, &settings.auth_session)?;
    let attempt_matched = attempt_hash.as_ref().map(|_| {
        auth_metrics::record_session_recovery(SessionRecoveryOutcome::Unauthenticated);
        false
    });
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    let mut clear_stale_mfa = false;
    let mfa_pending = match cookies::read_cookie(&headers, mfa_cookie_name) {
        Ok(Some(raw_mfa)) if !raw_mfa.trim().is_empty() => {
            match totp_mfa::inspect_pending_mfa_cookie(&ctx.db, &raw_mfa).await {
                Ok(true) => Some(true),
                Ok(false) => {
                    clear_stale_mfa = true;
                    None
                }
                Err(err) => {
                    auth_metrics::record_bootstrap(
                        started.elapsed(),
                        BootstrapMetricOutcome::Error,
                    );
                    return Err(err.into());
                }
            }
        }
        Ok(Some(_)) | Err(CookieReadError::Duplicate) => {
            clear_stale_mfa = true;
            None
        }
        Ok(None) => None,
    };
    let multi_account = match account_sessions::bootstrap_view(&ctx, &headers, None).await {
        Ok(block) => block,
        Err(err) => {
            auth_metrics::record_bootstrap(started.elapsed(), BootstrapMetricOutcome::Error);
            return Err(err.into());
        }
    };
    auth_metrics::record_bootstrap(started.elapsed(), BootstrapMetricOutcome::Guest);

    let mut response = AxumJson(AuthBootstrapResponse {
        authenticated: false,
        user: None,
        csrf_token,
        google_oauth_enabled: settings.google_oauth.enabled,
        attempt_matched,
        mfa_pending,
        kiosk_locked_event_id: None,
        multi_account,
        session_expires_in: None,
    })
    .into_response();
    if should_clear_stale_session {
        cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    }
    if clear_stale_mfa {
        let clear_mfa = cookies::build_clear_cookie(
            mfa_cookie_name,
            &settings.auth_session.cookie_path,
            settings.auth_session.cookie_secure,
            settings.auth_session.cookie_same_site,
        )?;
        response.headers_mut().append(header::SET_COOKIE, clear_mfa);
    }
    let res_headers = response.headers_mut();
    attach_no_store_vary_cookie(res_headers);
    if let Some(cookie) = set_pre_cookie {
        res_headers.append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// `GET /api/v1/auth/csrf`: returns an HMAC-bound CSRF token for the active session, or reuses/issues
/// a host-only HttpOnly pre-auth CSRF cookie and pre-auth token for guest forms (login/register).
#[debug_handler]
async fn get_csrf(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
) -> Result<Response> {
    if auth_metrics::is_retry_attempt_header(&headers) {
        auth_metrics::record_retry(RetryEndpointMetric::Csrf);
    }
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthInitIp).await?
    {
        return Ok(resp);
    }

    let settings = AppSettings::get(&ctx)?;
    let secret = settings.auth_session.csrf_secret.expose();

    if let Ok(Some(raw_session)) =
        cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
    {
        if !raw_session.is_empty() {
            let hash = tokens::hash(&raw_session);
            if let Some((session, user)) =
                user_sessions::find_active_with_user_by_token_hash(&ctx.db, &hash).await?
            {
                let is_active = user
                    .account_status()
                    .map(|s| identity::ensure_active_status(s).is_ok())
                    .unwrap_or(false);
                if is_active {
                    let csrf_token = csrf::issue_session_token(secret, session.pid);
                    let mut response = AxumJson(CsrfTokenResponse { csrf_token }).into_response();
                    attach_no_store_vary_cookie(response.headers_mut());
                    return Ok(response);
                }
            }
        }
    }

    let (csrf_token, set_pre_cookie) =
        resolve_or_issue_pre_auth_csrf(&headers, &settings.auth_session)?;
    let mut response = AxumJson(CsrfTokenResponse { csrf_token }).into_response();
    let res_headers = response.headers_mut();
    attach_no_store_vary_cookie(res_headers);
    if let Some(cookie) = set_pre_cookie {
        res_headers.append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// `POST /api/v1/auth/login` (#4). Issues HttpOnly session cookie (rotating any existing session,
/// or joining the browser's account group: `intent`, `reauth_account_id`).
#[debug_handler]
async fn login(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    ValidJson(params): ValidJson<LoginParams>,
) -> Result<Response> {
    let started = Instant::now();
    if let Some(resp) = http_rate_limit::check_auth_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthLoginEmail,
    )
    .await?
    {
        auth_metrics::record_login(started.elapsed(), LoginMetricOutcome::RateLimited);
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let intent = AuthIntent::parse(params.intent.as_deref())?;
    let audit =
        AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
    let placement = account_sessions::resolve_placement(
        &ctx,
        &headers,
        audit,
        intent,
        params.reauth_account_id,
    )
    .await?;
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );
    let attempt_hash = csrf::parse_login_attempt_hash(&headers);

    let outcome = match identity::login_with_device_and_attempt(
        &ctx,
        &params.email,
        &params.password,
        &placement,
        device_label.as_deref(),
        attempt_hash.as_deref(),
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            let metric = match &err {
                AppError::InvalidCredentials => LoginMetricOutcome::InvalidCredentials,
                AppError::AccountSuspended | AppError::AccountDeactivated => {
                    LoginMetricOutcome::Locked
                }
                _ => LoginMetricOutcome::Error,
            };
            auth_metrics::record_login(started.elapsed(), metric);
            return Err(err.into());
        }
    };
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    match outcome {
        LoginOutcome::Authenticated(res) => {
            auth_metrics::record_login(started.elapsed(), LoginMetricOutcome::Authenticated);
            let body = LoginOutcomeResponse::Authenticated(Box::new(LoginResponse::new(&res)));
            let mut response = cookies::session_json_response(&settings.auth_session, &res, &body)?;
            cookies::attach_clear_cookie_if_present(
                &mut response,
                &headers,
                mfa_cookie_name,
                &settings.auth_session,
            )?;
            Ok(response)
        }
        mfa @ LoginOutcome::MfaRequired { .. } => {
            auth_metrics::record_login(started.elapsed(), LoginMetricOutcome::MfaRequired);
            let mut response = (
                StatusCode::OK,
                [(header::CACHE_CONTROL, "no-store")],
                AxumJson(LoginOutcomeResponse::new(&mfa)),
            )
                .into_response();
            cookies::attach_clear_cookie_if_present(
                &mut response,
                &headers,
                mfa_cookie_name,
                &settings.auth_session,
            )?;
            Ok(response)
        }
    }
}

/// `POST /api/v1/auth/login/mfa` (`API-112`). Issues HttpOnly session cookie (placed like a
/// password sign-in: rotating the presented session or joining the browser's account group).
#[debug_handler]
async fn login_mfa(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    ValidJson(params): ValidJson<LoginMfaParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_auth_ip_and_token(&ctx, ip).await? {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    let (effective_challenge, binding_secret, had_mfa_cookie) =
        match cookies::read_cookie(&headers, mfa_cookie_name) {
            Ok(Some(raw)) => {
                let Some((ch, bd)) = raw.trim().split_once('.') else {
                    return Err(AppError::OAuthBrowserBindingMismatch.into());
                };
                if ch.is_empty() || bd.is_empty() {
                    return Err(AppError::OAuthBrowserBindingMismatch.into());
                }
                if let Some(body_ch) = params.mfa_challenge_token.as_deref() {
                    if body_ch != ch {
                        return Err(AppError::InvalidToken.into());
                    }
                }
                (ch.to_string(), Some(bd.to_string()), true)
            }
            Ok(None) => {
                let Some(body_ch) = params
                    .mfa_challenge_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Err(AppError::validation(
                        "mfa_challenge_token",
                        "invalid_mfa_challenge_token",
                        "Phiên xác thực không hợp lệ.",
                    )
                    .into());
                };
                (body_ch.to_string(), None, false)
            }
            Err(CookieReadError::Duplicate) => {
                return Err(AppError::OAuthBrowserBindingMismatch.into());
            }
        };

    let intent = AuthIntent::parse(params.intent.as_deref())?;
    let audit =
        AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
    let placement = account_sessions::resolve_placement(
        &ctx,
        &headers,
        audit,
        intent,
        params.reauth_account_id,
    )
    .await?;
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );
    let attempt_hash = csrf::parse_login_attempt_hash(&headers);

    let result = totp_mfa::login_mfa_with_device_and_attempt(
        &ctx,
        &effective_challenge,
        binding_secret.as_deref(),
        params.code.as_deref(),
        params.recovery_code.as_deref(),
        &placement,
        device_label.as_deref(),
        attempt_hash.as_deref(),
    )
    .await?;
    let body = LoginResponse::new(&result.session)
        .with_mfa_recovery_codes_remaining(result.recovery_codes_remaining);
    let mut response =
        cookies::session_json_response(&settings.auth_session, &result.session, &body)?;
    if had_mfa_cookie {
        let clear_mfa = cookies::build_clear_cookie(
            mfa_cookie_name,
            &settings.auth_session.cookie_path,
            settings.auth_session.cookie_secure,
            settings.auth_session.cookie_same_site,
        )?;
        response.headers_mut().append(header::SET_COOKIE, clear_mfa);
    }
    Ok(response)
}

/// `POST /api/v1/auth/forgot-password` (#5). Always `202`.
#[debug_handler]
async fn forgot_password(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<EmailParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_scoped_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthForgotPasswordIp,
        RateLimitScope::AuthForgotPasswordEmail,
    )
    .await?
    {
        return Ok(resp);
    }
    identity::request_password_reset(&ctx, &params.email).await?;
    accepted(FORGOT_MESSAGE)
}

/// `POST /api/v1/auth/reset-password` (#6).
#[debug_handler]
async fn reset_password(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<ResetParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_scoped_ip_and_token(&ctx, ip, RateLimitScope::AuthForgotPasswordIp)
            .await?
    {
        return Ok(resp);
    }
    identity::reset_password(&ctx, &params.token, &params.password).await?;
    format::json(MessageResponse::new("password_reset"))
}

/// `POST /api/v1/auth/logout` (Logout Current): revokes the current session, removes it from the
/// browser's account group, and clears the session cookie (the group cookie only after a
/// verified group deletion).
#[debug_handler]
async fn logout(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let raw_session = cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten();
    let audit =
        AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
    let deleted_group =
        account_sessions::logout_current(&ctx, &headers, raw_session.as_deref(), &audit).await?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    if let Some(deleted) = &deleted_group {
        cookies::attach_group_clear(&mut response, &settings.auth_session, deleted)?;
    }
    let secure = settings.auth_session.cookie_secure;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings.google_oauth.effective_step_up_cookie_name(secure),
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings.google_oauth.effective_bind_cookie_name(secure),
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings
            .google_oauth
            .effective_mfa_pending_cookie_name(secure),
        &settings.auth_session,
    )?;
    Ok(response)
}

/// `POST /api/v1/auth/logout-all` (#7, Logout All Devices).
#[debug_handler]
async fn logout_all(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    current: CurrentUser,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let audit =
        AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
    let deleted_group = account_sessions::logout_all_devices(
        &ctx,
        &headers,
        &current.actor,
        current.session.id,
        &audit,
    )
    .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    if let Some(deleted) = &deleted_group {
        cookies::attach_group_clear(&mut response, &settings.auth_session, deleted)?;
    }
    let secure = settings.auth_session.cookie_secure;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings.google_oauth.effective_step_up_cookie_name(secure),
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings.google_oauth.effective_bind_cookie_name(secure),
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        settings
            .google_oauth
            .effective_mfa_pending_cookie_name(secure),
        &settings.auth_session,
    )?;
    Ok(response)
}

/// `POST /api/v1/auth/renew` (Finding 35): extends the current session up to `max_expires_at`.
#[debug_handler]
async fn renew(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let raw_session = cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten()
        .filter(|v| !v.is_empty())
        .ok_or(crate::errors::AppError::Unauthorized)?;
    let res = identity::renew_current_session(&ctx, current.session.id, current.user.id).await?;
    let body = SessionRenewResponse {
        user: UserView::with_avatar_and_ttl(
            &res.user,
            res.avatar.as_ref(),
            settings.auth.email_verification_ttl_hours,
        ),
        expires_in: res.expires_in,
        csrf_token: res.csrf_token,
        expires_at: rfc3339(res.expires_at),
        max_expires_at: rfc3339(res.max_expires_at),
        can_renew: res.can_renew,
    };
    let cookie = cookies::build_set_cookie(
        &settings.auth_session.cookie_name,
        &raw_session,
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
        res.expires_in,
    )?;
    let mut response = AxumJson(body).into_response();
    let res_headers = response.headers_mut();
    res_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res_headers.append(header::SET_COOKIE, cookie);
    Ok(response)
}

/// `POST /api/v1/auth/login/mfa/cancel`: clear any browser `eh_mfa_pending` cookie cleanly
/// when the user cancels out of an in-progress Google OIDC MFA challenge (`HIGH-2`).
#[debug_handler]
async fn cancel_mfa_login(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthIp).await? {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    let mut response = (
        StatusCode::NO_CONTENT,
        [(header::CACHE_CONTROL, "no-store")],
    )
        .into_response();
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        mfa_cookie_name,
        &settings.auth_session,
    )?;
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/auth")
        .add("/bootstrap", get(bootstrap))
        .add("/csrf", get(get_csrf))
        .add("/register", post(register))
        .add("/verify-email", post(verify_email))
        .add("/resend-verification", post(resend_verification))
        .add("/login", post(login))
        .add("/login/mfa", post(login_mfa))
        .add("/login/mfa/cancel", post(cancel_mfa_login))
        .add("/renew", post(renew))
        .add("/logout", post(logout))
        .add("/forgot-password", post(forgot_password))
        .add("/reset-password", post(reset_password))
        .add("/logout-all", post(logout_all))
}
