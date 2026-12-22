//! Pending offline check-ins of the signed-in account (Multi-account Switch level B,
//! ADR-multi-account 3.10.5). `POST /api/v1/me/offline-check-ins/discards` audits the owner's
//! deliberate discard of the check-ins one event left unsynced on this device. It is a protected
//! CSRF route, outside the kiosk allowlist, and the session guard checks `X-Account-Context`.

use axum::http::{header, HeaderValue, StatusCode};
use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{current_user::CurrentUser, valid_json::ValidJson},
    services::{
        http_rate_limit::{self, RateLimitScope},
        offline_check_ins,
    },
};

/// `{ "event_id": UUID, "count": 1..=10000 }` (ADR 3.13).
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct DiscardOfflineCheckInsParams {
    pub event_id: Uuid,
    #[validate(range(min = 1, max = 10000, message = "count must be between 1 and 10000."))]
    pub count: u32,
}

/// `POST /api/v1/me/offline-check-ins/discards`: `204`, after which the device deletes exactly
/// these records; any failure leaves them on the device.
#[debug_handler]
async fn discard(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<DiscardOfflineCheckInsParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::SensitiveAccount)
            .await?
    {
        return Ok(resp);
    }
    offline_check_ins::record_discard(&ctx, &current.actor, params.event_id, params.count).await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/offline-check-ins")
        .add("/discards", post(discard))
}
