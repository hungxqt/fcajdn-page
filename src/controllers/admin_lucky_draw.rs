//! Organizer Lucky Draw / Swag Picker HTTP endpoints (`P1-F03`).
//!
//! Routes (all protected by `StaffOrAdmin`, `policies::can_manage_lucky_draw`, CSRF, and
//! `Cache-Control: no-store`):
//! - `GET    /api/v1/admin/events/{event_id}/lucky-draw`
//! - `POST   /api/v1/admin/events/{event_id}/lucky-draw/prizes`
//! - `PATCH  /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}`
//! - `DELETE /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}`
//! - `POST   /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}/draw`
//! - `POST   /api/v1/admin/events/{event_id}/lucky-draw/winners/{winner_id}/claim`
//! - `POST   /api/v1/admin/events/{event_id}/lucky-draw/winners/{winner_id}/forfeit`

use axum::{
    http::StatusCode,
    routing::{get, patch, post},
};
use loco_rs::prelude::{debug_handler, format, AppContext, Path, Response, Result, Routes, State};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::StaffOrAdmin,
        valid_json::{
            single_line, single_line_nonempty_double_option, single_line_nonempty_opt,
            single_line_present, OptionalValidJson, ValidJson,
        },
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        lucky_draw::{
            self, CreatePrizeInput, ExecuteDrawInput, ForfeitWinnerInput, UpdatePrizeInput,
        },
    },
    views::tickets::with_no_store,
};

const fn default_true() -> bool {
    true
}

const fn default_quantity() -> i32 {
    1
}

const fn default_draw_count() -> u32 {
    1
}

fn parse_uuid_param(raw: &str, field: &'static str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw)
        .map_err(|_| AppError::validation(field, "invalid_id", "Invalid identifier."))
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreatePrizeParams {
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub description: Option<String>,
    #[serde(default = "default_quantity")]
    #[validate(range(min = 1, max = 100, message = "quantity must be between 1 and 100."))]
    pub quantity: i32,
    #[serde(default)]
    #[validate(range(
        min = 0,
        max = 10000,
        message = "display_order must be between 0 and 10000."
    ))]
    pub display_order: i32,
    #[serde(default = "default_true")]
    pub exclude_staff: bool,
    #[serde(default)]
    pub exclude_speakers: bool,
    #[serde(default = "default_true")]
    pub exclude_prior_event_winners: bool,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdatePrizeParams {
    #[serde(default, deserialize_with = "single_line_present")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_double_option")]
    pub description: Option<Option<String>>,
    #[validate(range(min = 1, max = 100, message = "quantity must be between 1 and 100."))]
    pub quantity: Option<i32>,
    #[validate(range(
        min = 0,
        max = 10000,
        message = "display_order must be between 0 and 10000."
    ))]
    pub display_order: Option<i32>,
    pub exclude_staff: Option<bool>,
    pub exclude_speakers: Option<bool>,
    pub exclude_prior_event_winners: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ExecuteDrawParams {
    pub draw_request_id: Uuid,
    #[serde(default = "default_draw_count")]
    #[validate(range(min = 1, max = 10, message = "count must be between 1 and 10."))]
    pub count: u32,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ClaimWinnerParams {}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ForfeitWinnerParams {
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub reason: Option<String>,
    #[serde(default)]
    pub redraw_immediately: bool,
    pub redraw_request_id: Option<Uuid>,
}

async fn check_mutate_rate_limit(
    ctx: &AppContext,
    actor_id: i64,
) -> std::result::Result<Option<Response>, AppError> {
    http_rate_limit::check_user_scope(ctx, actor_id, RateLimitScope::LuckyDrawMutate).await
}

/// `GET /api/v1/admin/events/{event_id}/lucky-draw`
#[debug_handler]
async fn overview(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let view = lucky_draw::get_event_draw_state(&ctx, &staff.actor, event_pid).await?;
    format::json(view)
}

/// `POST /api/v1/admin/events/{event_id}/lucky-draw/prizes`
#[debug_handler]
async fn create_prize(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreatePrizeParams>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let created = lucky_draw::create_prize(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        CreatePrizeInput {
            title: params.title,
            description: params.description,
            quantity: params.quantity,
            display_order: params.display_order,
            exclude_staff: params.exclude_staff,
            exclude_speakers: params.exclude_speakers,
            exclude_prior_event_winners: params.exclude_prior_event_winners,
        },
    )
    .await?;
    format::render().status(StatusCode::CREATED).json(created)
}

/// `PATCH /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}`
#[debug_handler]
async fn update_prize(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, prize_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdatePrizeParams>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let prize_pid = parse_uuid_param(&prize_id, "prize_id")?;
    let updated = lucky_draw::update_prize(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        prize_pid,
        UpdatePrizeInput {
            title: params.title,
            description: params.description,
            quantity: params.quantity,
            display_order: params.display_order,
            exclude_staff: params.exclude_staff,
            exclude_speakers: params.exclude_speakers,
            exclude_prior_event_winners: params.exclude_prior_event_winners,
        },
    )
    .await?;
    format::json(updated)
}

/// `DELETE /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}`
#[debug_handler]
async fn archive_prize(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, prize_id)): Path<(String, String)>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let prize_pid = parse_uuid_param(&prize_id, "prize_id")?;
    lucky_draw::archive_prize(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        prize_pid,
    )
    .await?;
    format::render().status(StatusCode::NO_CONTENT).empty()
}

/// `POST /api/v1/admin/events/{event_id}/lucky-draw/prizes/{prize_id}/draw`
#[debug_handler]
async fn draw(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, prize_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ExecuteDrawParams>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let prize_pid = parse_uuid_param(&prize_id, "prize_id")?;
    let result = lucky_draw::execute_draw(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        prize_pid,
        ExecuteDrawInput {
            draw_request_id: params.draw_request_id,
            count: params.count,
        },
    )
    .await?;
    let status = if result.idempotent_replay {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    format::render().status(status).json(result)
}

/// `POST /api/v1/admin/events/{event_id}/lucky-draw/winners/{winner_id}/claim`
#[debug_handler]
async fn claim_winner(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, winner_id)): Path<(String, String)>,
    OptionalValidJson(_params): OptionalValidJson<ClaimWinnerParams>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let winner_pid = parse_uuid_param(&winner_id, "winner_id")?;
    let view = lucky_draw::mark_winner_claimed(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        winner_pid,
    )
    .await?;
    format::json(view)
}

/// `POST /api/v1/admin/events/{event_id}/lucky-draw/winners/{winner_id}/forfeit`
#[debug_handler]
async fn forfeit_winner(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, winner_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ForfeitWinnerParams>,
) -> Result<Response> {
    if let Some(limit_resp) = check_mutate_rate_limit(&ctx, staff.actor.id).await? {
        return Ok(limit_resp);
    }
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let winner_pid = parse_uuid_param(&winner_id, "winner_id")?;
    let res = lucky_draw::forfeit_winner(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        winner_pid,
        ForfeitWinnerInput {
            reason: params.reason,
            redraw_immediately: params.redraw_immediately,
            redraw_request_id: params.redraw_request_id,
        },
    )
    .await?;
    format::json(res)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/lucky-draw",
            get(overview).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lucky-draw/prizes",
            post(create_prize).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lucky-draw/prizes/{prize_id}",
            patch(update_prize)
                .delete(archive_prize)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lucky-draw/prizes/{prize_id}/draw",
            post(draw).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lucky-draw/winners/{winner_id}/claim",
            post(claim_winner).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lucky-draw/winners/{winner_id}/forfeit",
            post(forfeit_winner).layer(axum::middleware::map_response(with_no_store)),
        )
}
