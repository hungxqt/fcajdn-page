//! Operational monitoring task `ops_report` (design 10.10, 19.3).

use event_platform::{app::App, tasks::ops_report};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::ConnectionTrait;
use serial_test::serial;

use crate::support::{
    create_user, email_notification_insert_sql, event_insert_sql, outbox_insert_sql, TEST_PASSWORD,
};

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
    let snap = ops_report::collect_snapshot(ctx).await.unwrap();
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
