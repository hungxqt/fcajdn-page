//! Authentication endpoints #1 to #7 (design 8.3). Handlers parse, call `services::identity`
//! and render; no business rules live here.

use axum::{
    http::{header, HeaderMap, HeaderValue, StatusCode},
    Json as AxumJson,
};
use loco_rs::{controller::middleware::remote_ip::RemoteIP, prelude::*};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        valid_json::{normalized_email, ValidJson},
    },
    models::{
        user_sessions,
        users::{RegisterParams, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    },
    services::{
        cookies::{self, CookieReadError},
        csrf,
        http_rate_limit::{self, RateLimitScope},
        identity::{self, LoginOutcome},
        tokens, totp_mfa,
    },
    settings::AppSettings,
    views::auth::{
        CsrfTokenResponse, LoginOutcomeResponse, LoginResponse, MessageResponse,
        SessionRenewResponse,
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

/// No `Debug` derive: holds a password.
#[derive(Deserialize, Validate)]
pub struct LoginParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(length(min = 1, max = 254))]
    pub email: String,
    #[validate(length(min = 1, max = 128))]
    pub password: String,
}

/// No `Debug` derive: holds an MFA login challenge token and second-factor secret.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginMfaParams {
    #[validate(length(min = 1, max = 256))]
    pub mfa_challenge_token: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub recovery_code: Option<String>,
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
    if let Some(resp) = http_rate_limit::check_auth_ip_and_email(
        &ctx,
        ip,
        &params.email,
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
    if let Some(resp) = http_rate_limit::check_auth_ip_and_token(&ctx, ip).await? {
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
    if let Some(resp) = http_rate_limit::check_auth_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthResendVerificationEmail,
    )
    .await?
    {
        return Ok(resp);
    }
    identity::request_verification_resend(&ctx, &params.email).await?;
    accepted(RESEND_MESSAGE)
}

/// `GET /api/v1/auth/csrf`: returns an HMAC-bound CSRF token for the active session, or issues
/// a host-only HttpOnly pre-auth CSRF cookie and pre-auth token for guest forms (login/register).
#[debug_handler]
async fn get_csrf(State(ctx): State<AppContext>, headers: HeaderMap) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let secret = settings.auth_session.csrf_secret.expose();

    if let Ok(Some(raw_session)) =
        cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
    {
        if !raw_session.is_empty() {
            let hash = tokens::hash(&raw_session);
            if let Some((session, _user)) =
                user_sessions::find_active_with_user_by_token_hash(&ctx.db, &hash).await?
            {
                let csrf_token = csrf::issue_session_token(secret, session.pid);
                return format::render()
                    .header("Cache-Control", "no-store")
                    .header("Vary", "Cookie")
                    .json(CsrfTokenResponse { csrf_token });
            }
        }
    }

    let existing_pre = match cookies::read_cookie(&headers, &settings.auth_session.csrf_cookie_name)
    {
        Ok(Some(v)) if csrf::is_valid_pre_auth_id(&v) => Some(v),
        Ok(_) | Err(CookieReadError::Duplicate) => None,
    };

    let (pre_id, set_pre_cookie) = match existing_pre {
        Some(existing) => (existing, None),
        None => {
            let (raw, _) = tokens::generate();
            let raw_str = raw.expose().to_string();
            let cookie = cookies::build_set_cookie(
                &settings.auth_session.csrf_cookie_name,
                &raw_str,
                &settings.auth_session.cookie_path,
                settings.auth_session.cookie_secure,
                settings.auth_session.cookie_same_site,
                settings.auth_session.ttl_seconds,
            )?;
            (raw_str, Some(cookie))
        }
    };

    let csrf_token = csrf::issue_pre_auth_token(secret, &pre_id);
    let mut response = AxumJson(CsrfTokenResponse { csrf_token }).into_response();
    let res_headers = response.headers_mut();
    res_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res_headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
    if let Some(cookie) = set_pre_cookie {
        res_headers.append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

/// `POST /api/v1/auth/login` (#4). Issues HttpOnly session cookie (rotating any existing session).
#[debug_handler]
async fn login(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    ValidJson(params): ValidJson<LoginParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_auth_ip_and_email(
        &ctx,
        ip,
        &params.email,
        RateLimitScope::AuthLoginEmail,
    )
    .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let replaced_hash = cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten()
        .filter(|v| !v.is_empty())
        .map(|raw| tokens::hash(&raw));
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );

    let outcome = identity::login_with_device(
        &ctx,
        &params.email,
        &params.password,
        replaced_hash.as_deref(),
        device_label.as_deref(),
    )
    .await?;
    match outcome {
        LoginOutcome::Authenticated(res) => {
            let body = LoginOutcomeResponse::Authenticated(Box::new(LoginResponse::new(&res)));
            Ok(cookies::session_json_response(
                &settings.auth_session,
                &res,
                &body,
            )?)
        }
        mfa @ LoginOutcome::MfaRequired { .. } => format::render()
            .header("Cache-Control", "no-store")
            .json(LoginOutcomeResponse::new(&mfa)),
    }
}

/// `POST /api/v1/auth/login/mfa` (`API-112`). Issues HttpOnly session cookie (rotating any existing session).
#[debug_handler]
async fn login_mfa(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    ValidJson(params): ValidJson<LoginMfaParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_auth_ip_and_token(&ctx, ip).await? {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let replaced_hash = cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten()
        .filter(|v| !v.is_empty())
        .map(|raw| tokens::hash(&raw));
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );

    let result = totp_mfa::login_mfa_with_device(
        &ctx,
        &params.mfa_challenge_token,
        params.code.as_deref(),
        params.recovery_code.as_deref(),
        replaced_hash.as_deref(),
        device_label.as_deref(),
    )
    .await?;
    let body = LoginResponse::new(&result.session)
        .with_mfa_recovery_codes_remaining(result.recovery_codes_remaining);
    Ok(cookies::session_json_response(
        &settings.auth_session,
        &result.session,
        &body,
    )?)
}

/// `POST /api/v1/auth/forgot-password` (#5). Always `202`.
#[debug_handler]
async fn forgot_password(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<EmailParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_auth_ip_and_email(
        &ctx,
        ip,
        &params.email,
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
    if let Some(resp) = http_rate_limit::check_auth_ip_and_token(&ctx, ip).await? {
        return Ok(resp);
    }
    identity::reset_password(&ctx, &params.token, &params.password).await?;
    format::json(MessageResponse::new("password_reset"))
}

/// `POST /api/v1/auth/logout`: revokes current session on backend and clears session cookie.
#[debug_handler]
async fn logout(State(ctx): State<AppContext>, headers: HeaderMap) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let raw_session = cookies::read_cookie(&headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten();
    identity::logout(&ctx, raw_session.as_deref()).await?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    Ok(response)
}

/// `POST /api/v1/auth/logout-all` (#7).
#[debug_handler]
async fn logout_all(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    identity::logout_all(&ctx, &current.actor).await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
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

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/auth")
        .add("/csrf", get(get_csrf))
        .add("/register", post(register))
        .add("/verify-email", post(verify_email))
        .add("/resend-verification", post(resend_verification))
        .add("/login", post(login))
        .add("/login/mfa", post(login_mfa))
        .add("/renew", post(renew))
        .add("/logout", post(logout))
        .add("/forgot-password", post(forgot_password))
        .add("/reset-password", post(reset_password))
        .add("/logout-all", post(logout_all))
}
