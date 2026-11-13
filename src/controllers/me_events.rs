//! `GET /api/v1/me/events` (#17): the signed-in speaker's own events, every status (design 8.6.1).

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};

use crate::{
    controllers::events::{summary_list, EventListQuery},
    extractors::{current_user::CurrentUser, valid_json::ValidQuery},
    services::events::{self, ListScope},
};

#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<EventListQuery>,
) -> Result<Response> {
    let (filter, page) = query.into_filter(ListScope::Own)?;
    let rows = events::list_mine(&ctx, &current.actor, filter, &page).await?;
    format::json(summary_list(rows))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/events")
        .add("", get(index))
}
