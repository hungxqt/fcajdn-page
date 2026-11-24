//! Context-aware UI hint dismissal endpoints.

use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, Path, Response, Result, Routes, State,
};

use crate::{
    extractors::current_user::CurrentUser, services::ui_hints, views::ui_hints::UiHintsResponse,
};

/// `GET /api/v1/me/ui-hints`.
#[debug_handler]
async fn index(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let dismissed_keys = ui_hints::list_dismissed(&ctx, &current.actor).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(UiHintsResponse { dismissed_keys })
}

/// `POST /api/v1/me/ui-hints/{key}/dismiss`.
#[debug_handler]
async fn dismiss(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(key): Path<String>,
) -> Result<Response> {
    let dismissed_keys = ui_hints::dismiss(&ctx, &current.actor, &key).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(UiHintsResponse { dismissed_keys })
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/ui-hints")
        .add("", get(index))
        .add("/{key}/dismiss", post(dismiss))
}
