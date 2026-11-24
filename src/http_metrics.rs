//! Lock-free in-process HTTP request counters, in-flight gauge, and latency histogram
//! exported by `GET /_metrics` (Wave 4 Finding 26).

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use axum::{
    extract::Request, http::Method, middleware::Next, response::Response, Router as AXRouter,
};
use loco_rs::{app::AppContext, controller::middleware::MiddlewareLayer, Result};

pub const HTTP_METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "OTHER"];
pub const STATUS_CLASSES: [&str; 5] = ["1xx", "2xx", "3xx", "4xx", "5xx"];
pub const DURATION_BOUNDS_SECS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];
pub const DURATION_BOUND_LABELS: [&str; 11] = [
    "0.005", "0.01", "0.025", "0.05", "0.1", "0.25", "0.5", "1", "2.5", "5", "10",
];

static IN_FLIGHT: AtomicU64 = AtomicU64::new(0);
static REQUEST_COUNTS: [AtomicU64; 30] = [const { AtomicU64::new(0) }; 30];
static DURATION_BUCKET_COUNTS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
static DURATION_MICROS_SUM: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq)]
pub struct HttpMetricsSnapshot {
    pub in_flight: u64,
    pub request_counts: [[u64; 5]; 6],
    /// Cumulative histogram counts matching `DURATION_BOUND_LABELS` (11 finite upper bounds).
    pub cumulative_buckets: [u64; 11],
    pub total_count: u64,
    pub duration_sum_seconds: f64,
}

fn is_internal_probe_path(path: &str) -> bool {
    matches!(path, "/_ping" | "/_health" | "/_readiness" | "/_metrics")
}

fn method_index(method: &Method) -> usize {
    match *method {
        Method::GET => 0,
        Method::POST => 1,
        Method::PUT => 2,
        Method::PATCH => 3,
        Method::DELETE => 4,
        _ => 5,
    }
}

fn status_class_index(status: u16) -> usize {
    match status {
        100..=199 => 0,
        200..=299 => 1,
        300..=399 => 2,
        400..=499 => 3,
        _ => 4,
    }
}

struct InFlightGuard;

impl InFlightGuard {
    fn enter() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn record_http_metrics(req: Request, next: Next) -> Response {
    if is_internal_probe_path(req.uri().path()) {
        return next.run(req).await;
    }

    let method_idx = method_index(req.method());
    let _in_flight = InFlightGuard::enter();
    let started = Instant::now();
    let response = next.run(req).await;
    let elapsed = started.elapsed();

    let status_idx = status_class_index(response.status().as_u16());
    REQUEST_COUNTS[method_idx * 5 + status_idx].fetch_add(1, Ordering::Relaxed);

    let secs = elapsed.as_secs_f64();
    let bucket_idx = DURATION_BOUNDS_SECS
        .iter()
        .position(|&bound| secs <= bound)
        .unwrap_or(11);
    DURATION_BUCKET_COUNTS[bucket_idx].fetch_add(1, Ordering::Relaxed);

    let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    DURATION_MICROS_SUM.fetch_add(micros, Ordering::Relaxed);

    response
}

/// Read a lock-free snapshot of in-flight, per-(method, status_class) counts, and cumulative
/// latency histogram buckets.
#[must_use]
pub fn snapshot() -> HttpMetricsSnapshot {
    let mut request_counts = [[0_u64; 5]; 6];
    for (m_idx, row) in request_counts.iter_mut().enumerate() {
        for (s_idx, cell) in row.iter_mut().enumerate() {
            *cell = REQUEST_COUNTS[m_idx * 5 + s_idx].load(Ordering::Relaxed);
        }
    }

    let mut raw_buckets = [0_u64; 12];
    for (i, cell) in raw_buckets.iter_mut().enumerate() {
        *cell = DURATION_BUCKET_COUNTS[i].load(Ordering::Relaxed);
    }

    let mut cumulative_buckets = [0_u64; 11];
    let mut running = 0_u64;
    for i in 0..11 {
        running = running.saturating_add(raw_buckets[i]);
        cumulative_buckets[i] = running;
    }
    let total_count = running.saturating_add(raw_buckets[11]);
    let duration_sum_seconds = DURATION_MICROS_SUM.load(Ordering::Relaxed) as f64 / 1_000_000.0;

    HttpMetricsSnapshot {
        in_flight: IN_FLIGHT.load(Ordering::Relaxed),
        request_counts,
        cumulative_buckets,
        total_count,
        duration_sum_seconds,
    }
}

/// Outermost LIFO middleware recording HTTP request counts, active concurrency, and latencies.
pub struct HttpMetricsLayer;

impl MiddlewareLayer for HttpMetricsLayer {
    fn name(&self) -> &'static str {
        "http_metrics"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::json!({ "enable": true }))
    }

    fn apply(&self, app: AXRouter<AppContext>) -> Result<AXRouter<AppContext>> {
        Ok(app.layer(axum::middleware::from_fn(record_http_metrics)))
    }
}
