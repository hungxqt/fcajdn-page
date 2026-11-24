//! Prometheus `0.0.4` `/_metrics` exposition formatter and 5-second singleflight
//! `OpsSnapshot` cache (`MetricsSnapshotCache`, Wave 4 Finding 26).

use std::{
    fmt::Write,
    sync::Arc,
    time::{Duration, Instant},
};

use loco_rs::{app::AppContext, Result};
use tokio::sync::Mutex;

use crate::{
    http_metrics::{self, DURATION_BOUND_LABELS, HTTP_METHODS, STATUS_CLASSES},
    services::{
        avatar_codec::avatar_decode_metrics_snapshot,
        identity::argon2_metrics_snapshot,
        ops::{self, OpsSnapshot},
    },
    settings::AppSettings,
};

#[derive(Debug, Clone)]
struct CachedSnapshot {
    fetched_at: Instant,
    snapshot: Arc<OpsSnapshot>,
}

/// Coalesces concurrent `/_metrics` scrapes into at most one PostgreSQL snapshot query per TTL.
/// Errors are never cached.
#[derive(Debug, Default)]
pub struct MetricsSnapshotCache {
    inner: Mutex<Option<CachedSnapshot>>,
}

impl MetricsSnapshotCache {
    /// Return a cached `OpsSnapshot` if younger than `ttl`, or hold the singleflight lock across
    /// `ops::collect_snapshot` to refresh it. Also returns snapshot age in whole seconds.
    ///
    /// # Errors
    /// Propagates database/settings errors from `ops::collect_snapshot`.
    pub async fn get_or_collect(
        &self,
        ctx: &AppContext,
        ttl: Duration,
    ) -> Result<(Arc<OpsSnapshot>, u64)> {
        let mut guard = self.inner.lock().await;
        if let Some(entry) = guard.as_ref() {
            let age = entry.fetched_at.elapsed();
            if age < ttl {
                return Ok((Arc::clone(&entry.snapshot), age.as_secs()));
            }
        }
        let collected = Arc::new(ops::collect_snapshot(ctx).await?);
        let now = Instant::now();
        *guard = Some(CachedSnapshot {
            fetched_at: now,
            snapshot: Arc::clone(&collected),
        });
        Ok((collected, 0))
    }

    #[doc(hidden)]
    pub async fn invalidate(&self) {
        let mut guard = self.inner.lock().await;
        *guard = None;
    }
}

fn push_gauge_header(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} gauge");
}

fn push_counter_header(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} counter");
}

fn push_gauge_i64(out: &mut String, name: &str, help: &str, value: i64) {
    push_gauge_header(out, name, help);
    let _ = writeln!(out, "{name} {value}");
}

fn push_gauge_usize(out: &mut String, name: &str, help: &str, value: usize) {
    push_gauge_header(out, name, help);
    let _ = writeln!(out, "{name} {value}");
}

fn push_counter_u64(out: &mut String, name: &str, help: &str, value: u64) {
    push_counter_header(out, name, help);
    let _ = writeln!(out, "{name} {value}");
}

/// Format all `event_platform_*` metric families into Prometheus text `0.0.4` format.
/// Never includes email addresses, UUIDs, raw paths, or secrets.
#[must_use]
pub fn format_prometheus(
    snapshot: &OpsSnapshot,
    snapshot_age_secs: u64,
    settings: &AppSettings,
) -> String {
    let mut out = String::with_capacity(6144);
    let breaches = snapshot.breaches();
    let healthy = i64::from(breaches.is_empty());

    // Overall & breaches
    push_gauge_i64(
        &mut out,
        "event_platform_healthy",
        "1 when all operational health thresholds and invariants pass, 0 otherwise.",
        healthy,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_breaches_active",
        "Number of currently breached operational health checks.",
        i64::try_from(breaches.len()).unwrap_or(i64::MAX),
    );
    push_gauge_header(
        &mut out,
        "event_platform_snapshot_age_seconds",
        "Age in seconds of the cached operational PostgreSQL snapshot.",
    );
    let _ = writeln!(
        out,
        "event_platform_snapshot_age_seconds {snapshot_age_secs}"
    );

    // Outbox
    push_gauge_header(
        &mut out,
        "event_platform_outbox_events",
        "Outbox event counts partitioned by status.",
    );
    let _ = writeln!(
        out,
        "event_platform_outbox_events{{status=\"pending\"}} {}",
        snapshot.outbox_pending
    );
    let _ = writeln!(
        out,
        "event_platform_outbox_events{{status=\"processing\"}} {}",
        snapshot.outbox_processing
    );
    let _ = writeln!(
        out,
        "event_platform_outbox_events{{status=\"failed\"}} {}",
        snapshot.outbox_failed
    );
    push_gauge_i64(
        &mut out,
        "event_platform_outbox_oldest_unfinished_age_seconds",
        "Age in seconds of the oldest unfinished pending/processing outbox event.",
        snapshot.outbox_oldest_unfinished_age_secs,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_outbox_expired_leases_5m",
        "Processing outbox leases expired for more than 5 minutes.",
        snapshot.expired_outbox_leases_5m,
    );

    // Email notifications
    push_gauge_header(
        &mut out,
        "event_platform_email_notifications",
        "Email notification queue depth by active status.",
    );
    let _ = writeln!(
        out,
        "event_platform_email_notifications{{status=\"pending\"}} {}",
        snapshot.email_pending
    );
    let _ = writeln!(
        out,
        "event_platform_email_notifications{{status=\"sending\"}} {}",
        snapshot.email_sending
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_sent_1h",
        "Emails sent in the last hour.",
        snapshot.email_sent_1h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_failed_1h",
        "Emails failed in the last hour.",
        snapshot.email_failed_1h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_pending_stale_1h",
        "Pending emails older than 1 hour.",
        snapshot.email_pending_stale_1h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_expired_leases_5m",
        "Sending email leases expired for more than 5 minutes.",
        snapshot.expired_email_leases_5m,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_bounces_24h",
        "Recorded email hard bounces in the last 24 hours.",
        snapshot.email_bounces_24h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_email_complaints_24h",
        "Recorded email spam complaints in the last 24 hours.",
        snapshot.email_complaints_24h,
    );

    // Queue
    push_gauge_i64(
        &mut out,
        "event_platform_queue_jobs_queued",
        "Total queued Loco background jobs.",
        snapshot.queue_queued,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_queue_backlog_5m",
        "Queued jobs overdue by more than 5 minutes.",
        snapshot.queue_backlog_5m,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_queue_failed_1h",
        "Failed background jobs in the last hour.",
        snapshot.queue_failed_1h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_queue_failed_total",
        "Total retained failed background jobs.",
        snapshot.queue_failed_total,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_queue_table_missing",
        "1 if pg_loco_queue is missing in production, 0 otherwise.",
        i64::from(snapshot.queue_table_missing),
    );

    // Invariants & review queue
    push_gauge_header(
        &mut out,
        "event_platform_invariant_violations",
        "Detected domain data invariant violations.",
    );
    for (label, value) in [
        (
            "registration_counter_drift",
            snapshot.registration_counter_drift,
        ),
        (
            "approved_speaker_count_drift",
            snapshot.approved_speaker_count_drift,
        ),
        (
            "published_without_outbox",
            snapshot.published_without_outbox,
        ),
        (
            "attendee_without_application",
            snapshot.attendee_without_application,
        ),
        (
            "attendee_decision_mismatch",
            snapshot.attendee_decision_mismatch,
        ),
        ("attendee_self_review", snapshot.attendee_self_review),
        (
            "active_participation_duplicates",
            snapshot.active_participation_duplicates,
        ),
    ] {
        let _ = writeln!(
            out,
            "event_platform_invariant_violations{{invariant=\"{label}\"}} {value}"
        );
    }

    push_gauge_i64(
        &mut out,
        "event_platform_pending_applications",
        "Pending attendee applications awaiting review.",
        snapshot.pending_application_count,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_pending_oldest_age_seconds",
        "Age in seconds of the oldest pending attendee application.",
        snapshot.pending_oldest_age_secs,
    );

    // Backup RPO
    push_gauge_i64(
        &mut out,
        "event_platform_backup_healthy",
        "1 when backup freshness satisfies policy, 0 when stale or required-and-missing.",
        i64::from(!snapshot.backup_stale && !snapshot.backup_missing),
    );
    push_gauge_i64(
        &mut out,
        "event_platform_backup_has_verified_run",
        "1 when at least one TOC-verified backup run exists, 0 otherwise.",
        i64::from(snapshot.last_backup_age_secs.is_some()),
    );
    push_gauge_i64(
        &mut out,
        "event_platform_last_backup_age_seconds",
        "Seconds elapsed since the latest TOC-verified backup (-1 if none recorded).",
        snapshot.last_backup_age_secs.unwrap_or(-1),
    );
    push_gauge_i64(
        &mut out,
        "event_platform_last_backup_completed_timestamp_seconds",
        "Unix timestamp of the latest TOC-verified backup (0 if none recorded).",
        snapshot.last_backup_completed_at_unix.unwrap_or(0),
    );
    push_gauge_i64(
        &mut out,
        "event_platform_last_backup_size_bytes",
        "Size in bytes of the latest TOC-verified backup (0 if none recorded).",
        snapshot.last_backup_size_bytes.unwrap_or(0),
    );

    // Semaphores
    let argon2 = argon2_metrics_snapshot();
    push_gauge_usize(
        &mut out,
        "event_platform_argon2_permits_capacity",
        "Maximum concurrent Argon2 password hashing/verification permits.",
        argon2.capacity,
    );
    push_gauge_usize(
        &mut out,
        "event_platform_argon2_permits_available",
        "Available Argon2 semaphore permits.",
        argon2.available_permits,
    );
    push_gauge_usize(
        &mut out,
        "event_platform_argon2_in_flight",
        "Currently running Argon2 hash/verify operations.",
        argon2.in_flight,
    );
    push_counter_header(
        &mut out,
        "event_platform_argon2_operations_total",
        "Total Argon2 operations performed by operation kind.",
    );
    let _ = writeln!(
        out,
        "event_platform_argon2_operations_total{{op=\"hash\"}} {}",
        argon2.hash_total
    );
    let _ = writeln!(
        out,
        "event_platform_argon2_operations_total{{op=\"verify\"}} {}",
        argon2.verify_total
    );
    push_counter_u64(
        &mut out,
        "event_platform_argon2_saturated_total",
        "Total Argon2 operations rejected with 503 after wait timeout.",
        argon2.saturated_total,
    );

    let decode = avatar_decode_metrics_snapshot(settings.avatars.decode_concurrency);
    push_gauge_usize(
        &mut out,
        "event_platform_avatar_decode_permits_capacity",
        "Maximum concurrent image decode permits.",
        decode.capacity,
    );
    push_gauge_usize(
        &mut out,
        "event_platform_avatar_decode_permits_available",
        "Available image decode permits.",
        decode.available_permits,
    );
    push_gauge_usize(
        &mut out,
        "event_platform_avatar_decode_in_flight",
        "Currently executing image decode operations.",
        decode.in_flight,
    );
    push_counter_u64(
        &mut out,
        "event_platform_avatar_decode_saturated_total",
        "Total image decode requests rejected with 503 after wait/budget exhaustion.",
        decode.saturated_total,
    );

    // HTTP metrics
    let http = http_metrics::snapshot();
    push_gauge_header(
        &mut out,
        "event_platform_http_requests_in_flight",
        "Currently executing non-probe HTTP requests.",
    );
    let _ = writeln!(
        out,
        "event_platform_http_requests_in_flight {}",
        http.in_flight
    );

    push_counter_header(
        &mut out,
        "event_platform_http_requests_total",
        "Total completed non-probe HTTP requests by method and status class.",
    );
    for (m_idx, method) in HTTP_METHODS.iter().enumerate() {
        for (s_idx, status_class) in STATUS_CLASSES.iter().enumerate() {
            let count = http.request_counts[m_idx][s_idx];
            let _ = writeln!(
                out,
                "event_platform_http_requests_total{{method=\"{method}\",status_class=\"{status_class}\"}} {count}"
            );
        }
    }

    let _ = writeln!(
        out,
        "# HELP event_platform_http_request_duration_seconds HTTP request latency histogram in seconds."
    );
    let _ = writeln!(
        out,
        "# TYPE event_platform_http_request_duration_seconds histogram"
    );
    for (i, label) in DURATION_BOUND_LABELS.iter().enumerate() {
        let _ = writeln!(
            out,
            "event_platform_http_request_duration_seconds_bucket{{le=\"{label}\"}} {}",
            http.cumulative_buckets[i]
        );
    }
    let _ = writeln!(
        out,
        "event_platform_http_request_duration_seconds_bucket{{le=\"+Inf\"}} {}",
        http.total_count
    );
    let _ = writeln!(
        out,
        "event_platform_http_request_duration_seconds_sum {:.6}",
        http.duration_sum_seconds
    );
    let _ = writeln!(
        out,
        "event_platform_http_request_duration_seconds_count {}",
        http.total_count
    );

    // HTTP rate limiter (Finding 28)
    push_gauge_i64(
        &mut out,
        "event_platform_http_rate_limit_active_buckets",
        "Current non-expired token buckets tracked in http_rate_limits.",
        snapshot.http_rate_limit_active_buckets,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_http_rate_limited_1h",
        "Total HTTP requests rejected with 429 rate_limited in the trailing hour.",
        snapshot.http_rate_limited_1h,
    );
    push_counter_header(
        &mut out,
        "event_platform_http_rate_limit_rejected_total",
        "Total HTTP requests rejected with 429 rate_limited by scope.",
    );
    for (scope, count) in &snapshot.http_rate_limit_rejected_by_scope {
        let _ = writeln!(
            out,
            "event_platform_http_rate_limit_rejected_total{{scope=\"{scope}\"}} {count}"
        );
    }

    out
}
