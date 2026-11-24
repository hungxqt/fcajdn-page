//! Event cover banner endpoints (`API-89`, `API-90`, `API-91`; Finding 7).

use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, DefaultBodyLimit, FromRequest, Path, Request, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, put},
};
use loco_rs::prelude::*;
use serde_json::{json, Value};
use tower_http::limit::RequestBodyLimitLayer;

use crate::{
    errors::AppError,
    extractors::current_user::{CurrentUser, OptionalUser},
    services::{
        event_banners::{
            self, ensure_event_banners_enabled, parse_if_match_header,
            parse_upload_attempt_id_header, EventBannerError,
        },
        events as events_service,
    },
    settings::{AppSettings, EVENT_BANNER_MAX_BODY_BYTES_CAP},
    views::events::AdminEventView,
};

/// Enforces Axum/Loco's inherited global `DefaultBodyLimit` on non-upload banner routes
/// without triggering the 5 MiB exception scoped exclusively to `PUT /api/v1/admin/events/{event_id}/banner`.
struct EnforceGlobalBodyLimit;

impl<S> FromRequest<S> for EnforceGlobalBodyLimit
where
    S: Send + Sync,
{
    type Rejection = loco_rs::Error;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Bytes::from_request(req, state).await {
            Ok(_) => Ok(Self),
            Err(BytesRejection::FailedToBufferBody(err))
                if err.status() == StatusCode::PAYLOAD_TOO_LARGE =>
            {
                Err(AppError::PayloadTooLarge.into())
            }
            Err(_) => Err(AppError::InvalidRequest("failed reading request body".into()).into()),
        }
    }
}

fn error_detail_response(
    status: StatusCode,
    code: &str,
    description: &str,
    errors: Option<Value>,
    retry_after: Option<String>,
) -> Response {
    let mut body = serde_json::Map::new();
    body.insert("error".to_string(), json!(code));
    body.insert("description".to_string(), json!(description));
    if let Some(errs) = errors {
        body.insert("errors".to_string(), errs);
    }
    let mut response = (status, axum::Json(Value::Object(body))).into_response();
    if let Some(retry) = retry_after {
        if let Ok(val) = header::HeaderValue::from_str(&retry) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
    }
    response
}

async fn payload_too_large_json_on_413(response: Response) -> Response {
    if response.status() != StatusCode::PAYLOAD_TOO_LARGE {
        return response;
    }
    let already_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("application/json"));
    if already_json {
        return response;
    }
    error_detail_response(
        StatusCode::PAYLOAD_TOO_LARGE,
        AppError::PayloadTooLarge.code(),
        AppError::PayloadTooLarge.description(),
        None,
        None,
    )
}

fn map_banner_err(err: EventBannerError) -> Result<Response> {
    match err {
        EventBannerError::InvalidIfMatch => Ok(error_detail_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "The request is invalid.",
            Some(json!({
                "if_match": [{
                    "code": "invalid_precondition",
                    "message": "The If-Match header is invalid."
                }]
            })),
            None,
        )),
        EventBannerError::PreconditionFailed { current_version } => Ok(error_detail_response(
            StatusCode::PRECONDITION_FAILED,
            "precondition_failed",
            "The event cover image has changed. Reload the page and try again.",
            Some(json!({
                "banner_version": current_version.to_string(),
            })),
            None,
        )),
        EventBannerError::ConcurrentUploadInProgress {
            attempt_id,
            upload_expires_at,
        } => Ok(error_detail_response(
            StatusCode::CONFLICT,
            "concurrent_upload_in_progress",
            "Another event cover image upload is already in progress.",
            Some(json!({
                "upload": {
                    "attempt_id": attempt_id,
                    "upload_expires_at": upload_expires_at,
                }
            })),
            None,
        )),
        EventBannerError::UploadExpired { attempt_id } => Ok(error_detail_response(
            StatusCode::CONFLICT,
            "banner_upload_expired",
            "The event cover image upload has expired.",
            attempt_id.map(|id| {
                json!({
                    "upload": {
                        "attempt_id": id,
                        "state": "retired",
                        "retry": "new_attempt",
                    }
                })
            }),
            None,
        )),
        EventBannerError::UploadRetired => Ok(error_detail_response(
            StatusCode::CONFLICT,
            "banner_upload_retired",
            "This event cover image upload has ended and cannot be resumed.",
            None,
            None,
        )),
        EventBannerError::BannerUnavailable => Ok(error_detail_response(
            StatusCode::NOT_FOUND,
            "banner_unavailable",
            "The event cover image is currently unavailable.",
            None,
            None,
        )),
        EventBannerError::RateLimited {
            retry_after_seconds,
        } => Ok(error_detail_response(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            "You are doing that too quickly. Wait a moment and try again.",
            None,
            Some(retry_after_seconds.max(1).to_string()),
        )),
        EventBannerError::App(app_err) => Err(app_err.into()),
    }
}

fn json_with_etag_no_store<T: serde::Serialize>(value: &T, etag: &str) -> Result<Response> {
    let mut response = format::json(value)?;
    if let Ok(val) = header::HeaderValue::from_str(etag) {
        response.headers_mut().insert(header::ETAG, val);
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `PUT /api/v1/admin/events/{event_id}/banner` (API-89).
#[debug_handler]
async fn upload(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    headers: HeaderMap,
    Path(event_id): Path<String>,
    req: Request,
) -> Result<Response> {
    if !current.actor.is_admin() {
        return Err(AppError::Forbidden.into());
    }
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let expected_version = match parse_if_match_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_banner_err(err),
    };
    let attempt_id = match parse_upload_attempt_id_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_banner_err(err),
    };
    let settings = AppSettings::get(&ctx)?;
    if let Err(err) = ensure_event_banners_enabled(&settings) {
        return map_banner_err(err);
    }

    let result = match event_banners::upload_banner(
        &ctx,
        &current.actor,
        current.user.token_version,
        &event_id,
        expected_version,
        attempt_id,
        req,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => return map_banner_err(err),
    };

    let counts =
        events_service::load_admin_event_counts(&ctx, &current.actor, &result.event).await?;
    let intake_questions = crate::models::event_intake_questions::Model::find_active_for_event(
        &ctx.db,
        result.event.id,
    )
    .await?
    .iter()
    .map(crate::views::intake_questions::IntakeQuestionView::from)
    .collect();
    let view = AdminEventView::from_counts(&result.event, counts)
        .with_banner(Some(&result.banner))
        .with_intake_questions(intake_questions);
    json_with_etag_no_store(&view, &result.etag)
}

/// `DELETE /api/v1/admin/events/{event_id}/banner` (API-90).
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    headers: HeaderMap,
    Path(event_id): Path<String>,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    if !current.actor.is_admin() {
        return Err(AppError::Forbidden.into());
    }
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let expected_version = match parse_if_match_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_banner_err(err),
    };

    let result = match event_banners::remove_banner(
        &ctx,
        &current.actor,
        current.user.token_version,
        &event_id,
        expected_version,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => return map_banner_err(err),
    };

    let counts =
        events_service::load_admin_event_counts(&ctx, &current.actor, &result.event).await?;
    let intake_questions = crate::models::event_intake_questions::Model::find_active_for_event(
        &ctx.db,
        result.event.id,
    )
    .await?
    .iter()
    .map(crate::views::intake_questions::IntakeQuestionView::from)
    .collect();
    let view = AdminEventView::from_counts(&result.event, counts)
        .with_banner(None)
        .with_intake_questions(intake_questions);
    json_with_etag_no_store(&view, &result.etag)
}

/// `GET /api/v1/events/{event_id}/banner/{banner_id}` (API-91).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: OptionalUser,
    headers: HeaderMap,
    Path((event_id, banner_id)): Path<(String, String)>,
) -> Result<Response> {
    let viewer = current.0.as_ref().map(|c| &c.actor);
    let download =
        match event_banners::fetch_banner_bytes(&ctx, viewer, &event_id, &banner_id).await {
            Ok(res) => res,
            Err(err) => {
                let mut resp = match map_banner_err(err) {
                    Ok(r) => r,
                    Err(loco_err) => loco_err.into_response(),
                };
                resp.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("private, no-store"),
                );
                resp.headers_mut()
                    .insert(header::VARY, header::HeaderValue::from_static("Cookie"));
                return Ok(resp);
            }
        };

    let if_none_match = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|inm| {
            inm.split(',')
                .map(str::trim)
                .any(|tag| tag == "*" || tag == download.etag)
        });

    let mut response = if if_none_match {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (StatusCode::OK, download.bytes).into_response()
    };

    let res_headers = response.headers_mut();
    if !if_none_match {
        res_headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("image/webp"),
        );
        res_headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            header::HeaderValue::from_static("nosniff"),
        );
        res_headers.insert(
            header::CONTENT_DISPOSITION,
            header::HeaderValue::from_static("inline; filename=\"event-banner.webp\""),
        );
    }
    if let Ok(etag_val) = header::HeaderValue::from_str(&download.etag) {
        res_headers.insert(header::ETAG, etag_val);
    }

    if download.is_public {
        res_headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("public, max-age=86400, immutable"),
        );
    } else {
        res_headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("private, no-store"),
        );
        res_headers.insert(header::VARY, header::HeaderValue::from_static("Cookie"));
    }

    Ok(response)
}

pub fn routes(ctx: &AppContext) -> Routes {
    let max_body_bytes = AppSettings::get(ctx)
        .map(|s| s.event_banners.max_body_bytes)
        .unwrap_or(EVENT_BANNER_MAX_BODY_BYTES_CAP);

    let upload_route = put(upload)
        .route_layer(DefaultBodyLimit::max(max_body_bytes))
        .route_layer(RequestBodyLimitLayer::new(max_body_bytes))
        .route_layer(axum::middleware::map_response(
            payload_too_large_json_on_413,
        ));

    Routes::new()
        .prefix("/api/v1")
        .add("/admin/events/{event_id}/banner", upload_route)
        .add("/admin/events/{event_id}/banner", delete(remove))
        .add("/events/{event_id}/banner/{banner_id}", get(show))
}
