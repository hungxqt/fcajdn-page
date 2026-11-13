//! Admin review endpoints #33 to #36 (design 8.5.3).

use axum::body::Bytes;
use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::{de::DeserializeOwned, Deserialize};
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{trimmed, trimmed_opt, ValidJson, ValidQuery},
    },
    services::speakers::{self, ApplicationSort},
    views::{
        common::ListResponse,
        speakers::{AdminSpeakerApplicationView, SpeakerApplicationView},
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminListQuery {
    pub status: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct ApproveParams {
    #[serde(default, deserialize_with = "trimmed_opt")]
    #[validate(length(max = 1000, message = "Ghi chú tối đa 1000 ký tự."))]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RejectParams {
    #[serde(deserialize_with = "trimmed")]
    #[validate(length(min = 1, max = 1000, message = "Ghi chú phải từ 1 đến 1000 ký tự."))]
    pub note: String,
}

/// The approve body is optional: an empty body means "no note".
fn optional_body<T: DeserializeOwned + Validate + Default>(body: &Bytes) -> Result<T> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    let value: T = serde_json::from_slice(body)
        .map_err(|e| AppError::InvalidRequest(format!("invalid JSON body: {e}")))?;
    value
        .validate()
        .map_err(|e| AppError::from_validation_errors(&e))?;
    Ok(value)
}

/// `GET /api/v1/admin/speaker-applications` (#33).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminListQuery>,
) -> Result<Response> {
    let status = speakers::parse_status_filter(query.status.as_deref())?;
    let sort = ApplicationSort::parse(query.sort.as_deref())?;
    let page =
        speakers::admin_list_applications(&ctx, &admin.actor, status, sort, &query.page).await?;
    format::json(ListResponse::from_page(page, |(app, applicant)| {
        AdminSpeakerApplicationView::new(&app, &applicant, None)
    }))
}

/// `GET /api/v1/admin/speaker-applications/{id}` (#34).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let (app, applicant, reviewer) =
        speakers::admin_get_application(&ctx, &admin.actor, &id).await?;
    format::json(AdminSpeakerApplicationView::new(
        &app,
        &applicant,
        reviewer.as_ref(),
    ))
}

/// `POST /api/v1/admin/speaker-applications/{id}/approve` (#35).
#[debug_handler]
async fn approve(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response> {
    let params: ApproveParams = optional_body(&body)?;
    let note = params.note.filter(|n| !n.is_empty());
    let app = speakers::approve(&ctx, &admin.actor, &id, note).await?;
    format::json(SpeakerApplicationView::new(&app))
}

/// `POST /api/v1/admin/speaker-applications/{id}/reject` (#36).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<RejectParams>,
) -> Result<Response> {
    let app = speakers::reject(&ctx, &admin.actor, &id, params.note).await?;
    format::json(SpeakerApplicationView::new(&app))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/speaker-applications")
        .add("", get(index))
        .add("/{id}", get(show))
        .add("/{id}/approve", post(approve))
        .add("/{id}/reject", post(reject))
}
