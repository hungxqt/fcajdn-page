//! HTTP controllers for the Event Photo Gallery public/participant & organizer/admin APIs.

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, get, patch, post, put, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use tower_http::limit::RequestBodyLimitLayer;
use uuid::Uuid;
use validator::Validate;

use crate::{
    controllers::event_banners::{payload_too_large_json_on_413, EnforceGlobalBodyLimit},
    errors::AppError,
    extractors::{
        current_user::{CurrentUser, OptionalUser, StaffOrAdmin},
        valid_json::{double_option, ValidJson, ValidQuery},
    },
    services::{
        avatar_codec::read_photo_upload_parts,
        event_photos::{
            self, StreamPhotoOutcome, TakedownFilterStatus, UpdateAlbumPatch, UpdatePhotoPatch,
            UploadPhotoOutcome,
        },
        http_rate_limit::{self, RateLimitScope},
    },
    settings::{AppSettings, EVENT_PHOTO_MAX_BODY_BYTES_CAP},
    views::tickets::with_no_store,
};

#[derive(Debug, Default, Deserialize, Validate)]
struct GalleryListQuery {
    featured_only: Option<bool>,
    page: Option<u64>,
    page_size: Option<u64>,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct StreamVariantQuery {
    download: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
struct CreateTakedownParams {
    reason: String,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct UpdateAlbumParams {
    visibility: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    cover_photo_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    album_note: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    photographer_credit: Option<Option<String>>,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct UpdatePhotoParams {
    #[serde(default, deserialize_with = "double_option")]
    caption: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    alt_text: Option<Option<String>>,
    is_featured: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
struct ReorderPhotosParams {
    photo_ids: Vec<Uuid>,
}

#[derive(Debug, Default, Deserialize, Validate)]
struct AdminTakedownListQuery {
    status: Option<String>,
    page: Option<u64>,
    page_size: Option<u64>,
}

#[derive(Debug, Deserialize, Validate)]
struct ResolveTakedownParams {
    decision: String,
    #[serde(default)]
    resolution_note: Option<String>,
}

fn cache_control_for_visibility(is_public: bool) -> &'static str {
    if is_public {
        "public, max-age=86400, immutable"
    } else {
        "private, no-store"
    }
}

fn apply_image_cache_headers(headers: &mut axum::http::HeaderMap, etag: &str, is_public: bool) {
    if let Ok(val) = HeaderValue::from_str(cache_control_for_visibility(is_public)) {
        headers.insert(header::CACHE_CONTROL, val);
    }
    if let Ok(val) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, val);
    }
    if !is_public {
        headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
}

/// `GET /api/v1/events/{event_id}/photos`
#[debug_handler]
async fn public_list(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<GalleryListQuery>,
) -> Result<Response> {
    let view = event_photos::list_public_photos(
        &ctx,
        viewer.as_ref().map(|v| &v.actor),
        &event_id,
        query.featured_only.unwrap_or(false),
        query.page.unwrap_or(1),
        query.page_size.unwrap_or(24),
    )
    .await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `GET /api/v1/events/{event_id}/photos/{photo_id}/{variant}`
#[debug_handler]
async fn stream_variant(
    State(ctx): State<AppContext>,
    OptionalUser(viewer): OptionalUser,
    Path((event_id, photo_id, variant)): Path<(String, String, String)>,
    ValidQuery(query): ValidQuery<StreamVariantQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    let is_download = matches!(
        query.download.as_deref().map(str::trim),
        Some("1" | "true" | "yes")
    );

    match event_photos::stream_photo_variant(
        &ctx,
        viewer.as_ref().map(|v| &v.actor),
        &event_id,
        &photo_id,
        &variant,
        is_download,
        &headers,
    )
    .await?
    {
        StreamPhotoOutcome::NotModified { etag, is_public } => {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::NOT_MODIFIED;
            apply_image_cache_headers(resp.headers_mut(), &etag, is_public);
            Ok(resp)
        }
        StreamPhotoOutcome::Found {
            bytes,
            etag,
            is_public,
            download_filename,
        } => {
            let mut resp = Response::new(Body::from(bytes));
            *resp.status_mut() = StatusCode::OK;
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
            apply_image_cache_headers(resp.headers_mut(), &etag, is_public);
            let disp = match download_filename {
                Some(name) => {
                    // Omit ETag on attachment downloads so upstream ETag middleware never turns a
                    // `?download=1` request carrying an inline If-None-Match into 304 Not Modified.
                    resp.headers_mut().remove(header::ETAG);
                    format!("attachment; filename=\"{name}\"")
                }
                None => "inline".to_string(),
            };
            if let Ok(val) = HeaderValue::from_str(&disp) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
            }
            Ok(resp)
        }
    }
}

/// `POST /api/v1/events/{event_id}/photos/{photo_id}/takedown-requests`
#[debug_handler]
async fn create_takedown(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((event_id, photo_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<CreateTakedownParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::PhotoTakedownCreate,
    )
    .await?
    {
        return Ok(resp);
    }

    let created = event_photos::create_takedown_request(
        &ctx,
        &current.actor,
        &event_id,
        &photo_id,
        &params.reason,
    )
    .await?;

    Ok((StatusCode::CREATED, axum::Json(created)).into_response())
}

/// `GET /api/v1/admin/events/{event_id}/photos`
#[debug_handler]
async fn admin_list(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let view = event_photos::list_admin_photos(&ctx, &staff.actor, &event_id).await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `PATCH /api/v1/admin/events/{event_id}/photo-album`
#[debug_handler]
async fn admin_update_album(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<UpdateAlbumParams>,
) -> Result<Response> {
    let view = event_photos::update_album(
        &ctx,
        &staff.actor,
        &event_id,
        UpdateAlbumPatch {
            visibility: params.visibility,
            cover_photo_id: params.cover_photo_id,
            album_note: params.album_note,
            photographer_credit: params.photographer_credit,
        },
    )
    .await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `POST /api/v1/admin/events/{event_id}/photos` (multipart upload, route-scoped 10 MiB limit).
#[debug_handler]
async fn admin_upload(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    headers: HeaderMap,
    req: Request,
) -> Result<Response> {
    let attempt_id = event_photos::parse_upload_attempt_id_header(&headers)?;

    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, staff.actor.id, RateLimitScope::EventPhotoUpload)
            .await?
    {
        return Ok(resp);
    }

    let settings = AppSettings::get(&ctx)?;
    if !settings.event_photos.enabled {
        return Err(AppError::ServiceUnavailable("event photo uploads are disabled".into()).into());
    }

    let multipart =
        read_photo_upload_parts(req, &ctx, settings.event_photos.max_size_bytes).await?;

    match event_photos::upload_photo(&ctx, &staff.actor, &event_id, attempt_id, multipart).await? {
        UploadPhotoOutcome::Created(view) => {
            Ok((StatusCode::CREATED, axum::Json(view)).into_response())
        }
        UploadPhotoOutcome::Existing(view) => {
            Ok((StatusCode::OK, axum::Json(view)).into_response())
        }
    }
}

/// `PATCH /api/v1/admin/events/{event_id}/photos/{photo_id}`
#[debug_handler]
async fn admin_update_photo(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, photo_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<UpdatePhotoParams>,
) -> Result<Response> {
    let view = event_photos::update_photo(
        &ctx,
        &staff.actor,
        &event_id,
        &photo_id,
        UpdatePhotoPatch {
            caption: params.caption,
            alt_text: params.alt_text,
            is_featured: params.is_featured,
        },
    )
    .await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `PUT /api/v1/admin/events/{event_id}/photos/order`
#[debug_handler]
async fn admin_reorder(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<ReorderPhotosParams>,
) -> Result<Response> {
    let view =
        event_photos::reorder_photos(&ctx, &staff.actor, &event_id, &params.photo_ids).await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `DELETE /api/v1/admin/events/{event_id}/photos/{photo_id}`
#[debug_handler]
async fn admin_delete_photo(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, photo_id)): Path<(String, String)>,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    event_photos::retire_photo(&ctx, &staff.actor, &event_id, &photo_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /api/v1/admin/events/{event_id}/photo-takedown-requests`
#[debug_handler]
async fn admin_list_takedowns(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AdminTakedownListQuery>,
) -> Result<Response> {
    let status = TakedownFilterStatus::parse(query.status.as_deref())?;
    let view = event_photos::list_takedown_requests(
        &ctx,
        &staff.actor,
        &event_id,
        status,
        query.page.unwrap_or(1),
        query.page_size.unwrap_or(20),
    )
    .await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

/// `POST /api/v1/admin/events/{event_id}/photo-takedown-requests/{request_id}/resolve`
#[debug_handler]
async fn admin_resolve_takedown(
    State(ctx): State<AppContext>,
    StaffOrAdmin(staff): StaffOrAdmin,
    Path((event_id, request_id)): Path<(String, String)>,
    ValidJson(params): ValidJson<ResolveTakedownParams>,
) -> Result<Response> {
    let view = event_photos::resolve_takedown_request(
        &ctx,
        &staff.actor,
        &event_id,
        &request_id,
        &params.decision,
        params.resolution_note,
    )
    .await?;
    Ok((StatusCode::OK, axum::Json(view)).into_response())
}

pub fn routes(ctx: &AppContext) -> Routes {
    let max_body_bytes = AppSettings::get(ctx)
        .map(|s| s.event_photos.max_body_bytes)
        .unwrap_or(EVENT_PHOTO_MAX_BODY_BYTES_CAP);

    let upload_route = post(admin_upload)
        .route_layer(DefaultBodyLimit::max(max_body_bytes))
        .route_layer(RequestBodyLimitLayer::new(max_body_bytes))
        .route_layer(axum::middleware::map_response(
            payload_too_large_json_on_413,
        ))
        .route_layer(axum::middleware::map_response(with_no_store));

    Routes::new()
        .prefix("/api/v1")
        .add(
            "/events/{event_id}/photos",
            get(public_list).route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/events/{event_id}/photos/{photo_id}/{variant}",
            get(stream_variant),
        )
        .add(
            "/events/{event_id}/photos/{photo_id}/takedown-requests",
            post(create_takedown).route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/photos",
            get(admin_list)
                .route_layer(axum::middleware::map_response(with_no_store))
                .merge(upload_route),
        )
        .add(
            "/admin/events/{event_id}/photo-album",
            patch(admin_update_album).route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/photos/order",
            put(admin_reorder).route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/photos/{photo_id}",
            patch(admin_update_photo)
                .delete(admin_delete_photo)
                .route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/photo-takedown-requests",
            get(admin_list_takedowns).route_layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/admin/events/{event_id}/photo-takedown-requests/{request_id}/resolve",
            post(admin_resolve_takedown).route_layer(axum::middleware::map_response(with_no_store)),
        )
}
