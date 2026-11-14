//! Profile endpoints #8 to #10 (design 8.4).

use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        valid_json::{single_line_opt, ValidJson},
    },
    models::users::{NAME_MAX_LENGTH, NAME_MIN_LENGTH, PASSWORD_MAX_LENGTH, PASSWORD_MIN_LENGTH},
    services::identity,
    views::{auth::LoginResponse, users::UserView},
};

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

/// `GET /api/v1/me` (#8).
#[debug_handler]
async fn show(State(_ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    format::json(UserView::new(&current.user))
}

/// `PATCH /api/v1/me` (#9).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdateMeParams>,
) -> Result<Response> {
    let user = identity::update_profile(&ctx, &current.actor, params.name).await?;
    format::json(UserView::new(&user))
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

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me", get(show))
        .add("/me", patch(update))
        .add("/me/password", post(change_password))
}
