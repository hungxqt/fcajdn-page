//! Operational monitoring task `ops_report` (design 10.10, 19.3).

use event_platform::{
    app::App,
    services::ops::{self, OpsSummary},
};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::ConnectionTrait;
use serial_test::serial;

use crate::support::{
    create_user, email_notification_insert_sql, event_insert_sql, outbox_insert_sql, TEST_PASSWORD,
};

const QUEUE_DDL: &str = "CREATE TABLE pg_loco_queue (
    id varchar PRIMARY KEY, name varchar NOT NULL, task_data jsonb NOT NULL,
    status varchar NOT NULL DEFAULT 'queued', run_at timestamptz NOT NULL, interval bigint,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    tags jsonb, priority integer NOT NULL DEFAULT 0, attempts integer NOT NULL DEFAULT 0,
    unique_key varchar)";

/// The unit-test database has no Loco queue table; create a scratch one (tests are serial).
async fn with_queue_table(ctx: &loco_rs::app::AppContext) {
    ctx.db
        .execute_unprepared("DROP TABLE IF EXISTS pg_loco_queue")
        .await
        .unwrap();
    ctx.db.execute_unprepared(QUEUE_DDL).await.unwrap();
}

async fn drop_queue_table(ctx: &loco_rs::app::AppContext) {
    ctx.db
        .execute_unprepared("DROP TABLE IF EXISTS pg_loco_queue")
        .await
        .unwrap();
}

async fn insert_job(ctx: &loco_rs::app::AppContext, status: &str, age: &str) {
    ctx.db
        .execute_unprepared(&format!(
            "INSERT INTO pg_loco_queue (id, name, task_data, status, run_at, created_at, updated_at)
             VALUES (gen_random_uuid()::text, 'AuthEmailWorker', '{{}}', '{status}',
                     now() - interval '{age}', now() - interval '{age}', now() - interval '{age}')"
        ))
        .await
        .unwrap();
}

async fn run(ctx: &loco_rs::app::AppContext, allow_degraded: bool) -> loco_rs::Result<()> {
    let vars = if allow_degraded {
        task::Vars::from_cli_args(vec![("allow_degraded".to_string(), "true".to_string())])
    } else {
        task::Vars::default()
    };
    run_task::<App>(ctx, Some(&"ops_report".to_string()), &vars).await
}

#[tokio::test]
#[serial]
async fn clean_database_reports_healthy() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let snap = ops::collect_snapshot(ctx).await.unwrap();
    assert!(snap.breaches().is_empty(), "{snap:?}");
    run(ctx, false).await.expect("clean database passes");
}

#[tokio::test]
#[serial]
async fn stale_pending_outbox_breaches_threshold() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    ctx.db
        .execute_unprepared(&outbox_insert_sql(
            1,
            &[("created_at", "now() - interval '15 minutes'")],
        ))
        .await
        .unwrap();
    let err = run(ctx, false)
        .await
        .expect_err("stale outbox must fail ops_report")
        .to_string();
    assert!(err.contains("outbox_oldest_unfinished_gt_600s"), "{err}");
    run(ctx, true)
        .await
        .expect("allow_degraded=true overrides non-zero exit");
}

#[tokio::test]
#[serial]
async fn recent_failed_emails_breach_threshold() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "ops-email@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&email_notification_insert_sql(
            user.id,
            &[("status", "'failed'"), ("failed_at", "now()")],
        ))
        .await
        .unwrap();
    let err = run(ctx, false)
        .await
        .expect_err("failed email ratio > 5% must fail ops_report")
        .to_string();
    assert!(err.contains("email_failed_1h_gt_5pct"), "{err}");
    assert!(
        !err.contains("ops-email@example.test"),
        "error must not contain PII: {err}"
    );
}

#[tokio::test]
#[serial]
async fn registration_counter_drift_breaches_threshold() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "ops-drift@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(user.id, &[("registered_count", "3")]))
        .await
        .unwrap();
    let err = run(ctx, false)
        .await
        .expect_err("counter drift must fail ops_report")
        .to_string();
    assert!(err.contains("registration_counter_drift_gt_0"), "{err}");
}

#[tokio::test]
#[serial]
async fn below_threshold_values_do_not_breach() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    // A 5-minute-old pending outbox row is under the 600 s limit.
    ctx.db
        .execute_unprepared(&outbox_insert_sql(
            1,
            &[("created_at", "now() - interval '5 minutes'")],
        ))
        .await
        .unwrap();
    // 1 failed of 20 sent in the last hour is exactly 5 %, which is not a breach.
    let user = create_user(ctx, "ops-ratio@example.test", TEST_PASSWORD, true).await;
    for _ in 0..20 {
        ctx.db
            .execute_unprepared(&email_notification_insert_sql(
                user.id,
                &[("status", "'sent'"), ("sent_at", "now()")],
            ))
            .await
            .unwrap();
    }
    ctx.db
        .execute_unprepared(&email_notification_insert_sql(
            user.id,
            &[("status", "'failed'"), ("failed_at", "now()")],
        ))
        .await
        .unwrap();
    // Three recent failed jobs is within the allowed noise (threshold is "more than 3").
    with_queue_table(ctx).await;
    for _ in 0..3 {
        insert_job(ctx, "failed", "5 minutes").await;
    }
    let snap = ops::collect_snapshot(ctx).await.unwrap();
    drop_queue_table(ctx).await;
    assert_eq!(snap.email_sent_1h, 20, "{snap:?}");
    assert_eq!(snap.email_failed_1h, 1, "{snap:?}");
    assert_eq!(snap.queue_failed_1h, 3, "{snap:?}");
    let summary = OpsSummary::new(&snap);
    let json = serde_json::to_string(&summary).unwrap();
    assert!(summary.healthy, "{json}");
    assert!(json.contains("\"healthy\":true"), "{json}");
    assert!(json.contains("\"breaches\":[]"), "{json}");
    assert!(
        !json.contains("ops-ratio@example.test") && !json.contains("recipient@example.test"),
        "serialised summary must not contain PII: {json}"
    );
}

#[tokio::test]
#[serial]
async fn old_failed_queue_job_does_not_breach() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    with_queue_table(ctx).await;
    for _ in 0..5 {
        insert_job(ctx, "failed", "2 days").await;
    }
    let snap = ops::collect_snapshot(ctx).await.unwrap();
    let res = run(ctx, false).await;
    drop_queue_table(ctx).await;
    assert_eq!(snap.queue_failed_1h, 0, "{snap:?}");
    assert_eq!(snap.queue_failed_total, 5, "{snap:?}");
    assert!(snap.breaches().is_empty(), "{snap:?}");
    res.expect("old failed jobs are informational only");
}

#[tokio::test]
#[serial]
async fn backup_runs_freshness_policy_and_unverified_ignore() {
    use event_platform::settings::AppSettings;
    use std::sync::Arc;

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    // Empty backup_runs stays healthy when backup_freshness_required == false.
    let snap_empty_optional = ops::collect_snapshot(ctx).await.unwrap();
    assert!(!snap_empty_optional.backup_missing);
    assert!(!snap_empty_optional.backup_stale);
    assert!(snap_empty_optional.last_backup_age_secs.is_none());

    // When backup_freshness_required == true and no verified row exists -> breach "backup_missing".
    let mut custom = (*AppSettings::get(ctx).unwrap()).clone();
    custom.metrics.backup_freshness_required = true;
    ctx.shared_store.insert(Arc::new(custom.clone()));

    let snap_missing = ops::collect_snapshot(ctx).await.unwrap();
    assert!(snap_missing.backup_missing);
    assert!(snap_missing.breaches().contains(&"backup_missing"));

    // An unverified row (toc_verified = false) is ignored.
    ctx.db
        .execute_unprepared(
            "INSERT INTO backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
             VALUES ('scheduled', now(), 1024, repeat('a', 64), false)",
        )
        .await
        .unwrap();
    let snap_unverified = ops::collect_snapshot(ctx).await.unwrap();
    assert!(snap_unverified.backup_missing);
    assert!(snap_unverified.last_backup_age_secs.is_none());

    // Verified row aged 37h -> breaches "backup_stale".
    ctx.db
        .execute_unprepared(
            "INSERT INTO backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
             VALUES ('scheduled', now() - interval '37 hours', 2048, repeat('b', 64), true)",
        )
        .await
        .unwrap();
    let snap_stale = ops::collect_snapshot(ctx).await.unwrap();
    assert!(!snap_stale.backup_missing);
    assert!(snap_stale.backup_stale);
    assert!(snap_stale.breaches().contains(&"backup_stale"));

    // Newer verified row aged 2h -> healthy!
    ctx.db
        .execute_unprepared(
            "INSERT INTO backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
             VALUES ('manual', now() - interval '2 hours', 4096, repeat('c', 64), true)",
        )
        .await
        .unwrap();
    let snap_fresh = ops::collect_snapshot(ctx).await.unwrap();
    assert!(!snap_fresh.backup_missing);
    assert!(!snap_fresh.backup_stale);
    assert_eq!(snap_fresh.last_backup_size_bytes, Some(4096));
    assert!(snap_fresh.breaches().is_empty(), "{snap_fresh:?}");
}

#[tokio::test]
#[serial]
async fn recent_failed_queue_jobs_breach_above_threshold() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    with_queue_table(ctx).await;
    for _ in 0..4 {
        insert_job(ctx, "failed", "10 minutes").await;
    }
    let res = run(ctx, false).await;
    let snap = ops::collect_snapshot(ctx).await.unwrap();
    drop_queue_table(ctx).await;
    let err = res
        .expect_err("4 recent failed jobs must breach")
        .to_string();
    assert!(err.contains("queue_failed_1h_gt_3"), "{err}");
    let json = serde_json::to_string(&OpsSummary::new(&snap)).unwrap();
    assert!(json.contains("\"queue_failed_1h\":4"), "{json}");
    assert!(json.contains("\"queue_failed_total\":4"), "{json}");
}

#[test]
fn missing_queue_table_in_production_is_a_breach() {
    let mut snap = ops::OpsSnapshot::default();
    assert!(snap.breaches().is_empty());
    snap.queue_table_missing = true;
    assert_eq!(snap.breaches(), vec!["queue_table_missing"]);
}

#[test]
fn http_rate_limit_rejections_stay_informational_without_breach() {
    let mut snap = ops::OpsSnapshot {
        http_rate_limited_1h: 500,
        http_rate_limit_active_buckets: 1200,
        ..Default::default()
    };
    snap.http_rate_limit_rejected_by_scope
        .insert("auth_login_email".to_string(), 500);
    assert!(snap.breaches().is_empty());
}
