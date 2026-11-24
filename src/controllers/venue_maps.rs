//! Structured interactive SVG venue map endpoints (`Finding 43`).

use axum::{http::StatusCode, routing::put};
use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::{OptionalUser, RequireAdmin},
        valid_json::{single_line, ValidJson},
    },
    models::event_venue_maps::VenueMapZone,
    services::venue_maps::{self, UpsertVenueMapInput},
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpsertVenueMapParams {
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub zones: Vec<VenueMapZone>,
}

/// `GET /api/v1/events/{event_id}/venue-map`.
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view =
        venue_maps::get_for_event(&ctx, viewer.as_ref().map(|c| &c.actor), &event_id).await?;
    format::json(view)
}

/// `PUT /api/v1/admin/events/{event_id}/venue-map`.
#[debug_handler]
async fn admin_upsert(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpsertVenueMapParams>,
) -> Result<Response> {
    let saved = venue_maps::upsert_admin(
        &ctx,
        &admin.actor,
        &event_id,
        UpsertVenueMapInput {
            title: params.title,
            width: params.width,
            height: params.height,
            zones: params.zones,
        },
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(saved)
}

/// `DELETE /api/v1/admin/events/{event_id}/venue-map`.
#[debug_handler]
async fn admin_delete(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    venue_maps::delete_admin(&ctx, &admin.actor, &event_id).await?;
    format::render()
        .status(StatusCode::NO_CONTENT)
        .header("Cache-Control", "no-store")
        .empty()
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/venue-map", get(show))
}

pub fn admin_routes() -> Routes {
    Routes::new().prefix("/api/v1/admin/events").add(
        "/{event_id}/venue-map",
        put(admin_upsert).delete(admin_delete),
    )
}
