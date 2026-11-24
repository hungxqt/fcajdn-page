//! Admin participation reliability tracking (API-218).

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        valid_json::{single_line_opt, ValidQuery},
    },
    services::participation_tracking,
};

#[derive(Debug, Deserialize, Validate)]
pub struct TrackingQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100))]
    pub search: Option<String>,
    pub sort: Option<String>,
}

#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<TrackingQuery>,
) -> Result<Response> {
    let data = participation_tracking::list(
        &ctx,
        &admin.actor,
        query.search.as_deref(),
        query.sort.as_deref(),
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(serde_json::json!({"data": data}))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/participation-tracking")
        .add("", get(index))
}
