//! Discovery / Referral Attribution admin & co-organizer HTTP endpoints (`P2-F05`).
//!
//! Routes (protected by `StaffOrAdmin`, scoped RBAC policies, CSRF on mutations, and `Cache-Control: no-store`):
//! - `GET   /api/v1/admin/referral-codes`
//! - `POST  /api/v1/admin/referral-codes`
//! - `PATCH /api/v1/admin/referral-codes/{code_id}`
//! - `GET   /api/v1/admin/events/{event_id}/attribution`

use axum::{
    http::StatusCode,
    routing::{get, patch},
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
            single_line, single_line_nonempty_opt, single_line_opt, single_line_present, ValidJson,
            ValidQuery,
        },
    },
    services::{
        attribution::{
            self, CreateReferralCodeInput, ReferralCodeListFilter, UpdateReferralCodeInput,
        },
        http_rate_limit::{self, RateLimitScope},
    },
    views::tickets::with_no_store,
};

fn parse_uuid_param(raw: &str, field: &'static str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw)
        .map_err(|_| AppError::validation(field, "invalid_id", "Invalid identifier."))
}

fn parse_opt_uuid_param(
    raw: Option<&str>,
    field: &'static str,
) -> std::result::Result<Option<Uuid>, AppError> {
    raw.map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_param(s, field))
        .transpose()
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ReferralCodeListQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub event_id: Option<String>,
    pub is_active: Option<bool>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub partner_category: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateReferralCodeParams {
    #[serde(deserialize_with = "single_line")]
    pub code: String,
    #[serde(deserialize_with = "single_line")]
    pub label: String,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub partner_category: Option<String>,
    #[serde(default)]
    pub event_id: Option<Uuid>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateReferralCodeParams {
    #[serde(default, deserialize_with = "single_line_present")]
    pub label: Option<String>,
    #[serde(default, deserialize_with = "single_line_present")]
    pub partner_category: Option<String>,
    #[serde(default)]
    pub is_active: Option<bool>,
}

/// `GET /api/v1/admin/referral-codes`
#[debug_handler]
async fn list_referral_codes(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidQuery(query): ValidQuery<ReferralCodeListQuery>,
) -> Result<Response> {
    let event_id = parse_opt_uuid_param(query.event_id.as_deref(), "event_id")?;
    let list = attribution::list_referral_codes(
        &ctx,
        &staff.actor,
        ReferralCodeListFilter {
            event_id,
            is_active: query.is_active,
            partner_category: query.partner_category,
        },
    )
    .await?;
    format::json(list)
}

/// `POST /api/v1/admin/referral-codes`
#[debug_handler]
async fn create_referral_code(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidJson(params): ValidJson<CreateReferralCodeParams>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::ReferralCodeMutate)
            .await?
    {
        return Ok(limit_resp);
    }
    let created = attribution::create_referral_code(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        CreateReferralCodeInput {
            code: params.code,
            label: params.label,
            partner_category: params.partner_category,
            event_id: params.event_id,
            is_active: params.is_active,
        },
    )
    .await?;
    let resp = format::render().status(StatusCode::CREATED).json(created)?;
    Ok(resp)
}

/// `PATCH /api/v1/admin/referral-codes/{code_id}`
#[debug_handler]
async fn update_referral_code(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(code_id): Path<String>,
    ValidJson(params): ValidJson<UpdateReferralCodeParams>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::ReferralCodeMutate)
            .await?
    {
        return Ok(limit_resp);
    }
    let code_pid = parse_uuid_param(&code_id, "code_id")?;
    let updated = attribution::update_referral_code(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        code_pid,
        UpdateReferralCodeInput {
            label: params.label,
            partner_category: params.partner_category,
            is_active: params.is_active,
        },
    )
    .await?;
    format::json(updated)
}

/// `GET /api/v1/admin/events/{event_id}/attribution`
#[debug_handler]
async fn event_attribution(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let summary = attribution::event_attribution_summary(&ctx, &staff.actor, event_pid).await?;
    format::json(summary)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/referral-codes",
            get(list_referral_codes)
                .post(create_referral_code)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/referral-codes/{code_id}",
            patch(update_referral_code).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/attribution",
            get(event_attribution).layer(axum::middleware::map_response(with_no_store)),
        )
}
