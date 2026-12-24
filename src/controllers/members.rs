//! Public member community profile endpoints and owner configuration endpoints (`P4-F01`).

use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, get, AppContext, Response, Result, Routes},
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser},
        listing::MeCollectionPageParams,
        valid_json::{ValidJson, ValidQuery},
    },
    services::{
        contributions::profile::{
            self as contribution_profile, ContributionHistoryQuery, ContributionSummaryQuery,
        },
        feature_switches::{self, FeatureSwitch},
        http_rate_limit::{self, RateLimitScope},
        members as member_service,
    },
    views::members::UpdateMemberProfileParams,
};

#[derive(Debug, Default, Deserialize, Validate)]
struct MemberActivityQuery {
    #[serde(default)]
    pub tab: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub paging: MeCollectionPageParams,
}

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

/// `GET /api/v1/members/{member_id}` — Public community member profile or owner preview.
#[debug_handler]
async fn get_public(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path(member_id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicMemberProfileIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }

    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    match member_service::get_public_member_profile(&ctx, viewer_actor, &member_id).await {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

/// `GET /api/v1/members/{member_id}/activity` — Paginated single activity section.
#[debug_handler]
async fn get_activity(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path(member_id): Path<String>,
    ValidQuery(query): ValidQuery<MemberActivityQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicMemberProfileIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }

    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    let tab_raw = query.tab.as_deref().unwrap_or("attendance");
    match member_service::get_public_member_activity(
        &ctx,
        viewer_actor,
        &member_id,
        tab_raw,
        query.paging.page,
        query.paging.page_size,
    )
    .await
    {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

/// `GET /api/v1/members/{member_id}/avatar/{avatar_id}` — Public (or owner-preview) member avatar.
#[debug_handler]
async fn get_avatar(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path((member_id, avatar_id)): Path<(String, String)>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicMemberProfileIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }

    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    let download = match member_service::fetch_public_member_avatar(
        &ctx,
        viewer_actor,
        &member_id,
        &avatar_id,
    )
    .await
    {
        Ok(d) => d,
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
        header::HeaderValue::from_static("inline; filename=\"member-avatar.webp\""),
    );
    if download.is_public {
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("public, max-age=86400, immutable"),
        );
    } else {
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("private, no-store"),
        );
        headers.insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    }
    Ok(response)
}

/// `GET /api/v1/members/{member_id}/contributions?months=12|24` — Contribution summary (ADR-057,
/// design 4.10). No `as_of`: it always answers for the current revision. 404 while the
/// leaderboard switch is off.
#[debug_handler]
async fn get_contributions(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path(member_id): Path<String>,
    Query(query): Query<ContributionSummaryQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicMemberProfileIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }
    if !feature_switches::is_enabled(&ctx, FeatureSwitch::CommunityLeaderboard).await {
        return Ok(no_store_error_response(AppError::NotFound));
    }
    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    match contribution_profile::read_summary(&ctx.db, viewer_actor, &member_id, &query).await {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

/// `GET /api/v1/members/{member_id}/contributions/history?page=&page_size=` — Contribution
/// history, newest first (ADR-057, design 4.10). 404 while the leaderboard switch is off.
#[debug_handler]
async fn get_contribution_history(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    OptionalUser(viewer): OptionalUser,
    Path(member_id): Path<String>,
    Query(query): Query<ContributionHistoryQuery>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::PublicMemberProfileIp).await?
    {
        return Ok(with_no_store_vary_cookie(resp));
    }
    if !feature_switches::is_enabled(&ctx, FeatureSwitch::CommunityLeaderboard).await {
        return Ok(no_store_error_response(AppError::NotFound));
    }
    let viewer_actor = viewer.as_ref().map(|c| &c.actor);
    match contribution_profile::read_history(&ctx.db, viewer_actor, &member_id, &query).await {
        Ok(view) => Ok(with_no_store_vary_cookie(
            (StatusCode::OK, axum::Json(view)).into_response(),
        )),
        Err(err) => Ok(no_store_error_response(err)),
    }
}

/// `GET /api/v1/me/member-profile` — Authenticated owner settings & import hints.
#[debug_handler]
async fn get_my_profile(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let view = member_service::get_my_member_profile(&ctx, &current.actor).await?;
    Ok(with_no_store_vary_cookie(
        (StatusCode::OK, axum::Json(view)).into_response(),
    ))
}

/// `PATCH /api/v1/me/member-profile` — Authenticated owner member profile update.
#[debug_handler]
async fn update_my_profile(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdateMemberProfileParams>,
) -> Result<Response> {
    let view = member_service::update_my_member_profile(&ctx, &current.actor, params).await?;
    Ok(with_no_store_vary_cookie(
        (StatusCode::OK, axum::Json(view)).into_response(),
    ))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/members")
        .add("/{member_id}", get(get_public))
        .add("/{member_id}/activity", get(get_activity))
        .add("/{member_id}/avatar/{avatar_id}", get(get_avatar))
        .add("/{member_id}/contributions", get(get_contributions))
        .add(
            "/{member_id}/contributions/history",
            get(get_contribution_history),
        )
}

pub fn me_routes() -> Routes {
    Routes::new().prefix("/api/v1/me").add(
        "/member-profile",
        get(get_my_profile).patch(update_my_profile),
    )
}
