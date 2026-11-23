//! Admin notification endpoints (`API-43..48`, `API-103..106`; design 8.8 & Wave 2 Finding 14).

use axum::{
    http::{header, StatusCode},
    Json as AxumJson,
};
use loco_rs::prelude::{
    debug_handler, format, get, post, AppContext, IntoResponse, Path, Response, Result, Routes,
    State,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{ValidJson, ValidQuery},
    },
    services::{
        admin_manual_emails,
        admin_notifications::{self, EmailFilter},
        email_deliverability,
    },
    views::{
        common::CursorListResponse,
        notifications::{AdminEmailView, NotificationSummaryView},
        tickets::with_no_store,
    },
};

/// Values stay strings here; `EmailFilter::parse` reports each bad one on its field.
#[derive(Debug, Deserialize, Validate)]
pub struct EmailListQuery {
    pub status: Option<String>,
    pub notification_type: Option<String>,
    pub event_id: Option<String>,
    pub sort: Option<String>,
    pub cursor: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

fn map_manual_email_err(err: AppError) -> Result<Response> {
    if let AppError::TooManyRequests {
        retry_after_seconds,
    }
    | AppError::RateLimited {
        retry_after_seconds,
    } = err
    {
        let body = json!({
            "error": err.code(),
            "description": err.description(),
            "errors": {
                "retry_after_seconds": retry_after_seconds,
            }
        });
        let mut response = (StatusCode::TOO_MANY_REQUESTS, AxumJson(body)).into_response();
        if let Ok(val) = header::HeaderValue::from_str(&retry_after_seconds.max(1).to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        return Ok(response);
    }
    Err(err.into())
}

fn parse_optional_uuid_field(
    body: &Value,
    field: &'static str,
) -> std::result::Result<Option<Uuid>, AppError> {
    let Some(val) = body.get(field) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(raw) = val.as_str() else {
        return Err(AppError::validation(
            field,
            "invalid_uuid",
            "The value must be a valid UUID.",
        ));
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Uuid::parse_str(trimmed)
        .map(Some)
        .map_err(|_| AppError::validation(field, "invalid_uuid", "The value must be a valid UUID."))
}

/// `GET /api/v1/admin/events/{event_id}/notification-summary` (#43).
#[debug_handler]
async fn summary(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let summary = admin_notifications::event_summary(&ctx, &admin.actor, &event_id).await?;
    format::json(NotificationSummaryView::new(&summary))
}

/// `GET /api/v1/admin/email-notifications` (#44 / API-47).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<EmailListQuery>,
) -> Result<Response> {
    let filter = EmailFilter::parse(
        query.status.as_deref(),
        query.notification_type.as_deref(),
        query.event_id.as_deref(),
        query.sort.as_deref(),
    )?;
    let result = admin_notifications::list_emails_with_cursor(
        &ctx,
        &admin.actor,
        &filter,
        &query.page,
        query.cursor.as_deref(),
    )
    .await?;
    let events = result.events;
    let data = result
        .rows
        .into_iter()
        .map(|email| {
            let event = email.event_id.and_then(|id| events.get(&id).cloned());
            AdminEmailView::new(&email, event)
        })
        .collect();
    format::json(CursorListResponse {
        data,
        meta: result.meta,
        next_cursor: result.next_cursor,
    })
}

/// `POST /api/v1/admin/email-notifications/{notification_id}/resend` (API-106).
#[debug_handler]
async fn resend(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    Path(notification_id): Path<String>,
) -> Result<Response> {
    let pid = Uuid::parse_str(&notification_id).map_err(|_| AppError::NotFound)?;
    let res = match admin_manual_emails::resend_notification(&ctx, pid).await {
        Ok(val) => val,
        Err(err) => return map_manual_email_err(err),
    };
    Ok((StatusCode::ACCEPTED, AxumJson(res)).into_response())
}

/// `POST /api/v1/admin/email-notifications/{notification_id}/retry` (#45 / API-48).
#[debug_handler]
async fn retry(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(notification_id): Path<String>,
) -> Result<Response> {
    let (email, event) = admin_notifications::retry(&ctx, &admin.actor, &notification_id).await?;
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(AdminEmailView::new(&email, event)),
    )
        .into_response())
}

/// `POST /api/v1/admin/emails/preview` (API-103).
#[debug_handler]
async fn preview(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    AxumJson(body): AxumJson<Value>,
) -> Result<Response> {
    let email_type = body
        .get("email_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let event_id = parse_optional_uuid_field(&body, "event_id")?;
    let recipient_name = body
        .get("recipient_name")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let variant = body.get("variant").cloned();
    let res =
        admin_manual_emails::preview_template(&ctx, email_type, event_id, recipient_name, variant)
            .await?;
    format::json(res)
}

/// `POST /api/v1/admin/emails/send-test` (API-104).
#[debug_handler]
async fn send_test(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    AxumJson(body): AxumJson<Value>,
) -> Result<Response> {
    let email_type = body
        .get("email_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let event_id = parse_optional_uuid_field(&body, "event_id")?;
    let recipient_name = body
        .get("recipient_name")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let to_email = body
        .get("to_email")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let variant = body.get("variant").cloned();
    let res = match admin_manual_emails::send_test_email_with_options(
        &ctx,
        admin.actor.id,
        email_type,
        event_id,
        recipient_name,
        to_email,
        variant,
    )
    .await
    {
        Ok(val) => val,
        Err(err) => return map_manual_email_err(err),
    };
    format::json(res)
}

/// `POST /api/v1/admin/emails/dispatch` (API-105).
#[debug_handler]
async fn dispatch(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    AxumJson(body): AxumJson<Value>,
) -> Result<Response> {
    let email_type = body
        .get("email_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let scope = body
        .get("scope")
        .and_then(|v| v.as_str())
        .unwrap_or("single_user");
    let user_id = parse_optional_uuid_field(&body, "user_id")?;
    let event_id = parse_optional_uuid_field(&body, "event_id")?;
    let submission_id = parse_optional_uuid_field(&body, "submission_id")?;
    let res = match admin_manual_emails::dispatch_operational_with_submission(
        &ctx,
        email_type,
        scope,
        user_id,
        event_id,
        submission_id,
    )
    .await
    {
        Ok(val) => val,
        Err(err) => return map_manual_email_err(err),
    };
    Ok((StatusCode::ACCEPTED, AxumJson(res)).into_response())
}

#[derive(Debug, Deserialize, Validate)]
pub struct SuppressionListQuery {
    pub status: Option<String>,
    pub reason: Option<String>,
    pub q: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LiftSuppressionParams {
    pub lift_reason: String,
}

/// `GET /api/v1/admin/email-suppressions` (`API-123`).
#[debug_handler]
async fn list_suppressions(
    State(ctx): State<AppContext>,
    RequireAdmin(_admin): RequireAdmin,
    ValidQuery(query): ValidQuery<SuppressionListQuery>,
) -> Result<Response> {
    let res = email_deliverability::list_suppressions(
        &ctx,
        query.status.as_deref(),
        query.reason.as_deref(),
        query.q.as_deref(),
        query.page,
    )
    .await?;
    format::json(res)
}

/// `POST /api/v1/admin/email-suppressions/{suppression_id}/lift` (`API-124`).
#[debug_handler]
async fn lift_suppression(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(suppression_id): Path<String>,
    ValidJson(params): ValidJson<LiftSuppressionParams>,
) -> Result<Response> {
    let view = email_deliverability::lift_suppression(
        &ctx,
        &admin.actor,
        &suppression_id,
        &params.lift_reason,
    )
    .await?;
    format::json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin")
        .add(
            "/events/{event_id}/notification-summary",
            get(summary).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/email-notifications",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/email-notifications/{notification_id}/retry",
            post(retry).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/email-notifications/{notification_id}/resend",
            post(resend).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/emails/preview",
            post(preview).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/emails/send-test",
            post(send_test).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/emails/dispatch",
            post(dispatch).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/email-suppressions",
            get(list_suppressions).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/email-suppressions/{suppression_id}/lift",
            post(lift_suppression).layer(axum::middleware::map_response(with_no_store)),
        )
}
