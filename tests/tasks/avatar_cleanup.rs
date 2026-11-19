//! Scheduled task tests for `avatar_cleanup` and daily `avatars/` inventory sweep
//! (`TC-AV-06`, design 4.6, 5.9, 8.18.3, 8.18.6, 10.16).

use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

use axum::body::Bytes;
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::user_avatars,
        user_avatars::{AvatarRetiredReason, AvatarStatus},
    },
    services::avatars,
};
use loco_rs::{
    app::AppContext,
    boot::run_task,
    config::{AwsStorageConfig, StorageConfig},
    task,
    testing::prelude::*,
};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};
use serial_test::serial;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::support::{create_user, execute, log_capture, reload, TEST_PASSWORD};

struct AvatarFixture {
    user_id: i64,
    user_pid: Uuid,
    status: AvatarStatus,
    reason: Option<AvatarRetiredReason>,
    with_key: bool,
    upload_expires_at: Option<chrono::DateTime<Utc>>,
    retired_at: Option<chrono::DateTime<Utc>>,
    purge_after: Option<chrono::DateTime<Utc>>,
    object_deleted_at: Option<chrono::DateTime<Utc>>,
}

async fn insert_avatar_row(ctx: &AppContext, f: AvatarFixture) -> user_avatars::Model {
    let pid = Uuid::new_v4();
    let key = f
        .with_key
        .then(|| user_avatars::Model::object_key_for_pids(f.user_pid, pid));
    user_avatars::ActiveModel {
        pid: Set(pid),
        user_id: Set(f.user_id),
        attempt_id: Set(Uuid::new_v4()),
        object_key: Set(key),
        status: Set(f.status.as_str().to_string()),
        retired_reason: Set(f.reason.map(|r| r.as_str().to_string())),
        base_version: Set(0),
        content_type: Set(f.with_key.then(|| "image/webp".to_string())),
        size_bytes: Set(f.with_key.then_some(128)),
        width: Set(f.with_key.then_some(64)),
        height: Set(f.with_key.then_some(64)),
        sha256: Set(f.with_key.then(|| "0".repeat(64))),
        upload_expires_at: Set(f.upload_expires_at.map(Into::into)),
        activated_at: Set((f.status == AvatarStatus::Active).then(|| Utc::now().into())),
        retired_at: Set(f.retired_at.map(Into::into)),
        purge_after: Set(f.purge_after.map(Into::into)),
        object_deleted_at: Set(f.object_deleted_at.map(Into::into)),
        next_cleanup_at: Set(None),
        cleanup_attempts: Set(0),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert avatar fixture")
}

#[tokio::test]
#[serial]
async fn tc_av_06_cleanup_and_inventory_on_live_minio_never_touch_active_or_submission_files() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "cleanup-live@example.test", TEST_PASSWORD, true).await;
    let now = Utc::now();

    // 1. Active avatar -> MUST stay intact in DB and MinIO
    let active = insert_avatar_row(
        ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Active,
            reason: None,
            with_key: true,
            upload_expires_at: Some(now + Duration::minutes(5)),
            retired_at: None,
            purge_after: None,
            object_deleted_at: None,
        },
    )
    .await;
    let active_key = active.object_key.clone().unwrap();
    ctx.storage
        .upload(Path::new(&active_key), &Bytes::from_static(b"RIFFxxxxWEBP"))
        .await
        .unwrap();

    // 2. Expired pending -> retired (`expired`), `avatar_version` unchanged, NOT immediately purged before grace!
    let exp_pending = insert_avatar_row(
        ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Pending,
            reason: None,
            with_key: true,
            upload_expires_at: Some(now - Duration::seconds(30)),
            retired_at: None,
            purge_after: None,
            object_deleted_at: None,
        },
    )
    .await;
    let exp_key = exp_pending.object_key.clone().unwrap();
    ctx.storage
        .upload(Path::new(&exp_key), &Bytes::from_static(b"pending-bytes"))
        .await
        .unwrap();

    // 3. Retired past grace -> deleted in MinIO, `object_deleted_at` stamped
    let due_retired = insert_avatar_row(
        ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Retired,
            reason: Some(AvatarRetiredReason::Abandoned),
            with_key: true,
            upload_expires_at: Some(now - Duration::hours(2)),
            retired_at: Some(now - Duration::hours(2)),
            purge_after: Some(now - Duration::minutes(5)),
            object_deleted_at: None,
        },
    )
    .await;
    let due_key = due_retired.object_key.clone().unwrap();
    ctx.storage
        .upload(Path::new(&due_key), &Bytes::from_static(b"due-bytes"))
        .await
        .unwrap();

    // 4. Already-purged retired row whose object re-appeared via ultra-late PUT
    let late_retired = insert_avatar_row(
        ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Retired,
            reason: Some(AvatarRetiredReason::Removed),
            with_key: true,
            upload_expires_at: Some(now - Duration::hours(3)),
            retired_at: Some(now - Duration::hours(3)),
            purge_after: Some(now - Duration::hours(2)),
            object_deleted_at: Some(now - Duration::hours(1)),
        },
    )
    .await;
    let late_key = late_retired.object_key.clone().unwrap();
    ctx.storage
        .upload(Path::new(&late_key), &Bytes::from_static(b"ultra-late-put"))
        .await
        .unwrap();

    // 5. Tombstone row (NULL object_key) -> never fails or touches storage
    let tombstone = insert_avatar_row(
        ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Retired,
            reason: Some(AvatarRetiredReason::Abandoned),
            with_key: false,
            upload_expires_at: None,
            retired_at: Some(now - Duration::hours(2)),
            purge_after: Some(now - Duration::minutes(5)),
            object_deleted_at: None,
        },
    )
    .await;

    // 6. Unindexed orphan under avatars/ AND unrelated `submission-files/` object
    let orphan_key = format!("avatars/{}/orphan-restore.webp", Uuid::new_v4());
    let submission_key = format!("submission-files/{}.pdf", Uuid::new_v4());
    ctx.storage
        .upload(Path::new(&orphan_key), &Bytes::from_static(b"orphan"))
        .await
        .unwrap();
    ctx.storage
        .upload(Path::new(&submission_key), &Bytes::from_static(b"%PDF-1.7"))
        .await
        .unwrap();

    // Run standard `avatar_cleanup` task
    run_task::<App>(
        ctx,
        Some(&"avatar_cleanup".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("avatar_cleanup task succeeds");

    assert_eq!(reload(ctx, user.id).await.avatar_version, 0);
    let exp_after = user_avatars::Entity::find_by_id(exp_pending.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(exp_after.status, "retired");
    assert_eq!(exp_after.retired_reason.as_deref(), Some("expired"));
    assert!(exp_after.object_deleted_at.is_none());
    assert!(ctx.storage.stat(Path::new(&exp_key)).await.is_ok());

    let due_after = user_avatars::Entity::find_by_id(due_retired.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(due_after.object_deleted_at.is_some());
    assert!(ctx.storage.stat(Path::new(&due_key)).await.is_err());

    let tomb_after = user_avatars::Entity::find_by_id(tombstone.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(tomb_after.object_deleted_at.is_none());

    // Run `avatar_cleanup mode:inventory` -> catches ultra-late PUT (`late_key`) while preserving
    // active, pending/inside-grace, restore orphan (<24h), and `submission-files/`.
    let mut inv_vars = task::Vars::default();
    inv_vars
        .cli
        .insert("mode".to_string(), "inventory".to_string());
    run_task::<App>(ctx, Some(&"avatar_cleanup".to_string()), &inv_vars)
        .await
        .expect("avatar_cleanup mode:inventory succeeds");

    assert!(ctx.storage.stat(Path::new(&late_key)).await.is_err());
    assert!(ctx.storage.stat(Path::new(&active_key)).await.is_ok());
    assert!(ctx.storage.stat(Path::new(&orphan_key)).await.is_ok());
    assert!(ctx.storage.stat(Path::new(&submission_key)).await.is_ok());

    // Cleanup all test MinIO objects
    for k in [&active_key, &exp_key, &orphan_key, &submission_key] {
        let _ = ctx.storage.delete(Path::new(k)).await;
    }
}

#[tokio::test]
#[serial]
async fn tc_av_06_delete_failure_backoff_overdue_alert_and_idempotent_recovery() {
    let boot = boot_test::<App>().await.unwrap();
    let fail_delete = Arc::new(AtomicBool::new(true));
    let delete_calls = Arc::new(AtomicUsize::new(0));
    let fail_clone = Arc::clone(&fail_delete);
    let calls_clone = Arc::clone(&delete_calls);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let fail = Arc::clone(&fail_clone);
            let calls = Arc::clone(&calls_clone);
            tokio::spawn(async move {
                let mut buf = [0_u8; 4096];
                let _ = stream.read(&mut buf).await;
                let req = String::from_utf8_lossy(&buf);
                let is_del = req.starts_with("DELETE ");
                if is_del {
                    calls.fetch_add(1, Ordering::SeqCst);
                }
                let (status, body) = if is_del && fail.load(Ordering::SeqCst) {
                    (
                        "403 Forbidden",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Denied</Message></Error>"#.as_slice(),
                    )
                } else {
                    ("204 No Content", b"".as_slice())
                };
                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    let mut ctx = boot.app_context.clone();
    ctx.config.storage = StorageConfig::Aws(AwsStorageConfig {
        bucket: "test-bucket".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });

    let user = create_user(&ctx, "cleanup-retry@example.test", TEST_PASSWORD, true).await;
    let now = Utc::now();
    let row = insert_avatar_row(
        &ctx,
        AvatarFixture {
            user_id: user.id,
            user_pid: user.pid,
            status: AvatarStatus::Retired,
            reason: Some(AvatarRetiredReason::Removed),
            with_key: true,
            upload_expires_at: Some(now - Duration::hours(3)),
            retired_at: Some(now - Duration::hours(3)), // > 1h retired -> triggers overdue alert
            purge_after: Some(now - Duration::hours(2)),
            object_deleted_at: None,
        },
    )
    .await;

    log_capture::start();
    let sum1 = avatars::run_cleanup(&ctx).await.unwrap();
    let logs1 = log_capture::stop();

    assert_eq!(sum1.purged_objects, 0);
    assert_eq!(sum1.failed_purge_objects, 1);
    assert_eq!(sum1.overdue_failures, 1);
    assert!(logs1.contains("overdue"), "must alert after 1h failure");

    let row1 = user_avatars::Entity::find_by_id(row.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(row1.object_deleted_at.is_none());
    assert_eq!(row1.cleanup_attempts, 1);
    assert!(row1.next_cleanup_at.is_some());

    // Immediate second run before backoff window elapses skips candidate
    let calls_before = delete_calls.load(Ordering::SeqCst);
    let sum2 = avatars::run_cleanup(&ctx).await.unwrap();
    assert_eq!(delete_calls.load(Ordering::SeqCst), calls_before);
    assert_eq!(sum2.failed_purge_objects, 0);

    // Move `next_cleanup_at` to past & restore storage -> cleanup deletes and marks `object_deleted_at`
    execute(
        &ctx,
        "UPDATE user_avatars SET next_cleanup_at = now() - interval '1 second' WHERE id = $1",
        vec![row.id.into()],
    )
    .await;
    fail_delete.store(false, Ordering::SeqCst);

    let sum3 = avatars::run_cleanup(&ctx).await.unwrap();
    assert_eq!(sum3.purged_objects, 1);
    let row3 = user_avatars::Entity::find_by_id(row.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(row3.object_deleted_at.is_some());

    srv.abort();
}

#[tokio::test]
#[serial]
async fn user_avatar_model_queries_and_state_transitions() {
    use event_platform::models::user_avatars::{
        Entity as AvatarEntity, Model as AvatarModel, NewPendingAvatarParams,
    };
    use sea_orm::{IntoActiveModel, TransactionTrait};

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(
        ctx,
        "avatar-model-helpers@example.test",
        TEST_PASSWORD,
        true,
    )
    .await;

    let now = Utc::now();
    let tx = ctx.db.begin().await.unwrap();
    let attempt_id = Uuid::new_v4();
    let avatar_pid = Uuid::new_v4();
    let object_key = AvatarModel::object_key_for_pids(user.pid, avatar_pid);

    let pending = AvatarModel::insert_pending_attempt(
        &tx,
        NewPendingAvatarParams {
            pid: avatar_pid,
            user_id: user.id,
            attempt_id,
            object_key: object_key.clone(),
            base_version: 0,
            content_type: "image/webp".to_string(),
            size_bytes: 128,
            width: 64,
            height: 64,
            sha256: "a".repeat(64),
            upload_expires_at: now + Duration::minutes(5),
        },
    )
    .await
    .expect("insert_pending_attempt succeeds");
    assert_eq!(pending.status_enum().unwrap(), AvatarStatus::Pending);

    let locked = AvatarModel::lock_non_retired_and_attempt_ordered(&tx, user.id, Some(attempt_id))
        .await
        .unwrap();
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].id, pending.id);

    let active = pending
        .into_active_model()
        .mark_active(&tx, now)
        .await
        .expect("mark_active succeeds");
    assert_eq!(active.status_enum().unwrap(), AvatarStatus::Active);
    assert!(active.activated_at.is_some());

    let found_by_key = AvatarModel::find_by_object_key(&tx, &object_key)
        .await
        .unwrap()
        .expect("find_by_object_key finds active row");
    assert_eq!(found_by_key.id, active.id);

    let retired = active
        .into_active_model()
        .mark_retired(
            &tx,
            AvatarRetiredReason::Removed,
            now - Duration::minutes(10),
            now - Duration::minutes(1),
        )
        .await
        .unwrap();
    assert_eq!(retired.status_enum().unwrap(), AvatarStatus::Retired);
    assert_eq!(
        retired.retired_reason_enum().unwrap(),
        Some(AvatarRetiredReason::Removed)
    );

    let locked_retired = AvatarModel::find_retired_unpurged_by_id_for_update(&tx, retired.id)
        .await
        .unwrap()
        .expect("find_retired_unpurged_by_id_for_update finds retired row");
    let failed = locked_retired
        .into_active_model()
        .record_cleanup_failure(&tx, 1, now + Duration::minutes(2))
        .await
        .unwrap();
    assert_eq!(failed.cleanup_attempts, 1);
    assert!(failed.next_cleanup_at.is_some());

    // While next_cleanup_at is in the future, row is skipped from purge candidates.
    assert!(AvatarModel::find_purge_candidates(&tx, now, 10)
        .await
        .unwrap()
        .into_iter()
        .all(|r| r.id != failed.id));

    let metrics_before = AvatarModel::cleanup_metrics(&tx, now).await.unwrap();
    assert!(metrics_before.retired_unpurged_count >= 1);

    let purged = failed
        .into_active_model()
        .mark_object_deleted(&tx, now)
        .await
        .unwrap();
    assert!(purged.object_deleted_at.is_some());
    assert!(purged.next_cleanup_at.is_none());

    let tomb_attempt = Uuid::new_v4();
    let tomb = AvatarModel::insert_abandoned_tombstone(
        &tx,
        user.id,
        tomb_attempt,
        1,
        now,
        now + Duration::hours(1),
    )
    .await
    .unwrap();
    assert!(tomb.object_key.is_none());
    assert_eq!(
        tomb.retired_reason_enum().unwrap(),
        Some(AvatarRetiredReason::Abandoned)
    );
    assert!(AvatarEntity::find_by_id(tomb.id)
        .one(&tx)
        .await
        .unwrap()
        .is_some());
    tx.commit().await.unwrap();
}
