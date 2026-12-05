//! Live Polls & Mini-Quizzes HTTP endpoints (`P2-F01`).
//!
//! Public / participant routes:
//! - `GET  /api/v1/events/{event_id}/polls` (conditional `ETag`/`304`, `Cache-Control: private, no-cache`, `Vary: Cookie`)
//! - `POST /api/v1/events/{event_id}/polls/{poll_id}/vote`
//!
//! Organizer (`Admin` or scoped `co_organizer`) routes:
//! - `GET   /api/v1/admin/events/{event_id}/polls` (`ETag`/`304` supported for presenter screen)
//! - `POST  /api/v1/admin/events/{event_id}/polls`
//! - `PATCH /api/v1/admin/events/{event_id}/polls/{poll_id}`
//! - `POST  /api/v1/admin/events/{event_id}/polls/{poll_id}/open`
//! - `POST  /api/v1/admin/events/{event_id}/polls/{poll_id}/close`
//! - `POST  /api/v1/admin/events/{event_id}/polls/{poll_id}/reveal`
//! - `POST  /api/v1/admin/events/{event_id}/polls/{poll_id}/archive`
//! - `GET   /api/v1/admin/events/{event_id}/polls/{poll_id}/voters`

use axum::{
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::{get, patch, post},
    Json,
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{debug_handler, format, AppContext, Path, Query, Response, Result, Routes, State},
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser, StaffOrAdmin},
        valid_json::ValidJson,
    },
    services::{
        event_polls::{
            self, PollConditionalFetch, DEFAULT_VOTERS_PAGE_SIZE, MAX_VOTERS_PAGE_SIZE,
        },
        http_rate_limit::{self, RateLimitScope},
    },
    views::{
        event_polls::{CastPollVoteParams, CreateEventPollParams, UpdateEventPollParams},
        tickets::with_no_store,
    },
};

#[derive(Debug, Default, Deserialize)]
pub struct PollVotersQuery {
    #[serde(default)]
    pub page: Option<i64>,
    #[serde(default)]
    pub per_page: Option<i64>,
}

fn parse_uuid_param(raw: &str, field: &'static str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim())
        .map_err(|_| AppError::validation(field, "invalid_id", "Invalid identifier."))
}

fn build_conditional_response<T: serde::Serialize>(
    result: PollConditionalFetch<T>,
) -> Result<Response> {
    let (etag, status, mut resp) = match result {
        PollConditionalFetch::NotModified { etag } => (
            etag,
            StatusCode::NOT_MODIFIED,
            StatusCode::NOT_MODIFIED.into_response(),
        ),
        PollConditionalFetch::Ok { etag, payload } => {
            (etag, StatusCode::OK, Json(payload).into_response())
        }
    };
    *resp.status_mut() = status;
    let etag_value = HeaderValue::from_str(&etag)
        .map_err(|_| AppError::Internal("invalid ETag header value".into()))?;
    let headers = resp.headers_mut();
    headers.insert(header::ETAG, etag_value);
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
    Ok(resp)
}

/// `GET /api/v1/events/{event_id}/polls`
#[debug_handler]
async fn public_index(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    headers: HeaderMap,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let rate_limit = if let Some(user) = viewer.as_ref() {
        http_rate_limit::check_user_scope(&ctx, user.actor.id, RateLimitScope::LivePollRead).await?
    } else {
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::LivePollRead).await?
    };
    if let Some(resp) = rate_limit {
        return Ok(resp);
    }

    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let fetch = event_polls::list_public_polls(
        &ctx,
        viewer.as_ref().map(|v| &v.actor),
        event_pid,
        &headers,
    )
    .await?;
    build_conditional_response(fetch)
}

/// `POST /api/v1/events/{event_id}/polls/{poll_id}/vote`
#[debug_handler]
async fn cast_vote(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, poll_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<CastPollVoteParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::LivePollVote)
            .await?
    {
        return Ok(resp);
    }

    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let (res, etag) = event_polls::cast_vote(
        &ctx,
        &current.actor,
        current.user.token_version,
        event_pid,
        poll_pid,
        &params.option_ids,
    )
    .await?;

    let status = if res.idempotent_replay || res.vote_updated {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let mut resp = format::render().status(status).json(res)?;
    if let Ok(etag_val) = HeaderValue::from_str(&etag) {
        resp.headers_mut().insert(header::ETAG, etag_val);
    }
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

/// `GET /api/v1/admin/events/{event_id}/polls`
#[debug_handler]
async fn admin_index(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let fetch =
        event_polls::list_admin_polls(&ctx, &staff.actor, event_pid, &headers).await?;
    build_conditional_response(fetch)
}

/// `POST /api/v1/admin/events/{event_id}/polls`
#[debug_handler]
async fn admin_create(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreateEventPollParams>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let created = event_polls::create_poll(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        params,
    )
    .await?;
    format::render().status(StatusCode::CREATED).json(created)
}

/// `PATCH /api/v1/admin/events/{event_id}/polls/{poll_id}`
#[debug_handler]
async fn admin_update(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdateEventPollParams>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let updated = event_polls::update_poll(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        poll_pid,
        params,
    )
    .await?;
    format::json(updated)
}

/// `POST /api/v1/admin/events/{event_id}/polls/{poll_id}/open`
#[debug_handler]
async fn admin_open(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let updated = event_polls::open_poll(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        poll_pid,
    )
    .await?;
    format::json(updated)
}

/// `POST /api/v1/admin/events/{event_id}/polls/{poll_id}/close`
#[debug_handler]
async fn admin_close(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let updated = event_polls::close_poll(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        poll_pid,
    )
    .await?;
    format::json(updated)
}

/// `POST /api/v1/admin/events/{event_id}/polls/{poll_id}/reveal`
#[debug_handler]
async fn admin_reveal(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let updated = event_polls::reveal_quiz_answer(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        poll_pid,
    )
    .await?;
    format::json(updated)
}

/// `POST /api/v1/admin/events/{event_id}/polls/{poll_id}/archive`
#[debug_handler]
async fn admin_archive(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let updated = event_polls::archive_poll(
        &ctx,
        &staff.actor,
        staff.user.token_version,
        event_pid,
        poll_pid,
    )
    .await?;
    format::json(updated)
}

/// `GET /api/v1/admin/events/{event_id}/polls/{poll_id}/voters`
#[debug_handler]
async fn admin_voters(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, poll_id)): Path<(String, String)>,
    Query(query): Query<PollVotersQuery>,
) -> Result<Response> {
    let event_pid = parse_uuid_param(&event_id, "event_id")?;
    let poll_pid = parse_uuid_param(&poll_id, "poll_id")?;
    let page = query.page.unwrap_or(1).max(1);
    let per_page = query
        .per_page
        .unwrap_or(DEFAULT_VOTERS_PAGE_SIZE)
        .clamp(1, MAX_VOTERS_PAGE_SIZE);
    let list = event_polls::list_poll_voters(
        &ctx,
        &staff.actor,
        event_pid,
        poll_pid,
        page,
        per_page,
    )
    .await?;
    format::json(list)
}

pub fn public_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/polls", get(public_index))
        .add("/{event_id}/polls/{poll_id}/vote", post(cast_vote))
}

pub fn admin_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add("/{event_id}/polls", get(admin_index))
        .add(
            "/{event_id}/polls",
            post(admin_create).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}",
            patch(admin_update).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}/open",
            post(admin_open).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}/close",
            post(admin_close).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}/reveal",
            post(admin_reveal).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}/archive",
            post(admin_archive).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/polls/{poll_id}/voters",
            get(admin_voters).layer(axum::middleware::map_response(with_no_store)),
        )
}
