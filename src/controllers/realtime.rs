//! Public realtime config & Server-Sent Events (SSE) stream endpoints.

use std::{sync::Arc, time::Duration};

use axum::{
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::IntoResponse,
    Json as AxumJson,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State},
};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    errors::AppError,
    extractors::current_user::OptionalUser,
    services::{
        http_rate_limit::canonical_client_ip,
        realtime::{
            config::RealtimeFeatureConfig,
            hub::RealtimeHub,
            stream::{build_sse_stream, load_stream_principal},
        },
    },
    settings::AppSettings,
    views::realtime::PublicRealtimeConfigView,
};

fn hash_ip_key(ip: RemoteIP) -> String {
    match canonical_client_ip(ip) {
        Some(canon) => {
            let digest = Sha256::digest(canon.as_bytes());
            hex::encode(&digest[..16])
        }
        None => "unresolved".to_string(),
    }
}

fn parse_last_event_id(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())
}

/// `GET /api/v1/config/realtime` — public non-sensitive realtime feature flags.
#[debug_handler]
async fn get_public_config(State(ctx): State<AppContext>) -> Result<Response> {
    let snap = ctx
        .shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .map(|cfg| cfg.snapshot())
        .unwrap_or_default();

    format::render()
        .header("Cache-Control", "no-store")
        .json(PublicRealtimeConfigView::from_snapshot(&snap))
}

/// `GET /api/v1/events/stream` — shared per-session SSE invalidation stream.
#[debug_handler]
async fn stream_events(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    OptionalUser(viewer): OptionalUser,
) -> Result<Response> {
    let config = ctx
        .shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .ok_or_else(|| {
            AppError::Internal("RealtimeFeatureConfig missing from shared_store".into())
        })?;
    let hub = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .ok_or_else(|| AppError::Internal("RealtimeHub missing from shared_store".into()))?;

    if !config.is_global_enabled() {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            [
                (header::CACHE_CONTROL, "no-store".to_string()),
                (header::RETRY_AFTER, "30".to_string()),
            ],
            AxumJson(json!({
                "error": "realtime_disabled",
                "description": "Real-time updates are currently disabled.",
            })),
        )
            .into_response());
    }

    let user_id = viewer.as_ref().map(|u| u.actor.id);
    let ip_key = hash_ip_key(ip);
    let guard = match hub.try_acquire_connection(user_id, ip_key) {
        Ok(g) => g,
        Err(_) => {
            return Ok((
                StatusCode::TOO_MANY_REQUESTS,
                [
                    (header::CACHE_CONTROL, "no-store".to_string()),
                    (header::RETRY_AFTER, "5".to_string()),
                ],
                AxumJson(json!({
                    "error": "too_many_requests",
                    "description": "Too many concurrent real-time connections.",
                    "errors": { "retry_after_seconds": 5 },
                })),
            )
                .into_response());
        }
    };

    let principal = load_stream_principal(&ctx, viewer.as_ref()).await?;
    let settings = AppSettings::get(&ctx)?;
    let heartbeat = Duration::from_secs(settings.realtime.heartbeat_seconds);
    let max_lifetime = Duration::from_secs(settings.realtime.max_stream_lifetime_seconds);
    let last_event_id = parse_last_event_id(&headers);

    let sse = build_sse_stream(
        hub,
        config,
        principal,
        guard,
        last_event_id,
        heartbeat,
        max_lifetime,
    );

    let mut resp = sse.into_response();
    let resp_headers = resp.headers_mut();
    resp_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, no-transform"),
    );
    resp_headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    resp_headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
    Ok(resp)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/config/realtime", get(get_public_config))
        .add("/events/stream", get(stream_events))
}
