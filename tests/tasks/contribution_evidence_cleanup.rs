//! `contribution_evidence_cleanup` (ADR-057, FEAT-003; design 4.9; revised AC 50 of plan R3-2;
//! the claim-then-delete sweep of R3-5), through `ctx.storage`.

use std::path::Path;

use axum::body::Bytes;
use event_platform::app::App;
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, log_capture};

const OBJECT: &[u8] = b"%PDF-1.4 cleanup evidence";

/// Insert an evidence row of `status` (and, for `attached`, its operation), and optionally its
/// object. Returns the object key.
async fn evidence(
    ctx: &AppContext,
    uploaded_by: i64,
    status: &str,
    expires: &str,
    with_object: bool,
) -> String {
    let pid = Uuid::new_v4();
    let key = format!("contribution-evidence/{pid}");
    let operation: Option<i64> = if status == "attached" {
        let row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO contribution_operations (operation_type, actor_user_id,
                     idempotency_key, request_hash, internal_reason, result)
                 VALUES ('manual_award', $1, gen_random_uuid(), repeat('c', 64),
                         'Cleanup fixture', '{}'::jsonb)
                 RETURNING id",
                [uploaded_by.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        Some(row.try_get("", "id").unwrap())
    } else {
        None
    };
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "INSERT INTO contribution_evidence (pid, uploaded_by, operation_id, evidence_type,
                     object_key, content_type, size_bytes, sha256, status, expires_at, attached_at)
                 VALUES ($1, $2, $3, 'file', $4, 'application/pdf', 25, repeat('d', 64), $5,
                         {expires}, CASE WHEN $5 = 'attached' THEN now() END)"
            ),
            [
                pid.into(),
                uploaded_by.into(),
                operation.into(),
                key.clone().into(),
                status.into(),
            ],
        ))
        .await
        .unwrap();
    if with_object {
        put(ctx, &key).await;
    }
    key
}

async fn put(ctx: &AppContext, key: &str) {
    ctx.storage
        .upload(Path::new(key), &Bytes::from_static(OBJECT))
        .await
        .expect("upload evidence object");
}

async fn exists(ctx: &AppContext, key: &str) -> bool {
    ctx.storage.exists(Path::new(key)).await.expect("stat")
}

async fn status_of(ctx: &AppContext, key: &str) -> String {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT status FROM contribution_evidence WHERE object_key = $1",
            [key.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "status")
        .unwrap()
}

async fn run(ctx: &AppContext, inventory: bool) {
    let mut vars = task::Vars::default();
    if inventory {
        vars.cli.insert("mode".to_string(), "inventory".to_string());
    }
    run_task::<App>(
        ctx,
        Some(&"contribution_evidence_cleanup".to_string()),
        &vars,
    )
    .await
    .expect("contribution_evidence_cleanup succeeds");
}

#[tokio::test]
#[serial]
async fn r3_5_the_default_mode_claims_expired_pending_rows_and_then_deletes_their_objects() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-cl-a@example.test").await;

    let expired = evidence(
        ctx,
        admin.id,
        "pending",
        "now() - interval '1 minute'",
        true,
    )
    .await;
    let expired_without_object = evidence(
        ctx,
        admin.id,
        "pending",
        "now() - interval '2 minutes'",
        false,
    )
    .await;
    let live = evidence(
        ctx,
        admin.id,
        "pending",
        "now() + interval '30 minutes'",
        true,
    )
    .await;
    let attached = evidence(ctx, admin.id, "attached", "NULL", true).await;

    run(ctx, false).await;

    assert_eq!(status_of(ctx, &expired).await, "expired");
    assert!(
        !exists(ctx, &expired).await,
        "the expired upload's object is deleted"
    );
    // A missing object counts as deleted.
    assert_eq!(status_of(ctx, &expired_without_object).await, "expired");
    assert_eq!(status_of(ctx, &live).await, "pending");
    assert!(exists(ctx, &live).await);
    assert_eq!(status_of(ctx, &attached).await, "attached");
    assert!(exists(ctx, &attached).await);

    // A rerun has nothing to claim.
    run(ctx, false).await;
    assert!(exists(ctx, &live).await);
}

#[tokio::test]
#[serial]
async fn ac50_the_inventory_deletes_expired_objects_and_only_logs_rowless_ones() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-cl-b@example.test").await;

    // A late write: the row is already expired, the object appeared afterwards.
    let late = evidence(ctx, admin.id, "expired", "now() - interval '2 hours'", true).await;
    let pending = evidence(
        ctx,
        admin.id,
        "pending",
        "now() + interval '30 minutes'",
        true,
    )
    .await;
    let attached = evidence(ctx, admin.id, "attached", "NULL", true).await;
    // An object without a row (an upload after a restore point, for example).
    let rowless = format!("contribution-evidence/{}", Uuid::new_v4());
    put(ctx, &rowless).await;
    // Objects outside the prefix are never looked at.
    let foreign = format!("event-photos/{}/full.webp", Uuid::new_v4());
    put(ctx, &foreign).await;

    log_capture::start();
    run(ctx, true).await;
    let logs = log_capture::stop();

    assert!(
        !exists(ctx, &late).await,
        "the object of an expired row is deleted"
    );
    assert!(exists(ctx, &pending).await);
    assert!(exists(ctx, &attached).await);
    assert!(
        exists(ctx, &rowless).await,
        "a rowless object is never deleted"
    );
    assert!(exists(ctx, &foreign).await);
    let line = logs
        .lines()
        .find(|l| {
            l.contains("quarantined for restore reconciliation") && l.contains(rowless.as_str())
        })
        .unwrap_or_else(|| panic!("no quarantine warning for {rowless}:\n{logs}"));
    assert!(line.contains("WARN"), "{line}");
    assert!(line.contains("age_hours"), "{line}");
    assert!(line.contains("eligible_after_quarantine=false"), "{line}");

    for key in [&pending, &attached, &rowless, &foreign] {
        ctx.storage.delete(Path::new(key)).await.ok();
    }
}
