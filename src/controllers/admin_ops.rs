//! Admin System Health Dashboard endpoint (`API-101`, Finding 11).
//! Always returns `200 OK` JSON (even when `healthy == false`) with `Cache-Control: no-store`.

use chrono::Utc;
use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};

use crate::{
    extractors::current_user::RequireAdmin,
    services::ops,
    views::{admin::AdminOpsHealthView, tickets::with_no_store},
};

/// `GET /api/v1/admin/ops/health` (`API-101`).
#[debug_handler]
async fn health(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
) -> Result<Response> {
    let snapshot = ops::collect_snapshot(&ctx).await?;
    let view = AdminOpsHealthView::from_snapshot(&snapshot, Utc::now().fixed_offset());
    format::json(view)
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/ops").add(
        "/health",
        get(health).layer(axum::middleware::map_response(with_no_store)),
    )
}
