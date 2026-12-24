//! Runtime feature switches on `/admin/settings` (Addendum 2026-12-20 (1), design 4.15):
//! `GET` and `PATCH /api/v1/admin/settings/feature-switches`.
//!
//! Both routes use `RequireAdmin` and answer `Cache-Control: no-store`. The leaderboard switch
//! needs `contributions.configure` and a step-up proof (`X-Step-Up-Token` or the step-up
//! cookie); the Ink switch needs neither.

use axum::http::HeaderMap;
use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::RequireAdmin, valid_json::ValidJson},
    services::{
        cookies,
        feature_switches::{self, SwitchActor},
        step_up,
    },
    settings::AppSettings,
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateFeatureSwitchParams {
    #[serde(default)]
    pub switch: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// `GET /api/v1/admin/settings/feature-switches`.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let view = feature_switches::admin_view(&ctx, admin.user.id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `PATCH /api/v1/admin/settings/feature-switches`.
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<UpdateFeatureSwitchParams>,
) -> Result<Response> {
    let (switch, enabled) =
        feature_switches::parse_patch(params.switch.as_deref(), params.enabled)?;
    let settings = AppSettings::get(&ctx)?;
    let token = step_up::extract_step_up_token(&headers, None, &settings)?;
    let outcome = feature_switches::update(
        &ctx,
        SwitchActor {
            user_id: admin.user.id,
            token_version: admin.user.token_version,
            session_id: admin.session.id,
            step_up_token: token.as_deref(),
        },
        switch,
        enabled,
    )
    .await?;
    let mut response = format::render()
        .header("Cache-Control", "no-store")
        .json(outcome.view)?;
    if outcome.proof_consumed {
        let cookie = settings
            .google_oauth
            .effective_step_up_cookie_name(settings.auth_session.cookie_secure);
        cookies::attach_clear_cookie_if_present(
            &mut response,
            &headers,
            cookie,
            &settings.auth_session,
        )?;
    }
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/settings")
        .add("/feature-switches", get(show).patch(update))
}
