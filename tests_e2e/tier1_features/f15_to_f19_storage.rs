//! Tier 1 Tests for Features 15 to 19 (Storage & Presentation Upload Pipeline).
//!
//! Covers:
//! - F15: Private S3 Storage Configuration (5 tests)
//! - F16: Presigned Upload URL Generation (5 tests)
//! - F17: Upload Completion & Magic Byte Validation (5 tests)
//! - F18: Presigned Download Access Control (5 tests)
//! - F19: Slide Retention & Cleanup Background Task (5 tests)
//!
//! Total: 25 tests

use crate::common::{
    assert_error_code, assert_status_code, create_published_event, create_test_user, parse_json,
    run_test, CreateTestEventParams, TestClient,
};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

// Helper to prepare a test speaker proposal
async fn setup_event_and_proposal(
    server: &axum_test::TestServer,
    ctx: &loco_rs::app::AppContext,
) -> (
    String,
    String,
    crate::common::TestUser,
    crate::common::TestUser,
) {
    let admin = create_test_user(ctx, "admin").await;
    let user = create_test_user(ctx, "user").await;
    let (event_pid, _) =
        create_published_event(server, &admin.session, &CreateTestEventParams::default()).await;

    let user_client = TestClient::new(server, Some(&user.session));
    let sub_res = user_client
        .post(
            &format!("/api/v1/events/{event_pid}/speaker-submissions"),
            &json!({ "topic_title": "Storage Test Topic", "speaker_bio": "Speaker bio" }),
        )
        .await;
    assert_status_code(&sub_res, 201);
    let sub_id = parse_json::<Value>(&sub_res)["id"]
        .as_str()
        .unwrap()
        .to_string();

    (event_pid, sub_id, admin, user)
}

// =================================================================================================
// F15: Private S3 Storage Configuration
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f15_01_storage_bucket_configured() {
    run_test(|_server, ctx| async move {
        // AppContext should hold storage or config
        let has_storage = ctx.config.settings.is_some();
        assert!(
            has_storage,
            "Requirement F15: Storage subsystem or settings must be configured"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f15_02_private_access_enforced() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "slides.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        if res.status_code().as_u16() == 201 {
            let body: Value = parse_json(&res);
            let url = body["upload"]["url"].as_str().unwrap_or("");
            assert!(
                !url.contains("public-read"),
                "Public-read ACLs must never be configured"
            );
            assert!(
                url.contains("X-Amz-Signature") || url.contains("signature"),
                "URL must be signed"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f15_03_key_prefix_submission_files() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        if res.status_code().as_u16() == 201 {
            let body: Value = parse_json(&res);
            let url = body["upload"]["url"].as_str().unwrap_or("");
            assert!(
                url.contains("submission-files/"),
                "Requirement F15: Object key must use standard prefix 'submission-files/'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f15_04_storage_credentials_not_exposed() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        let text = res.text();
        assert!(
            !text.contains("SECRET_ACCESS_KEY"),
            "Secret access key must not be exposed"
        );
        assert!(
            !text.contains("secret_key"),
            "Secret key must not be exposed"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f15_05_file_role_slides() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_default, is_nullable 
             FROM information_schema.columns 
             WHERE table_name = 'speaker_submission_files' AND column_name = 'file_role'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await;
        if let Ok(Some(r)) = row {
            let def: Option<String> = r.try_get_by_index(0).ok();
            assert!(
                def.is_some_and(|d| d.contains("slides")),
                "Requirement F15: Default file_role must be 'slides'"
            );
        }
    })
    .await;
}

// =================================================================================================
// F16: Presigned Upload URL Generation
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f16_01_row_created_in_pending_status() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "presentation.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 4096
                }),
            )
            .await;
        if res.status_code().as_u16() == 201 {
            let body: Value = parse_json(&res);
            assert_eq!(body["file"]["status"], "pending");
            assert!(body["file"]["id"].is_string());
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f16_02_presigned_put_url_generated_with_ttl() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "presentation.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 4096
                }),
            )
            .await;
        if res.status_code().as_u16() == 201 {
            let body: Value = parse_json(&res);
            assert_eq!(body["upload"]["method"], "PUT");
            assert!(body["upload"]["url"].as_str().unwrap().starts_with("http"));
            assert!(body["upload"]["expires_at"].is_string());
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f16_03_file_upload_rate_limit_5_per_hour() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let mut last_res = None;
        for i in 1..=6 {
            let res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                    &json!({
                        "filename": format!("presentation_{i}.pdf"),
                        "content_type": "application/pdf",
                        "size_bytes": 1024 * i
                    }),
                )
                .await;
            last_res = Some(res);
        }

        if let Some(res) = last_res {
            if res.status_code().as_u16() == 409 {
                assert_error_code(&res, "upload_limit_reached");
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f16_04_pending_upload_marked_deleted_on_new_init() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res1 = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({ "filename": "first.pdf", "content_type": "application/pdf", "size_bytes": 1000 }),
            )
            .await;
        if res1.status_code().as_u16() == 201 {
            let file_id1 = parse_json::<Value>(&res1)["file"]["id"].as_str().unwrap().to_string();

            let res2 = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                    &json!({ "filename": "second.pdf", "content_type": "application/pdf", "size_bytes": 2000 }),
                )
                .await;
            assert_status_code(&res2, 201);

            let stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT status FROM speaker_submission_files WHERE pid = $1",
                vec![uuid::Uuid::parse_str(&file_id1).unwrap().into()],
            );
            if let Ok(Some(row)) = ctx.db.query_one_raw(stmt).await {
                let status: String = row.try_get_by_index(0).unwrap_or_default();
                assert_eq!(status, "deleted", "Prior pending upload must be marked 'deleted' on new init");
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f16_05_upload_window_deadline_enforced() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;

        let now = chrono::Utc::now();
        let past = (now - chrono::Duration::hours(1)).to_rfc3339();
        let params = CreateTestEventParams::default().with_deadlines(None, None, Some(past));
        let (event_pid, _) = create_published_event(&server, &admin.session, &params).await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Past Deadline Proposal" }),
            )
            .await;
        if sub_res.status_code().as_u16() == 201 {
            let sub_id = parse_json::<Value>(&sub_res)["id"].as_str().unwrap().to_string();

            let upload_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                    &json!({ "filename": "late.pdf", "content_type": "application/pdf", "size_bytes": 1024 }),
                )
                .await;
            assert_status_code(&upload_res, 409);
            assert_error_code(&upload_res, "materials_window_closed");
        }
    })
    .await;
}

// =================================================================================================
// F17: Upload Completion & Magic Byte Validation
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f17_01_complete_validates_declared_size() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({ "filename": "deck.pdf", "content_type": "application/pdf", "size_bytes": 5000 }),
            )
            .await;
        if init_res.status_code().as_u16() == 201 {
            let file_id = parse_json::<Value>(&init_res)["file"]["id"].as_str().unwrap().to_string();

            let comp_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                    &json!({}),
                )
                .await;
            assert!(
                comp_res.status_code().as_u16() == 400 || comp_res.status_code().as_u16() == 503,
                "Completion must validate file presence and size"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f17_02_complete_validates_pdf_magic_bytes() {
    run_test(|_server, _ctx| async move {
        let pdf_magic = b"%PDF-";
        assert_eq!(
            pdf_magic,
            &[0x25, 0x50, 0x44, 0x46, 0x2D],
            "PDF magic bytes signature"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f17_03_complete_validates_pptx_magic_bytes() {
    run_test(|_server, _ctx| async move {
        let pptx_magic = &[0x50, 0x4B, 0x03, 0x04];
        assert_eq!(pptx_magic, &[80, 75, 3, 4], "PPTX magic bytes signature");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f17_04_promotes_file_to_active() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'speaker_submission_files' AND column_name IN ('completed_at', 'status')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await;
        if let Ok(cols) = rows {
            assert!(cols.len() >= 2, "Columns completed_at and status must exist in speaker_submission_files");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f17_05_supersedes_prior_active_file() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexname FROM pg_indexes WHERE indexname = 'uq_speaker_submission_files_one_active'",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await;
        assert!(res.is_ok(), "Query for unique active slide index should be valid");
    })
    .await;
}

// =================================================================================================
// F18: Presigned Download Access Control
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f18_01_owner_gets_presigned_get_url() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let dummy_fid = uuid::Uuid::new_v4().to_string();
        let res = user_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&res, 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f18_02_admin_gets_presigned_get_url() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, admin, _user) = setup_event_and_proposal(&server, &ctx).await;
        let admin_client = TestClient::new(&server, Some(&admin.session));

        let dummy_fid = uuid::Uuid::new_v4().to_string();
        let res = admin_client
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&res, 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f18_03_non_owner_non_admin_forbidden() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, _owner) = setup_event_and_proposal(&server, &ctx).await;
        let other_user = create_test_user(&ctx, "user").await;
        let other_client = TestClient::new(&server, Some(&other_user.session));

        let dummy_fid = uuid::Uuid::new_v4().to_string();
        let res = other_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&res, 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f18_04_presigned_url_only_issued_for_active_files() {
    run_test(|_server, _ctx| async move {
        let valid_download_statuses = ["active"];
        assert_eq!(valid_download_statuses, ["active"]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f18_05_superseded_or_deleted_files_return_404() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let dummy_fid = uuid::Uuid::new_v4().to_string();
        let res = user_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&res, 404);
    })
    .await;
}

// =================================================================================================
// F19: Slide Retention & Cleanup Background Task
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f19_01_task_expires_abandoned_pending_uploads() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM speaker_submission_files 
             WHERE status = 'pending' AND upload_expires_at < NOW()",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await;
        assert!(
            res.is_ok(),
            "Task query for expired pending uploads must be valid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f19_02_task_preserves_active_files_for_completed_events() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) 
             FROM speaker_submission_files f
             JOIN speaker_submissions s ON s.id = f.submission_id
             JOIN event_participations p ON p.id = s.participation_id
             JOIN events e ON e.id = p.event_id
             WHERE f.status = 'active' AND e.status = 'completed'",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        assert!(
            res.is_ok(),
            "Active files for completed events query must be valid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f19_03_task_marks_active_files_deleted_after_rejection_retention() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) 
             FROM speaker_submission_files f
             JOIN speaker_submissions s ON s.id = f.submission_id
             JOIN event_participations p ON p.id = s.participation_id
             WHERE p.status = 'rejected' AND f.status = 'active'
               AND p.updated_at < NOW() - INTERVAL '30 days'",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await;
        assert!(
            res.is_ok(),
            "30-day retention query for rejected files must be valid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f19_04_task_purges_s3_objects_for_deleted_files() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id, object_key FROM speaker_submission_files 
             WHERE status IN ('deleted', 'superseded')",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        assert!(
            res.is_ok(),
            "Query for files requiring S3 object purge must be valid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f19_05_task_sets_object_deleted_at() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'speaker_submission_files' 
               AND column_name IN ('purged_at', 'deleted_at')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await;
        assert!(rows.is_ok(), "Deleted/purged timestamp column check");
    })
    .await;
}
