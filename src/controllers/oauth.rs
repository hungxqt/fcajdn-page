//! Google OAuth 2.0 / OIDC login, registration, explicit account linking, and unlinking
//! endpoints (`RFC 9700`, `RFC 7636`, `OIDC Core 1.0`).

use axum::{
    extract::{Extension, Query},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::{delete, get, post},
    Json as AxumJson,
};
use loco_rs::{
    controller::middleware::{remote_ip::RemoteIP, request_id::LocoRequestId},
    prelude::*,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    controllers::step_up::OptionalStepUpParams,
    errors::AppError,
    extractors::{current_user::CurrentUser, valid_json::OptionalValidJson},
    models::oauth_transactions,
    services::{
        account_sessions::{AuditContext, GroupCookieChange},
        cookies, csrf,
        http_rate_limit::{self, RateLimitScope},
        identity,
        moderation::extract_request_id,
        oidc, step_up,
    },
    settings::AppSettings,
    views::auth::{LoginResponse, OAuthStartResponse},
};

#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct StartGoogleOAuthParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 32))]
    pub intent: Option<String>,
    #[serde(default)]
    #[validate(length(max = 256))]
    pub redirect_after: Option<String>,
    /// Member to re-authenticate; only with `intent = add_account` (ADR-multi-account 3.7).
    #[serde(default)]
    pub reauth_account_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct GoogleCallbackQuery {
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// No `Debug` derive: may hold `current_password` or `step_up_token`.
#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct StartGoogleLinkParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 128))]
    pub current_password: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
    #[serde(default)]
    #[validate(length(max = 256))]
    pub redirect_after: Option<String>,
}

fn percent_encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(*byte));
            }
            other => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

/// `POST /api/v1/auth/oauth/google/start`: initiate Authorization Code + PKCE (`S256`) flow.
#[debug_handler]
async fn start_google_auth(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    OptionalValidJson(params): OptionalValidJson<StartGoogleOAuthParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::OauthStartIp).await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let operation = match params.intent.as_deref().map(str::trim) {
        None | Some("") | Some("login") => oauth_transactions::OP_LOGIN,
        Some("register") => oauth_transactions::OP_REGISTER,
        Some("add_account") => oauth_transactions::OP_ADD_ACCOUNT,
        Some(_) => {
            return Err(AppError::validation(
                "intent",
                "invalid_oauth_intent",
                "OAuth intent must be 'login', 'register' or 'add_account'.",
            )
            .into());
        }
    };
    if params.reauth_account_id.is_some() && operation != oauth_transactions::OP_ADD_ACCOUNT {
        return Err(AppError::validation(
            "reauth_account_id",
            "invalid_auth_intent",
            "reauth_account_id requires the add_account intent.",
        )
        .into());
    }
    let attempt_hash = csrf::parse_login_attempt_hash(&headers);
    let started = if operation == oauth_transactions::OP_ADD_ACCOUNT {
        let audit =
            AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
        oidc::start_google_add_account(
            &ctx,
            &headers,
            audit,
            params.redirect_after.as_deref(),
            attempt_hash,
            params.reauth_account_id,
        )
        .await?
    } else {
        oidc::start_google_authorization(
            &ctx,
            operation,
            params.redirect_after.as_deref(),
            None,
            None,
            attempt_hash,
            None,
            None,
            None,
        )
        .await?
    };

    let bind_cookie = cookies::build_set_cookie(
        &started.cookie_name,
        &started.browser_binding_secret,
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
        started.ttl_seconds,
    )?;

    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(OAuthStartResponse {
            authorize_url: started.authorize_url,
        }),
    )
        .into_response();
    response
        .headers_mut()
        .append(header::SET_COOKIE, bind_cookie);
    Ok(response)
}

/// `GET /api/v1/auth/oauth/google/callback`: complete authorization code exchange, verify ID token
/// server-side, apply link/reclaim/login/add/step-up/MFA rules, and redirect back to SPA via `303`.
#[debug_handler]
async fn google_callback(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Query(query): Query<GoogleCallbackQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::OauthCallbackIp).await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let audit =
        AuditContext::from_request(&settings, &headers, ip, extract_request_id(maybe_req_id));
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );

    let bind_cookie_name = settings
        .google_oauth
        .effective_bind_cookie_name(settings.auth_session.cookie_secure);
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    let step_up_cookie_name = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    let clear_bind = cookies::build_clear_cookie(
        bind_cookie_name,
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
    )?;

    let base_url = settings.frontend_url.trim_end_matches('/');
    let outcome = match oidc::handle_google_callback(
        &ctx,
        &headers,
        audit,
        query.state.as_deref(),
        query.code.as_deref(),
        query.error.as_deref(),
        device_label.as_deref(),
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(AppError::OAuthProviderDisabled) => oidc::OAuthCallbackOutcome::ErrorRedirect {
            location: format!("{base_url}/login?oauth_error=provider_disabled"),
        },
        Err(AppError::ServiceUnavailable(_)) => oidc::OAuthCallbackOutcome::ErrorRedirect {
            location: format!("{base_url}/login?oauth_error=provider_unavailable"),
        },
        Err(AppError::OAuthStateInvalid) => oidc::OAuthCallbackOutcome::ErrorRedirect {
            location: format!("{base_url}/login?oauth_error=invalid_state"),
        },
        Err(err) => {
            tracing::warn!(error = %err, "oauth callback error redirected safely");
            oidc::OAuthCallbackOutcome::ErrorRedirect {
                location: format!("{base_url}/login?oauth_error=exchange_failed"),
            }
        }
    };

    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::SEE_OTHER;
    let res_headers = response.headers_mut();
    res_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res_headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    res_headers.append(header::SET_COOKIE, clear_bind);

    let location = match outcome {
        oidc::OAuthCallbackOutcome::Authenticated {
            session,
            redirect_after,
        } => {
            let session_cookie = cookies::build_set_cookie(
                &settings.auth_session.cookie_name,
                session.raw_session_token.expose(),
                &settings.auth_session.cookie_path,
                settings.auth_session.cookie_secure,
                settings.auth_session.cookie_same_site,
                session.expires_in,
            )?;
            res_headers.append(header::SET_COOKIE, session_cookie);
            match &session.group_cookie {
                GroupCookieChange::None => {}
                GroupCookieChange::Set(token) => {
                    cookies::attach_group_cookie(&mut response, &settings.auth_session, token)?;
                }
                GroupCookieChange::Clear(deleted) => {
                    cookies::attach_group_clear(&mut response, &settings.auth_session, deleted)?;
                }
            }
            cookies::attach_clear_cookie_if_present(
                &mut response,
                &headers,
                mfa_cookie_name,
                &settings.auth_session,
            )?;
            redirect_after
        }
        oidc::OAuthCallbackOutcome::MfaPending {
            mfa_cookie_value,
            mfa_cookie_name: cookie_name,
            mfa_ttl_seconds,
            redirect_after,
            add_account,
        } => {
            let mfa_cookie = cookies::build_set_cookie(
                &cookie_name,
                &mfa_cookie_value,
                &settings.auth_session.cookie_path,
                settings.auth_session.cookie_secure,
                settings.auth_session.cookie_same_site,
                mfa_ttl_seconds,
            )?;
            response
                .headers_mut()
                .append(header::SET_COOKIE, mfa_cookie);
            let encoded_next = percent_encode_query_component(&redirect_after);
            if add_account {
                // Adding an account keeps this browser's active session and its step-up cookie;
                // the second factor completes at `/accounts/add` (ADR-multi-account 3.7).
                format!("{base_url}/accounts/add?mfa=pending&next={encoded_next}")
            } else {
                cookies::attach_clear_cookie_if_present(
                    &mut response,
                    &headers,
                    &settings.auth_session.cookie_name,
                    &settings.auth_session,
                )?;
                cookies::attach_clear_cookie_if_present(
                    &mut response,
                    &headers,
                    step_up_cookie_name,
                    &settings.auth_session,
                )?;
                format!("{base_url}/login?mfa=pending&next={encoded_next}")
            }
        }
        oidc::OAuthCallbackOutcome::Linked { redirect_after } => redirect_after,
        oidc::OAuthCallbackOutcome::StepUpReady {
            step_up_cookie_name,
            step_up_cookie_value,
            step_up_ttl_seconds,
            redirect_after,
        } => {
            let step_up_cookie = cookies::build_set_cookie(
                &step_up_cookie_name,
                &step_up_cookie_value,
                &settings.auth_session.cookie_path,
                settings.auth_session.cookie_secure,
                settings.auth_session.cookie_same_site,
                step_up_ttl_seconds,
            )?;
            res_headers.append(header::SET_COOKIE, step_up_cookie);
            redirect_after
        }
        oidc::OAuthCallbackOutcome::ErrorRedirect { location } => location,
    };

    let loc_header = HeaderValue::from_str(&location)
        .map_err(|e| AppError::Internal(format!("invalid redirect location: {e}")))?;
    response.headers_mut().insert(header::LOCATION, loc_header);
    Ok(response)
}

/// `POST /api/v1/me/oauth/google/link/start`: start explicit linking onto current account.
#[debug_handler]
async fn start_google_link(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    OptionalValidJson(params): OptionalValidJson<StartGoogleLinkParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let step_up_token =
        step_up::extract_step_up_token(&headers, params.step_up_token.as_deref(), &settings)?;

    let started = oidc::start_google_link(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
        params.redirect_after.as_deref(),
    )
    .await?;

    let bind_cookie = cookies::build_set_cookie(
        &started.cookie_name,
        &started.browser_binding_secret,
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
        started.ttl_seconds,
    )?;

    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(OAuthStartResponse {
            authorize_url: started.authorize_url,
        }),
    )
        .into_response();
    response
        .headers_mut()
        .append(header::SET_COOKIE, bind_cookie);
    let step_up_cookie = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        step_up_cookie,
        &settings.auth_session,
    )?;
    Ok(response)
}

/// `DELETE /api/v1/me/oauth/google`: unlink Google after step-up and last-credential guard.
#[debug_handler]
async fn unlink_google(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    OptionalValidJson(params): OptionalValidJson<OptionalStepUpParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let step_up_token =
        step_up::extract_step_up_token(&headers, params.step_up_token.as_deref(), &settings)?;
    let preverified = identity::preverify_password_for_step_up(
        &ctx,
        &current.actor,
        current.user.token_version,
        params.current_password.as_deref(),
    )
    .await?;

    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );
    let session = oidc::unlink_google_identity(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        &current.session.auth_method,
        device_label.as_deref(),
        step_up_token.as_deref(),
        preverified.as_ref(),
    )
    .await?;

    let body = LoginResponse::new(&session);
    let mut response = cookies::session_json_response(&settings.auth_session, &session, &body)?;
    let step_up_cookie = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        step_up_cookie,
        &settings.auth_session,
    )?;
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/auth/oauth/google/start", post(start_google_auth))
        .add("/auth/oauth/google/callback", get(google_callback))
        .add("/me/oauth/google/link/start", post(start_google_link))
        .add("/me/oauth/google", delete(unlink_google))
}
