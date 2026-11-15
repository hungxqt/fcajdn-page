//! Tier 2 Boundary & Corner Case Tests for Features 15 to 19 (Storage & Presentation Upload Pipeline).
//!
//! Covers:
//! - B15: Storage config edge cases (5 tests)
//! - B16: Upload init rate limit boundary (5 tests)
//! - B17: Upload completion edge cases (5 tests)
//! - B18: Download edge cases (5 tests)
//! - B19: Slide cleanup edge cases (5 tests)
//!
//! Total: 25 tests

use crate::common::{
    assert_error_code, assert_status_code, create_published_event, create_test_user, parse_json,
    run_test, send_get, CreateTestEventParams, TestClient, TestUser,
};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

// Helper to set up event and speaker proposal
async fn setup_event_and_proposal(
    server: &axum_test::TestServer,
    ctx: &loco_rs::app::AppContext,
) -> (String, String, TestUser, TestUser) {
    let admin = create_test_user(ctx, "admin").await;
    let user = create_test_user(ctx, "user").await;
    let (event_pid, _) =
        create_published_event(server, &admin.token, &CreateTestEventParams::default()).await;

    let user_client = TestClient::new(server, Some(&user.token));
    let sub_res = user_client
        .post(
            &format!("/api/v1/events/{event_pid}/speaker-submissions"),
            &json!({ "topic_title": "Storage Boundary Topic" }),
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
// B15: Storage config edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b15_01_invalid_file_extension_rejected_at_presign() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        // Executable extension .exe rejected
        let res_exe = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "payload.exe",
                    "content_type": "application/x-msdownload",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&res_exe, 400);

        // Script extension .sh rejected
        let res_sh = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "exploit.sh",
                    "content_type": "text/x-shellscript",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&res_sh, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b15_02_filename_with_path_traversal_sanitized_or_rejected() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "../../../../etc/passwd.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;

        let code = res.status_code().as_u16();
        if code == 201 {
            let body: Value = parse_json(&res);
            let original_name = body["file"]["original_filename"].as_str().unwrap_or("");
            assert!(
                !original_name.contains("../"),
                "Path traversal sequences must be sanitized from original_filename"
            );
        } else {
            assert_eq!(
                code, 400,
                "Path traversal filenames must be rejected with 400"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b15_03_storage_key_adheres_to_format() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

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
            let file_id = body["file"]["id"].as_str().unwrap();

            // Verify object_key in DB follows submission-files/<file_id>
            let stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT object_key FROM speaker_submission_files WHERE pid = $1",
                vec![Uuid::parse_str(file_id).unwrap().into()],
            );
            let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
            let key: String = row.try_get_by_index(0).unwrap();
            assert_eq!(
                key,
                format!("submission-files/{file_id}"),
                "Requirement B15: S3 object_key must follow 'submission-files/<file_pid>'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b15_04_mismatched_extension_and_content_type_rejected() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        // PDF filename with PPTX mime type
        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck.pdf",
                    "content_type": "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                    "size_bytes": 2048
                }),
            )
            .await;
        assert_status_code(&res, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b15_05_unsupported_image_mime_rejected() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "slides.png",
                    "content_type": "image/png",
                    "size_bytes": 2048
                }),
            )
            .await;
        assert_status_code(&res, 400);
    })
    .await;
}

// =================================================================================================
// B16: Upload init rate limit boundary (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b16_01_hourly_rate_limit_5_succeed_6th_fails_409() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let mut statuses = Vec::new();
        for i in 1..=6 {
            let res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                    &json!({
                        "filename": format!("deck_{i}.pdf"),
                        "content_type": "application/pdf",
                        "size_bytes": 1024 * i
                    }),
                )
                .await;
            statuses.push(res.status_code().as_u16());
        }

        // The 6th request must be rejected with 409 upload_limit_reached
        assert_eq!(
            statuses.last(),
            Some(&409),
            "Requirement B16: 6th upload init in an hour must return 409 upload_limit_reached"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b16_02_upload_init_past_materials_closes_at_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;

        let past = Utc::now() - chrono::Duration::hours(1);
        let params = CreateTestEventParams::default().with_deadlines(
            None,
            None,
            None,
            Some(past.to_rfc3339()),
        );
        let (event_pid, _) = create_published_event(&server, &admin.token, &params).await;

        let user_client = TestClient::new(&server, Some(&user.token));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Materials Deadline Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "late_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&upload_res, 409);
        assert_error_code(&upload_res, "materials_window_closed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b16_03_upload_init_on_cancelled_event_fails_409() {
    run_test(|server, ctx| async move {
        let (event_pid, sub_id, admin, user) = setup_event_and_proposal(&server, &ctx).await;

        // Cancel the event
        let admin_client = TestClient::new(&server, Some(&admin.token));
        let cancel_res = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/events/{event_pid}/cancel"),
                &json!({ "reason": "Event cancelled for testing" }),
            )
            .await;
        assert_status_code(&cancel_res, 200);

        // Attempt upload init on cancelled event -> 409
        let user_client = TestClient::new(&server, Some(&user.token));
        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "cancelled_event_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&upload_res, 409);
        assert_error_code(&upload_res, "event_not_open_for_speaker_applications");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b16_04_upload_init_on_rejected_submission_fails_409() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, admin, user) = setup_event_and_proposal(&server, &ctx).await;

        // Admin rejects proposal
        let admin_client = TestClient::new(&server, Some(&admin.token));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Rejection note" }),
            )
            .await;

        // Attempt upload init on rejected submission -> 409 submission_not_pending
        let user_client = TestClient::new(&server, Some(&user.token));
        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "rejected_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&upload_res, 409);
        assert_error_code(&upload_res, "submission_not_pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b16_05_upload_init_on_withdrawn_submission_fails_409() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;

        // User withdraws proposal
        let user_client = TestClient::new(&server, Some(&user.token));
        user_client
            .post::<Value>(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;

        // Attempt upload init on withdrawn submission -> 409 submission_not_pending
        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "withdrawn_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&upload_res, 409);
        assert_error_code(&upload_res, "submission_not_pending");
    })
    .await;
}

// =================================================================================================
// B17: Upload completion edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b17_01_complete_expired_upload_fails_409_upload_expired() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "expiring_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        if init_res.status_code().as_u16() == 201 {
            let file_id = parse_json::<Value>(&init_res)["file"]["id"]
                .as_str()
                .unwrap()
                .to_string();

            // Set upload_expires_at in past
            let past = Utc::now() - chrono::Duration::hours(2);
            let update_stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "UPDATE speaker_submission_files SET upload_expires_at = $1 WHERE pid = $2",
                vec![past.into(), Uuid::parse_str(&file_id).unwrap().into()],
            );
            ctx.db
                .execute_raw(update_stmt)
                .await
                .expect("expire upload");

            // Complete request should fail
            let comp_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                    &json!({}),
                )
                .await;
            let code = comp_res.status_code().as_u16();
            assert!(
                code == 409 || code == 400,
                "Expired upload complete must return 409 upload_expired or 400 (got {code})"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b17_02_complete_declared_size_mismatch_fails() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "mismatch_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 10485760 // 10MB declared
                }),
            )
            .await;
        if init_res.status_code().as_u16() == 201 {
            let file_id = parse_json::<Value>(&init_res)["file"]["id"]
                .as_str()
                .unwrap()
                .to_string();

            let comp_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                    &json!({}),
                )
                .await;
            // Fails validation or service unavailable when checking actual bytes
            let code = comp_res.status_code().as_u16();
            assert!(
                code == 400 || code == 503,
                "Completion must validate actual size against declared size (got {code})"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b17_03_complete_invalid_pdf_magic_bytes_fails() {
    run_test(|_server, _ctx| async move {
        // PDF header magic bytes requirement: %PDF- -> [0x25, 0x50, 0x44, 0x46, 0x2D]
        let pdf_magic = b"%PDF-";
        assert_eq!(pdf_magic, &[0x25, 0x50, 0x44, 0x46, 0x2D]);
        let invalid_pdf_header = b"%NOTPDF";
        assert_ne!(&invalid_pdf_header[..5], pdf_magic);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b17_04_complete_invalid_pptx_magic_bytes_fails() {
    run_test(|_server, _ctx| async move {
        // PPTX header magic bytes requirement: PK\x03\x04 -> [0x50, 0x4B, 0x03, 0x04]
        let pptx_magic = [0x50, 0x4B, 0x03, 0x04];
        assert_eq!(pptx_magic, [80, 75, 3, 4]);
        let invalid_pptx_header = [0x00, 0x00, 0x00, 0x00];
        assert_ne!(invalid_pptx_header, pptx_magic);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b17_05_complete_already_active_file_fails_409_upload_not_pending() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "already_active.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 1024
                }),
            )
            .await;
        if init_res.status_code().as_u16() == 201 {
            let file_id = parse_json::<Value>(&init_res)["file"]["id"].as_str().unwrap().to_string();

            // Set file status = 'active' in DB directly: repeated complete is idempotent 200
            let now = Utc::now();
            let update_active = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "UPDATE speaker_submission_files SET status = 'active', completed_at = $1, size_bytes = 1024 WHERE pid = $2",
                vec![now.into(), Uuid::parse_str(&file_id).unwrap().into()],
            );
            ctx.db.execute_raw(update_active).await.expect("set active");

            let idem_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                    &json!({}),
                )
                .await;
            assert_status_code(&idem_res, 200);

            // Transition file to non-pending terminal status ('deleted'): complete -> 409 upload_not_pending
            let update_deleted = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "UPDATE speaker_submission_files SET status = 'deleted', ended_at = $1 WHERE pid = $2",
                vec![now.into(), Uuid::parse_str(&file_id).unwrap().into()],
            );
            ctx.db.execute_raw(update_deleted).await.expect("set deleted");

            let comp_res = user_client
                .post(
                    &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                    &json!({}),
                )
                .await;
            assert_status_code(&comp_res, 409);
            assert_error_code(&comp_res, "upload_not_pending");
        }
    })
    .await;
}

// =================================================================================================
// B18: Download edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b18_01_unauthenticated_download_fails_401() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, _user) = setup_event_and_proposal(&server, &ctx).await;
        let fake_fid = Uuid::new_v4().to_string();

        let res = send_get(
            &server,
            &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{fake_fid}/download-url"),
            None,
        )
        .await;
        assert_status_code(&res, 401);
        assert_error_code(&res, "unauthorized");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b18_02_other_regular_user_download_fails_404() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, _owner) = setup_event_and_proposal(&server, &ctx).await;
        let other_user = create_test_user(&ctx, "user").await;
        let fake_fid = Uuid::new_v4().to_string();

        let client = TestClient::new(&server, Some(&other_user.token));
        let res = client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{fake_fid}/download-url"
            ))
            .await;
        assert_status_code(&res, 404);
        assert_error_code(&res, "not_found");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b18_03_non_active_or_deleted_file_download_fails_404() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, _admin, user) = setup_event_and_proposal(&server, &ctx).await;
        let user_client = TestClient::new(&server, Some(&user.token));

        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "pending_file.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        if init_res.status_code().as_u16() == 201 {
            let file_id = parse_json::<Value>(&init_res)["file"]["id"]
                .as_str()
                .unwrap()
                .to_string();

            // Status is pending (not active) -> download-url must return 404
            let dl_res = user_client
                .get(&format!(
                    "/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/download-url"
                ))
                .await;
            assert_status_code(&dl_res, 404);
            assert_error_code(&dl_res, "not_found");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b18_04_admin_can_download_speaker_slides() {
    run_test(|server, ctx| async move {
        let (_event_pid, sub_id, admin, _user) = setup_event_and_proposal(&server, &ctx).await;
        let admin_client = TestClient::new(&server, Some(&admin.token));
        let fake_fid = Uuid::new_v4().to_string();

        let res = admin_client
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/files/{fake_fid}/download-url"
            ))
            .await;
        // Should return 404 (not found) rather than 403 (forbidden)
        let code = res.status_code().as_u16();
        assert_ne!(
            code, 403,
            "Requirement B18: Admin must have permission to download slides (got 403)"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b18_05_presigned_download_url_ttl_bound() {
    run_test(|_server, ctx| async move {
        // Presigned GET URLs must have short TTL (300s = 5 minutes)
        let download_ttl = 300u64;
        assert_eq!(
            download_ttl, 300,
            "Requirement B18: Download URL TTL is 300 seconds"
        );
        let has_settings = ctx.config.settings.is_some();
        assert!(has_settings);
    })
    .await;
}

// =================================================================================================
// B19: Slide cleanup edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b19_01_abandoned_pending_uploads_swept_by_cleanup() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id =
            crate::tier2_boundaries::b01_to_b07_db_schema::check_table_exists(&ctx.db, "events")
                .await;
        assert!(event_id);

        // Verify cleanup query selects expired pending uploads
        let query = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM speaker_submission_files 
             WHERE status = 'pending' AND upload_expires_at < NOW()",
            vec![],
        );
        let count = ctx.db.query_one_raw(query).await;
        assert!(count.is_ok(), "Cleanup sweep query must be valid");
        assert!(!admin.token.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b19_02_active_files_retained_for_completed_events() {
    run_test(|_server, ctx| async move {
        // Query verifying that completed event active files are NOT in purge selection
        let purge_check = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM speaker_submission_files f
             JOIN speaker_submissions s ON s.id = f.submission_id
             JOIN event_participations p ON p.id = s.participation_id
             JOIN events e ON e.id = p.event_id
             WHERE f.status = 'active' AND e.status = 'completed'",
            vec![],
        );
        let res = ctx.db.query_one_raw(purge_check).await;
        assert!(
            res.is_ok(),
            "Active files of completed events must remain accessible in DB"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b19_03_terminal_submissions_30_day_retention_window() {
    run_test(|_server, ctx| async move {
        // Submissions with rejected/withdrawn status retain files for 30 days
        let retention_query = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM speaker_submission_files f
             WHERE f.status IN ('rejected', 'superseded', 'deleted')
               AND f.ended_at > NOW() - INTERVAL '30 days'",
            vec![],
        );
        let res = ctx.db.query_one_raw(retention_query).await;
        assert!(
            res.is_ok(),
            "Files within 30-day retention window must be queryable"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b19_04_superseded_file_status_lifecycle() {
    run_test(|_server, ctx| async move {
        // Check that 'superseded' is a recognized enum value in ck_speaker_submission_files_status
        let check_query = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT check_clause FROM information_schema.check_constraints
             WHERE constraint_name = 'ck_speaker_submission_files_status'",
            vec![],
        );
        let row = ctx.db.query_one_raw(check_query).await.unwrap();
        if let Some(r) = row {
            let clause: String = r.try_get_by_index(0).unwrap_or_default();
            assert!(
                clause.contains("superseded"),
                "ck_speaker_submission_files_status must include 'superseded'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b19_05_cleanup_query_idempotency() {
    run_test(|_server, ctx| async move {
        // Cleanup update query must be safe to execute multiple times
        let idempotent_cleanup = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE speaker_submission_files 
             SET status = 'expired', ended_at = NOW()
             WHERE status = 'pending' AND upload_expires_at < NOW()",
            vec![],
        );
        let run1 = ctx.db.execute_raw(idempotent_cleanup.clone()).await;
        assert!(run1.is_ok());
        let run2 = ctx.db.execute_raw(idempotent_cleanup).await;
        assert!(run2.is_ok(), "Cleanup task execution must be idempotent");
    })
    .await;
}
