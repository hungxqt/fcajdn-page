//! Organizer event announcement & participant broadcast endpoints (`API-107..109`).

use axum::{
    http::{header, StatusCode},
    Json as AxumJson,
};
use loco_rs::prelude::{
    debug_handler, get, post, AppContext, IntoResponse, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use serde_json::json;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, RequireAdmin},
        listing::PageParams,
        valid_json::{ValidJson, ValidQuery},
    },
    services::announcements,
    views::tickets::with_no_store,
};

const fn default_send_email() -> bool {
    true
}

/// JSON request payload for `POST /api/v1/admin/events/{event_id}/announcements` (`API-107`).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateAnnouncementRequest {
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    pub audience: String,
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    #[validate(length(
        min = 3,
        max = 160,
        message = "Tiêu đề thông báo phải có từ 3 đến 160 ký tự."
    ))]
    pub subject: String,
    #[serde(deserialize_with = "crate::extractors::valid_json::multi_line")]
    #[validate(length(
        min = 10,
        max = 10000,
        message = "Nội dung thông báo phải có từ 10 đến 10.000 ký tự."
    ))]
    pub body_markdown: String,
    #[serde(default = "default_send_email")]
    pub send_email: bool,
}

fn map_announcement_err(err: AppError) -> Result<Response> {
    if let AppError::AnnouncementRateLimited {
        reason,
        limit,
        window_seconds,
        retry_after_seconds,
    } = err
    {
        let body = json!({
            "error": err.code(),
            "description": err.description(),
            "errors": {
                "reason": reason,
                "limit": limit,
                "window_seconds": window_seconds,
                "retry_after_seconds": retry_after_seconds,
            }
        });
        let mut response = (StatusCode::TOO_MANY_REQUESTS, AxumJson(body)).into_response();
        if let Ok(val) = header::HeaderValue::from_str(&retry_after_seconds.max(1).to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        return Ok(response);
    }
    Err(err.into())
}

/// `POST /api/v1/admin/events/{event_id}/announcements` (`API-107`).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(body): ValidJson<CreateAnnouncementRequest>,
) -> Result<Response> {
    let created = match announcements::create(
        &ctx,
        &admin.actor,
        &event_id,
        &body.audience,
        &body.subject,
        &body.body_markdown,
        body.send_email,
    )
    .await
    {
        Ok(view) => view,
        Err(err) => return map_announcement_err(err),
    };
    Ok((StatusCode::CREATED, AxumJson(created)).into_response())
}

/// `GET /api/v1/admin/events/{event_id}/announcements` (`API-108`).
#[debug_handler]
async fn admin_list(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidQuery(page): ValidQuery<PageParams>,
) -> Result<Response> {
    let paged =
        announcements::admin_list(&ctx, &admin.actor, &event_id, page.page, page.page_size).await?;
    Ok((StatusCode::OK, AxumJson(paged)).into_response())
}

/// `GET /api/v1/events/{event_id}/announcements` (`API-109`).
#[debug_handler]
async fn participant_list(
    State(ctx): State<AppContext>,
    CurrentUser { actor, .. }: CurrentUser,
    Path(event_id): Path<String>,
    ValidQuery(page): ValidQuery<PageParams>,
) -> Result<Response> {
    let paged =
        announcements::participant_list(&ctx, &actor, &event_id, page.page, page.page_size).await?;
    Ok((StatusCode::OK, AxumJson(paged)).into_response())
}

/// Admin announcement routes (`API-107`, `API-108`).
pub fn admin_routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/events").add(
        "/{event_id}/announcements",
        post(create)
            .get(admin_list)
            .layer(axum::middleware::map_response(with_no_store)),
    )
}

/// Authenticated participant announcement routes (`API-109`).
pub fn event_routes() -> Routes {
    Routes::new().prefix("/api/v1/events").add(
        "/{event_id}/announcements",
        get(participant_list).layer(axum::middleware::map_response(with_no_store)),
    )
}
