//! Public community leaderboard endpoints (ADR-057, design 4.10, FR-LB-34).
//!
//! Every handler takes the `PublicImpactIp` rate limit, reads in one `REPEATABLE READ READ ONLY`
//! transaction and answers `Cache-Control: no-store` with `Vary: Cookie`, errors and 429
//! included. The leaderboard answers 404 while the `community_leaderboard_enabled` switch is off;
//! the config endpoint never does.

use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, get, AppContext, Response, Result, Routes},
};

use crate::{
    errors::AppError,
    extractors::current_user::OptionalUser,
    services::{
        contributions::ranking::{self, LeaderboardQuery},
        feature_switches::{self, FeatureSwitch},
        http_rate_limit::{self, RateLimitScope},
    },
};

fn with_no_store_vary_cookie(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers.insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    response
}

fn no_store_error_response(err: AppError) -> Response {
    with_no_store_vary_cookie(loco_rs::Error::from(err).into_response())
}

/// `GET /api/v1/community/contributions/config` — whether the leaderboard is public, the oldest
/// business month and the active rules.
#[debug_handler]
async fn get_config(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(_viewer): OptionalUser,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicImpactIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }
    let enabled = feature_switches::is_enabled(&ctx, FeatureSwitch::CommunityLeaderboard).await;
    match ranking::read_config(&ctx.db, enabled).await {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

/// `GET /api/v1/community/leaderboard?period=&year=&month=&page=&page_size=&as_of=`.
#[debug_handler]
async fn get_leaderboard(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Query(query): Query<LeaderboardQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicImpactIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }
    if !feature_switches::is_enabled(&ctx, FeatureSwitch::CommunityLeaderboard).await {
        return Ok(no_store_error_response(AppError::NotFound));
    }
    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    match ranking::read_leaderboard(&ctx.db, viewer_actor, &query).await {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/community")
        .add("/contributions/config", get(get_config))
        .add("/leaderboard", get(get_leaderboard))
}
