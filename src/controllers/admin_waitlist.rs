//! Admin waiting list endpoints (API-66, API-67, API-69, design 8.21, 8.24.3). API-68
//! (`promote-next`) lives under the admin events routes. All endpoints require `RequireAdmin`
//! and emit `Cache-Control: no-store`.
//!
//! A promotion only moves an entry to `pending` (awaiting review); it never reserves a seat.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::StaffOrAdmin,
        listing::PageParams,
        valid_json::{multi_line, multi_line_opt, OptionalValidJson, ValidJson, ValidQuery},
    },
    services::waitlist::{self, WaitlistFilter},
    views::{
        common::ListResponse, registrations::AdminRegistrationView, tickets::with_no_store,
        waitlist::WaitlistItemView,
    },
};

/// Values stay strings here; `WaitlistFilter::parse` reports each bad one on its field.
#[derive(Debug, Deserialize, Validate)]
pub struct AdminWaitlistQuery {
    pub event_id: Option<String>,
    pub lifecycle: Option<String>,
    pub source_type: Option<String>,
    pub applicant_status: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct PromoteWaitlistParams {
    #[serde(default)]
    pub override_fifo: bool,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub override_reason: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RejectWaitlistParams {
    #[serde(deserialize_with = "multi_line")]
    pub review_note: String,
}

/// `GET /api/v1/admin/waitlist` (API-66).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    ValidQuery(query): ValidQuery<AdminWaitlistQuery>,
) -> Result<Response> {
    let filter = WaitlistFilter::parse(
        query.event_id.as_deref(),
        query.source_type.as_deref(),
        query.applicant_status.as_deref(),
        query.lifecycle.as_deref(),
        query.q.as_deref(),
        query.sort.as_deref(),
    )?;
    let page = waitlist::admin_list(&ctx, &admin.actor, filter, &query.page).await?;
    format::json(ListResponse::from_page(page, |row| {
        WaitlistItemView::from_row(&row)
    }))
}

/// `POST /api/v1/admin/waitlist/{registration_id}/promote` (API-67).
#[debug_handler]
async fn promote(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(registration_id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<PromoteWaitlistParams>,
) -> Result<Response> {
    let row = waitlist::promote(
        &ctx,
        &admin.actor,
        &registration_id,
        params.override_fifo,
        params.override_reason.as_deref(),
    )
    .await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

/// `POST /api/v1/admin/waitlist/{registration_id}/reject` (API-69).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectWaitlistParams>,
) -> Result<Response> {
    let row = waitlist::reject(&ctx, &admin.actor, &registration_id, &params.review_note).await?;
    format::json(AdminRegistrationView::from_row(&row)?)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/waitlist")
        .add(
            "",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{registration_id}/promote",
            post(promote).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{registration_id}/reject",
            post(reject).layer(axum::middleware::map_response(with_no_store)),
        )
}
