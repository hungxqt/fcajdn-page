//! WebAuthn passkey registration, authentication, and management endpoints (`Finding 35`).

use axum::{
    extract::Extension,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json as AxumJson,
};
use loco_rs::{
    controller::middleware::{remote_ip::RemoteIP, request_id::LocoRequestId},
    prelude::*,
};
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
        account_sessions::{self, AuditContext, AuthIntent},
        cookies,
        http_rate_limit::{self, RateLimitScope},
        identity,
        moderation::extract_request_id,
        step_up,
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
    /// `login` (default) or `add_account` (ADR-multi-account 3.5.1).
    #[serde(default)]
    #[validate(length(min = 1, max = 32))]
    pub intent: Option<String>,
    /// Member to re-authenticate; only with `intent = add_account`.
    #[serde(default)]
    pub reauth_account_id: Option<Uuid>,
}

/// Absent or `{}` keeps today's discoverable challenge (ADR-multi-account 3.7, 3.13).
#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PasskeyLoginOptionsParams {
    /// Member to re-authenticate in this browser's account group.
    #[serde(default)]
    pub reauth_account_id: Option<Uuid>,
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

/// `POST /api/v1/auth/passkeys/login/options` (optional body `{ "reauth_account_id" }`).
#[debug_handler]
async fn login_options(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    OptionalValidJson(params): OptionalValidJson<PasskeyLoginOptionsParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthIp).await? {
        return Ok(resp);
    }
    let res = match params.reauth_account_id {
        None => webauthn::begin_authentication(&ctx).await?,
        Some(account_id) => {
            let settings = AppSettings::get(&ctx)?;
            let audit = AuditContext::from_request(
                &settings,
                &headers,
                ip,
                extract_request_id(maybe_req_id),
            );
            account_sessions::begin_passkey_reauth(&ctx, &headers, audit, account_id).await?
        }
    };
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
    maybe_req_id: Option<Extension<LocoRequestId>>,
    ValidJson(params): ValidJson<FinishAuthenticationParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::AuthIp).await? {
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

    let attempt_hash = crate::services::csrf::parse_login_attempt_hash(&headers);

    let res = webauthn::finish_authentication_with_attempt(
        &ctx,
        params.challenge_id,
        &params.credential,
        &placement,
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
