//! Admin participation reliability tracking (API-218).

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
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
    #[serde(default)]
    pub include_without_issues: bool,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<TrackingQuery>,
) -> Result<Response> {
    let result = participation_tracking::list(
        &ctx,
        &admin.actor,
        query.search.as_deref(),
        query.sort.as_deref(),
        query.include_without_issues,
        query.page,
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(result)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/participation-tracking")
        .add("", get(index))
}
