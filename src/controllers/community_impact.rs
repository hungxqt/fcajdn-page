//! Public PII-free Community Impact endpoint (`GET /api/v1/community/impact`, `P4-F05`).

use std::sync::Arc;

use axum::{
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State},
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::valid_json::ValidQuery,
    services::{
        analytics::{CommunityImpactCache, ImpactWindow, ReportingGranularity},
        http_rate_limit::{self, RateLimitScope},
        icalendar::if_none_match_matches,
    },
};

const PUBLIC_IMPACT_CACHE_CONTROL: &str = "public, max-age=300";

#[derive(Debug, Default, Deserialize, Validate)]
pub struct CommunityImpactQuery {
    #[validate(length(max = 16))]
    pub window: Option<String>,
    #[validate(length(max = 16))]
    pub granularity: Option<String>,
}

/// `GET /api/v1/community/impact`.
#[debug_handler]
async fn get_impact(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    ValidQuery(query): ValidQuery<CommunityImpactQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicImpactIp).await?
    {
        return Ok(resp);
    }

    let window = ImpactWindow::parse(query.window.as_deref())?;
    let granularity = ReportingGranularity::parse(query.granularity.as_deref())?;

    let cached = if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
        cache.get_or_load(&ctx, window, granularity).await?
    } else {
        CommunityImpactCache::default()
            .get_or_load(&ctx, window, granularity)
            .await?
    };

    if let Some(raw_inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if if_none_match_matches(raw_inm, &cached.etag) {
            return Ok((
                StatusCode::NOT_MODIFIED,
                [
                    (
                        header::CACHE_CONTROL,
                        PUBLIC_IMPACT_CACHE_CONTROL.to_string(),
                    ),
                    (header::ETAG, cached.etag),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
            )
                .into_response());
        }
    }

    format::render()
        .header("Cache-Control", PUBLIC_IMPACT_CACHE_CONTROL)
        .header("ETag", &cached.etag)
        .header("X-Content-Type-Options", "nosniff")
        .json(cached.payload.as_ref())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/community")
        .add("/impact", get(get_impact))
}
