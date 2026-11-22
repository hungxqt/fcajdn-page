//! Public speaker portfolio (`API-110`) and public speaker avatar (`API-111`) endpoints.

use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::get,
};
use loco_rs::prelude::*;

use crate::{
    errors::AppError, extractors::current_user::OptionalUser, services::speakers as speaker_service,
};

fn no_store_error_response(err: AppError) -> Response {
    let mut response = loco_rs::Error::from(err).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

/// `GET /api/v1/speakers/{speaker_id}` (`API-110`).
#[debug_handler]
pub async fn portfolio(
    State(ctx): State<AppContext>,
    viewer: OptionalUser,
    Path(speaker_id): Path<String>,
) -> Result<Response> {
    let viewer_actor = viewer.0.as_ref().map(|c| &c.actor);
    let view = speaker_service::get_public_portfolio(&ctx, viewer_actor, &speaker_id).await?;
    let mut response = format::json(&view)?;
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers.insert(
        header::VARY,
        header::HeaderValue::from_static("Authorization"),
    );
    Ok(response)
}

/// `GET /api/v1/speakers/{speaker_id}/avatar/{avatar_id}` (`API-111`).
#[debug_handler]
pub async fn avatar(
    State(ctx): State<AppContext>,
    Path((speaker_id, avatar_id)): Path<(String, String)>,
) -> Result<Response> {
    let download =
        match speaker_service::fetch_public_speaker_avatar(&ctx, &speaker_id, &avatar_id).await {
            Ok(res) => res,
            Err(err) => return Ok(no_store_error_response(err)),
        };

    let mut response = (StatusCode::OK, download.bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("image/webp"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        header::HeaderValue::from_static("inline; filename=\"speaker-avatar.webp\""),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("public, max-age=86400, immutable"),
    );
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/speakers")
        .add("/{speaker_id}", get(portfolio))
        .add("/{speaker_id}/avatar/{avatar_id}", get(avatar))
}
