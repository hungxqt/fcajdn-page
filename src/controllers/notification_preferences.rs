//! Notification preferences #11 to #13 (design 8.4). Handlers parse, call
//! `services::notification_preferences` and render.

use axum::{
    body::{to_bytes, Body},
    extract::{Form, FromRequest, Multipart, Query, Request},
    http::{
        header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE},
        HeaderValue,
    },
};
use loco_rs::{
    controller::middleware::remote_ip::RemoteIP,
    prelude::{
        debug_handler, delete, format, get, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        valid_json::{single_line_opt, ValidJson},
    },
    services::{
        http_rate_limit::{self, RateLimitScope},
        notification_preferences,
    },
    views::notifications::{PreferencesResponse, SubscriptionsResponse, UnsubscribeView},
};

const ONE_CLICK_MAX_BODY_BYTES: usize = 8192;
const ONE_CLICK_MAX_MULTIPART_PARTS: usize = 8;

/// One entry of the `PUT` body. A missing or non-boolean field is `invalid_request`; the type
/// itself is checked against the catalogue by the service (`validation_failed`).
#[derive(Debug, Deserialize)]
pub struct PreferenceInput {
    #[serde(rename = "type")]
    pub notification_type: String,
    pub email_enabled: bool,
}

#[derive(Debug, Deserialize, Validate)]
pub struct UpdatePreferencesParams {
    pub preferences: Vec<PreferenceInput>,
}

/// No `Debug` derive: the token is a credential.
#[derive(Deserialize, Validate)]
pub struct UnsubscribeParams {
    pub token: String,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpsertSubscriptionParams {
    #[serde(default)]
    pub series_id: Option<Uuid>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub topic_tag: Option<String>,
    #[serde(default = "default_true")]
    pub email_enabled: bool,
}

const fn default_true() -> bool {
    true
}

/// No `Debug` derive: the query token is a credential and must never be logged.
#[derive(Deserialize)]
struct OneClickUnsubscribeQuery {
    token: String,
}

fn with_no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn content_type_essence(raw: &str) -> &str {
    raw.split(';').next().unwrap_or("").trim()
}

fn is_valid_one_click_pairs(pairs: Vec<(String, String)>) -> bool {
    pairs
        .into_iter()
        .any(|(key, value)| key.eq_ignore_ascii_case("List-Unsubscribe") && value == "One-Click")
}

async fn validate_one_click_body(ctx: &AppContext, req: Request) -> Result<String> {
    let (parts, body) = req.into_parts();

    if let Some(len_header) = parts.headers.get(CONTENT_LENGTH) {
        let len: usize = len_header
            .to_str()
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .ok_or_else(|| AppError::InvalidRequest("invalid content-length".into()))?;
        if len > ONE_CLICK_MAX_BODY_BYTES {
            return Err(AppError::PayloadTooLarge.into());
        }
    }

    let bytes = to_bytes(body, ONE_CLICK_MAX_BODY_BYTES)
        .await
        .map_err(|_| AppError::PayloadTooLarge)?;

    let Query(query) = Query::<OneClickUnsubscribeQuery>::try_from_uri(&parts.uri)
        .map_err(|_| AppError::InvalidRequest("missing one-click unsubscribe token".into()))?;

    let content_type = parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(content_type_essence)
        .unwrap_or("");

    let confirmed =
        if content_type.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
            let rebuilt = Request::from_parts(parts, Body::from(bytes));
            let Form(pairs) = Form::<Vec<(String, String)>>::from_request(rebuilt, ctx)
                .await
                .map_err(|_| AppError::InvalidRequest("invalid one-click form body".into()))?;
            is_valid_one_click_pairs(pairs)
        } else if content_type.eq_ignore_ascii_case("multipart/form-data") {
            let rebuilt = Request::from_parts(parts, Body::from(bytes));
            let mut multipart = Multipart::from_request(rebuilt, ctx)
                .await
                .map_err(|_| AppError::InvalidRequest("invalid one-click multipart body".into()))?;
            let mut seen_parts: usize = 0;
            let mut found = false;
            while let Some(field) = multipart.next_field().await.map_err(|_| {
                AppError::InvalidRequest("malformed one-click multipart field".into())
            })? {
                seen_parts += 1;
                if seen_parts > ONE_CLICK_MAX_MULTIPART_PARTS {
                    return Err(AppError::InvalidRequest(
                        "too many multipart parts in one-click body".into(),
                    )
                    .into());
                }
                let is_target_name = field
                    .name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("List-Unsubscribe"));
                let value = field.text().await.map_err(|_| {
                    AppError::InvalidRequest("non-utf8 one-click multipart field".into())
                })?;
                if is_target_name && value == "One-Click" {
                    found = true;
                }
            }
            found
        } else {
            return Err(AppError::InvalidRequest(
                "unsupported one-click unsubscribe content-type".into(),
            )
            .into());
        };

    if !confirmed {
        return Err(
            AppError::InvalidRequest("missing List-Unsubscribe=One-Click field".into()).into(),
        );
    }

    Ok(query.token)
}

/// `GET /api/v1/me/notification-preferences` (#11).
#[debug_handler]
async fn show(State(ctx): State<AppContext>, current: CurrentUser) -> Result<Response> {
    let states = notification_preferences::list(&ctx, current.user.id).await?;
    format::json(PreferencesResponse::new(&states))
}

/// `PUT /api/v1/me/notification-preferences` (#12).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpdatePreferencesParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::UnsubscribeUser)
            .await?
    {
        return Ok(resp);
    }
    let changes: Vec<(String, bool)> = params
        .preferences
        .into_iter()
        .map(|p| (p.notification_type, p.email_enabled))
        .collect();
    let states = notification_preferences::update(&ctx, current.user.id, &changes).await?;
    format::json(PreferencesResponse::new(&states))
}

/// `POST /api/v1/notification-preferences/unsubscribe` (#13). Public: the token is the credential.
#[debug_handler]
async fn unsubscribe(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    ValidJson(params): ValidJson<UnsubscribeParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::UnsubscribeIp).await?
    {
        return Ok(resp);
    }
    let kind = notification_preferences::unsubscribe(&ctx, &params.token).await?;
    Ok(with_no_store(format::json(UnsubscribeView::new(kind))?))
}

/// `POST /api/v1/notification-preferences/unsubscribe-one-click` (`API-117`, RFC 8058).
#[debug_handler]
async fn unsubscribe_one_click(
    State(ctx): State<AppContext>,
    ip: RemoteIP,
    req: Request,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_ip_scope(&ctx, ip, RateLimitScope::UnsubscribeIp).await?
    {
        return Ok(resp);
    }
    let token = validate_one_click_body(&ctx, req).await?;
    let kind = notification_preferences::unsubscribe(&ctx, &token).await?;
    Ok(with_no_store(format::json(UnsubscribeView::new(kind))?))
}

/// `GET /api/v1/me/notification-preferences/subscriptions` (`Finding 34`).
#[debug_handler]
async fn list_subscriptions(
    State(ctx): State<AppContext>,
    current: CurrentUser,
) -> Result<Response> {
    let rows = notification_preferences::list_subscriptions(&ctx, current.user.id).await?;
    format::json(SubscriptionsResponse::new(&rows))
}

/// `POST /api/v1/me/notification-preferences/subscriptions` (`Finding 34`).
#[debug_handler]
async fn upsert_subscription(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidJson(params): ValidJson<UpsertSubscriptionParams>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::UnsubscribeUser)
            .await?
    {
        return Ok(resp);
    }
    let rows = notification_preferences::upsert_subscription(
        &ctx,
        current.user.id,
        params.series_id,
        params.topic_tag,
        params.email_enabled,
    )
    .await?;
    format::json(SubscriptionsResponse::new(&rows))
}

/// `DELETE /api/v1/me/notification-preferences/subscriptions/{scope_key}` (`Finding 34`).
#[debug_handler]
async fn delete_subscription(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(scope_key): Path<String>,
) -> Result<Response> {
    if let Some(resp) =
        http_rate_limit::check_user_scope(&ctx, current.actor.id, RateLimitScope::UnsubscribeUser)
            .await?
    {
        return Ok(resp);
    }
    notification_preferences::delete_subscription(&ctx, current.user.id, &scope_key).await?;
    Ok(loco_rs::prelude::IntoResponse::into_response(
        axum::http::StatusCode::NO_CONTENT,
    ))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1")
        .add("/me/notification-preferences", get(show).put(update))
        .add(
            "/me/notification-preferences/subscriptions",
            get(list_subscriptions).post(upsert_subscription),
        )
        .add(
            "/me/notification-preferences/subscriptions/{scope_key}",
            delete(delete_subscription),
        )
        .add("/notification-preferences/unsubscribe", post(unsubscribe))
        .add(
            "/notification-preferences/unsubscribe-one-click",
            post(unsubscribe_one_click),
        )
}
