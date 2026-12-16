//! HTTP handlers for the Attendee Networking Directory (`P2-F02`).

use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::get,
};
use loco_rs::prelude::*;
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser},
        listing::lenient_u64,
        valid_json::{present, single_line_opt, ValidJson, ValidQuery},
    },
    models::event_directory_opt_ins::{DirectoryQueryFilter, DEFAULT_DIRECTORY_PAGE_SIZE},
    services::{
        http_rate_limit::{self, RateLimitScope},
        networking_directory::{self as directory_service, UpsertConsentInput},
    },
};

const fn default_directory_page() -> u64 {
    1
}

const fn default_directory_per_page() -> u64 {
    DEFAULT_DIRECTORY_PAGE_SIZE
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, Validate)]
pub struct EventDirectoryQueryParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub q: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub role: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub experience: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub occupation: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub tag: Option<String>,
    #[serde(default = "default_directory_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(
        default = "default_directory_per_page",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 24, message = "per_page must be between 1 and 24."))]
    pub per_page: u64,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpsertDirectoryConsentParams {
    pub opted_in: bool,
    #[serde(default, deserialize_with = "present")]
    pub show_linkedin: Option<bool>,
    #[serde(default = "default_true")]
    pub show_github: bool,
    #[serde(default)]
    pub focus_tags: Vec<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 140, message = "Networking note must not exceed 140 characters."))]
    pub networking_note: Option<String>,
    #[serde(default)]
    pub save_tags_to_profile: Option<bool>,
}

fn private_no_store_json<T: serde::Serialize>(body: &T) -> Result<Response> {
    format::render()
        .header("Cache-Control", "private, no-store")
        .header("Vary", "Cookie")
        .json(body)
}

fn private_no_store_error(err: AppError) -> Response {
    let mut response = loco_rs::Error::from(err).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    headers.insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    response
}

/// `GET /api/v1/events/{event_id}/directory`
#[debug_handler]
pub async fn browse(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<EventDirectoryQueryParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::DirectoryBrowse)
            .await?
    {
        return Ok(resp);
    }

    let filter = DirectoryQueryFilter::parse(
        query.q.as_deref(),
        query.role.as_deref(),
        query.experience.as_deref(),
        query.occupation.as_deref(),
        query.tag.as_deref(),
    )?;

    let view = directory_service::list_directory(
        &ctx,
        &current.actor,
        &event_id,
        &filter,
        query.page,
        query.per_page,
    )
    .await?;
    private_no_store_json(&view)
}

/// `GET /api/v1/events/{event_id}/directory/me`
#[debug_handler]
pub async fn get_me(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::DirectoryBrowse)
            .await?
    {
        return Ok(resp);
    }
    let view = directory_service::get_my_consent(&ctx, &current.actor, &event_id).await?;
    private_no_store_json(&view)
}

/// `PUT /api/v1/events/{event_id}/directory/me`
#[debug_handler]
pub async fn put_me(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpsertDirectoryConsentParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::DirectoryConsent)
            .await?
    {
        return Ok(resp);
    }
    let view = directory_service::upsert_my_consent(
        &ctx,
        &current.actor,
        &event_id,
        UpsertConsentInput {
            opted_in: params.opted_in,
            show_linkedin: params.show_linkedin,
            show_github: params.show_github,
            focus_tags: params.focus_tags,
            networking_note: params.networking_note,
            save_tags_to_profile: params.save_tags_to_profile.unwrap_or(false),
        },
    )
    .await?;
    private_no_store_json(&view)
}

/// `DELETE /api/v1/events/{event_id}/directory/me`
#[debug_handler]
pub async fn delete_me(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::DirectoryConsent)
            .await?
    {
        return Ok(resp);
    }
    let view = directory_service::withdraw_my_consent(&ctx, &current.actor, &event_id).await?;
    private_no_store_json(&view)
}

/// `GET /api/v1/events/{event_id}/directory/{member_id}/avatar`
#[debug_handler]
pub async fn member_avatar(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, member_id)): Path<(String, String)>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::DirectoryBrowse)
            .await?
    {
        return Ok(resp);
    }

    let download =
        match directory_service::fetch_member_avatar(&ctx, &current.actor, &event_id, &member_id)
            .await
        {
            Ok(res) => res,
            Err(err) => return Ok(private_no_store_error(err)),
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
        header::HeaderValue::from_static("inline; filename=\"directory-avatar.webp\""),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    headers.insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    Ok(response)
}

/// `GET /api/v1/tags/suggestions`
#[debug_handler]
pub async fn tag_suggestions(
    State(_ctx): State<AppContext>,
    _viewer: OptionalUser,
) -> Result<Response> {
    format::render()
        .header("Cache-Control", "public, max-age=3600")
        .json(directory_service::list_tag_suggestions())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/tags/suggestions", get(tag_suggestions))
        .add("/events/{event_id}/directory", get(browse))
        .add(
            "/events/{event_id}/directory/me",
            get(get_me).put(put_me).delete(delete_me),
        )
        .add(
            "/events/{event_id}/directory/{member_id}/avatar",
            get(member_avatar),
        )
}
