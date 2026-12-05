//! HTTP controllers for Pre-Event Lab / Setup Checklists (`P2-F03`).
//!
//! Public & Participant routes (`/api/v1/events/...`):
//! - `GET /api/v1/events/{event_id}/lab-checklist` (`OptionalUser`)
//! - `PUT /api/v1/events/{event_id}/lab-checklist/items/{item_id}/progress` (`CurrentUser`, rate-limited)
//!
//! Organizer / Admin routes (`/api/v1/admin/...`):
//! - `GET  /api/v1/admin/events/{event_id}/lab-checklist` (`StaffOrAdmin`)
//! - `PUT  /api/v1/admin/events/{event_id}/lab-checklist` (`StaffOrAdmin`)
//! - `POST /api/v1/admin/events/{event_id}/lab-checklist/apply-template` (`StaffOrAdmin`)
//! - `GET  /api/v1/admin/lab-checklist-templates` (`StaffOrAdmin`)
//! - `POST /api/v1/admin/lab-checklist-templates` (`StaffOrAdmin`)
//! - `PUT  /api/v1/admin/lab-checklist-templates/{template_id}` (`StaffOrAdmin`)
//! - `POST /api/v1/admin/lab-checklist-templates/{template_id}/archive` (`RequireAdmin`)

use axum::{
    http::StatusCode,
    routing::{get, post},
};
use loco_rs::prelude::{debug_handler, format, AppContext, Path, Response, Result, Routes, State};

use crate::{
    extractors::{
        current_user::{CurrentUser, OptionalUser, RequireAdmin, StaffOrAdmin},
        valid_json::ValidJson,
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        lab_checklists,
    },
    views::{
        lab_checklists::{
            ApplyLabChecklistTemplateRequest, CreateLabChecklistTemplateRequest,
            LabChecklistTemplateListResponse, ReplaceEventLabChecklistRequest,
            ToggleLabChecklistProgressRequest, UpdateLabChecklistTemplateRequest,
        },
        tickets::with_no_store,
    },
};

/// `GET /api/v1/events/{event_id}/lab-checklist`
#[debug_handler]
async fn get_event_checklist(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view = lab_checklists::get_event_lab_checklist(
        &ctx,
        viewer.as_ref().map(|u| &u.actor),
        &event_id,
    )
    .await?;
    format::json(view)
}

/// `PUT /api/v1/events/{event_id}/lab-checklist/items/{item_id}/progress`
#[debug_handler]
async fn toggle_item_progress(
    State(ctx): State<AppContext>,
    CurrentUser(user): CurrentUser,
    Path((event_id, item_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ToggleLabChecklistProgressRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, user.actor.id, RateLimitScope::LabChecklistToggle)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = lab_checklists::toggle_participant_progress(
        &ctx,
        &user.actor,
        &event_id,
        &item_id,
        params.completed,
    )
    .await?;
    format::json(view)
}

/// `GET /api/v1/admin/events/{event_id}/lab-checklist`
#[debug_handler]
async fn admin_get_event_checklist(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view =
        lab_checklists::get_admin_event_lab_checklist(&ctx, &staff.actor, &event_id).await?;
    format::json(view)
}

/// `PUT /api/v1/admin/events/{event_id}/lab-checklist`
#[debug_handler]
async fn admin_replace_event_checklist(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ReplaceEventLabChecklistRequest>,
) -> Result<Response> {
    let view = lab_checklists::replace_event_lab_checklist(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        params,
    )
    .await?;
    format::json(view)
}

/// `POST /api/v1/admin/events/{event_id}/lab-checklist/apply-template`
#[debug_handler]
async fn admin_apply_template(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ApplyLabChecklistTemplateRequest>,
) -> Result<Response> {
    let view = lab_checklists::apply_template_to_event(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &event_id,
        params,
    )
    .await?;
    format::json(view)
}

/// `GET /api/v1/admin/lab-checklist-templates`
#[debug_handler]
async fn admin_list_templates(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
) -> Result<Response> {
    let data = lab_checklists::list_templates(&ctx, &staff.actor).await?;
    format::json(LabChecklistTemplateListResponse { data })
}

/// `POST /api/v1/admin/lab-checklist-templates`
#[debug_handler]
async fn admin_create_template(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    ValidJson(params): ValidJson<CreateLabChecklistTemplateRequest>,
) -> Result<Response> {
    let view = lab_checklists::create_template(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        params,
    )
    .await?;
    format::render().status(StatusCode::CREATED).json(view)
}

/// `PUT /api/v1/admin/lab-checklist-templates/{template_id}`
#[debug_handler]
async fn admin_update_template(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(template_id): Path<String>,
    ValidJson(params): ValidJson<UpdateLabChecklistTemplateRequest>,
) -> Result<Response> {
    let view = lab_checklists::update_template(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        &template_id,
        params,
    )
    .await?;
    format::json(view)
}

/// `POST /api/v1/admin/lab-checklist-templates/{template_id}/archive`
#[debug_handler]
async fn admin_archive_template(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(template_id): Path<String>,
) -> Result<Response> {
    let view = lab_checklists::archive_template(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        &template_id,
    )
    .await?;
    format::json(view)
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add(
            "/{event_id}/lab-checklist",
            get(get_event_checklist).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/lab-checklist/items/{item_id}/progress",
            axum::routing::put(toggle_item_progress)
                .layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/events/{event_id}/lab-checklist",
            get(admin_get_event_checklist)
                .put(admin_replace_event_checklist)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/lab-checklist/apply-template",
            post(admin_apply_template).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/lab-checklist-templates",
            get(admin_list_templates)
                .post(admin_create_template)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/lab-checklist-templates/{template_id}",
            axum::routing::put(admin_update_template)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/lab-checklist-templates/{template_id}/archive",
            post(admin_archive_template).layer(axum::middleware::map_response(with_no_store)),
        )
}
