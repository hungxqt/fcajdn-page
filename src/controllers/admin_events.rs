//! `GET /api/v1/admin/events` (#42): every event, drafts included (design 8.6.1).

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};

use crate::{
    controllers::events::{summary_list, EventListQuery},
    extractors::{current_user::RequireAdmin, valid_json::ValidQuery},
    services::events::{self, ListScope},
};

#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EventListQuery>,
) -> Result<Response> {
    let (filter, page) = query.into_filter(ListScope::Own)?;
    let rows = events::list_admin(&ctx, &admin.actor, filter, &page).await?;
    format::json(summary_list(rows))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add("", get(index))
}
