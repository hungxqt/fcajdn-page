//! `speaker_submission_files` model persistence and state transition helpers (Task 2).

use event_platform::{
    app::App,
    models::{
        _entities::{event_participations, events, speaker_submissions},
        speaker_submission_files::{
            Entity, FileKind, FileStatus, Model as FileModel, NewPendingFileParams, RejectionReason,
        },
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel,
    TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, create_user, event_insert_sql, TEST_PASSWORD};

async fn create_submission(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
) -> speaker_submissions::Model {
    let now = chrono::Utc::now().fixed_offset();
    let part = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event_id),
        user_id: Set(user_id),
        participation_type: Set("speaker".to_string()),
        status: Set("pending".to_string()),
        registered_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert speaker participation");
    speaker_submissions::ActiveModel {
        participation_id: Set(part.id),
        participation_type: Set("speaker".to_string()),
        topic_title: Set("Modularizing Rust Services".to_string()),
        tags: Set(Vec::new()),
        submitted_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert speaker submission")
}

#[tokio::test]
#[serial]
async fn insert_pending_and_active_model_status_transitions() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-sfile@example.test").await;
    let speaker = create_user(ctx, "spk-sfile@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();
    let sub = create_submission(ctx, event.id, speaker.id).await;

    let now_utc = chrono::Utc::now();
    let now = now_utc.fixed_offset();
    let expires = (now_utc + chrono::Duration::minutes(10)).fixed_offset();

    let tx = db.begin().await.unwrap();

    // 1. Insert pending and reject it
    let pid_rej = Uuid::new_v4();
    let pending_rej = FileModel::insert_pending(
        &tx,
        NewPendingFileParams {
            pid: pid_rej,
            submission_id: sub.id,
            uploaded_by: speaker.id,
            original_filename: "bad.pdf".to_string(),
            file_kind: FileKind::Pdf,
            content_type: FileKind::Pdf.expected_content_type().to_string(),
            declared_size_bytes: 512,
            upload_expires_at: expires,
        },
    )
    .await
    .unwrap();
    assert_eq!(pending_rej.pid, pid_rej);
    assert_eq!(
        pending_rej.object_key,
        FileModel::object_key_for_pid(pid_rej)
    );
    assert_eq!(pending_rej.status, FileStatus::Pending.as_str());
    assert!(pending_rej.etag.is_none());

    let rejected = pending_rej
        .into_active_model()
        .mark_rejected(&tx, RejectionReason::FileSizeMismatch, Some(999), now)
        .await
        .unwrap();
    assert_eq!(rejected.status, FileStatus::Rejected.as_str());
    assert_eq!(
        rejected.rejection_reason.as_deref(),
        Some(RejectionReason::FileSizeMismatch.as_str())
    );
    assert_eq!(rejected.size_bytes, Some(999));
    assert!(rejected.ended_at.is_some());

    // 2. Insert pending -> mark_active -> mark_superseded
    let pid_v1 = Uuid::new_v4();
    let pending_v1 = FileModel::insert_pending(
        &tx,
        NewPendingFileParams {
            pid: pid_v1,
            submission_id: sub.id,
            uploaded_by: speaker.id,
            original_filename: "deck-v1.pdf".to_string(),
            file_kind: FileKind::Pdf,
            content_type: FileKind::Pdf.expected_content_type().to_string(),
            declared_size_bytes: 1024,
            upload_expires_at: expires,
        },
    )
    .await
    .unwrap();
    let active_v1 = pending_v1
        .into_active_model()
        .mark_active(&tx, 1024, "0123456789abcdef".to_string(), now)
        .await
        .unwrap();
    assert_eq!(active_v1.status, FileStatus::Active.as_str());
    assert_eq!(active_v1.size_bytes, Some(1024));
    assert_eq!(active_v1.etag.as_deref(), Some("0123456789abcdef"));
    assert!(active_v1.completed_at.is_some());
    assert!(active_v1.ended_at.is_none());

    let superseded_v1 = active_v1
        .into_active_model()
        .mark_superseded(&tx, now)
        .await
        .unwrap();
    assert_eq!(superseded_v1.status, FileStatus::Superseded.as_str());
    assert!(superseded_v1.ended_at.is_some());

    // 3. Insert pending -> mark_deleted
    let pid_del = Uuid::new_v4();
    let pending_del = FileModel::insert_pending(
        &tx,
        NewPendingFileParams {
            pid: pid_del,
            submission_id: sub.id,
            uploaded_by: speaker.id,
            original_filename: "deck-v2.pptx".to_string(),
            file_kind: FileKind::Pptx,
            content_type: FileKind::Pptx.expected_content_type().to_string(),
            declared_size_bytes: 2048,
            upload_expires_at: expires,
        },
    )
    .await
    .unwrap();
    let deleted = pending_del
        .into_active_model()
        .mark_deleted(&tx, now)
        .await
        .unwrap();
    assert_eq!(deleted.status, FileStatus::Deleted.as_str());
    assert!(deleted.ended_at.is_some());

    tx.commit().await.unwrap();

    App::truncate(ctx).await.unwrap();
    assert!(Entity::find().all(db).await.unwrap().is_empty());
}
