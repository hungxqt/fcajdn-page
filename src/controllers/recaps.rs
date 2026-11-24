//! Personalized post-event recap endpoints (`Finding 46`).

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};

use crate::{extractors::current_user::CurrentUser, services::recaps};

/// `GET /api/v1/events/{event_id}/me/recap`.
#[debug_handler]
async fn show_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view = recaps::get_my_recap(&ctx, &current.actor, &event_id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

/// `POST /api/v1/events/{event_id}/me/recap`.
#[debug_handler]
async fn generate_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view = recaps::generate_my_recap(&ctx, &current.actor, &event_id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/me/recap", get(show_mine).post(generate_mine))
}
