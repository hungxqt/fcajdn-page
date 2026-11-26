//! WebAuthn passkey registration, authentication, and management endpoints (`Finding 35`).

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json as AxumJson,
};
use loco_rs::{controller::middleware::remote_ip::RemoteIP, prelude::*};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    controllers::step_up::OptionalStepUpParams,
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{OptionalValidJson, ValidJson},
    },
    models::user_passkeys,
    services::{
        cookies,
        http_rate_limit::{self, RateLimitScope},
        identity, step_up, tokens,
        webauthn::{self, AuthenticationCredentialPayload, RegistrationCredentialPayload},
    },
    settings::AppSettings,
    views::{
        auth::{
            LoginResponse, PasskeyAuthenticationOptionsResponse, PasskeyRegistrationOptionsResponse,
        },
        users::{PasskeyView, PasskeysListResponse},
    },
};

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct FinishRegistrationParams {
    pub challenge_id: Uuid,
    #[validate(length(max = 80))]
    #[serde(default)]
    pub nickname: Option<String>,
    pub credential: RegistrationCredentialPayload,
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct FinishAuthenticationParams {
    pub challenge_id: Uuid,
    pub credential: AuthenticationCredentialPayload,
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RenamePasskeyParams {
    #[validate(length(min = 1, max = 80))]
    pub nickname: String,
}

/// `GET /api/v1/me/passkeys`
#[debug_handler]
async fn list_my_passkeys(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let settings = AppSettings::get(&ctx)?;
    let rows = user_passkeys::Model::list_active_for_user(&ctx.db, current.actor.id)
        .await
        .map_err(AppError::from)?;
    let data = rows.iter().map(PasskeyView::from_model).collect();
    format::render()
        .header("Cache-Control", "no-store")
        .json(PasskeysListResponse {
            data,
            rp_id: settings.auth_session.effective_webauthn_rp_id(&settings),
            user_id_b64url: URL_SAFE_NO_PAD.encode(current.user.pid.as_bytes()),
        })
}

/// `POST /api/v1/me/passkeys/register/options`
#[debug_handler]
async fn register_options(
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
    let res = webauthn::begin_registration(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
    )
    .await?;
    let options = serde_json::to_value(res.options)
        .map_err(|e| AppError::Internal(format!("serialize passkey options: {e}")))?;
    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(PasskeyRegistrationOptionsResponse {
            challenge_id: res.challenge_id,
            options,
        }),
    )
        .into_response();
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

/// `POST /api/v1/me/passkeys/register/finish`
#[debug_handler]
async fn register_finish(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<FinishRegistrationParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let saved = webauthn::finish_registration(
        &ctx,
        &current.user,
        params.challenge_id,
        params.nickname.as_deref(),
        &params.credential,
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(PasskeyView::from_model(&saved)),
    )
        .into_response())
}

/// `PATCH /api/v1/me/passkeys/{passkey_id}`
#[debug_handler]
async fn rename_passkey(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(passkey_id): Path<Uuid>,
    ValidJson(params): ValidJson<RenamePasskeyParams>,
) -> Result<Response> {
    let saved =
        webauthn::rename_passkey(&ctx, current.actor.id, passkey_id, &params.nickname).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(PasskeyView::from_model(&saved))
}

/// `DELETE /api/v1/me/passkeys/{passkey_id}`
#[debug_handler]
async fn delete_passkey(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    Path(passkey_id): Path<Uuid>,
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
    webauthn::revoke_passkey(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        passkey_id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::NO_CONTENT,
        [(header::CACHE_CONTROL, "no-store")],
    )
        .into_response();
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

/// `POST /api/v1/auth/passkeys/login/options`
#[debug_handler]
async fn login_options(State(ctx): State<AppContext>, ip: RemoteIP) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthIp).await? {
        return Ok(resp);
    }
    let res = webauthn::begin_authentication(&ctx).await?;
    let options = serde_json::to_value(res.options)
        .map_err(|e| AppError::Internal(format!("serialize assertion options: {e}")))?;
    format::render().header("Cache-Control", "no-store").json(
        PasskeyAuthenticationOptionsResponse {
            challenge_id: res.challenge_id,
            options,
        },
    )
}

/// `POST /api/v1/auth/passkeys/login/finish`
#[debug_handler]
async fn login_finish(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    ValidJson(params): ValidJson<FinishAuthenticationParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthIp).await? {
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

    let attempt_hash = crate::services::csrf::parse_login_attempt_hash(&headers);

    let res = webauthn::finish_authentication_with_attempt(
        &ctx,
        params.challenge_id,
        &params.credential,
        replaced_hash.as_deref(),
        device_label.as_deref(),
        attempt_hash.as_deref(),
    )
    .await?;
    let body = LoginResponse::new(&res);
    let mut response = cookies::session_json_response(&settings.auth_session, &res, &body)?;
    let mfa_cookie_name = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        mfa_cookie_name,
        &settings.auth_session,
    )?;
    Ok(response)
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me")
        .add("/passkeys", get(list_my_passkeys))
        .add("/passkeys/register/options", post(register_options))
        .add("/passkeys/register/finish", post(register_finish))
        .add("/passkeys/{passkey_id}", patch(rename_passkey))
        .add("/passkeys/{passkey_id}", delete(delete_passkey))
}

pub fn auth_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/auth")
        .add("/passkeys/login/options", post(login_options))
        .add("/passkeys/login/finish", post(login_finish))
}
