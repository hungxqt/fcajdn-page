//! Admin targeted extra-slot allocation endpoints (`API-88`, design `8.24.4`):
//! - `POST /api/v1/admin/extra-slots/{allocation_id}/revoke` (`API-88`)
//!
//! Event-scoped endpoints `API-86` (`POST .../extra-slots`) and `API-87` (`GET .../extra-slots`)
//! live under `controllers::admin_events`.

use loco_rs::prelude::{
    debug_handler, format, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        valid_json::{multi_line, ValidJson},
    },
    services::waitlist,
    views::{extra_slots::ExtraSlotAllocationView, tickets::with_no_store},
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RevokeExtraSlotParams {
    #[serde(deserialize_with = "multi_line")]
    pub reason: String,
}

/// `POST /api/v1/admin/extra-slots/{allocation_id}/revoke` (`API-88`).
#[debug_handler]
async fn revoke(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(allocation_id): Path<String>,
    ValidJson(params): ValidJson<RevokeExtraSlotParams>,
) -> Result<Response> {
    let record =
        waitlist::revoke_extra_slot(&ctx, &admin.actor, &allocation_id, &params.reason).await?;
    format::json(ExtraSlotAllocationView::from_record(&record))
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/extra-slots").add(
        "/{allocation_id}/revoke",
        post(revoke).layer(axum::middleware::map_response(with_no_store)),
    )
}
