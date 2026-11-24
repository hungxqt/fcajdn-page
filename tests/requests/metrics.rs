//! Integration tests for Prometheus `/_metrics`, 5s `MetricsSnapshotCache` singleflight,
//! Bearer token constant-time auth, backup RPO gauges, semaphore metrics, HTTP histograms,
//! and static Nginx gate (`Finding 26`).

use std::{fs, path::PathBuf, sync::Arc};

use axum::http::header;
use event_platform::{
    app::App,
    services::metrics::MetricsSnapshotCache,
    settings::{AppSettings, Secret},
};
use loco_rs::testing::prelude::*;
use sea_orm::ConnectionTrait;
use serial_test::serial;

use crate::support::{create_admin, create_user, insert_event, TEST_PASSWORD};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

#[test]
fn nginx_conf_gates_metrics_alongside_health_endpoints() {
    let nginx =
        fs::read_to_string(repo_path("deploy/nginx/nginx.conf.template")).expect("read nginx.conf");
    assert!(
        nginx.contains("location ~ ^/_(ping|health|readiness|metrics)$"),
        "expected /_metrics in loopback/CIDR allowlist location: {nginx}"
    );
    assert!(
        nginx.contains("allow 127.0.0.0/8;")
            && nginx.contains("allow ::1;")
            && nginx.contains("deny all;"),
        "expected strict allow/deny block around /_metrics"
    );
}

#[tokio::test]
#[serial]
async fn metrics_endpoint_exports_all_families_zero_pii_and_records_http_counts() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "metrics-admin@example.test").await;
        let _member = create_user(&ctx, "metrics-user@example.test", TEST_PASSWORD, true).await;
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;

        // Record one TOC-verified backup heartbeat so backup RPO gauges are populated.
        ctx.db
            .execute_unprepared(
                "INSERT INTO backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
                 VALUES ('scheduled', now() - interval '2 hours', 123456, repeat('c', 64), true)",
            )
            .await
            .unwrap();

        if let Some(cache) = ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
            cache.invalidate().await;
        }

        let baseline = request.get("/_metrics").await;
        assert_eq!(baseline.status_code(), 200, "{}", baseline.text());
        assert_eq!(
            baseline.header(header::CONTENT_TYPE).to_str().unwrap(),
            "text/plain; version=0.0.4; charset=utf-8"
        );
        assert_eq!(
            baseline.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        assert_eq!(
            baseline.header("x-content-type-options").to_str().unwrap(),
            "nosniff"
        );

        let body1 = baseline.text();
        assert!(!body1.contains("@example.test"), "zero email PII in /_metrics");
        assert!(!body1.contains(&ev_pid), "zero UUIDs in /_metrics");
        assert!(!body1.contains(&admin.pid.to_string()), "zero actor PIDs");
        for metric_name in [
            "event_platform_healthy ",
            "event_platform_breaches_active ",
            "event_platform_snapshot_age_seconds ",
            "event_platform_outbox_events{status=\"pending\"} ",
            "event_platform_email_notifications{status=\"pending\"} ",
            "event_platform_invariant_violations{invariant=\"registration_counter_drift\"} ",
            "event_platform_backup_healthy 1",
            "event_platform_backup_has_verified_run 1",
            "event_platform_last_backup_size_bytes 123456",
            "event_platform_argon2_permits_capacity ",
            "event_platform_avatar_decode_permits_capacity ",
            "event_platform_http_requests_in_flight 0",
            "event_platform_http_request_duration_seconds_bucket{le=\"+Inf\"} ",
            "event_platform_http_rate_limit_active_buckets ",
            "event_platform_http_rate_limited_1h ",
        ] {
            assert!(
                body1.contains(metric_name),
                "missing metric `{metric_name}` in:\n{body1}"
            );
        }

        // Probe requests (2xx + 4xx) increment http_requests_total, while /_metrics itself does not.
        let parse_http_total = |text: &str, method: &str, status_class: &str| -> u64 {
            let prefix = format!(
                "event_platform_http_requests_total{{method=\"{method}\",status_class=\"{status_class}\"}} "
            );
            text.lines()
                .find_map(|line| line.strip_prefix(&prefix))
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or_else(|| panic!("missing {prefix}"))
        };
        let get_2xx_before = parse_http_total(&body1, "GET", "2xx");
        let get_4xx_before = parse_http_total(&body1, "GET", "4xx");

        assert_eq!(request.get("/api/v1/events").await.status_code(), 200);
        assert_eq!(request.get("/api/v1/does-not-exist").await.status_code(), 404);

        let after_probe = request.get("/_metrics").await;
        assert_eq!(after_probe.status_code(), 200);
        let body2 = after_probe.text();
        assert_eq!(parse_http_total(&body2, "GET", "2xx"), get_2xx_before + 1);
        assert_eq!(parse_http_total(&body2, "GET", "4xx"), get_4xx_before + 1);

        // Third /_metrics call right after does NOT increment GET 2xx counters.
        let after_third = request.get("/_metrics").await;
        assert_eq!(after_third.status_code(), 200);
        let body3 = after_third.text();
        assert_eq!(parse_http_total(&body3, "GET", "2xx"), get_2xx_before + 1);

        // Mutating DB state within the 5s TTL serves the cached snapshot until invalidated.
        ctx.db
            .execute_unprepared(
                "INSERT INTO backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
                 VALUES ('manual', now(), 999999, repeat('d', 64), true)",
            )
            .await
            .unwrap();
        let cached = request.get("/_metrics").await.text();
        assert!(cached.contains("event_platform_last_backup_size_bytes 123456"));

        if let Some(cache) = ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
            cache.invalidate().await;
        }
        let refreshed = request.get("/_metrics").await.text();
        assert!(refreshed.contains("event_platform_last_backup_size_bytes 999999"));

        // Bearer scrape token enforcement + metrics.enabled toggle.
        let mut custom = (*AppSettings::get(&ctx).unwrap()).clone();
        custom.metrics.scrape_token =
            Secret::new("scrape-secret-token-at-least-32-bytes-long-ok");
        ctx.shared_store.insert(Arc::new(custom.clone()));

        let no_auth = request.get("/_metrics").await;
        assert_eq!(no_auth.status_code(), 401);
        assert_eq!(
            no_auth.header(header::WWW_AUTHENTICATE).to_str().unwrap(),
            "Bearer realm=\"metrics\""
        );
        assert_eq!(
            no_auth.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );

        let wrong_auth = request
            .get("/_metrics")
            .add_header(header::AUTHORIZATION, "Bearer wrong-token")
            .await;
        assert_eq!(wrong_auth.status_code(), 401);

        let ok_auth = request
            .get("/_metrics")
            .add_header(
                header::AUTHORIZATION,
                "Bearer scrape-secret-token-at-least-32-bytes-long-ok",
            )
            .await;
        assert_eq!(ok_auth.status_code(), 200);

        custom.metrics.enabled = false;
        ctx.shared_store.insert(Arc::new(custom));
        let disabled = request.get("/_metrics").await;
        assert_eq!(disabled.status_code(), 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn metrics_endpoint_exports_resilient_auth_families_with_zero_pii_or_secrets() {
    use serde_json::json;

    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "auth-metrics@example.test", TEST_PASSWORD, true).await;
        let guest = crate::support::fetch_guest_csrf(&request).await;

        // Exercise bootstrap (guest), retry header on bootstrap, login (invalid & success),
        // CSRF failure (missing header -> 403), and session-recovery match on bootstrap.
        let boot_retry = request
            .get("/api/v1/auth/bootstrap")
            .add_header("x-auth-attempt", "2")
            .await;
        assert_eq!(boot_retry.status_code(), 200);

        let bad_login = request
            .post("/api/v1/auth/login")
            .add_header("origin", crate::support::TEST_ORIGIN)
            .add_header("cookie", format!("{}={}", guest.cookie_name, guest.pre_id))
            .add_header("x-csrf-token", &guest.csrf_token)
            .json(&json!({ "email": user.email, "password": "WrongPassword123!" }))
            .await;
        assert_eq!(bad_login.status_code(), 401);

        let csrf_fail = request
            .post("/api/v1/auth/login")
            .add_header("origin", crate::support::TEST_ORIGIN)
            .json(&json!({ "email": user.email, "password": TEST_PASSWORD }))
            .await;
        assert_eq!(csrf_fail.status_code(), 403);

        let ok_login = request
            .post("/api/v1/auth/login")
            .add_header("origin", crate::support::TEST_ORIGIN)
            .add_header("cookie", format!("{}={}", guest.cookie_name, guest.pre_id))
            .add_header("x-csrf-token", &guest.csrf_token)
            .add_header("x-login-attempt-id", "metrics-attempt-correlation-1")
            .json(&json!({ "email": user.email, "password": TEST_PASSWORD }))
            .await;
        assert_eq!(ok_login.status_code(), 200);
        let sess = crate::support::extract_session_from_login_response(&ok_login, "eh_session");

        let boot_matched = request
            .get("/api/v1/auth/bootstrap")
            .add_header("cookie", sess.cookie_value())
            .add_header("x-login-attempt-id", "metrics-attempt-correlation-1")
            .await;
        assert_eq!(boot_matched.status_code(), 200);

        if let Some(cache) = ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
            cache.invalidate().await;
        }
        let metrics = request.get("/_metrics").await;
        assert_eq!(metrics.status_code(), 200);
        let body = metrics.text();

        assert!(!body.contains("auth-metrics@example.test"));
        assert!(!body.contains("metrics-attempt-correlation-1"));
        assert!(!body.contains(&sess.secret));
        assert!(!body.contains(&guest.csrf_token));

        for prefix in [
            "event_platform_auth_bootstrap_total{outcome=\"authenticated\"} ",
            "event_platform_auth_bootstrap_total{outcome=\"guest\"} ",
            "event_platform_auth_bootstrap_duration_seconds_bucket{le=\"+Inf\"} ",
            "event_platform_auth_login_total{outcome=\"authenticated\"} ",
            "event_platform_auth_login_total{outcome=\"invalid_credentials\"} ",
            "event_platform_auth_login_duration_seconds_bucket{le=\"+Inf\"} ",
            "event_platform_auth_csrf_initialization_failures_total{reason=\"missing_header\"} ",
            "event_platform_auth_retry_total{endpoint=\"bootstrap\"} ",
            "event_platform_auth_session_recovery_total{outcome=\"matched\"} ",
            "event_platform_auth_rate_limited_total{scope=\"auth_ip\"} ",
        ] {
            assert!(
                body.contains(prefix),
                "missing metric `{prefix}` in /_metrics:\n{body}"
            );
        }
    })
    .await;
}
