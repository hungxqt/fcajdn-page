//! Admin attendee application review endpoints (API-50 to API-53, design 8.12, 8.24.3).
//! All endpoints require `RequireAdmin` and emit `Cache-Control: no-store`.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use sea_orm::ConnectionTrait;
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{
            multi_line, multi_line_nonempty_opt, single_line_opt, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    services::registrations::{self, AdminQueueFilter},
    views::{common::ListResponse, registrations::AdminRegistrationView, tickets::with_no_store},
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRegistrationsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    pub lifecycle: Option<String>,
    pub queue_category: Option<String>,
    pub stalled: Option<String>,
    pub stalled_only: Option<String>,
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
            "The value must be true or false.",
        )),
    }
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ApproveRegistrationParams {
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub review_note: Option<String>,
    /// Repeat the call with `true` after a `409 confirmation_required` to approve over the target
    /// `N` or the room limit.
    #[serde(default)]
    pub confirm_over_limit: bool,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RejectRegistrationParams {
    #[serde(deserialize_with = "multi_line")]
    pub review_note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct PeopleLookupQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 100))]
    pub q: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ManualAttendeeParams {
    pub user_id: String,
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub note: Option<String>,
    #[serde(default)]
    pub confirm_over_limit: bool,
}

#[debug_handler]
async fn manual_add(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ManualAttendeeParams>,
) -> Result<Response> {
    let registration_id = crate::services::participation::manual_add(
        &ctx,
        &admin.actor,
        &event_id,
        &params.user_id,
        params.note,
        params.confirm_over_limit,
    )
    .await?;
    format::json(serde_json::json!({ "registration_id": registration_id }))
}

/// `GET /api/v1/admin/events/{id}/people-lookup` (API-215).
#[debug_handler]
async fn people_lookup(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<PeopleLookupQuery>,
) -> Result<Response> {
    let event_pid = uuid::Uuid::parse_str(&event_id).map_err(|_| AppError::NotFound)?;
    let event = crate::models::events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let q = query.q.unwrap_or_default();
    let rows = ctx.db.query_all_raw(sea_orm::Statement::from_sql_and_values(
        sea_orm::DatabaseBackend::Postgres,
        r#"SELECT u.pid::text AS user_id, u.name, u.email,
                  u.occupation_status, u.school_name, u.cloud_experience_band,
                  u.job_title, u.company_name, u.linkedin_url, u.facebook_url,
                  COALESCE((SELECT CASE
                    WHEN ep.participation_type = 'speaker' THEN 'speaker_' || ep.status
                    ELSE ep.status END
                    FROM event_participations ep
                    WHERE ep.event_id = $1 AND ep.user_id = u.id
                    ORDER BY CASE WHEN ep.participation_type = 'speaker' AND ep.status = 'approved' THEN 0
                                  WHEN ep.participation_type = 'attendee' AND ep.status IN ('pending','registered') THEN 1
                                  ELSE 2 END, ep.id DESC LIMIT 1), 'none') AS event_status
           FROM users u
           WHERE u.status = 'active' AND ($2 = '' OR u.name ILIKE '%' || $2 || '%' OR u.email ILIKE '%' || $2 || '%')
           ORDER BY u.name, u.id LIMIT 20"#,
        vec![event.id.into(), q.into()],
    )).await?;
    let data = rows.into_iter().map(|r| {
        serde_json::json!({
            "user_id": r.try_get::<String>("", "user_id").unwrap_or_default(),
            "name": r.try_get::<String>("", "name").unwrap_or_default(),
            "email": r.try_get::<String>("", "email").unwrap_or_default(),
            "occupation_status": r.try_get::<Option<String>>("", "occupation_status").ok().flatten(),
            "school_name": r.try_get::<Option<String>>("", "school_name").ok().flatten(),
            "cloud_experience_band": r.try_get::<Option<String>>("", "cloud_experience_band").ok().flatten(),
            "job_title": r.try_get::<Option<String>>("", "job_title").ok().flatten(),
            "company_name": r.try_get::<Option<String>>("", "company_name").ok().flatten(),
            "linkedin_url": r.try_get::<Option<String>>("", "linkedin_url").ok().flatten(),
            "facebook_url": r.try_get::<Option<String>>("", "facebook_url").ok().flatten(),
            "event_status": r.try_get::<String>("", "event_status").unwrap_or_else(|_| "none".to_string()),
        })
    }).collect::<Vec<_>>();
    format::json(serde_json::json!({ "data": data }))
}

/// `GET /api/v1/admin/registrations` (API-52).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminRegistrationsQuery>,
) -> Result<Response> {
    let stalled = match parse_bool_query("stalled", query.stalled.as_deref())? {
        Some(v) => Some(v),
        None => parse_bool_query("stalled_only", query.stalled_only.as_deref())?,
    };
    let filter = AdminQueueFilter::parse_v110_with_q(
        query.event_id.as_deref(),
        query.status.as_deref(),
        query.lifecycle.as_deref(),
        query.queue_category.as_deref(),
        stalled,
        query.q.as_deref(),
        query.sort.as_deref(),
    )?;
    let page =
        registrations::admin_list_applications(&ctx, &admin.actor, filter, &query.page).await?;
    let meta = page.meta;
    let data = page
        .page
        .iter()
        .map(AdminRegistrationView::from_row)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    format::json(ListResponse { data, meta })
}

/// `GET /api/v1/admin/registrations/{registration_id}` (API-53).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(registration_id): Path<String>,
) -> Result<Response> {
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/approve` (API-50).
#[debug_handler]
async fn approve(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(registration_id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<ApproveRegistrationParams>,
) -> Result<Response> {
    registrations::approve_confirmed(
        &ctx,
        &admin.actor,
        &registration_id,
        params.review_note,
        params.confirm_over_limit,
    )
    .await?;
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/reject` (API-51).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    registrations::reject(&ctx, &admin.actor, &registration_id, &params.review_note).await?;
    let row = registrations::admin_get_application(&ctx, &admin.actor, &registration_id).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

#[debug_handler]
async fn revoke(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    crate::services::participation::revoke(
        &ctx,
        &admin.actor,
        &registration_id,
        &params.review_note,
    )
    .await?;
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
        .add(
            "/{registration_id}/revoke",
            post(revoke).layer(axum::middleware::map_response(with_no_store)),
        )
}

pub fn people_lookup_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/people-lookup",
            get(people_lookup).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/attendees",
            post(manual_add).layer(axum::middleware::map_response(with_no_store)),
        )
}
