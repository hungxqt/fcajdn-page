//! Internal Prometheus `/_metrics` exposition endpoint (Wave 4 Finding 26).

use std::{sync::Arc, time::Duration};

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};
use hmac::{Hmac, Mac};
use loco_rs::prelude::{debug_handler, get, AppContext, Response, Result, Routes, State};
use sha2::Sha256;

use crate::{
    errors::AppError,
    services::metrics::{format_prometheus, MetricsSnapshotCache},
    settings::AppSettings,
};

type HmacSha256 = Hmac<Sha256>;

const SCRAPE_TOKEN_HMAC_KEY: &[u8] = b"event-platform-metrics-scrape-v1";
const MAX_AUTH_HEADER_BYTES: usize = 512;

fn verify_bearer_token(headers: &HeaderMap, expected: &str) -> bool {
    let Some(raw) = headers.get(header::AUTHORIZATION) else {
        return false;
    };
    if raw.as_bytes().len() > MAX_AUTH_HEADER_BYTES {
        return false;
    }
    let Ok(header_str) = raw.to_str() else {
        return false;
    };
    let Some(presented) = header_str.strip_prefix("Bearer ") else {
        return false;
    };
    let Ok(mut expected_mac) = HmacSha256::new_from_slice(SCRAPE_TOKEN_HMAC_KEY) else {
        return false;
    };
    expected_mac.update(expected.as_bytes());
    let expected_tag = expected_mac.finalize().into_bytes();

    let Ok(mut presented_mac) = HmacSha256::new_from_slice(SCRAPE_TOKEN_HMAC_KEY) else {
        return false;
    };
    presented_mac.update(presented.as_bytes());
    presented_mac.verify_slice(&expected_tag).is_ok()
}

fn unauthorized_metrics_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [
            (header::WWW_AUTHENTICATE, "Bearer realm=\"metrics\""),
            (header::CACHE_CONTROL, "no-store"),
        ],
        "Unauthorized\n",
    )
        .into_response()
}

/// `GET /_metrics`: Prometheus `0.0.4` telemetry endpoint.
#[debug_handler]
async fn scrape(State(ctx): State<AppContext>, headers: HeaderMap) -> Result<Response> {
    let settings = AppSettings::get(&ctx)?;
    if !settings.metrics.enabled {
        return Err(AppError::NotFound.into());
    }
    let expected_token = settings.metrics.scrape_token.expose().trim();
    if !expected_token.is_empty() && !verify_bearer_token(&headers, expected_token) {
        return Ok(unauthorized_metrics_response());
    }

    let ttl = Duration::from_secs(settings.metrics.cache_ttl_seconds);
    let (snapshot, age_secs) = match ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
        Some(cache) => cache.get_or_collect(&ctx, ttl).await?,
        None => {
            let fallback = MetricsSnapshotCache::default();
            fallback.get_or_collect(&ctx, ttl).await?
        }
    };
    let body = format_prometheus(&snapshot, age_secs, &settings);
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/plain; version=0.0.4; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response())
}

pub fn routes() -> Routes {
    Routes::new().add("/_metrics", get(scrape))
}
