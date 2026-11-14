//! Notification preferences #11 to #13 (design 8.4). Handlers parse, call
//! `services::notification_preferences` and render.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::CurrentUser, valid_json::ValidJson},
    services::notification_preferences,
    views::notifications::{PreferencesResponse, UnsubscribeView},
};

/// One entry of the `PUT` body. A missing or non-boolean field is `invalid_request`; the type
/// itself is checked against the catalogue by the service (`validation_failed`).
#[derive(Debug, Deserialize)]
pub struct PreferenceInput {
    #[serde(rename = "type")]
    pub notification_type: String,
    pub email_enabled: bool,
}

#[derive(Debug, Deserialize, Validate)]
pub struct UpdatePreferencesParams {
    pub preferences: Vec<PreferenceInput>,
}

/// No `Debug` derive: the token is a credential.
#[derive(Deserialize, Validate)]
pub struct UnsubscribeParams {
    pub token: String,
}

/// `GET /api/v1/me/notification-preferences` (#11).
#[debug_handler]
async fn show(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let states = notification_preferences::list(&ctx, current.user.id).await?;
    format::json(PreferencesResponse::new(&states))
}

/// `PUT /api/v1/me/notification-preferences` (#12).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdatePreferencesParams>,
) -> Result<Response> {
    let changes: Vec<(String, bool)> = params
        .preferences
        .into_iter()
        .map(|p| (p.notification_type, p.email_enabled))
        .collect();
    let states = notification_preferences::update(&ctx, current.user.id, &changes).await?;
    format::json(PreferencesResponse::new(&states))
}

/// `POST /api/v1/notification-preferences/unsubscribe` (#13). Public: the token is the credential.
#[debug_handler]
async fn unsubscribe(
    State(ctx): State<AppContext>,
    ValidJson(params): ValidJson<UnsubscribeParams>,
) -> Result<Response> {
    let kind = notification_preferences::unsubscribe(&ctx, &params.token).await?;
    format::json(UnsubscribeView::new(kind))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me/notification-preferences", get(show).put(update))
        .add("/notification-preferences/unsubscribe", post(unsubscribe))
}
