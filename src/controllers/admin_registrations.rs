//! Admin attendee application review endpoints (API-50 to API-53, design 8.12, 8.24.3).
//! All endpoints require `RequireAdmin` and emit `Cache-Control: no-store`.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::StaffOrAdmin,
        listing::PageParams,
        valid_json::{
            multi_line, multi_line_nonempty_opt, single_line_opt, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    models::event_participations::Model as ParticipationModel,
    services::registrations::{self, AdminQueueFilter},
    settings::AppSettings,
    views::{
        registrations::{AdminRegistrationView, AdminRegistrationsListResponse},
        tickets::with_no_store,
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRegistrationsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    pub lifecycle: Option<String>,
    pub queue_category: Option<String>,
    pub stalled: Option<String>,
    pub stalled_only: Option<String>,
    #[validate(range(min = 1, max = 720, message = "stale_hours phải từ 1 đến 720."))]
    pub stale_hours: Option<u32>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

fn parse_bool_query(
    field: &'static str,
    raw: Option<&str>,
) -> std::result::Result<Option<bool>, AppError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(Some(true)),
        "false" | "0" => Ok(Some(false)),
        _ => Err(AppError::validation(
            field,
            "invalid_boolean",
            "Giá trị phải là true hoặc false.",
        )),
    }
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ApproveRegistrationParams {
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub review_note: Option<String>,
    #[serde(default)]
    pub override_priority: bool,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub override_reason: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RejectRegistrationParams {
    #[serde(deserialize_with = "multi_line")]
    pub review_note: String,
}

/// `GET /api/v1/admin/registrations` (API-52).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    ValidQuery(query): ValidQuery<AdminRegistrationsQuery>,
) -> Result<Response> {
    let stalled = match parse_bool_query("stalled", query.stalled.as_deref())? {
        Some(v) => Some(v),
        None => parse_bool_query("stalled_only", query.stalled_only.as_deref())?,
    };
    let filter = AdminQueueFilter::parse_full(
        query.event_id.as_deref(),
        query.status.as_deref(),
        query.lifecycle.as_deref(),
        query.queue_category.as_deref(),
        stalled,
        query.stale_hours,
        query.q.as_deref(),
        query.sort.as_deref(),
    )?;
    let event_pid_filter = filter.event_id;
    let settings = AppSettings::get(&ctx)?;
    let page =
        registrations::admin_list_applications(&ctx, &admin.actor, filter, &query.page).await?;
    let meta = page.meta;
    let data = page
        .page
        .iter()
        .map(AdminRegistrationView::from_row)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let stale_pending_count = ParticipationModel::stale_pending_count_for_queue(
        &ctx.db,
        event_pid_filter,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    format::json(AdminRegistrationsListResponse {
        data,
        meta,
        stale_pending_count,
    })
}

/// `GET /api/v1/admin/registrations/{registration_id}` (API-53).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/approve` (API-50).
#[debug_handler]
async fn approve(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(registration_id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<ApproveRegistrationParams>,
) -> Result<Response> {
    registrations::approve_v110(
        &ctx,
        &admin.actor,
        &registration_id,
        params.review_note,
        params.override_priority,
        params.override_reason,
    )
    .await?;
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/reject` (API-51).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    registrations::reject(&ctx, &admin.actor, &registration_id, &params.review_note).await?;
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/registrations")
        .add(
            "",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{registration_id}",
            get(show).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{registration_id}/approve",
            post(approve).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{registration_id}/reject",
            post(reject).layer(axum::middleware::map_response(with_no_store)),
        )
}
