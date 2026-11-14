//! Admin notification endpoints #43 to #45 (design 8.8).

use axum::{http::StatusCode, Json as AxumJson};
use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, IntoResponse, Path, Response, Result, Routes,
    State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::RequireAdmin, listing::PageParams, valid_json::ValidQuery},
    services::admin_notifications::{self, EmailFilter},
    views::{
        common::ListResponse,
        notifications::{AdminEmailView, NotificationSummaryView},
    },
};

/// Values stay strings here; `EmailFilter::parse` reports each bad one on its field.
#[derive(Debug, Deserialize, Validate)]
pub struct EmailListQuery {
    pub status: Option<String>,
    pub event_id: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/admin/events/{event_id}/notification-summary` (#43).
#[debug_handler]
async fn summary(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let summary = admin_notifications::event_summary(&ctx, &admin.actor, &event_id).await?;
    format::json(NotificationSummaryView::new(&summary))
}

/// `GET /api/v1/admin/email-notifications` (#44).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EmailListQuery>,
) -> Result<Response> {
    let filter = EmailFilter::parse(
        query.status.as_deref(),
        query.event_id.as_deref(),
        query.sort.as_deref(),
    )?;
    let result = admin_notifications::list_emails(&ctx, &admin.actor, &filter, &query.page).await?;
    let events = result.events;
    format::json(ListResponse::from_page(result.page, |email| {
        let event = email.event_id.and_then(|id| events.get(&id).cloned());
        AdminEmailView::new(&email, event)
    }))
}

/// `POST /api/v1/admin/email-notifications/{notification_id}/retry` (#45).
#[debug_handler]
async fn retry(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(notification_id): Path<String>,
) -> Result<Response> {
    let (email, event) = admin_notifications::retry(&ctx, &admin.actor, &notification_id).await?;
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(AdminEmailView::new(&email, event)),
    )
        .into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add("/events/{event_id}/notification-summary", get(summary))
        .add("/email-notifications", get(index))
        .add("/email-notifications/{notification_id}/retry", post(retry))
}
