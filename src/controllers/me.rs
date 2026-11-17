//! Profile endpoints #8 to #10 (design 8.4).

use axum::{http::StatusCode, Json as AxumJson};
use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{single_line_opt, ValidJson},
    },
    models::{
        user_avatars,
        users::{NAME_MAX_LENGTH, NAME_MIN_LENGTH, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    },
    services::{email_ownership_policies, identity},
    views::{
        auth::{LoginResponse, MessageResponse},
        users::{EmailOwnershipConfirmResponse, EmailOwnershipPolicyView, UserView},
    },
};

const EMAIL_OWNERSHIP_REQUEST_MESSAGE: &str =
    "Nếu yêu cầu hợp lệ, hướng dẫn xác minh sẽ được gửi tới email đã đăng ký.";

#[derive(Deserialize, Validate)]
pub struct UpdateMeParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = NAME_MIN_LENGTH,
        max = NAME_MAX_LENGTH,
        message = "Tên phải từ 2 đến 100 ký tự."
    ))]
    pub name: Option<String>,
}

/// No `Debug` derive: holds passwords.
#[derive(Deserialize, Validate)]
pub struct ChangePasswordParams {
    #[validate(length(min = 1, max = 128))]
    pub current_password: String,
    #[validate(length(
        min = PASSWORD_MIN_LENGTH,
        max = PASSWORD_MAX_LENGTH,
        message = "Mật khẩu phải từ 12 đến 128 ký tự."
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

/// `GET /api/v1/me` (#8).
#[debug_handler]
async fn show(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, current.user.id).await?;
    format::json(UserView::with_avatar(&current.user, avatar.as_ref()))
}

/// `PATCH /api/v1/me` (#9).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdateMeParams>,
) -> Result<Response> {
    let user = identity::update_profile(&ctx, &current.actor, params.name).await?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?;
    format::json(UserView::with_avatar(&user, avatar.as_ref()))
}

/// `POST /api/v1/me/password` (#10). Returns a new session; every other session is revoked.
#[debug_handler]
async fn change_password(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<ChangePasswordParams>,
) -> Result<Response> {
    let result = identity::change_password(
        &ctx,
        &current.actor,
        &params.current_password,
        &params.new_password,
    )
    .await?;
    format::json(LoginResponse::new(&result))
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
}
