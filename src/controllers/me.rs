//! Profile, credential, verified email change, and account closure endpoints (design 8.4, 8.19).

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
    routing::delete,
    Json as AxumJson,
};
use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{
            normalized_email, single_line_double_option, single_line_nonempty_opt, single_line_opt,
            ValidJson,
        },
    },
    models::{
        user_avatars,
        users::{
            ProfilePatch, NAME_MAX_LENGTH, NAME_MIN_LENGTH, PASSWORD_MAX_LENGTH,
            PASSWORD_MIN_LENGTH,
        },
    },
    services::{cookies, email_ownership_policies, identity},
    settings::AppSettings,
    views::{
        auth::{LoginResponse, MessageResponse},
        users::{
            EmailChangeRequestResponse, EmailOwnershipConfirmResponse, EmailOwnershipPolicyView,
            UserView,
        },
    },
};

const EMAIL_OWNERSHIP_REQUEST_MESSAGE: &str =
    "If the request is valid, verification instructions have been sent to the registered email address.";
const EMAIL_CHANGE_REQUEST_MESSAGE: &str =
    "Instructions to confirm the email change have been sent to the new email address.";

#[derive(Deserialize, Validate)]
pub struct UpdateMeParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = NAME_MIN_LENGTH,
        max = NAME_MAX_LENGTH,
        message = "The name must be between 2 and 100 characters."
    ))]
    pub name: Option<String>,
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
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub linkedin_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub facebook_url: Option<Option<String>>,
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

/// No `Debug` derive: holds the caller's current password.
#[derive(Deserialize, Validate)]
pub struct EmailOwnershipRequestParams {
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailOwnershipConfirmParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

/// No `Debug` derive: holds the caller's current password.
#[derive(Deserialize, Validate)]
pub struct EmailChangeRequestParams {
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "The email address is invalid."), length(max = 254))]
    pub new_email: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailChangeConfirmParams {
    #[validate(length(min = 1, max = 256))]
    pub token: String,
}

/// No `Debug` derive: holds the caller's current password.
#[derive(Deserialize, Validate)]
pub struct DeactivateAccountParams {
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The reason must not exceed 1,000 characters."
    ))]
    pub reason: Option<String>,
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
async fn show(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, current.user.id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(UserView::with_avatar_and_ttl(
            &current.user,
            avatar.as_ref(),
            settings.auth.email_verification_ttl_hours,
        ))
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
    let user = identity::update_profile(&ctx, &current.actor, params.name, &patch).await?;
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
    let settings = AppSettings::get(&ctx)?;
    let result = identity::change_password(
        &ctx,
        &current.actor,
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
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailOwnershipRequestParams>,
) -> Result<Response> {
    identity::request_email_ownership(
        &ctx,
        &current.actor,
        current.user.token_version,
        &params.current_password,
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(MessageResponse::new(EMAIL_OWNERSHIP_REQUEST_MESSAGE)),
    )
        .into_response())
}

/// `POST /api/v1/me/email-ownership/confirm` (API-59).
#[debug_handler]
async fn confirm_email_ownership(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailOwnershipConfirmParams>,
) -> Result<Response> {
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
    current: CurrentUser,
    ValidJson(params): ValidJson<EmailChangeRequestParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    match identity::request_email_change(
        &ctx,
        &current.actor,
        current.user.token_version,
        &params.current_password,
        &params.new_email,
    )
    .await
    {
        Ok((user, avatar)) => Ok((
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
            .into_response()),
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
    let settings = AppSettings::get(&ctx)?;
    let result = identity::confirm_email_change(
        &ctx,
        &current.actor,
        current.user.token_version,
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
    current: CurrentUser,
    ValidJson(params): ValidJson<DeactivateAccountParams>,
) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    identity::deactivate_account(
        &ctx,
        &current.actor,
        current.user.token_version,
        &params.current_password,
        params.reason.as_deref(),
    )
    .await?;
    let mut response = (
        StatusCode::OK,
        AxumJson(MessageResponse::new("account_deactivated")),
    )
        .into_response();
    cookies::attach_clear_session_cookie(&mut response, &settings.auth_session)?;
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me", get(show))
        .add("/me", patch(update))
        .add("/me/password", post(change_password))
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
}
