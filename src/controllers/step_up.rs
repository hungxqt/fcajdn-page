//! Unified step-up authentication, security method summary, and passwordless transition
//! endpoints (`POST/DELETE /api/v1/me/password`, `/api/v1/me/step-up/*`, `/api/v1/me/security-methods`).

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, post},
    Json as AxumJson,
};
use loco_rs::{controller::middleware::remote_ip::RemoteIP, prelude::*};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{OptionalValidJson, ValidJson},
    },
    models::{
        user_oauth_identities, user_passkeys, user_step_up_proofs,
        users::{PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    },
    services::{
        cookies,
        http_rate_limit::{self, RateLimitScope},
        identity, oidc, step_up, tokens,
        webauthn::{self, AuthenticationCredentialPayload},
    },
    settings::AppSettings,
    views::{
        auth::{
            LinkedOAuthIdentityView, LoginResponse, OAuthStartResponse, SecurityMethodsView,
            StepUpPasskeyOptionsResponse, StepUpProofResponse, StepUpStatusResponse,
        },
        common::rfc3339,
    },
};

/// Optional inline step-up credential or single-use proof accepted across sensitive endpoints.
///
/// No `Debug` derive: holds `current_password` or `step_up_token`.
#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct OptionalStepUpParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 128))]
    pub current_password: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
}

/// No `Debug` derive: holds `current_password`.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct VerifyStepUpPasswordParams {
    #[validate(length(min = 1, max = 64))]
    pub action: String,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub resource_scope: Option<String>,
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
}

#[derive(Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct StepUpPasskeyOptionsParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 64))]
    pub action: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub resource_scope: Option<String>,
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct StepUpPasskeyFinishParams {
    #[validate(length(min = 1, max = 64))]
    pub action: String,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub resource_scope: Option<String>,
    pub challenge_id: Uuid,
    pub credential: AuthenticationCredentialPayload,
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct StartGoogleStepUpParams {
    #[validate(length(min = 1, max = 64))]
    pub action: String,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub resource_scope: Option<String>,
    #[serde(default)]
    #[validate(length(max = 256))]
    pub redirect_after: Option<String>,
}

/// No `Debug` derive: holds `new_password` and `step_up_token`.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct SetInitialPasswordParams {
    #[validate(length(
        min = PASSWORD_MIN_LENGTH,
        max = PASSWORD_MAX_LENGTH,
        message = "The password must be between 12 and 128 characters."
    ))]
    pub new_password: String,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
}

/// `GET /api/v1/me/security-methods`: inspect current authentication methods and removal guards.
#[debug_handler]
async fn get_security_methods(
    State(ctx): State<AppContext>,
    current: CurrentUser,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let has_password = current.user.has_password();
    let passkey_count =
        user_passkeys::Model::count_active_for_user(&ctx.db, current.user.id).await?;
    let google_row = user_oauth_identities::Model::find_active_for_user_provider(
        &ctx.db,
        current.user.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?;
    let google = google_row.map(|g| LinkedOAuthIdentityView {
        id: g.pid,
        provider: g.provider,
        email: g.provider_email,
        email_verified: g.provider_email_verified,
        hosted_domain: g.hosted_domain,
        linked_at: rfc3339(g.created_at),
        last_authenticated_at: g.last_authenticated_at.map(rfc3339),
    });
    let can_remove_password = has_password && (passkey_count > 0 || google.is_some());
    let can_unlink_google = google.is_some() && (has_password || passkey_count > 0);

    format::render()
        .header("Cache-Control", "no-store")
        .json(SecurityMethodsView {
            has_password,
            passkey_count,
            mfa_enabled: current.user.mfa_enabled_at.is_some(),
            google_oauth_enabled: settings.google_oauth.enabled,
            google,
            can_remove_password,
            can_unlink_google,
        })
}

/// `GET /api/v1/me/step-up/status`: report whether an active unconsumed step-up proof cookie
/// exists for the current session without consuming it.
#[debug_handler]
async fn get_step_up_status(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let step_up_cookie = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    let token_res = step_up::extract_step_up_token(&headers, None, &settings);

    if let Ok(Some(raw_token)) = token_res {
        let token_hash = tokens::hash(&raw_token);
        if let Some(proof) = user_step_up_proofs::Model::find_active_unconsumed(
            &ctx.db,
            &token_hash,
            current.user.id,
            current.session.id,
            current.user.token_version,
        )
        .await?
        {
            let now_ts = chrono::Utc::now();
            let remaining = (proof.expires_at.with_timezone(&chrono::Utc) - now_ts)
                .num_seconds()
                .max(0);
            return Ok((
                StatusCode::OK,
                [(header::CACHE_CONTROL, "no-store")],
                AxumJson(StepUpStatusResponse {
                    active: true,
                    method: Some(proof.method),
                    action: Some(proof.action),
                    expires_in: Some(remaining),
                }),
            )
                .into_response());
        }
    }

    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(StepUpStatusResponse {
            active: false,
            method: None,
            action: None,
            expires_in: None,
        }),
    )
        .into_response();
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        step_up_cookie,
        &settings.auth_session,
    )?;
    Ok(response)
}

/// `POST /api/v1/me/step-up/verify`: mint a single-use step-up proof via current local password.
#[debug_handler]
async fn verify_password_step_up(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    current: CurrentUser,
    ValidJson(params): ValidJson<VerifyStepUpPasswordParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::StepUpIp).await? {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let action = step_up::StepUpAction::parse_input(&params.action)?;
    let canonical_scope =
        step_up::canonicalize_resource_scope(action, params.resource_scope.as_deref())?;
    let (proof, raw_token, expires_in) = step_up::verify_password_and_issue_proof(
        &ctx,
        &headers,
        &current.actor,
        current.user.token_version,
        action,
        canonical_scope.as_deref(),
        &params.current_password,
    )
    .await?;

    let step_up_cookie_name = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    let cookie = cookies::build_set_cookie(
        step_up_cookie_name,
        raw_token.expose(),
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
        expires_in,
    )?;

    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(StepUpProofResponse {
            proof_id: proof.proof_id,
            method: proof.method,
            action: proof.action,
            expires_in,
        }),
    )
        .into_response();
    response.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(response)
}

/// `POST /api/v1/me/step-up/passkey/options`: create `UV = required` WebAuthn challenge for actor.
#[debug_handler]
async fn passkey_step_up_options(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    current: CurrentUser,
    OptionalValidJson(params): OptionalValidJson<StepUpPasskeyOptionsParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::StepUpIp).await? {
        return Ok(resp);
    }
    if let Some(ref action_raw) = params.action {
        let action = step_up::StepUpAction::parse_input(action_raw)?;
        let _canonical =
            step_up::canonicalize_resource_scope(action, params.resource_scope.as_deref())?;
        let (_, _, _, allowed) = step_up::user_allowed_methods(&ctx, &current.user, action).await?;
        if !allowed.contains(&"passkey") {
            return Err(AppError::StepUpRequired {
                action: action.as_str(),
                allowed_methods: allowed,
                reason: "method_not_allowed_for_action",
            }
            .into());
        }
    }
    let res = webauthn::begin_step_up_authentication(&ctx, &current.user).await?;
    let options = serde_json::to_value(res.options)
        .map_err(|e| AppError::Internal(format!("serialize passkey step-up options: {e}")))?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(StepUpPasskeyOptionsResponse {
            challenge_id: res.challenge_id,
            options,
        })
}

/// `POST /api/v1/me/step-up/passkey/finish`: verify `UV = true` passkey assertion and mint proof.
#[debug_handler]
async fn passkey_step_up_finish(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    current: CurrentUser,
    ValidJson(params): ValidJson<StepUpPasskeyFinishParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    if let Some(resp) = http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::StepUpIp).await? {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let action = step_up::StepUpAction::parse_input(&params.action)?;
    let canonical_scope =
        step_up::canonicalize_resource_scope(action, params.resource_scope.as_deref())?;
    let (proof, raw_token, expires_in) = oidc::finish_passkey_step_up(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        action,
        canonical_scope.as_deref(),
        params.challenge_id,
        &params.credential,
    )
    .await?;

    let step_up_cookie_name = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    let cookie = cookies::build_set_cookie(
        step_up_cookie_name,
        raw_token.expose(),
        &settings.auth_session.cookie_path,
        settings.auth_session.cookie_secure,
        settings.auth_session.cookie_same_site,
        expires_in,
    )?;

    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(StepUpProofResponse {
            proof_id: proof.proof_id,
            method: proof.method,
            action: proof.action,
            expires_in,
        }),
    )
        .into_response();
    response.headers_mut().append(header::SET_COOKIE, cookie);
    Ok(response)
}

/// `POST /api/v1/me/step-up/google/start`: initiate fresh Google OIDC (`prompt=login`) step-up.
#[debug_handler]
async fn start_google_step_up(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    current: CurrentUser,
    ValidJson(params): ValidJson<StartGoogleStepUpParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::OauthStartIp).await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let action = step_up::StepUpAction::parse_input(&params.action)?;
    let canonical_scope =
        step_up::canonicalize_resource_scope(action, params.resource_scope.as_deref())?;
    let started = oidc::start_google_step_up(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        action,
        canonical_scope.as_deref(),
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
    Ok(response)
}

/// `POST /api/v1/me/password/set`: configure an initial password for a passwordless account.
#[debug_handler]
async fn set_initial_password(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    ValidJson(params): ValidJson<SetInitialPasswordParams>,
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
    let device_label = identity::parse_device_label(
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    );

    let session = identity::set_initial_password(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        &current.session.auth_method,
        device_label.as_deref(),
        &params.new_password,
        step_up_token.as_deref(),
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

/// `DELETE /api/v1/me/password`: remove the local password while preserving another sign-in factor.
#[debug_handler]
async fn remove_local_password(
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

    let session = identity::remove_local_password(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        &current.session.auth_method,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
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
        .prefix("/api/v1/me")
        .add("/security-methods", get(get_security_methods))
        .add("/step-up/status", get(get_step_up_status))
        .add("/step-up/verify", post(verify_password_step_up))
        .add("/step-up/passkey/options", post(passkey_step_up_options))
        .add("/step-up/passkey/finish", post(passkey_step_up_finish))
        .add("/step-up/google/start", post(start_google_step_up))
        .add("/password/set", post(set_initial_password))
        .add("/password", delete(remove_local_password))
}
