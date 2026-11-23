//! Email delivery webhook ingestion (`API-122`, Wave 4 Finding 24).
//!
//! Reads raw bytes up to `256 KiB` (`DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES)`) and delegates
//! constant-time HMAC-SHA256 verification before JSON parsing. Zero SSRF outbound calls.

use axum::{
    body::Bytes,
    extract::DefaultBodyLimit,
    http::{HeaderMap, StatusCode},
    Json as AxumJson,
};
use loco_rs::prelude::{debug_handler, post, AppContext, IntoResponse, Response, Result, Routes, State};

use crate::{
    services::email_deliverability::{
        self, MAX_WEBHOOK_BODY_BYTES, WEBHOOK_SIGNATURE_HEADER,
    },
    views::tickets::with_no_store,
};

/// `POST /api/v1/webhooks/email/delivery-events` (`API-122`).
#[debug_handler]
async fn delivery_events(
    State(ctx): State<AppContext>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let sig_header = headers
        .get(WEBHOOK_SIGNATURE_HEADER)
        .and_then(|v| v.to_str().ok());
    let summary = email_deliverability::ingest_webhook_events(&ctx, sig_header, &body).await?;
    Ok((StatusCode::OK, AxumJson(summary)).into_response())
}

#[must_use]
pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/webhooks/email")
        .add(
            "/delivery-events",
            post(delivery_events)
                .layer(DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES))
                .layer(axum::middleware::map_response(with_no_store)),
        )
}
