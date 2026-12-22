//! Profile, credential, verified email change, and account closure endpoints (design 8.4, 8.19).

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::delete,
    Json as AxumJson,
};
use loco_rs::prelude::*;
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    controllers::step_up::OptionalStepUpParams,
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{
            double_option, https_required, multi_line_nonempty_double_option, normalized_email,
            single_line_double_option, single_line_nonempty_double_option,
            single_line_nonempty_opt, single_line_opt, OptionalValidJson, ValidJson,
        },
    },
    models::{
        user_avatars, user_sessions,
        users::{
            ProfilePatch, DEFAULT_SPEAKER_BIO_MAX_LENGTH, HEADLINE_MAX_LENGTH, NAME_MAX_LENGTH,
            NAME_MIN_LENGTH, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH, PROFILE_URL_MAX_LENGTH,
        },
    },
    services::{
        auth_metrics::{self, RetryEndpointMetric},
        cookies, data_export, email_ownership_policies,
        http_rate_limit::{self, RateLimitScope},
        identity,
        realtime::{self, ControlSignal},
        step_up, totp_mfa,
    },
    settings::AppSettings,
    views::{
        auth::{LoginResponse, MessageResponse, TotpEnableResponse, TotpSetupResponse},
        users::{
            ActiveSessionView, ActiveSessionsListResponse, EmailChangeRequestResponse,
            EmailOwnershipConfirmResponse, EmailOwnershipPolicyView, UserView,
        },
    },
};

const EMAIL_OWNERSHIP_REQUEST_MESSAGE: &str =
    "If the request is valid, verification instructions have been sent to the registered email address.";
const EMAIL_CHANGE_REQUEST_MESSAGE: &str =
    "Instructions to confirm the email change have been sent to the new email address.";

#[derive(Debug, Default, Deserialize)]
pub struct UpdateMeParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_double_option")]
    pub headline: Option<Option<String>>,
    #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
    pub default_speaker_bio: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_nonempty_double_option")]
    pub github_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_nonempty_double_option")]
    pub website_url: Option<Option<String>>,
    /// Profile fields (plan 2.9). Absent leaves the column alone; `null` or an empty string
    /// clears it. Shape rules live in `ProfilePatch::violations`.
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub occupation_status: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub school_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub cloud_experience_band: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub job_title: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub company_name: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub linkedin_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub facebook_url: Option<Option<String>>,
    #[serde(default)]
    pub technical_interests: Option<Vec<String>>,
    #[serde(default, deserialize_with = "crate::extractors::valid_json::present")]
    pub personalization_enabled: Option<bool>,
}

#[derive(Validate)]
struct ValidatedUpdateMe<'a> {
    #[validate(length(
        min = NAME_MIN_LENGTH,
        max = NAME_MAX_LENGTH,
        message = "The name must be between 2 and 100 characters."
    ))]
    name: Option<&'a str>,
    #[validate(length(
        min = 1,
        max = HEADLINE_MAX_LENGTH,
        message = "Tiêu đề giới thiệu không được vượt quá 160 ký tự."
    ))]
    headline: Option<&'a str>,
    #[validate(length(
        min = 1,
        max = DEFAULT_SPEAKER_BIO_MAX_LENGTH,
        message = "Tiểu sử diễn giả mặc định không được vượt quá 2000 ký tự."
    ))]
    default_speaker_bio: Option<&'a str>,
    #[validate(
        length(
            max = PROFILE_URL_MAX_LENGTH,
            message = "Liên kết GitHub không được vượt quá 512 ký tự."
        ),
        url(message = "Liên kết GitHub phải là một URL hợp lệ."),
        custom(function = "https_required")
    )]
    github_url: Option<&'a str>,
    #[validate(
        length(
            max = PROFILE_URL_MAX_LENGTH,
            message = "Liên kết trang web không được vượt quá 512 ký tự."
        ),
        url(message = "Liên kết trang web phải là một URL hợp lệ."),
        custom(function = "https_required")
    )]
    website_url: Option<&'a str>,
}

impl Validate for UpdateMeParams {
    fn validate(&self) -> std::result::Result<(), validator::ValidationErrors> {
        validator::Validate::validate(&ValidatedUpdateMe {
            name: self.name.as_deref(),
            headline: self.headline.as_ref().and_then(|v| v.as_deref()),
            default_speaker_bio: self.default_speaker_bio.as_ref().and_then(|v| v.as_deref()),
            github_url: self.github_url.as_ref().and_then(|v| v.as_deref()),
            website_url: self.website_url.as_ref().and_then(|v| v.as_deref()),
        })
    }
}

impl UpdateMeParams {
    fn profile_patch(&self) -> ProfilePatch {
        ProfilePatch {
            occupation_status: self.occupation_status.clone(),
            school_name: self.school_name.clone(),
            cloud_experience_band: self.cloud_experience_band.clone(),
            job_title: self.job_title.clone(),
            company_name: self.company_name.clone(),
            linkedin_url: self.linkedin_url.clone(),
            facebook_url: self.facebook_url.clone(),
        }
    }
}

/// No `Debug` derive: holds passwords.
#[derive(Deserialize, Validate)]
pub struct ChangePasswordParams {
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
    #[validate(length(
        min = PASSWORD_MIN_LENGTH,
        max = PASSWORD_MAX_LENGTH,
        message = "The password must be between 12 and 128 characters."
    ))]
    pub new_password: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailOwnershipConfirmParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

/// No `Debug` derive: holds the caller's optional `current_password` or `step_up_token`.
#[derive(Deserialize, Validate)]
pub struct EmailChangeRequestParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 128))]
    pub current_password: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "The email address is invalid."), length(max = 254))]
    pub new_email: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailChangeConfirmParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

/// No `Debug` derive: holds optional `current_password` / `step_up_token`.
#[derive(Default, Deserialize, Validate)]
pub struct DeactivateAccountParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 128))]
    pub current_password: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The reason must not exceed 1,000 characters."
    ))]
    pub reason: Option<String>,
}

/// No `Debug` derive: holds a TOTP code.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct EnableTotpParams {
    #[validate(length(min = 1, max = 16))]
    pub code: String,
}

/// No `Debug` derive: holds optional `current_password`/`step_up_token` and second-factor TOTP/recovery code.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct DisableTotpParams {
    #[serde(default)]
    #[validate(length(min = 1, max = 128))]
    pub current_password: Option<String>,
    #[serde(default)]
    #[validate(length(min = 1, max = 256))]
    pub step_up_token: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub recovery_code: Option<String>,
}

fn map_me_err(err: AppError) -> Result<Response> {
    if let AppError::RateLimited {
        retry_after_seconds,
    } = err
    {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            [
                (header::RETRY_AFTER, retry_after_seconds.max(1).to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            AxumJson(serde_json::json!({
                "error": err.code(),
                "description": err.description(),
                "errors": { "retry_after_seconds": retry_after_seconds },
            })),
        )
            .into_response());
    }
    Err(err.into())
}

/// `GET /api/v1/me` (#8).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
) -> Result<Response> {
    if auth_metrics::is_retry_attempt_header(&headers) {
        auth_metrics::record_retry(RetryEndpointMetric::Me);
    }
    let settings = AppSettings::get(&ctx)?;
    let view = identity::build_authenticated_user_view(
        &ctx.db,
        &current.user,
        settings.auth.email_verification_ttl_hours,
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .header("Vary", "Cookie")
        .json(view)
}

/// `PATCH /api/v1/me` (#9).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdateMeParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let patch = params.profile_patch();
    let user = identity::update_profile(
        &ctx,
        &current.actor,
        params.name,
        &patch,
        &identity::SpeakerProfilePatch {
            headline: params.headline,
            default_speaker_bio: params.default_speaker_bio,
            github_url: params.github_url,
            website_url: params.website_url,
        },
        params.technical_interests,
        params.personalization_enabled,
    )
    .await?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?;
    format::json(UserView::with_avatar_and_ttl(
        &user,
        avatar.as_ref(),
        settings.auth.email_verification_ttl_hours,
    ))
}

/// `POST /api/v1/me/password` (#10). Returns a new session; every other session is revoked.
#[debug_handler]
async fn change_password(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<ChangePasswordParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let result = identity::change_password(
        &ctx,
        &current.actor,
        current.session.id,
        &params.current_password,
        &params.new_password,
    )
    .await?;
    let body = LoginResponse::new(&result);
    Ok(cookies::session_json_response(
        &settings.auth_session,
        &result,
        &body,
    )?)
}

/// `POST /api/v1/me/email-ownership/requests` (API-58).
#[debug_handler]
async fn request_email_ownership(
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
    identity::request_email_ownership(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::ACCEPTED,
        AxumJson(MessageResponse::new(EMAIL_OWNERSHIP_REQUEST_MESSAGE)),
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

/// `POST /api/v1/me/email-ownership/confirm` (API-59).
#[debug_handler]
async fn confirm_email_ownership(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailOwnershipConfirmParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let user = identity::confirm_email_ownership(
        &ctx,
        &current.actor,
        current.user.token_version,
        &params.token,
    )
    .await?;
    format::json(EmailOwnershipConfirmResponse::from_user(&user))
}

/// `GET /api/v1/me/email-ownership-policy` (API-64).
#[debug_handler]
async fn email_ownership_policy(
    State(ctx): State<AppContext>,
    _current: CurrentUser,
) -> Result<Response> {
    let policy = email_ownership_policies::load_effective_policy(&ctx.db)
        .await
        .map_err(AppError::from)?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(EmailOwnershipPolicyView::from_policy(policy))
}

/// `POST /api/v1/me/email-change` (API-92).
#[debug_handler]
async fn request_email_change(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailChangeRequestParams>,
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
    match identity::request_email_change(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
        &params.new_email,
    )
    .await
    {
        Ok((user, avatar)) => {
            let mut response = (
                StatusCode::ACCEPTED,
                [(header::CACHE_CONTROL, "no-store")],
                AxumJson(EmailChangeRequestResponse::new(
                    EMAIL_CHANGE_REQUEST_MESSAGE,
                    UserView::with_avatar_and_ttl(
                        &user,
                        avatar.as_ref(),
                        settings.auth.email_verification_ttl_hours,
                    ),
                )),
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
        Err(err) => map_me_err(err),
    }
}

/// `POST /api/v1/me/email-change/confirm` (API-93).
#[debug_handler]
async fn confirm_email_change(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailChangeConfirmParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let result = identity::confirm_email_change(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        &params.token,
    )
    .await?;
    let body = LoginResponse::new(&result);
    Ok(cookies::session_json_response(
        &settings.auth_session,
        &result,
        &body,
    )?)
}

/// `DELETE /api/v1/me/email-change` (API-94).
#[debug_handler]
async fn cancel_email_change(
    State(ctx): State<AppContext>,
    current: CurrentUser,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let (user, avatar) =
        identity::cancel_email_change(&ctx, &current.actor, current.user.token_version).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(UserView::with_avatar_and_ttl(
            &user,
            avatar.as_ref(),
            settings.auth.email_verification_ttl_hours,
        ))
}

/// `POST /api/v1/me/deactivate` (API-95).
#[debug_handler]
async fn deactivate_account(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    OptionalValidJson(params): OptionalValidJson<DeactivateAccountParams>,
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
    identity::deactivate_account(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
        params.reason.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::OK,
        AxumJson(MessageResponse::new("account_deactivated")),
    )
        .into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    let step_up_cookie = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
    let mfa_cookie = settings
        .google_oauth
        .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure);
    let bind_cookie = settings
        .google_oauth
        .effective_bind_cookie_name(settings.auth_session.cookie_secure);
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        step_up_cookie,
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        mfa_cookie,
        &settings.auth_session,
    )?;
    cookies::attach_clear_cookie_if_present(
        &mut response,
        &headers,
        bind_cookie,
        &settings.auth_session,
    )?;
    Ok(response)
}

/// `POST /api/v1/me/mfa/totp/setup` (`API-113`).
#[debug_handler]
async fn setup_totp(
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
    let details = totp_mfa::setup_totp(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        AxumJson(TotpSetupResponse::from(details)),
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

/// `POST /api/v1/me/mfa/totp/enable` (`API-114`).
#[debug_handler]
async fn enable_totp(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<EnableTotpParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    let settings = AppSettings::get(&ctx)?;
    let result = totp_mfa::enable_totp(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        &params.code,
    )
    .await?;
    let body = TotpEnableResponse::from_result(&result);
    Ok(cookies::session_json_response(
        &settings.auth_session,
        &result.session,
        &body,
    )?)
}

/// `POST /api/v1/me/mfa/totp/disable` (`API-115`).
#[debug_handler]
async fn disable_totp(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    current: CurrentUser,
    ValidJson(params): ValidJson<DisableTotpParams>,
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
    let result = totp_mfa::disable_totp(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
        params.code.as_deref(),
        params.recovery_code.as_deref(),
    )
    .await?;
    let body = LoginResponse::new(&result);
    let mut response = cookies::session_json_response(&settings.auth_session, &result, &body)?;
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

/// `GET /api/v1/me/sessions` (`Finding 35`).
#[debug_handler]
async fn list_sessions(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let rows = user_sessions::list_active_for_user(&ctx.db, current.user.id).await?;
    let data = rows
        .iter()
        .map(|s| ActiveSessionView::from_model(s, current.session.id))
        .collect();
    format::render()
        .header("Cache-Control", "no-store")
        .json(ActiveSessionsListResponse {
            data,
            sliding_renewal_threshold_seconds: settings
                .auth_session
                .sliding_renewal_threshold_seconds,
        })
}

/// `DELETE /api/v1/me/sessions/{session_id}` (`Finding 35`).
#[debug_handler]
async fn revoke_session(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(session_id): Path<Uuid>,
) -> Result<Response> {
    if let Some(revoked_id) = user_sessions::revoke_by_pid_for_user_returning_id(
        &ctx.db,
        current.user.id,
        session_id,
        current.session.id,
    )
    .await?
    {
        realtime::publish_control(&ctx, ControlSignal::InvalidateSession(revoked_id));
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /api/v1/me/data-export` (`Finding 38`): step-up-gated personal data download.
#[debug_handler]
async fn export_personal_data(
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
    let snapshot = data_export::export_personal_data(
        &ctx,
        &current.actor,
        current.user.token_version,
        current.session.id,
        params.current_password.as_deref(),
        step_up_token.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::OK,
        [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"fcaj-personal-data-export.json\"",
            ),
        ],
        AxumJson(snapshot),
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

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me", get(show))
        .add("/me", patch(update))
        .add("/me/password", post(change_password))
        .add("/me/sessions", get(list_sessions))
        .add("/me/sessions/{session_id}", delete(revoke_session))
        .add("/me/data-export", post(export_personal_data))
        .add(
            "/me/email-ownership/requests",
            post(request_email_ownership),
        )
        .add("/me/email-ownership/confirm", post(confirm_email_ownership))
        .add("/me/email-ownership-policy", get(email_ownership_policy))
        .add("/me/email-change", post(request_email_change))
        .add("/me/email-change/confirm", post(confirm_email_change))
        .add("/me/email-change", delete(cancel_email_change))
        .add("/me/deactivate", post(deactivate_account))
        .add("/me/mfa/totp/setup", post(setup_totp))
        .add("/me/mfa/totp/enable", post(enable_totp))
        .add("/me/mfa/totp/disable", post(disable_totp))
}
