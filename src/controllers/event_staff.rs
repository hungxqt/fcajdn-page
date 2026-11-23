//! Scoped event staff management (`API-118..120`) and caller staff portal (`API-121`) endpoints.

use axum::{http::StatusCode, Json as AxumJson};
use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, IntoResponse, Path, Response, Result, Routes,
    State,
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    authz::EventStaffRole,
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, RequireAdmin},
        listing::{lenient_u64, PageParams},
        valid_json::{
            single_line, single_line_nonempty_opt, single_line_opt, OptionalValidJson, ValidJson,
            ValidQuery,
        },
    },
    models::event_staff_assignments::StaffListStatusFilter,
    services::event_staff::{self, MyStaffEventsFilter, StaffTargetIdentifier},
    views::{
        common::ListResponse,
        event_staff::{
            AdminEventStaffListResponse, AdminEventStaffSummaryView, AdminEventStaffView,
            StaffEventSummaryView,
        },
        tickets::with_no_store,
    },
};

const fn default_staff_page() -> u64 {
    1
}

const fn default_staff_page_size() -> u64 {
    50
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminEventStaffQuery {
    pub status: Option<String>,
    #[serde(default = "default_staff_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(default = "default_staff_page_size", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct AssignEventStaffParams {
    pub user_id: Option<Uuid>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    #[validate(email(message = "Địa chỉ email không hợp lệ."))]
    pub email: Option<String>,
    #[serde(deserialize_with = "single_line")]
    pub staff_role: String,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RevokeEventStaffParams {}

#[derive(Debug, Deserialize, Validate)]
pub struct MyStaffEventsQuery {
    pub status: Option<String>,
    pub staff_role: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/admin/events/{event_id}/staff` (`API-118`).
#[debug_handler]
async fn list_event_staff(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AdminEventStaffQuery>,
) -> Result<Response> {
    let status_filter = StaffListStatusFilter::parse(query.status.as_deref())?;
    let page_params = PageParams {
        page: query.page,
        page_size: query.page_size,
    };
    let (page, summary) =
        event_staff::list_event_staff(&ctx, &admin.actor, &event_id, status_filter, &page_params)
            .await?;
    let data = page
        .page
        .into_iter()
        .map(AdminEventStaffView::from_item)
        .collect();
    format::json(AdminEventStaffListResponse {
        data,
        meta: page.meta,
        summary: AdminEventStaffSummaryView::from(summary),
    })
}

/// `POST /api/v1/admin/events/{event_id}/staff` (`API-119`).
#[debug_handler]
async fn assign_event_staff(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<AssignEventStaffParams>,
) -> Result<Response> {
    let target = match (params.user_id, params.email) {
        (Some(uid), None) => StaffTargetIdentifier::UserId(uid),
        (None, Some(email)) => StaffTargetIdentifier::Email(email),
        _ => {
            return Err(AppError::validation(
                "target",
                "exactly_one_identifier_required",
                "Vui lòng cung cấp chính xác một trong hai trường user_id hoặc email.",
            )
            .into());
        }
    };
    let role = EventStaffRole::parse_input(&params.staff_role)?;
    let outcome =
        event_staff::assign_or_update_staff(&ctx, &admin.actor, &event_id, target, role).await?;
    let status = if outcome.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        AxumJson(AdminEventStaffView::from_item(outcome.item)),
    )
        .into_response())
}

/// `POST /api/v1/admin/events/{event_id}/staff/{staff_id}/revoke` (`API-120`).
#[debug_handler]
async fn revoke_event_staff(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path((event_id, staff_id)): Path<(String, String)>,
    OptionalValidJson(_params): OptionalValidJson<RevokeEventStaffParams>,
) -> Result<Response> {
    let item = event_staff::revoke_staff(&ctx, &admin.actor, &event_id, &staff_id).await?;
    format::json(AdminEventStaffView::from_item(item))
}

/// `GET /api/v1/me/staff-events` (`API-121`).
#[debug_handler]
async fn list_my_staff_events(
    State(ctx): State<AppContext>,
    CurrentUser { actor, user, .. }: CurrentUser,
    ValidQuery(query): ValidQuery<MyStaffEventsQuery>,
) -> Result<Response> {
    let filter = MyStaffEventsFilter::parse(
        query.status.as_deref(),
        query.staff_role.as_deref(),
        query.q.as_deref(),
        query.sort.as_deref(),
    )?;
    let page = event_staff::list_my_staff_events(
        &ctx,
        &actor,
        user.email_verified_at.is_some(),
        filter,
        &query.page,
    )
    .await?;
    format::json(ListResponse::from_page(
        page,
        StaffEventSummaryView::from_item,
    ))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add(
            "/admin/events/{event_id}/staff",
            get(list_event_staff)
                .post(assign_event_staff)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/staff/{staff_id}/revoke",
            post(revoke_event_staff).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/me/staff-events",
            get(list_my_staff_events).layer(axum::middleware::map_response(with_no_store)),
        )
}
