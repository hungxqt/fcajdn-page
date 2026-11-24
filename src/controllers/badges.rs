//! Gamified achievement badges endpoint.

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};

use crate::{
    extractors::current_user::CurrentUser,
    services::badges,
    views::badges::{MyBadgesResponse, UserBadgeView},
};

/// `GET /api/v1/me/badges`.
#[debug_handler]
async fn mine(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let rows = badges::list_for_me(&ctx, &current.actor).await?;
    let data: Vec<UserBadgeView> = rows.iter().map(UserBadgeView::from_row).collect();
    let earned_count = i32::try_from(data.iter().filter(|b| b.earned).count()).unwrap_or(i32::MAX);
    let total_count = i32::try_from(data.len()).unwrap_or(i32::MAX);
    format::render()
        .header("Cache-Control", "no-store")
        .json(MyBadgesResponse {
            data,
            earned_count,
            total_count,
        })
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/me/badges").add("", get(mine))
}
