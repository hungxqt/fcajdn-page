//! Admin attendee application review endpoints (API-50 to API-53, design 8.12).
//! All endpoints require `RequireAdmin`.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{
            multi_line, multi_line_nonempty_opt, OptionalValidJson, ValidJson, ValidQuery,
        },
    },
    services::registrations::{self, AdminQueueFilter},
    views::{common::ListResponse, registrations::AdminRegistrationView},
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRegistrationsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ApproveRegistrationParams {
    #[serde(default, deserialize_with = "multi_line_nonempty_opt")]
    pub review_note: Option<String>,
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
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminRegistrationsQuery>,
) -> Result<Response> {
    let filter = AdminQueueFilter::parse(
        query.event_id.as_deref(),
        query.status.as_deref(),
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
    let outcome =
        registrations::approve(&ctx, &admin.actor, &registration_id, params.review_note).await?;
    let (source_pid, promoted_by) =
        registrations::audit_extras(&ctx.db, outcome.application.as_ref()).await?;
    format::json(AdminRegistrationView::from_outcome(
        &outcome,
        &admin.actor,
        (source_pid, promoted_by.as_ref()),
    )?)
}

/// `POST /api/v1/admin/registrations/{registration_id}/reject` (API-51).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<RejectRegistrationParams>,
) -> Result<Response> {
    let outcome =
        registrations::reject(&ctx, &admin.actor, &registration_id, &params.review_note).await?;
    let (source_pid, promoted_by) =
        registrations::audit_extras(&ctx.db, outcome.application.as_ref()).await?;
    format::json(AdminRegistrationView::from_outcome(
        &outcome,
        &admin.actor,
        (source_pid, promoted_by.as_ref()),
    )?)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/registrations")
        .add("", get(index))
        .add("/{registration_id}", get(show))
        .add("/{registration_id}/approve", post(approve))
        .add("/{registration_id}/reject", post(reject))
}
