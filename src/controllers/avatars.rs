//! User avatar endpoints (API-54, API-55, API-56, API-60, API-61; design 4.6, 8.13, 8.18, 13.6.1).

use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, DefaultBodyLimit, FromRequest, Path, Request},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, post, put},
};
use loco_rs::prelude::*;
use serde_json::{json, Value};
use tower_http::limit::RequestBodyLimitLayer;

use crate::{
    errors::AppError,
    extractors::current_user::CurrentUser,
    services::avatars::{
        self, ensure_avatars_enabled, parse_if_match_header, parse_upload_attempt_id_header,
        AvatarError,
    },
    settings::{AppSettings, AVATAR_MAX_BODY_BYTES_CAP},
    views::users::{AvatarUploadStatusView, UserView},
};

/// Enforces Axum/Loco's inherited global `DefaultBodyLimit` on non-upload `/me/avatar` routes
/// without triggering the 2,162,688-byte exception scoped exclusively to `PUT /api/v1/me/avatar`.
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

fn map_avatar_err(err: AvatarError) -> Result<Response> {
    match err {
        AvatarError::InvalidIfMatch => Ok(error_detail_response(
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
        AvatarError::RateLimited {
            retry_after_seconds,
        } => Ok(error_detail_response(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            "You are doing that too quickly. Wait a moment and try again.",
            None,
            Some(retry_after_seconds.max(1).to_string()),
        )),
        AvatarError::App(app_err) => Err(app_err.into()),
    }
}

fn json_with_etag_no_store<T: serde::Serialize>(value: &T, etag: Option<&str>) -> Result<Response> {
    let mut response = format::json(value)?;
    if let Some(tag) = etag {
        if let Ok(header_val) = header::HeaderValue::from_str(tag) {
            response.headers_mut().insert(header::ETAG, header_val);
        }
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

/// `PUT /api/v1/me/avatar` (API-54).
#[debug_handler]
async fn upload(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    headers: HeaderMap,
    req: Request,
) -> Result<Response> {
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let expected_version = match parse_if_match_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_avatar_err(err),
    };
    let attempt_id = parse_upload_attempt_id_header(&headers)?;
    let settings = AppSettings::get(&ctx)?;
    ensure_avatars_enabled(&settings)?;

    let result = match avatars::upload_avatar(
        &ctx,
        &current.actor,
        current.user.token_version,
        expected_version,
        attempt_id,
        req,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => return map_avatar_err(err),
    };

    let view = UserView::with_avatar(&result.user, Some(&result.avatar));
    json_with_etag_no_store(&view, Some(&result.etag))
}

/// `DELETE /api/v1/me/avatar` (API-55).
#[debug_handler]
async fn remove(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    headers: HeaderMap,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let expected_version = match parse_if_match_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_avatar_err(err),
    };

    let result = avatars::remove_avatar(
        &ctx,
        &current.actor,
        current.user.token_version,
        expected_version,
    )
    .await?;

    let view = UserView::new(&result.user);
    json_with_etag_no_store(&view, Some(&result.etag))
}

/// `GET /api/v1/users/{user_id}/avatar/{avatar_id}` (API-56).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((user_id, avatar_id)): Path<(String, String)>,
) -> Result<Response> {
    let download = avatars::fetch_avatar_bytes(
        &ctx,
        &current.actor,
        current.user.email_verified_at.is_some(),
        &user_id,
        &avatar_id,
    )
    .await?;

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
        header::HeaderValue::from_static("inline; filename=\"avatar.webp\""),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

/// `POST /api/v1/me/avatar/uploads/{attempt_id}/abandon` (API-60).
#[debug_handler]
async fn abandon(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    headers: HeaderMap,
    Path(attempt_id): Path<String>,
    _body_limit: EnforceGlobalBodyLimit,
) -> Result<Response> {
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let expected_version = match parse_if_match_header(&headers) {
        Ok(v) => v,
        Err(err) => return map_avatar_err(err),
    };

    let snap = avatars::abandon_upload(
        &ctx,
        &current.actor,
        current.user.token_version,
        expected_version,
        &attempt_id,
    )
    .await?;

    let view =
        AvatarUploadStatusView::new(&snap.attempt_row, &snap.owner, snap.active_avatar.as_ref());
    json_with_etag_no_store(&view, Some(&snap.etag))
}

/// `GET /api/v1/me/avatar/uploads/{attempt_id}` (API-61).
#[debug_handler]
async fn upload_status(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(attempt_id): Path<String>,
) -> Result<Response> {
    if current.user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified.into());
    }

    let snap = avatars::get_upload_status(
        &ctx,
        &current.actor,
        current.user.token_version,
        &attempt_id,
    )
    .await?;

    let view =
        AvatarUploadStatusView::new(&snap.attempt_row, &snap.owner, snap.active_avatar.as_ref());
    json_with_etag_no_store(&view, None)
}

pub fn routes(ctx: &AppContext) -> Routes {
    let max_body_bytes = AppSettings::get(ctx)
        .map(|s| s.avatars.max_body_bytes)
        .unwrap_or(AVATAR_MAX_BODY_BYTES_CAP);

    // Route-scoped body limit applies ONLY to `PUT /api/v1/me/avatar` via `MethodRouter::route_layer`,
    // keeping `DELETE` / `POST` / other methods / trailing slash / JSON routes at global 1 MB.
    let upload_route = put(upload)
        .route_layer(DefaultBodyLimit::max(max_body_bytes))
        .route_layer(RequestBodyLimitLayer::new(max_body_bytes))
        .route_layer(axum::middleware::map_response(
            payload_too_large_json_on_413,
        ));

    Routes::new()
        .prefix("/api/v1")
        .add("/me/avatar", upload_route)
        .add("/me/avatar", delete(remove))
        .add("/me/avatar/uploads/{attempt_id}/abandon", post(abandon))
        .add("/me/avatar/uploads/{attempt_id}", get(upload_status))
        .add("/users/{user_id}/avatar/{avatar_id}", get(show))
}
