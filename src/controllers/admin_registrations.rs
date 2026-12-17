//! Admin attendee application review endpoints (API-50 to API-53, design 8.12, 8.24.3).
//! All endpoints require `RequireAdmin` and emit `Cache-Control: no-store`.

use axum::Extension;
use loco_rs::{
    controller::middleware::request_id::LocoRequestId,
    prelude::{
        debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use sea_orm::{ConnectionTrait, EntityTrait};
use serde::Deserialize;
use validator::Validate;

use crate::models::profile_links::ProfilePlatform;
use crate::{
    errors::AppError,
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        listing::PageParams,
        valid_json::{
            multi_line, multi_line_nonempty_opt, single_line_opt, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    models::event_participations::Model as ParticipationModel,
    services::{
        moderation::extract_request_id,
        registrations::{self, AdminQueueFilter},
    },
    settings::AppSettings,
    views::{
        registrations::{
            AdminRegistrationView, AdminRegistrationsListResponse, LiftRestrictionResponse,
            ParticipationRestrictionView,
        },
        tickets::with_no_store,
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRegistrationsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    #[validate(range(min = 1, max = 720, message = "stale_hours phải từ 1 đến 720."))]
    pub stale_hours: Option<u32>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    pub sort: Option<String>,
    pub occupation_status: Option<String>,
    pub cloud_experience_band: Option<String>,
    /// `true` or `false`, parsed by the service (a flattened query cannot deserialize `bool`).
    pub has_links: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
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
    /// Optional status snapshot verified inside the locking transaction (`409 invalid_state_transition` on drift).
    #[serde(default, deserialize_with = "single_line_opt")]
    pub expected_status: Option<String>,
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

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LiftRestrictionParams {
    #[serde(deserialize_with = "multi_line")]
    pub reason: String,
}

#[debug_handler]
async fn lift_restriction(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path((event_id, user_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<LiftRestrictionParams>,
) -> Result<Response> {
    let request_id = extract_request_id(maybe_req_id);
    let outcome = crate::services::participation::lift_participation_restriction(
        &ctx,
        &admin.actor,
        &event_id,
        &user_id,
        &params.reason,
        request_id,
    )
    .await?;
    let r = &outcome.restriction;
    let created_by = match r.created_by {
        Some(id) if id == outcome.actor.id => Some(outcome.actor.clone()),
        Some(id) => {
            crate::models::_entities::users::Entity::find_by_id(id)
                .one(&ctx.db)
                .await?
        }
        None => None,
    };
    let lifted_by = match r.lifted_by {
        Some(id) if id == outcome.actor.id => Some(outcome.actor.clone()),
        Some(id) => {
            crate::models::_entities::users::Entity::find_by_id(id)
                .one(&ctx.db)
                .await?
        }
        None => None,
    };
    format::json(LiftRestrictionResponse {
        restriction: ParticipationRestrictionView::from_models(
            r,
            created_by.as_ref(),
            lifted_by.as_ref(),
        ),
        transitioned: outcome.transitioned,
    })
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
    let folded_name = crate::extractors::listing::fold_vn_search(&q);
    let name_query = if folded_name.is_empty() {
        &q
    } else {
        &folded_name
    };
    let name_pattern = crate::extractors::listing::ilike_pattern(name_query);
    let email_pattern = crate::extractors::listing::ilike_pattern(&q.to_lowercase());
    let rows = ctx.db.query_all_raw(sea_orm::Statement::from_sql_and_values(
        sea_orm::DatabaseBackend::Postgres,
        r#"SELECT u.pid::text AS user_id, u.name, u.email,
                  u.occupation_status, u.school_name, u.cloud_experience_band,
                  u.job_title, u.company_name, u.linkedin_url, u.facebook_url,
                  EXISTS (
                      SELECT 1
                      FROM event_participation_restrictions epr
                      WHERE epr.event_id = $1 AND epr.user_id = u.id AND epr.status = 'active'
                  ) AS has_active_restriction,
                  COALESCE((SELECT CASE
                    WHEN ep.participation_type = 'speaker' THEN 'speaker_' || ep.status
                    ELSE ep.status END
                    FROM event_participations ep
                    WHERE ep.event_id = $1 AND ep.user_id = u.id
                    ORDER BY CASE WHEN ep.participation_type = 'speaker' AND ep.status = 'approved' THEN 0
                                  WHEN ep.participation_type = 'attendee' AND ep.status IN ('pending','registered') THEN 1
                                  WHEN ep.participation_type = 'attendee' AND ep.status = 'revoked' THEN 2
                                  ELSE 3 END, ep.id DESC LIMIT 1), 'none') AS event_status
           FROM users u
           WHERE u.status = 'active' AND (
               $2 OR public.f_vn_fold(u.name) LIKE $3 ESCAPE chr(92)
                  OR lower(u.email) LIKE $4 ESCAPE chr(92)
           )
           ORDER BY u.name, u.id LIMIT 20"#,
        vec![event.id.into(), q.is_empty().into(), name_pattern.into(), email_pattern.into()],
    )).await?;
    let data = rows.into_iter().map(|r| {
        let linkedin = r.try_get::<Option<String>>("", "linkedin_url").ok().flatten();
        let facebook = r.try_get::<Option<String>>("", "facebook_url").ok().flatten();
        let (linkedin_url, invalid_linkedin_url) = ProfilePlatform::LinkedIn.for_review(linkedin.as_deref());
        let (facebook_url, invalid_facebook_url) = ProfilePlatform::Facebook.for_review(facebook.as_deref());
        serde_json::json!({
            "user_id": r.try_get::<String>("", "user_id").unwrap_or_default(),
            "name": r.try_get::<String>("", "name").unwrap_or_default(),
            "email": r.try_get::<String>("", "email").unwrap_or_default(),
            "occupation_status": r.try_get::<Option<String>>("", "occupation_status").ok().flatten(),
            "school_name": r.try_get::<Option<String>>("", "school_name").ok().flatten(),
            "cloud_experience_band": r.try_get::<Option<String>>("", "cloud_experience_band").ok().flatten(),
            "job_title": r.try_get::<Option<String>>("", "job_title").ok().flatten(),
            "company_name": r.try_get::<Option<String>>("", "company_name").ok().flatten(),
            "linkedin_url": linkedin_url,
            "facebook_url": facebook_url,
            "invalid_linkedin_url": invalid_linkedin_url.unwrap_or(false),
            "invalid_facebook_url": invalid_facebook_url.unwrap_or(false),
            "has_active_restriction": r.try_get::<bool>("", "has_active_restriction").unwrap_or(false),
            "event_status": r.try_get::<String>("", "event_status").unwrap_or_else(|_| "none".to_string()),
        })
    }).collect::<Vec<_>>();
    format::json(serde_json::json!({ "data": data }))
}

/// `GET /api/v1/admin/registrations` (API-52).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    ValidQuery(query): ValidQuery<AdminRegistrationsQuery>,
) -> Result<Response> {
    let filter = AdminQueueFilter::parse_full(
        query.event_id.as_deref(),
        query.status.as_deref(),
        query.stale_hours,
        query.q.as_deref(),
        query.sort.as_deref(),
    )?
    .with_profile_filters(
        query.occupation_status.as_deref(),
        query.cloud_experience_band.as_deref(),
        query.has_links.as_deref(),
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
    let outcome = registrations::approve_confirmed(
        &ctx,
        &admin.actor,
        &registration_id,
        params.review_note,
        params.confirm_over_limit,
    )
    .await?;
    let row = registrations::admin_review_row(&ctx, &admin.actor, outcome).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/reject` (API-51).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    let request_id = extract_request_id(maybe_req_id);
    let outcome = crate::services::participation::reject_with_expected_status_and_request_id(
        &ctx,
        &admin.actor,
        &registration_id,
        &params.review_note,
        params.expected_status.as_deref(),
        request_id,
    )
    .await?;
    let row = registrations::admin_review_row(&ctx, &admin.actor, outcome).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

#[debug_handler]
async fn revoke(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    let request_id = extract_request_id(maybe_req_id);
    let outcome = crate::services::participation::revoke_with_expected_status_and_request_id(
        &ctx,
        &admin.actor,
        &registration_id,
        &params.review_note,
        params.expected_status.as_deref(),
        request_id,
    )
    .await?;
    let row = registrations::admin_review_row(&ctx, &admin.actor, outcome).await?;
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
        .add(
            "/{event_id}/restrictions/{user_id}/lift",
            post(lift_restriction).layer(axum::middleware::map_response(with_no_store)),
        )
}
