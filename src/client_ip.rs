//! Client IP visibility and rate-limit key derivation behind the reverse proxy (design 11.10,
//! Wave 4 Finding 28).
//!
//! With `server.middlewares.remote_ip` enabled, Loco resolves the client address from the one
//! header the trusted proxy sets (`RightmostXForwardedFor` in production/test, `ConnectInfo` in
//! development). [`crate::services::http_rate_limit`] reads `RemoteIP` after IPv4 / `/64` IPv6
//! normalization and HMAC blinding; this middleware logs the resolved address at `debug` level.

use axum::{extract::Request, middleware::Next, response::Response, Router as AXRouter};
use loco_rs::{
    app::AppContext,
    controller::middleware::{remote_ip::RemoteIP, MiddlewareLayer, MiddlewareStackExt},
    Result,
};

/// Stable label of where the address came from, for the log field.
fn describe(ip: RemoteIP) -> (String, &'static str) {
    match ip {
        RemoteIP::Forwarded(ip) => (ip.to_string(), "forwarded"),
        RemoteIP::Socket(ip) => (ip.to_string(), "socket"),
        RemoteIP::None => (String::new(), "none"),
    }
}

async fn log_client_ip(ip: RemoteIP, req: Request, next: Next) -> Response {
    let (addr, source) = describe(ip);
    tracing::debug!(client_ip = %addr, client_ip_source = source, "client ip resolved");
    next.run(req).await
}

/// Must sit *inside* `remote_ip` (earlier in the stack): the extension that `remote_ip` adds is
/// only visible to layers beneath it.
pub struct ClientIpLog;

impl MiddlewareLayer for ClientIpLog {
    fn name(&self) -> &'static str {
        "client_ip_log"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({}))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        Ok(app.layer(axum::middleware::from_fn(log_client_ip)))
    }
}

/// Loco's default stack with [`ClientIpLog`] placed directly inside `remote_ip`, credentialed
/// [`AuthCorsLayer`] in the `cors` slot, and [`CsrfProtectionLayer`] inside `cors`.
pub fn middleware_stack(ctx: &AppContext) -> Vec<Box<dyn MiddlewareLayer>> {
    let mut stack = loco_rs::controller::middleware::default_middleware_stack(ctx);
    stack.replace(
        "cors",
        Box::new(crate::middleware::auth_security::AuthCorsLayer::new(ctx)),
    );
    stack.insert_before(
        "cors",
        Box::new(crate::middleware::auth_security::CsrfProtectionLayer::new(
            ctx,
        )),
    );
    stack.insert_before(
        "csrf_protection",
        Box::new(crate::middleware::auth_security::KioskSessionLockLayer::new(
            ctx,
        )),
    );
    stack.insert_before("remote_ip", Box::new(ClientIpLog));
    // SEC-06: same slot and switch as Loco's `logger`, but the span has no query string and no UA.
    stack.replace(
        "logger",
        Box::new(crate::request_log::SafeRequestLog::new(ctx)),
    );
    // Finding 26: Loco applies middleware_stack LIFO, so pushing last makes HttpMetricsLayer
    // outermost on the wire (capturing `catch_panic` 500s and `limit_payload` 413s).
    stack.push(Box::new(crate::http_metrics::HttpMetricsLayer));
    stack
}
