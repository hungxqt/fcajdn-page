//! Request log span without query string or User-Agent (design 11.13).
//!
//! Loco's `logger` middleware puts the full URI (path and query) and the User-Agent into the span
//! of every request, and Loco logs each 4xx/5xx inside it. Email links carry tokens in query
//! strings, so a failing request would write a token to the logs. This replacement records the
//! URI path only, and keeps the method, version, environment and the `request_id` correlation
//! field. It takes the place of the built-in `logger` in the middleware stack, with the same
//! position and the same `server.middlewares.logger.enable` switch.

use axum::{extract::Request, middleware::Next, response::Response, Router as AXRouter};
use loco_rs::{
    app::AppContext,
    controller::middleware::{request_id::LocoRequestId, MiddlewareLayer},
    Result,
};
use tracing::Instrument;

pub struct SafeRequestLog {
    enabled: bool,
    environment: String,
}

impl SafeRequestLog {
    #[must_use]
    pub fn new(ctx: &AppContext) -> Self {
        let enabled = ctx
            .config
            .server
            .middlewares
            .logger
            .as_ref()
            .is_none_or(|c| c.enable);
        Self {
            enabled,
            environment: ctx.environment.to_string(),
        }
    }
}

async fn trace_request(environment: String, req: Request, next: Next) -> Response {
    let request_id = req
        .extensions()
        .get::<LocoRequestId>()
        .map_or_else(|| "req-id-none".to_string(), |r| r.get().to_string());
    let span = tracing::error_span!(
        "http-request",
        "http.method" = tracing::field::display(req.method()),
        "http.path" = tracing::field::display(req.uri().path()),
        "http.version" = tracing::field::debug(req.version()),
        "environment" = tracing::field::display(environment),
        request_id = tracing::field::display(request_id),
    );
    next.run(req).instrument(span).await
}

impl MiddlewareLayer for SafeRequestLog {
    fn name(&self) -> &'static str {
        "logger"
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({ "enable": self.enabled, "kind": "path_only" }))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        let environment = self.environment.clone();
        Ok(app.layer(axum::middleware::from_fn(
            move |req: Request, next: Next| trace_request(environment.clone(), req, next),
        )))
    }
}
