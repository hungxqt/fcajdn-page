//! Personalized post-event recap endpoints (`Finding 46`).

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};

use crate::{
    extractors::{
        current_user::CurrentUser, listing::MeCollectionPageParams, valid_json::ValidQuery,
    },
    services::recaps,
    views::tickets::with_no_store,
};

/// `GET /api/v1/me/recaps` (`P1-F02`).
#[debug_handler]
async fn list_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(page): ValidQuery<MeCollectionPageParams>,
) -> Result<Response> {
    let view = recaps::list_my_recaps(&ctx, &current.actor, page.to_page_params()).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(view)
}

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

pub fn me_routes() -> Routes {
    Routes::new().prefix("/api/v1/me/recaps").add(
        "",
        get(list_mine).layer(axum::middleware::map_response(with_no_store)),
    )
}
