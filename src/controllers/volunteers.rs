//! Public, member, and organizer HTTP endpoints for Event Volunteer Management (`P4-F04`).
//!
//! Public & Member endpoints:
//! - `GET    /api/v1/events/{event_id}/volunteer-roles`
//! - `POST   /api/v1/events/{event_id}/volunteer-applications`
//! - `DELETE /api/v1/events/{event_id}/volunteer-assignments/me`
//! - `GET    /api/v1/me/volunteer-assignments`
//!
//! Organizer / Admin endpoints (Admin or assigned email-verified `co_organizer`):
//! - `GET    /api/v1/admin/events/{event_id}/volunteer-roles`
//! - `POST   /api/v1/admin/events/{event_id}/volunteer-roles`
//! - `PATCH  /{event_id}/volunteer-roles/{role_id}` -> `/api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`
//! - `DELETE /{event_id}/volunteer-roles/{role_id}` -> `/api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`
//! - `GET    /api/v1/admin/events/{event_id}/volunteer-assignments`
//! - `POST   /api/v1/admin/events/{event_id}/volunteer-assignments/{assignment_id}/review`
//! - `POST   /api/v1/admin/events/{event_id}/volunteer-assignments/{assignment_id}/complete`
//! - `POST   /api/v1/admin/events/{event_id}/volunteer-assignments/batch-complete`

use axum::{
    http::StatusCode,
    response::IntoResponse,
    routing::{delete, get, patch, post},
};
use loco_rs::prelude::{debug_handler, format, AppContext, Path, Response, Result, Routes, State};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser, StaffOrAdmin},
        listing::PageParams,
        valid_json::{single_line_opt, OptionalValidJson, ValidJson, ValidQuery},
    },
    models::event_volunteer_assignments::{VolunteerAssignmentStatus, VolunteerCompletionOutcome},
    services::{
        http_rate_limit::{self, RateLimitScope},
        volunteers::{
            self, AdminVolunteerAssignmentsFilter, CreateVolunteerRoleInput,
            UpdateVolunteerRoleInput,
        },
    },
    views::{
        common::ListResponse,
        tickets::with_no_store,
        volunteers::{
            AdminVolunteerAssignmentView, AdminVolunteerRoleView, AdminVolunteerRolesListResponse,
            ApplyVolunteerRequest, BatchCompleteVolunteerAssignmentsRequest,
            BatchVolunteerCompletionResponse, CompleteVolunteerAssignmentRequest,
            CreateVolunteerRoleRequest, MyVolunteerAssignmentView, PublicVolunteerRolesResponse,
            ReviewVolunteerAssignmentRequest, UpdateVolunteerRoleRequest, VolunteerAssignmentView,
        },
    },
};

#[derive(Debug, Default, Deserialize, Validate)]
struct MyVolunteerAssignmentsQuery {
    #[serde(flatten)]
    #[validate(nested)]
    page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct AdminVolunteerAssignmentsQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    role_id: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    page: PageParams,
}

/// `GET /api/v1/events/{event_id}/volunteer-roles`
#[debug_handler]
async fn list_public_roles(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = Uuid::parse_str(event_id.trim()).map_err(|_| AppError::NotFound)?;
    let actor = viewer.as_ref().map(|c| &c.actor);
    let result = volunteers::list_public_roles(&ctx, actor, &event_id).await?;
    let view = PublicVolunteerRolesResponse::try_from_result(event_pid, result)?;
    format::json(view)
}

/// `POST /api/v1/events/{event_id}/volunteer-applications`
#[debug_handler]
async fn apply(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ApplyVolunteerRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::VolunteerApply)
            .await?
    {
        return Ok(limit_resp);
    }
    let hydrated = volunteers::apply_for_volunteer_role(
        &ctx,
        &current.actor,
        &event_id,
        &params.role_id.to_string(),
        params.motivation.as_deref(),
    )
    .await?;
    let view = VolunteerAssignmentView::try_from_hydrated(&hydrated)?;
    format::render().status(StatusCode::CREATED).json(view)
}

/// `DELETE /api/v1/events/{event_id}/volunteer-assignments/me`
#[debug_handler]
async fn withdraw(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let hydrated = volunteers::withdraw_my_assignment(&ctx, &current.actor, &event_id).await?;
    let view = VolunteerAssignmentView::try_from_hydrated(&hydrated)?;
    format::json(view)
}

/// `GET /api/v1/me/volunteer-assignments`
#[debug_handler]
async fn list_my_assignments(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<MyVolunteerAssignmentsQuery>,
) -> Result<Response> {
    let page = volunteers::list_my_assignments(&ctx, &current.actor, &query.page).await?;
    let mut data = Vec::with_capacity(page.page.len());
    for item in &page.page {
        data.push(MyVolunteerAssignmentView::try_from_hydrated(item)?);
    }
    format::json(ListResponse {
        data,
        meta: page.meta,
    })
}

/// `GET /api/v1/admin/events/{event_id}/volunteer-roles`
#[debug_handler]
async fn list_admin_roles(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = Uuid::parse_str(event_id.trim()).map_err(|_| AppError::NotFound)?;
    let roles = volunteers::list_admin_roles(&ctx, &staff.actor, &event_id).await?;
    let data = roles
        .iter()
        .map(|r| AdminVolunteerRoleView::from_metrics(event_pid, r))
        .collect();
    format::json(AdminVolunteerRolesListResponse { data })
}

/// `POST /api/v1/admin/events/{event_id}/volunteer-roles`
#[debug_handler]
async fn create_role(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreateVolunteerRoleRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let event_pid = Uuid::parse_str(event_id.trim()).map_err(|_| AppError::NotFound)?;
    let created = volunteers::create_role(
        &ctx,
        &staff.actor,
        &event_id,
        CreateVolunteerRoleInput {
            title: params.title,
            description: params.description.unwrap_or_default(),
            capacity: params.capacity,
            display_order: params.display_order.unwrap_or(0),
        },
    )
    .await?;
    format::render()
        .status(StatusCode::CREATED)
        .json(AdminVolunteerRoleView::from_metrics(event_pid, &created))
}

/// `PATCH /api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`
#[debug_handler]
async fn update_role(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, role_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdateVolunteerRoleRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let event_pid = Uuid::parse_str(event_id.trim()).map_err(|_| AppError::NotFound)?;
    let updated = volunteers::update_role(
        &ctx,
        &staff.actor,
        &event_id,
        &role_id,
        UpdateVolunteerRoleInput {
            title: params.title,
            description: params.description,
            capacity: params.capacity,
            status: params.status,
            display_order: params.display_order,
        },
    )
    .await?;
    format::json(AdminVolunteerRoleView::from_metrics(event_pid, &updated))
}

/// `DELETE /api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`
#[debug_handler]
async fn archive_role(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, role_id)): Path<(String, String)>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    volunteers::archive_role(&ctx, &staff.actor, &event_id, &role_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /api/v1/admin/events/{event_id}/volunteer-assignments`
#[debug_handler]
async fn list_admin_assignments(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AdminVolunteerAssignmentsQuery>,
) -> Result<Response> {
    let status = query
        .status
        .as_deref()
        .map(VolunteerAssignmentStatus::parse_filter)
        .transpose()?;
    let role_pid = query
        .role_id
        .as_deref()
        .map(|raw| {
            Uuid::parse_str(raw.trim()).map_err(|_| {
                AppError::validation("role_id", "invalid_id", "Invalid volunteer role ID.")
            })
        })
        .transpose()?;

    let page = volunteers::list_admin_assignments(
        &ctx,
        &staff.actor,
        &event_id,
        &AdminVolunteerAssignmentsFilter {
            role_pid,
            status,
            page: query.page,
        },
    )
    .await?;

    let mut data = Vec::with_capacity(page.page.len());
    for item in &page.page {
        data.push(AdminVolunteerAssignmentView::try_from_hydrated(item)?);
    }
    format::json(ListResponse {
        data,
        meta: page.meta,
    })
}

/// `POST /api/v1/admin/events/{event_id}/volunteer-assignments/{assignment_id}/review`
#[debug_handler]
async fn review_assignment(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, assignment_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ReviewVolunteerAssignmentRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let updated = volunteers::review_assignment(
        &ctx,
        &staff.actor,
        &event_id,
        &assignment_id,
        params.decision,
        params.briefing_note.as_deref(),
    )
    .await?;
    format::json(AdminVolunteerAssignmentView::try_from_hydrated(&updated)?)
}

/// `POST /api/v1/admin/events/{event_id}/volunteer-assignments/{assignment_id}/complete`
#[debug_handler]
async fn complete_assignment(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, assignment_id)): Path<(String, String)>,
    OptionalValidJson(params): OptionalValidJson<CompleteVolunteerAssignmentRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let outcome = params
        .outcome
        .unwrap_or(VolunteerCompletionOutcome::Completed);
    let updated =
        volunteers::complete_assignment(&ctx, &staff.actor, &event_id, &assignment_id, outcome)
            .await?;
    format::json(AdminVolunteerAssignmentView::try_from_hydrated(&updated)?)
}

/// `POST /api/v1/admin/events/{event_id}/volunteer-assignments/batch-complete`
#[debug_handler]
async fn batch_complete_assignments(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<BatchCompleteVolunteerAssignmentsRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::AdminPrepMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let outcome = params
        .outcome
        .unwrap_or(VolunteerCompletionOutcome::Completed);
    let items = volunteers::batch_complete_assignments(
        &ctx,
        &staff.actor,
        &event_id,
        &params.assignment_ids,
        outcome,
    )
    .await?;
    let mut updated = Vec::with_capacity(items.len());
    for item in &items {
        updated.push(AdminVolunteerAssignmentView::try_from_hydrated(item)?);
    }
    format::json(BatchVolunteerCompletionResponse { updated })
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add(
            "/{event_id}/volunteer-roles",
            get(list_public_roles).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-applications",
            post(apply).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-assignments/me",
            delete(withdraw).layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn me_routes() -> Routes {
    Routes::new().prefix("/api/v1/me").add(
        "/volunteer-assignments",
        get(list_my_assignments).layer(axum::middleware::map_response(with_no_store)),
    )
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/volunteer-roles",
            get(list_admin_roles)
                .post(create_role)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-roles/{role_id}",
            patch(update_role)
                .delete(archive_role)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-assignments",
            get(list_admin_assignments).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-assignments/{assignment_id}/review",
            post(review_assignment).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-assignments/{assignment_id}/complete",
            post(complete_assignment).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/volunteer-assignments/batch-complete",
            post(batch_complete_assignments).layer(axum::middleware::map_response(with_no_store)),
        )
}
