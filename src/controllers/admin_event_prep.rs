//! Organizer Event Prep Checklist (`P3-F04`) REST endpoints.
//!
//! Template endpoints (`/api/v1/admin/prep-templates*`):
//! - `GET   /api/v1/admin/prep-templates`
//! - `POST  /api/v1/admin/prep-templates` (`RequireAdmin`)
//! - `GET   /api/v1/admin/prep-templates/{template_id}`
//! - `PUT   /api/v1/admin/prep-templates/{template_id}` (`RequireAdmin`)
//! - `PATCH /api/v1/admin/prep-templates/{template_id}/archive` (`RequireAdmin`)
//!
//! Event prep task endpoints (`/api/v1/admin/events/{event_id}/prep-tasks*`):
//! - `GET    /api/v1/admin/events/{event_id}/prep-tasks`
//! - `POST   /api/v1/admin/events/{event_id}/prep-tasks/apply-template`
//! - `POST   /api/v1/admin/events/{event_id}/prep-tasks`
//! - `PATCH  /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`
//! - `PUT    /api/v1/admin/events/{event_id}/prep-tasks/order`
//! - `DELETE /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`

use axum::{
    http::StatusCode,
    response::IntoResponse,
    routing::{get, patch, post, put},
};
use loco_rs::prelude::{
    debug_handler, format, AppContext, Path, Query, Response, Result, Routes, State,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        valid_json::ValidJson,
    },
    services::{
        event_prep,
        http_rate_limit::{self, RateLimitScope},
    },
    views::{
        event_prep::{
            ApplyPrepTemplateRequest, ArchivePrepTemplateRequest, CreatePrepTaskRequest,
            CreatePrepTemplateRequest, ReorderPrepTasksRequest, UpdatePrepTaskRequest,
            UpdatePrepTemplateRequest,
        },
        tickets::with_no_store,
    },
};

#[derive(Debug, Default, Deserialize)]
struct ListPrepTemplatesQuery {
    #[serde(default)]
    include_archived: bool,
}

fn parse_uuid_param(raw: &str, field: &'static str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim())
        .map_err(|_| AppError::validation(field, "invalid_id", "Invalid identifier."))
}

/// `GET /api/v1/admin/prep-templates`
#[debug_handler]
async fn list_prep_templates(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Query(query): Query<ListPrepTemplatesQuery>,
) -> Result<Response> {
    let view =
        event_prep::list_prep_templates(&ctx, &staff.actor, query.include_archived).await?;
    format::json(view)
}

/// `POST /api/v1/admin/prep-templates`
#[debug_handler]
async fn create_prep_template(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<CreatePrepTemplateRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = event_prep::create_prep_template(&ctx, &admin.actor, params).await?;
    format::render().status(StatusCode::CREATED).json(view)
}

/// `GET /api/v1/admin/prep-templates/{template_id}`
#[debug_handler]
async fn get_prep_template(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(template_id): Path<String>,
) -> Result<Response> {
    let template_pid = parse_uuid_param(&template_id, "template_id")?;
    let view = event_prep::get_prep_template(&ctx, &staff.actor, template_pid).await?;
    format::json(view)
}

/// `PUT /api/v1/admin/prep-templates/{template_id}`
#[debug_handler]
async fn update_prep_template(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(template_id): Path<String>,
    ValidJson(params): ValidJson<UpdatePrepTemplateRequest>,
) -> Result<Response> {
    let template_pid = parse_uuid_param(&template_id, "template_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view =
        event_prep::update_prep_template(&ctx, &admin.actor, template_pid, params).await?;
    format::json(view)
}

/// `PATCH /api/v1/admin/prep-templates/{template_id}/archive`
#[debug_handler]
async fn archive_prep_template(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(template_id): Path<String>,
    ValidJson(params): ValidJson<ArchivePrepTemplateRequest>,
) -> Result<Response> {
    let template_pid = parse_uuid_param(&template_id, "template_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = event_prep::set_prep_template_archived(
        &ctx,
        &admin.actor,
        template_pid,
        params.is_archived,
    )
    .await?;
    format::json(view)
}

/// `GET /api/v1/admin/events/{event_id}/prep-tasks`
#[debug_handler]
async fn get_event_prep_checklist(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let view = event_prep::get_event_prep_checklist(&ctx, &staff.actor, event_pid).await?;
    format::json(view)
}

/// `POST /api/v1/admin/events/{event_id}/prep-tasks/apply-template`
#[debug_handler]
async fn apply_prep_template(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ApplyPrepTemplateRequest>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = event_prep::apply_prep_template(&ctx, &staff.actor, event_pid, params).await?;
    format::render().status(StatusCode::CREATED).json(view)
}

/// `POST /api/v1/admin/events/{event_id}/prep-tasks`
#[debug_handler]
async fn create_prep_task(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreatePrepTaskRequest>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = event_prep::create_prep_task(&ctx, &staff.actor, event_pid, params).await?;
    format::render().status(StatusCode::CREATED).json(view)
}

/// `PATCH /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`
#[debug_handler]
async fn update_prep_task(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, task_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdatePrepTaskRequest>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let task_pid = parse_uuid_param(&task_id, "task_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view =
        event_prep::update_prep_task(&ctx, &staff.actor, event_pid, task_pid, params).await?;
    format::json(view)
}

/// `PUT /api/v1/admin/events/{event_id}/prep-tasks/order`
#[debug_handler]
async fn reorder_prep_tasks(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ReorderPrepTasksRequest>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let view = event_prep::reorder_prep_tasks(&ctx, &staff.actor, event_pid, params).await?;
    format::json(view)
}

/// `DELETE /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`
#[debug_handler]
async fn delete_prep_task(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, task_id)): Path<(String, String)>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let task_pid = parse_uuid_param(&task_id, "task_id")?;
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    event_prep::delete_prep_task(&ctx, &staff.actor, event_pid, task_pid).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/prep-templates",
            get(list_prep_templates)
                .post(create_prep_template)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/prep-templates/{template_id}",
            get(get_prep_template)
                .put(update_prep_template)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/prep-templates/{template_id}/archive",
            patch(archive_prep_template).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/prep-tasks",
            get(get_event_prep_checklist)
                .post(create_prep_task)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/prep-tasks/apply-template",
            post(apply_prep_template).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/prep-tasks/order",
            put(reorder_prep_tasks).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/prep-tasks/{task_id}",
            patch(update_prep_task)
                .delete(delete_prep_task)
                .layer(axum::middleware::map_response(with_no_store)),
        )
}
