//! Admin ChatOps webhook configuration and delivery history endpoints (`P3-F03`).
//!
//! All 7 routes enforce `RequireAdmin` (global active MFA-verified admins only), CSRF protection on
//! state-changing requests, `Cache-Control: no-store`, and dedicated rate limits:
//! - `GET    /api/v1/admin/chatops/endpoints`
//! - `POST   /api/v1/admin/chatops/endpoints`
//! - `GET    /api/v1/admin/chatops/endpoints/{endpoint_id}`
//! - `PATCH  /api/v1/admin/chatops/endpoints/{endpoint_id}`
//! - `DELETE /api/v1/admin/chatops/endpoints/{endpoint_id}`
//! - `POST   /api/v1/admin/chatops/endpoints/{endpoint_id}/test`
//! - `GET    /api/v1/admin/chatops/deliveries`

use std::str::FromStr;

use axum::{
    http::StatusCode,
    routing::{get, post},
};
use loco_rs::prelude::{debug_handler, format, AppContext, Path, Response, Result, Routes, State};
use serde::Deserialize;
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::RequireAdmin,
        valid_json::{single_line_nonempty_opt, single_line_opt, ValidJson, ValidQuery},
    },
    models::{
        chatops_deliveries::ChatopsDeliveryStatus,
        chatops_endpoints::{ChatopsProvider, ChatopsTriggerType},
    },
    services::{
        chatops::{self, DeliveryListFilter, EndpointListFilter},
        http_rate_limit::{self, RateLimitScope},
    },
    views::{
        chatops::{CreateChatopsEndpointRequest, UpdateChatopsEndpointRequest},
        tickets::with_no_store,
    },
};

fn parse_uuid_param(raw: &str, field: &'static str) -> std::result::Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim())
        .map_err(|_| AppError::validation(field, "invalid_id", "Invalid UUID identifier."))
}

fn parse_opt_uuid_param(
    raw: Option<&str>,
    field: &'static str,
) -> std::result::Result<Option<Uuid>, AppError> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_param(s, field))
        .transpose()
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct EndpointsListQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub event_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub provider: Option<String>,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct DeliveriesListQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub endpoint_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub event_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub trigger_type: Option<String>,
    pub page: Option<u64>,
    pub page_size: Option<u64>,
}

/// `GET /api/v1/admin/chatops/endpoints`
#[debug_handler]
async fn list_endpoints(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EndpointsListQuery>,
) -> Result<Response> {
    let event_id = parse_opt_uuid_param(query.event_id.as_deref(), "event_id")?;
    let provider = query
        .provider
        .as_deref()
        .map(|raw| {
            ChatopsProvider::from_str(raw.trim()).map_err(|_| {
                AppError::validation("provider", "invalid", "Unsupported ChatOps provider.")
            })
        })
        .transpose()?;
    let res = chatops::list_endpoints(&ctx, EndpointListFilter { event_id, provider }).await?;
    format::json(res)
}

/// `POST /api/v1/admin/chatops/endpoints`
#[debug_handler]
async fn create_endpoint(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(req): ValidJson<CreateChatopsEndpointRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::ChatopsMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let created = chatops::create_endpoint(&ctx, &admin.actor, req).await?;
    format::render().status(StatusCode::CREATED).json(created)
}

/// `GET /api/v1/admin/chatops/endpoints/{endpoint_id}`
#[debug_handler]
async fn get_endpoint(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    Path(endpoint_id): Path<String>,
) -> Result<Response> {
    let pid = parse_uuid_param(&endpoint_id, "endpoint_id")?;
    let view = chatops::get_endpoint(&ctx, pid).await?;
    format::json(view)
}

/// `PATCH /api/v1/admin/chatops/endpoints/{endpoint_id}`
#[debug_handler]
async fn update_endpoint(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(endpoint_id): Path<String>,
    ValidJson(req): ValidJson<UpdateChatopsEndpointRequest>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::ChatopsMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let pid = parse_uuid_param(&endpoint_id, "endpoint_id")?;
    let updated = chatops::update_endpoint(&ctx, &admin.actor, pid, req).await?;
    format::json(updated)
}

/// `DELETE /api/v1/admin/chatops/endpoints/{endpoint_id}`
#[debug_handler]
async fn delete_endpoint(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(endpoint_id): Path<String>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::ChatopsMutation)
            .await?
    {
        return Ok(limit_resp);
    }
    let pid = parse_uuid_param(&endpoint_id, "endpoint_id")?;
    chatops::delete_endpoint(&ctx, &admin.actor, pid).await?;
    Ok(axum::response::IntoResponse::into_response(
        StatusCode::NO_CONTENT,
    ))
}

/// `POST /api/v1/admin/chatops/endpoints/{endpoint_id}/test`
#[debug_handler]
async fn send_test_ping(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(endpoint_id): Path<String>,
) -> Result<Response> {
    if let Some(limit_resp) =
        http_rate_limit::check_user_scope(&ctx, admin.actor.id, RateLimitScope::ChatopsTestPing)
            .await?
    {
        return Ok(limit_resp);
    }
    let pid = parse_uuid_param(&endpoint_id, "endpoint_id")?;
    let res = chatops::send_test_ping(&ctx, &admin.actor, pid).await?;
    format::json(res)
}

/// `GET /api/v1/admin/chatops/deliveries`
#[debug_handler]
async fn list_deliveries(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    ValidQuery(query): ValidQuery<DeliveriesListQuery>,
) -> Result<Response> {
    let endpoint_id = parse_opt_uuid_param(query.endpoint_id.as_deref(), "endpoint_id")?;
    let event_id = parse_opt_uuid_param(query.event_id.as_deref(), "event_id")?;
    let status = query
        .status
        .as_deref()
        .map(|raw| {
            ChatopsDeliveryStatus::from_str(raw.trim()).map_err(|_| {
                AppError::validation("status", "invalid", "Invalid ChatOps delivery status.")
            })
        })
        .transpose()?;
    let trigger_type = query
        .trigger_type
        .as_deref()
        .map(|raw| {
            ChatopsTriggerType::from_str(raw.trim()).map_err(|_| {
                AppError::validation("trigger_type", "invalid", "Invalid ChatOps trigger type.")
            })
        })
        .transpose()?;
    let page = query.page.unwrap_or(1);
    let page_size = query.page_size.unwrap_or(20);
    let res = chatops::list_deliveries(
        &ctx,
        DeliveryListFilter {
            endpoint_id,
            event_id,
            status,
            trigger_type,
            page,
            page_size,
        },
    )
    .await?;
    format::json(res)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/chatops")
        .add(
            "/endpoints",
            get(list_endpoints)
                .post(create_endpoint)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/endpoints/{endpoint_id}",
            get(get_endpoint)
                .patch(update_endpoint)
                .delete(delete_endpoint)
                .layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/endpoints/{endpoint_id}/test",
            post(send_test_ping).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/deliveries",
            get(list_deliveries).layer(axum::middleware::map_response(with_no_store)),
        )
}
