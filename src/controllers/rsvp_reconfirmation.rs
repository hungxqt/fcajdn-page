//! RSVP reconfirmation endpoints (`P1-F04`):
//! - `POST /api/v1/rsvp-reconfirmation/inspect` (public, rate-limited, zero state change, zero PII)
//! - `POST /api/v1/rsvp-reconfirmation/respond` (public, rate-limited, explicit POST action)
//! - `POST /api/v1/me/registrations/{registration_id}/reconfirm` (authenticated owner, `BL-06`)

use axum::http::{header::CACHE_CONTROL, HeaderValue};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, format, post, AppContext, Path, Response, Result, Routes, State},
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::CurrentUser,
        valid_json::{single_line, ValidJson},
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        rsvp_reconfirmation::{self, ReconfirmationAction},
    },
    views::rsvp_reconfirmation::{RsvpReconfirmationInspectView, RsvpReconfirmationResponseView},
};

/// No `Debug` derive: the token is a credential.
#[derive(Deserialize, Validate)]
pub struct InspectReconfirmationParams {
    #[serde(deserialize_with = "single_line")]
    pub token: String,
}

/// No `Debug` derive: the token is a credential.
#[derive(Deserialize, Validate)]
pub struct RespondReconfirmationParams {
    #[serde(deserialize_with = "single_line")]
    pub token: String,
    pub action: ReconfirmationAction,
}

#[derive(Debug, Deserialize, Validate)]
pub struct OwnerReconfirmationParams {
    pub action: ReconfirmationAction,
}

fn with_no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `POST /api/v1/rsvp-reconfirmation/inspect`: scanner-safe read-only token inspection.
#[debug_handler]
async fn inspect(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<InspectReconfirmationParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::RsvpReconfirmIp).await?
    {
        return Ok(resp);
    }
    let outcome = rsvp_reconfirmation::inspect_token(&ctx, &params.token).await?;
    Ok(with_no_store(format::json(
        RsvpReconfirmationInspectView::from(outcome),
    )?))
}

/// `POST /api/v1/rsvp-reconfirmation/respond`: explicit human-initiated `confirm` or `release`.
#[debug_handler]
async fn respond(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<RespondReconfirmationParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::RsvpReconfirmIp).await?
    {
        return Ok(resp);
    }
    let outcome =
        rsvp_reconfirmation::respond_with_token(&ctx, &params.token, params.action).await?;
    Ok(with_no_store(format::json(
        RsvpReconfirmationResponseView::from(outcome),
    )?))
}

/// `POST /api/v1/me/registrations/{registration_id}/reconfirm`: owner self-service (`BL-06`).
#[debug_handler]
async fn respond_mine(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(registration_id): Path<String>,
    ValidJson(params): ValidJson<OwnerReconfirmationParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let outcome = rsvp_reconfirmation::respond_as_owner(
        &ctx,
        &current.actor,
        &registration_id,
        params.action,
    )
    .await?;
    Ok(with_no_store(format::json(
        RsvpReconfirmationResponseView::from(outcome),
    )?))
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/rsvp-reconfirmation")
        .add("/inspect", post(inspect))
        .add("/respond", post(respond))
}

pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/registrations")
        .add("/{registration_id}/reconfirm", post(respond_mine))
}
