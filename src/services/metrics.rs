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

    // Resilient authentication observability (bootstrap, login, CSRF, retries, recovery, 429s)
    let auth = crate::services::auth_metrics::snapshot();

    push_counter_header(
        &mut out,
        "event_platform_auth_bootstrap_total",
        "Total GET /api/v1/auth/bootstrap outcomes.",
    );
    for &(outcome, idx) in &crate::services::auth_metrics::BootstrapMetricOutcome::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_bootstrap_total{{outcome=\"{outcome}\"}} {}",
            auth.bootstrap_outcomes[idx]
        );
    }

    let _ = writeln!(
        out,
        "# HELP event_platform_auth_bootstrap_duration_seconds Auth bootstrap latency histogram in seconds."
    );
    let _ = writeln!(
        out,
        "# TYPE event_platform_auth_bootstrap_duration_seconds histogram"
    );
    for (i, label) in DURATION_BOUND_LABELS.iter().enumerate() {
        let _ = writeln!(
            out,
            "event_platform_auth_bootstrap_duration_seconds_bucket{{le=\"{label}\"}} {}",
            auth.bootstrap_duration.cumulative_buckets[i]
        );
    }
    let _ = writeln!(
        out,
        "event_platform_auth_bootstrap_duration_seconds_bucket{{le=\"+Inf\"}} {}",
        auth.bootstrap_duration.total_count
    );
    let _ = writeln!(
        out,
        "event_platform_auth_bootstrap_duration_seconds_sum {:.6}",
        auth.bootstrap_duration.duration_sum_seconds
    );
    let _ = writeln!(
        out,
        "event_platform_auth_bootstrap_duration_seconds_count {}",
        auth.bootstrap_duration.total_count
    );

    push_counter_header(
        &mut out,
        "event_platform_auth_login_total",
        "Total POST /api/v1/auth/login outcomes.",
    );
    for &(outcome, idx) in &crate::services::auth_metrics::LoginMetricOutcome::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_login_total{{outcome=\"{outcome}\"}} {}",
            auth.login_outcomes[idx]
        );
    }

    // Multi-account Switch. Only series that were incremented are rendered: the label set is
    // closed (10 ops x 2 outcomes x 20 reasons) but mostly empty.
    push_counter_header(
        &mut out,
        "event_platform_auth_account_ops_total",
        "Total account operations (sign-in, add, switch, remove, sign-outs, regroup, list) by outcome and reason.",
    );
    for &(op, op_idx) in &crate::services::auth_metrics::AccountOpMetric::ALL {
        for &(outcome, outcome_idx) in &crate::services::auth_metrics::AccountOpOutcomeMetric::ALL {
            for &(reason, reason_idx) in &crate::services::auth_metrics::AccountOpReasonMetric::ALL
            {
                let value = auth.account_ops[crate::services::auth_metrics::account_op_index(
                    op_idx,
                    outcome_idx,
                    reason_idx,
                )];
                if value > 0 {
                    let _ = writeln!(
                        out,
                        "event_platform_auth_account_ops_total{{op=\"{op}\",outcome=\"{outcome}\",reason=\"{reason}\"}} {value}"
                    );
                }
            }
        }
    }

    push_counter_header(
        &mut out,
        "event_platform_auth_account_context_mismatch_total",
        "Total requests refused because X-Account-Context differed from the session identity.",
    );
    for &(reason, idx) in &crate::services::auth_metrics::AccountContextMismatchMetric::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_account_context_mismatch_total{{reason=\"{reason}\"}} {}",
            auth.account_context_mismatches[idx]
        );
    }

    let _ = writeln!(
        out,
        "# HELP event_platform_auth_login_duration_seconds Auth login latency histogram in seconds."
    );
    let _ = writeln!(
        out,
        "# TYPE event_platform_auth_login_duration_seconds histogram"
    );
    for (i, label) in DURATION_BOUND_LABELS.iter().enumerate() {
        let _ = writeln!(
            out,
            "event_platform_auth_login_duration_seconds_bucket{{le=\"{label}\"}} {}",
            auth.login_duration.cumulative_buckets[i]
        );
    }
    let _ = writeln!(
        out,
        "event_platform_auth_login_duration_seconds_bucket{{le=\"+Inf\"}} {}",
        auth.login_duration.total_count
    );
    let _ = writeln!(
        out,
        "event_platform_auth_login_duration_seconds_sum {:.6}",
        auth.login_duration.duration_sum_seconds
    );
    let _ = writeln!(
        out,
        "event_platform_auth_login_duration_seconds_count {}",
        auth.login_duration.total_count
    );

    push_counter_header(
        &mut out,
        "event_platform_auth_csrf_initialization_failures_total",
        "Total CSRF validation and initialization failures by failure reason.",
    );
    for &(reason, idx) in &crate::services::auth_metrics::CsrfFailureReason::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_csrf_initialization_failures_total{{reason=\"{reason}\"}} {}",
            auth.csrf_failures[idx]
        );
    }

    push_counter_header(
        &mut out,
        "event_platform_auth_retry_total",
        "Total client retry attempts observed on safe auth recovery endpoints.",
    );
    for &(endpoint, idx) in &crate::services::auth_metrics::RetryEndpointMetric::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_retry_total{{endpoint=\"{endpoint}\"}} {}",
            auth.retry_counts[idx]
        );
    }

    push_counter_header(
        &mut out,
        "event_platform_auth_session_recovery_total",
        "Total post-failure login attempt reconciliation outcomes on auth bootstrap.",
    );
    for &(outcome, idx) in &crate::services::auth_metrics::SessionRecoveryOutcome::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_session_recovery_total{{outcome=\"{outcome}\"}} {}",
            auth.session_recoveries[idx]
        );
    }

    push_counter_header(
        &mut out,
        "event_platform_auth_rate_limited_total",
        "Total in-process HTTP 429 rate-limit rejections by auth scope.",
    );
    for &(scope, idx) in &crate::services::auth_metrics::AuthRateLimitScopeMetric::ALL {
        let _ = writeln!(
            out,
            "event_platform_auth_rate_limited_total{{scope=\"{scope}\"}} {}",
            auth.rate_limited[idx]
        );
    }

    // ChatOps webhook dispatch observability (P3-F03)
    push_gauge_i64(
        &mut out,
        "event_platform_chatops_deliveries_pending",
        "Pending ChatOps webhook deliveries awaiting dispatch or retry.",
        snapshot.chatops_pending,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_chatops_failed_1h",
        "ChatOps webhook deliveries marked failed in the last hour.",
        snapshot.chatops_failed_1h,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_chatops_expired_leases_5m",
        "Delivering ChatOps leases expired for more than 5 minutes.",
        snapshot.chatops_expired_leases_5m,
    );
    push_gauge_i64(
        &mut out,
        "event_platform_chatops_auto_disabled_endpoints",
        "ChatOps endpoints auto-disabled after consecutive permanent failures.",
        snapshot.chatops_auto_disabled_endpoints,
    );

    let (impact_hits, impact_misses) = crate::services::analytics::cache_hit_and_miss_totals();
    push_counter_header(
        &mut out,
        "event_platform_community_impact_cache_requests_total",
        "Public community impact endpoint cache lookups by result.",
    );
    let _ = writeln!(
        out,
        "event_platform_community_impact_cache_requests_total{{result=\"hit\"}} {impact_hits}"
    );
    let _ = writeln!(
        out,
        "event_platform_community_impact_cache_requests_total{{result=\"miss\"}} {impact_misses}"
    );

    out
}
