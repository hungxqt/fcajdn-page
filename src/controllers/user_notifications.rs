//! Authenticated user in-app notification endpoints (`API-125..127`, Wave 4 Finding 25).

use loco_rs::prelude::{debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        listing::PageParams,
        valid_json::ValidQuery,
    },
    services::user_notifications,
    views::tickets::with_no_store,
};

#[derive(Debug, Deserialize, Validate)]
pub struct MyNotificationsQuery {
    #[serde(default)]
    pub unread_only: bool,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/me/notifications` (`API-125`).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<MyNotificationsQuery>,
) -> Result<Response> {
    let res = user_notifications::list_for_actor(&ctx, &current.actor, query.unread_only, query.page)
        .await?;
    format::json(res)
}

/// `POST /api/v1/me/notifications/{notification_id}/read` (`API-126`).
#[debug_handler]
async fn mark_read(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(notification_id): Path<String>,
) -> Result<Response> {
    let res = user_notifications::mark_read(&ctx, &current.actor, &notification_id).await?;
    format::json(res)
}

/// `POST /api/v1/me/notifications/read-all` (`API-127`).
#[debug_handler]
async fn mark_all_read(
    State(ctx): State<AppContext>,
    current: CurrentUser,
) -> Result<Response> {
    let res = user_notifications::mark_all_read(&ctx, &current.actor).await?;
    format::json(res)
}

#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/notifications")
        .add(
            "/",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/read-all",
            post(mark_all_read).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{notification_id}/read",
            post(mark_read).layer(axum::middleware::map_response(with_no_store)),
        )
}
