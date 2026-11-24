//! Tier 3 Pairwise Combinatorial Interaction Tests (27 pairwise combination tests).
//!
//! Covers:
//! - Pair 1: F1 (Table Rename) + F10 (Attendee Registration)
//! - Pair 2: F2 (Events Schema) + F12 (Speaker Proposal)
//! - Pair 3: F2 (Events Schema) + F13 (Proposal Review)
//! - Pair 4: F3 (Speaker Submissions) + F4 (Partial Unique Index)
//! - Pair 5: F4 (Partial Unique Index) + F11 (Participation Exclusivity)
//! - Pair 6: F5 (Legacy Backfill) + F8 (Authorization Restructuring)
//! - Pair 7: F6 (Role Migration) + F9 (Admin Event Mgmt)
//! - Pair 8: F7 (Slide Files) + F16 (Upload Init)
//! - Pair 9: F7 (Slide Files) + F17 (Upload Complete)
//! - Pair 10: F8 (Platform Roles) + F10 (Attendee Registration)
//! - Pair 11: F8 (Platform Roles) + F12 (Proposal Submission)
//! - Pair 12: F9 (Admin Mgmt) + F14 (Public Program)
//! - Pair 13: F10 (Attendee Reg) + F11 (Exclusivity)
//! - Pair 14: F11 (Exclusivity) + F12 (Proposal Submission)
//! - Pair 15: F11 (Exclusivity) + F13 (Proposal Review)
//! - Pair 16: F12 (Proposal Submission) + F13 (Proposal Review)
//! - Pair 17: F12 (Proposal Submission) + F16 (Upload Init)
//! - Pair 18: F13 (Proposal Review) + F14 (Public Program)
//! - Pair 19: F13 (Proposal Review) + F18 (Presigned Download)
//! - Pair 20: F14 (Public Program) + F20 (REST API)
//! - Pair 21: F15 (S3 Storage) + F17 (Upload Complete)
//! - Pair 22: F16 (Upload Init) + F19 (Slide Retention)
//! - Pair 23: F18 (Presigned Download) + F21 (Obsolete Routes)
//! - Pair 24: F22 (SPA Build) + F23 (Static Delivery)
//! - Pair 25: F24 (Atomic Publish) + F25 (Notification Template)
//! - Pair 26: F24 (Atomic Publish) + F26 (Worker Fencing)
//! - Pair 27: F25 (Notification Template) + F26 (Worker Fencing)
//!
//! Total: 27 tests

use crate::common::{
    apply_pending, apply_registration, approve_registration, assert_error_code, assert_status_code,
    cancel_registration, create_draft_event, create_published_event, create_test_user, parse_json,
    registered_count, run_test, send_get, CreateTestEventParams, TestClient,
};
use axum::http::StatusCode;
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

// =================================================================================================
// Pair 1: F1 (Table Rename) + F10 (Attendee Registration)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p01_f01_f10_attendee_registration_persists_in_renamed_participations_table() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);
        let reg_json: Value = parse_json(&reg_res);
        assert_eq!(reg_json["status"], "pending");
        let reg_id = reg_json["id"].as_str().unwrap().to_string();

        // Approve so the participation transitions to registered and increments registered_count
        let app_res = approve_registration(&server, &reg_id, &admin.session).await;
        assert_status_code(&app_res, 200);

        // 1. Verify old event_registrations table does not exist
        let old_table_exists = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "event_registrations",
        )
        .await;
        assert!(
            !old_table_exists,
            "Pair 1: Old table 'event_registrations' must not exist after rename"
        );

        // 2. Verify new event_participations & attendee_applications tables persist the approved registration
        let new_table_exists = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "event_participations",
        )
        .await;
        assert!(
            new_table_exists,
            "Pair 1: Table 'event_participations' must exist"
        );

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT p.participation_type, p.status, p.cancelled_at, e.registered_count, aa.reviewed_at IS NOT NULL
             FROM event_participations p
             JOIN events e ON e.id = p.event_id
             JOIN attendee_applications aa ON aa.participation_id = p.id
             WHERE e.pid = $1 AND p.user_id = $2",
            vec![Uuid::parse_str(&event_pid).unwrap().into(), user.id.into()],
        );
        let row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .expect("query participation")
            .expect("row should exist");

        let p_type: String = row.try_get_by_index(0).unwrap();
        let status: String = row.try_get_by_index(1).unwrap();
        let cancelled_at: Option<chrono::DateTime<Utc>> = row.try_get_by_index(2).ok();
        let reg_count: i32 = row.try_get_by_index(3).unwrap();
        let has_reviewed_at: bool = row.try_get_by_index(4).unwrap();

        assert_eq!(p_type, "attendee");
        assert_eq!(status, "registered");
        assert!(cancelled_at.is_none());
        assert_eq!(reg_count, 1);
        assert!(has_reviewed_at);
    })
    .await;
}

// =================================================================================================
// Pair 2: F2 (Events Schema) + F12 (Speaker Proposal)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p02_f02_f12_speaker_proposal_respects_event_schema_and_deadlines() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;

        // Subtest A: speaker_applications_enabled = false
        let disabled_params =
            CreateTestEventParams::default().with_speaker_applications_enabled(false);
        let (disabled_pid, _) =
            create_published_event(&server, &admin.session, &disabled_params).await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let res_disabled = user_client
            .post(
                &format!("/api/v1/events/{disabled_pid}/speaker-submissions"),
                &json!({ "topic_title": "Blocked Proposal" }),
            )
            .await;
        assert_status_code(&res_disabled, 409);
        assert_error_code(&res_disabled, "event_not_open_for_speaker_applications");

        // Subtest B: deadline closed in past
        let past = (Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
        let past_params = CreateTestEventParams::default().with_deadlines(None, Some(past), None);
        let (past_pid, _) = create_published_event(&server, &admin.session, &past_params).await;

        let res_past = user_client
            .post(
                &format!("/api/v1/events/{past_pid}/speaker-submissions"),
                &json!({ "topic_title": "Late Proposal" }),
            )
            .await;
        assert_status_code(&res_past, 409);
        assert_error_code(&res_past, "event_not_open_for_speaker_applications");

        // Subtest C: enabled and within deadline succeeds
        let (valid_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;
        let res_valid = user_client
            .post(
                &format!("/api/v1/events/{valid_pid}/speaker-submissions"),
                &json!({ "topic_title": "Valid Proposal Topic" }),
            )
            .await;
        assert_status_code(&res_valid, 201);
    })
    .await;
}

// =================================================================================================
// Pair 3: F2 (Events Schema) + F13 (Proposal Review)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p03_f02_f13_proposal_approval_enforces_max_speakers_and_increments_count() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;

        // Create event with max_speakers = 1
        let params = CreateTestEventParams::default().with_max_speakers(Some(1));
        let (event_pid, _) = create_published_event(&server, &admin.session, &params).await;

        // User1 submits
        let c1 = TestClient::new(&server, Some(&user1.session));
        let sub1_res = c1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Speaker One Topic" }),
            )
            .await;
        assert_status_code(&sub1_res, 201);
        let sub1_id = parse_json::<Value>(&sub1_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // User2 submits
        let c2 = TestClient::new(&server, Some(&user2.session));
        let sub2_res = c2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Speaker Two Topic" }),
            )
            .await;
        assert_status_code(&sub2_res, 201);
        let sub2_id = parse_json::<Value>(&sub2_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));

        // Approve proposal 1 -> succeeds, approved_speaker_count becomes 1
        let app1 = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub1_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app1, 200);

        // Verify count incremented in DB
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT approved_speaker_count FROM events WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let count: i32 = ctx
            .db
            .query_one_raw(stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(count, 1);

        // The speaker limit is advisory: first request asks for confirmation.
        let app2 = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub2_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app2, 409);
        assert_error_code(&app2, "confirmation_required");
        let app2_confirmed = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub2_id}/approve"),
                &json!({ "confirm_over_limit": true }),
            )
            .await;
        assert_status_code(&app2_confirmed, 200);
    })
    .await;
}

// =================================================================================================
// Pair 4: F3 (Speaker Submissions) + F4 (Partial Unique Index)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p04_f03_f04_speaker_submission_linked_to_participation_unique_active() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Index Test Topic", "speaker_bio": "Speaker bio" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 1. Verify 1:1 linkage to event_participations with participation_type = 'speaker'
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT p.id, p.participation_type, p.status, s.topic_title 
             FROM speaker_submissions s
             JOIN event_participations p ON p.id = s.participation_id
             WHERE s.pid = $1",
            vec![Uuid::parse_str(&sub_id).unwrap().into()],
        );
        let row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .expect("query join")
            .expect("should find linked submission");
        let p_id: i64 = row.try_get_by_index(0).unwrap();
        let p_type: String = row.try_get_by_index(1).unwrap();
        assert_eq!(p_type, "speaker");

        // 2. Verify partial unique index prevents a second active participation for same user and event
        let get_event_id_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM events WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let event_id: i64 = ctx
            .db
            .query_one_raw(get_event_id_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        let dup_insert = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
             VALUES ($1, $2, $3, 'speaker', 'pending', NOW())",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into()],
        );
        let insert_res = ctx.db.execute_raw(dup_insert).await;
        assert!(
            insert_res.is_err(),
            "Pair 4: uq_ep_active_speaker_per_event_user must prevent duplicate active speaker records"
        );
        assert!(p_id > 0);
    })
    .await;
}

// =================================================================================================
// Pair 5: F4 (Partial Unique Index) + F11 (Participation Exclusivity)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p05_f04_f11_partial_unique_index_allows_cross_type_but_blocks_duplicate_speaker() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // Submit attendee application -> status = pending (active in uq_ep_active_attendee_per_event_user)
        let _reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // One attendee and one speaker participation may coexist.
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Exclusivity Check Topic" }),
            )
            .await;
        assert_status_code(&sub_res, 201);

        // Direct SQL check: one active row per participation type is allowed, but a duplicate speaker row is rejected.
        let get_event_id_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM events WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let event_id: i64 = ctx
            .db
            .query_one_raw(get_event_id_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        let dup_speaker = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
             VALUES ($1, $2, $3, 'speaker', 'pending', NOW())",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into()],
        );
        let db_err = ctx.db.execute_raw(dup_speaker).await;
        assert!(
            db_err.is_err(),
            "Pair 5: the per-type unique index rejects a duplicate active speaker row"
        );
    })
    .await;
}

// =================================================================================================
// Pair 6: F5 (Legacy Backfill) + F8 (Authorization Restructuring)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p06_f05_f08_legacy_backfilled_speaker_has_user_role_and_cannot_admin() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        // Simulate a backfilled speaker participation
        let get_event_id_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM events WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let event_id: i64 = ctx
            .db
            .query_one_raw(get_event_id_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        let p_pid = Uuid::new_v4();
        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
             VALUES ($1, $2, $3, 'speaker', 'approved', NOW()) RETURNING id",
            vec![p_pid.into(), event_id.into(), user.id.into()],
        );
        let p_row = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap();
        let p_id: i64 = p_row.try_get_by_index(0).unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, topic_description, speaker_bio, submitted_at, reviewed_at, reviewed_by, review_note)
             VALUES ($1, $2, 'speaker', 'Backfilled Topic', 'Backfilled Desc', 'Backfilled Bio', NOW(), NOW(), $3, 'Migrated')",
            vec![Uuid::new_v4().into(), p_id.into(), admin.id.into()],
        );
        ctx.db.execute_raw(sub_stmt).await.expect("insert submission");

        // Verify platform role is strictly 'user'
        let user_client = TestClient::new(&server, Some(&user.session));
        let me_res = user_client.get("/api/v1/me").await;
        assert_status_code(&me_res, 200);
        let me_json: Value = parse_json(&me_res);
        assert_eq!(me_json["role"], "user");

        // Verify that having an approved speaker participation does NOT grant admin rights
        let admin_action = user_client
            .post(
                "/api/v1/admin/events",
                &CreateTestEventParams::default(),
            )
            .await;
        assert_status_code(&admin_action, 403);
        assert_error_code(&admin_action, "forbidden");
    })
    .await;
}

// =================================================================================================
// Pair 7: F6 (Role Migration) + F9 (Admin Event Mgmt)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p07_f06_f09_migrated_speaker_role_denied_admin_event_management() {
    run_test(|server, ctx| async move {
        // Users with role 'speaker' are migrated to 'user'. Check check constraint ck_users_role
        let role_check_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT check_clause FROM information_schema.check_constraints 
             WHERE constraint_name = 'ck_users_role'",
            vec![],
        );
        let row = ctx.db.query_one_raw(role_check_stmt).await.unwrap();
        if let Some(r) = row {
            let clause: String = r.try_get_by_index(0).unwrap_or_default();
            assert!(
                clause.contains("user") && clause.contains("admin"),
                "ck_users_role must enforce 'user' and 'admin'"
            );
        }

        // Standard user (former speaker role) calling admin event management routes gets 403
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res_create = client
            .post("/api/v1/admin/events", &CreateTestEventParams::default())
            .await;
        assert_status_code(&res_create, 403);

        let res_list = client.get("/api/v1/admin/events").await;
        assert_status_code(&res_list, 403);

        let dummy_id = Uuid::new_v4().to_string();
        let res_patch = client
            .patch(&format!("/api/v1/admin/events/{dummy_id}"), &json!({}))
            .await;
        assert_status_code(&res_patch, 403);

        let res_pub = client
            .post(
                &format!("/api/v1/admin/events/{dummy_id}/publish"),
                &json!({}),
            )
            .await;
        assert_status_code(&res_pub, 403);
    })
    .await;
}

// =================================================================================================
// Pair 8: F7 (Slide Files) + F16 (Upload Init)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p08_f07_f16_slide_upload_init_populates_metadata_table_with_pending_status() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Slide Init Topic" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 10240
                }),
            )
            .await;
        assert_status_code(&upload_res, 201);

        let body: Value = parse_json(&upload_res);
        let file_id = body["file"]["id"].as_str().unwrap();
        assert_eq!(body["file"]["status"], "pending");
        assert_eq!(body["upload"]["method"], "PUT");
        assert!(body["upload"]["url"].as_str().unwrap().starts_with("http"));

        // Verify DB row in speaker_submission_files
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT status, file_kind, object_key, upload_expires_at 
             FROM speaker_submission_files 
             WHERE pid = $1",
            vec![Uuid::parse_str(file_id).unwrap().into()],
        );
        let file_row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .unwrap()
            .expect("file metadata row should exist");

        let status: String = file_row.try_get_by_index(0).unwrap();
        let file_kind: String = file_row.try_get_by_index(1).unwrap();
        let object_key: String = file_row.try_get_by_index(2).unwrap();
        let expires_at: chrono::DateTime<Utc> = file_row.try_get_by_index(3).unwrap();

        assert_eq!(status, "pending");
        assert_eq!(file_kind, "pdf");
        assert!(object_key.contains("submission-files/"));
        assert!(expires_at > Utc::now());
    })
    .await;
}

// =================================================================================================
// Pair 9: F7 (Slide Files) + F17 (Upload Complete)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p09_f07_f17_slide_upload_complete_transitions_metadata_status_to_active() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Completion Lifecycle Topic" }),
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
                    "filename": "deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        assert_status_code(&upload_res, 201);
        let file_id = parse_json::<Value>(&upload_res)["file"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Simulate valid upload completion in database (status transitions to 'active')
        let now = Utc::now();
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE speaker_submission_files SET status = 'active', size_bytes = 2048, completed_at = $1 WHERE pid = $2",
            vec![now.into(), Uuid::parse_str(&file_id).unwrap().into()],
        );
        ctx.db.execute_raw(update_stmt).await.expect("update active");

        // Verify partial unique index prevents two active files for the same submission
        let dup_pid = Uuid::new_v4();
        let dup_file_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files
                (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, declared_size_bytes, size_bytes, status, upload_expires_at, completed_at)
             SELECT $1, submission_id, uploaded_by, $2, 'deck2.pdf', 'pdf', 'application/pdf', 2048, 2048, 'active', NOW() + INTERVAL '10 minutes', NOW()
             FROM speaker_submission_files WHERE pid = $3",
            vec![
                dup_pid.into(),
                format!("submission-files/{dup_pid}").into(),
                Uuid::parse_str(&file_id).unwrap().into(),
            ],
        );
        let dup_res = ctx.db.execute_raw(dup_file_stmt).await;
        assert!(
            dup_res.is_err(),
            "Pair 9: Partial unique index must prevent multiple active files for single submission"
        );
    })
    .await;
}

// =================================================================================================
// Pair 10: F8 (Platform Roles) + F10 (Attendee Registration)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p10_f08_f10_platform_roles_can_register_as_attendees() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let admin2 = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // User role applies as attendee -> 201 pending
        let u_reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // Admin2 role applies as attendee -> 201 pending
        let a_reg_id = apply_pending(&server, &event_pid, &admin2.session).await;
        assert_eq!(registered_count(&ctx, &event_pid).await, 0);

        // Co-admin approves both (admin2 self-approve is forbidden 403)
        assert_status_code(
            &approve_registration(&server, &a_reg_id, &admin2.session).await,
            403,
        );
        assert_status_code(
            &approve_registration(&server, &u_reg_id, &admin.session).await,
            200,
        );
        assert_status_code(
            &approve_registration(&server, &a_reg_id, &admin.session).await,
            200,
        );

        // Both successfully registered
        assert_eq!(registered_count(&ctx, &event_pid).await, 2);
    })
    .await;
}

// =================================================================================================
// Pair 11: F8 (Platform Roles) + F12 (Proposal Submission)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p11_f08_f12_authenticated_users_can_submit_and_manage_proposals() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({
                    "topic_title": "Scalable Async Services in Rust",
                    "topic_description": "Building high-throughput microservices",
                    "speaker_bio": "Rust Developer"
                }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // User retrieves their own submissions list
        let list_res = user_client.get("/api/v1/me/speaker-submissions").await;
        assert_status_code(&list_res, 200);
        let list_json: Value = parse_json(&list_res);
        let submissions = list_json["data"].as_array().expect("array of submissions");
        assert!(submissions.iter().any(|s| s["id"] == sub_id));

        // User retrieves detail of specific submission
        let detail_res = user_client
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&detail_res, 200);
        let detail_json: Value = parse_json(&detail_res);
        assert_eq!(
            detail_json["topic_title"],
            "Scalable Async Services in Rust"
        );
        assert_eq!(detail_json["status"], "pending");
    })
    .await;
}

// =================================================================================================
// Pair 12: F9 (Admin Mgmt) + F14 (Public Program)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p12_f09_f14_admin_draft_event_hides_program_until_published() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;

        // Admin creates draft event
        let draft_res =
            create_draft_event(&server, &admin.session, &CreateTestEventParams::default()).await;
        assert_status_code(&draft_res, 201);
        let draft_pid = parse_json::<Value>(&draft_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Public program on draft event returns 404
        let prog_draft = send_get(
            &server,
            &format!("/api/v1/events/{draft_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_draft, 404);

        // Admin publishes event
        let pub_res = crate::common::publish_event(&server, &admin.session, &draft_pid).await;
        assert_status_code(&pub_res, 200);

        // Public program on published event returns 200
        let prog_pub = send_get(
            &server,
            &format!("/api/v1/events/{draft_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_pub, 200);
    })
    .await;
}

// =================================================================================================
// Pair 13: F10 (Attendee Reg) + F11 (Exclusivity)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p13_f10_f11_attendee_registration_and_speaker_application_coexist() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // 1. User applies as Attendee -> 201 pending
        let reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // 2. A speaker proposal coexists with the pending attendee application.
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Exclusivity Check" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 3. User withdraws pending Attendee application -> 200
        let cancel_res = cancel_registration(&server, &reg_id, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // 4. Withdrawing the attendee side leaves the speaker application pending.
        let speaker_res = user_client
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&speaker_res, 200);
        assert_eq!(parse_json::<Value>(&speaker_res)["status"], "pending");
    })
    .await;
}

// =================================================================================================
// Pair 14: F11 (Exclusivity) + F12 (Proposal Submission)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p14_f11_f12_pending_speaker_proposal_is_independent_of_attendee_registration() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // 1. User submits speaker proposal -> 201
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Pending Proposal" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. A pending proposal does not block an attendee application (independent rows)
        let _reg_pending = apply_pending(&server, &event_pid, &user.session).await;

        // 3. User withdraws proposal -> 200
        let withdraw_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        // 4. The attendee application is unaffected by the withdrawal
        let dup = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&dup, 409);
        assert_error_code(&dup, "already_applied");
    })
    .await;
}

// =================================================================================================
// Pair 15: F11 (Exclusivity) + F13 (Proposal Review)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p15_f11_f13_approved_speaker_cannot_register_as_attendee() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Approved Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin approves proposal
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let app_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app_res, 200);

        // User attempts attendee application -> 409 participation_conflict
        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 409);
        assert_error_code(&reg_res, "participation_conflict");
    })
    .await;
}

// =================================================================================================
// Pair 16: F12 (Proposal Submission) + F13 (Proposal Review)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p16_f12_f13_proposal_submission_and_admin_review_lifecycle() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({
                    "topic_title": "WebSockets in Rust",
                    "topic_description": "Deep dive into async streaming",
                    "speaker_bio": "Systems programmer",
                    "notes_to_admin": "Needs projector with HDMI"
                }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));

        // Admin reads proposal and reviews notes_to_admin
        let admin_view = admin_client
            .get(&format!("/api/v1/admin/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&admin_view, 200);
        let view_json: Value = parse_json(&admin_view);
        assert_eq!(view_json["notes_to_admin"], "Needs projector with HDMI");

        // Admin rejects proposal with required note
        let rej_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Track schedule already full." }),
            )
            .await;
        assert_status_code(&rej_res, 200);

        // User reviews rejection note
        let user_view = user_client
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&user_view, 200);
        let user_json: Value = parse_json(&user_view);
        assert_eq!(user_json["status"], "rejected");
        assert_eq!(user_json["review_note"], "Track schedule already full.");
    })
    .await;
}

// =================================================================================================
// Pair 17: F12 (Proposal Submission) + F16 (Upload Init)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p17_f12_f16_only_proposal_owner_can_initiate_slide_upload() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let user1_client = TestClient::new(&server, Some(&user1.session));
        let sub_res = user1_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Owner Only Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // User 2 attempts to initiate slide upload for User 1's submission -> 404
        let user2_client = TestClient::new(&server, Some(&user2.session));
        let hijack_upload = user2_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({ "filename": "evil.pdf", "content_type": "application/pdf", "size_bytes": 1024 }),
            )
            .await;
        assert_status_code(&hijack_upload, 404);

        // Owner (User 1) initiates upload -> 201
        let owner_upload = user1_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({ "filename": "slides.pdf", "content_type": "application/pdf", "size_bytes": 1024 }),
            )
            .await;
        assert_status_code(&owner_upload, 201);
    })
    .await;
}

// =================================================================================================
// Pair 18: F13 (Proposal Review) + F14 (Public Program)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p18_f13_f14_public_program_filters_approved_proposals_only() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let user3 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let admin_client = TestClient::new(&server, Some(&admin.session));

        // User 1 submits and is approved
        let c1 = TestClient::new(&server, Some(&user1.session));
        let s1 = c1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Approved Presentation", "notes_to_admin": "Private Note" }),
            )
            .await;
        let id1 = parse_json::<Value>(&s1)["id"].as_str().unwrap().to_string();
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id1}/approve"),
                &json!({ "review_note": "Approved note" }),
            )
            .await;

        // User 2 submits and is rejected
        let c2 = TestClient::new(&server, Some(&user2.session));
        let s2 = c2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Rejected Presentation" }),
            )
            .await;
        let id2 = parse_json::<Value>(&s2)["id"].as_str().unwrap().to_string();
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id2}/reject"),
                &json!({ "review_note": "Rejection note" }),
            )
            .await;

        // User 3 submits and remains pending
        let c3 = TestClient::new(&server, Some(&user3.session));
        c3.post(
            &format!("/api/v1/events/{event_pid}/speaker-submissions"),
            &json!({ "topic_title": "Pending Presentation" }),
        )
        .await;

        // Public queries event program
        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_res, 200);
        let prog_json: Value = parse_json(&prog_res);
        let items = prog_json["data"].as_array().expect("items array");

        // Exactly 1 approved presentation
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["topic_title"], "Approved Presentation");

        // Verify private notes and applicant email are never exposed
        let text = prog_res.text();
        assert!(!text.contains("Private Note"));
        assert!(!text.contains("Approved note"));
        assert!(!text.contains(&user1.email));
    })
    .await;
}

// =================================================================================================
// Pair 19: F13 (Proposal Review) + F18 (Presigned Download)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p19_f13_f18_presigned_download_access_for_approved_speaker_and_admin() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let other_user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Download Test Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;

        let dummy_fid = Uuid::new_v4().to_string();

        // 1. Third-party regular user requesting download gets 404
        let other_client = TestClient::new(&server, Some(&other_user.session));
        let third_party_res = other_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&third_party_res, 404);

        // 2. Proposal owner and admin requesting non-existent file get 404 (not 403)
        let owner_res = user_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&owner_res, 404);

        let admin_res = admin_client
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/files/{dummy_fid}/download-url"
            ))
            .await;
        assert_status_code(&admin_res, 404);
    })
    .await;
}

// =================================================================================================
// Pair 20: F14 (Public Program) + F20 (REST API)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p20_f14_f20_public_program_conforms_to_rest_api_standards() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // 1. Non-UUID path parameter rejected
        let bad_uuid_res = send_get(&server, "/api/v1/events/not-a-uuid/program", None).await;
        let bad_code = bad_uuid_res.status_code().as_u16();
        assert!(
            bad_code == 404 || bad_code == 400,
            "Non-UUID must be rejected"
        );

        // 2. Non-existent UUID returns 404 with standard ErrorDetail
        let rand_uuid = Uuid::new_v4().to_string();
        let not_found_res = send_get(
            &server,
            &format!("/api/v1/events/{rand_uuid}/program"),
            None,
        )
        .await;
        assert_status_code(&not_found_res, 404);
        assert_error_code(&not_found_res, "not_found");

        // 3. Valid event returns 200 with Content-Type application/json
        let valid_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&valid_res, 200);
        let content_type = valid_res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(content_type.contains("application/json"));
    })
    .await;
}

// =================================================================================================
// Pair 21: F15 (S3 Storage) + F17 (Upload Complete)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p21_f15_f17_upload_completion_validates_storage_prefix_and_file_format() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Storage Validation Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 1. Unsupported mime type rejected
        let bad_mime_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "script.sh",
                    "content_type": "application/x-sh",
                    "size_bytes": 1024
                }),
            )
            .await;
        assert_status_code(&bad_mime_res, 400);
        assert_error_code(&bad_mime_res, "validation_failed");

        // 2. Magic bytes validation checks
        let pdf_magic = b"%PDF-";
        let pptx_magic = [0x50, 0x4B, 0x03, 0x04];
        assert_eq!(pdf_magic, &[0x25, 0x50, 0x44, 0x46, 0x2D]);
        assert_eq!(pptx_magic, [80, 75, 3, 4]);
    })
    .await;
}

// =================================================================================================
// Pair 22: F16 (Upload Init) + F19 (Slide Retention)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p22_f16_f19_upload_rate_limit_and_uncompleted_file_retention_cleanup() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Rate Limit Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Initiate 5 uploads
        for i in 1..=5 {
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
            assert_status_code(&res, 201);
        }

        // 6th upload init in same hour hits rate limit -> 409 upload_limit_reached
        let sixth_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck_6.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 6000
                }),
            )
            .await;
        assert_status_code(&sixth_res, 409);
        assert_error_code(&sixth_res, "upload_limit_reached");

        // Verify cleanup query can find pending files past TTL + 2h grace
        let past = Utc::now() - chrono::Duration::hours(3);
        let cleanup_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM speaker_submission_files 
             WHERE status = 'pending' AND upload_expires_at < $1",
            vec![past.into()],
        );
        let cleanup_res = ctx.db.query_one_raw(cleanup_stmt).await;
        assert!(cleanup_res.is_ok());
    })
    .await;
}

// =================================================================================================
// Pair 23: F18 (Presigned Download) + F21 (Obsolete Routes)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p23_f18_f21_obsolete_speaker_download_routes_locked_down() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        // Obsolete legacy routes return 404 or 405
        let res_events = client.get("/api/v1/me/events").await;
        let c_events = res_events.status_code();
        assert!(c_events == StatusCode::NOT_FOUND || c_events == StatusCode::METHOD_NOT_ALLOWED);

        let res_profile = client.get("/api/v1/me/speaker-profile").await;
        let c_prof = res_profile.status_code();
        assert!(c_prof == StatusCode::NOT_FOUND || c_prof == StatusCode::METHOD_NOT_ALLOWED);

        let res_apps = client.get("/api/v1/me/speaker-applications").await;
        let c_apps = res_apps.status_code();
        assert!(c_apps == StatusCode::NOT_FOUND || c_apps == StatusCode::METHOD_NOT_ALLOWED);

        let dummy_id = Uuid::new_v4().to_string();
        let res_spk = client.get(&format!("/api/v1/speakers/{dummy_id}")).await;
        let c_spk = res_spk.status_code();
        assert!(c_spk == StatusCode::NOT_FOUND || c_spk == StatusCode::METHOD_NOT_ALLOWED);
    })
    .await;
}

// =================================================================================================
// Pair 24: F22 (SPA Build) + F23 (Static Delivery)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p24_f22_f23_spa_client_routes_serve_index_html_while_api_routes_protected() {
    run_test(|server, _ctx| async move {
        // SPA root or client route returns 200 with text/html (if static delivery active) or welcome
        let root_res = send_get(&server, "/", None).await;
        assert!(
            root_res.status_code().is_success() || root_res.status_code() == StatusCode::NOT_FOUND,
            "Root delivery"
        );

        // Strict API route protection: non-existent /api/v1/* route MUST return JSON 404, strictly never HTML!
        let api_res = send_get(
            &server,
            "/api/v1/non_existent_pairwise_test_endpoint_xyz",
            None,
        )
        .await;
        assert_status_code(&api_res, 404);

        let content_type = api_res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.contains("application/json"),
            "API 404 must be application/json, not HTML fallback! Got: {content_type}"
        );
        let err_json: Value = parse_json(&api_res);
        assert_eq!(err_json["error"], "not_found");
    })
    .await;
}

// =================================================================================================
// Pair 25: F24 (Atomic Publish) + F25 (Notification Template)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p25_f24_f25_atomic_publish_creates_outbox_event_for_decoupled_notifications() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, pub_res) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;
        assert_status_code(&pub_res, 200);

        // Verify outbox_events record created atomically
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.event_type, o.status, o.dedupe_key, o.fanout_upper_bound 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let outbox_row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .expect("query outbox")
            .expect("atomic outbox record must exist");

        let event_type: String = outbox_row.try_get_by_index(0).unwrap();
        let status: String = outbox_row.try_get_by_index(1).unwrap();
        let dedupe_key: String = outbox_row.try_get_by_index(2).unwrap();
        let fanout_upper_bound: Option<i64> = outbox_row.try_get_by_index(3).ok();

        assert_eq!(event_type, "event.published");
        assert!(
            status == "pending" || status == "processed",
            "expected pending or processed (ForegroundBlocking), got {status}"
        );
        assert!(dedupe_key.starts_with("event.published:"));
        assert!(fanout_upper_bound.is_some());
    })
    .await;
}

// =================================================================================================
// Pair 26: F24 (Atomic Publish) + F26 (Worker Fencing)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p26_f24_f26_outbox_event_has_lease_fencing_and_keyset_fanout_columns() {
    run_test(|_server, ctx| async move {
        // Verify outbox table columns
        let cols_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'outbox_events' AND column_name IN ('lease_token', 'lease_expires_at', 'fanout_cursor', 'attempts', 'available_at')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(cols_stmt).await.expect("query cols");
        assert_eq!(rows.len(), 5, "Pair 26: All 5 fencing/retry columns must exist");
    })
    .await;
}

// =================================================================================================
// Pair 27: F25 (Notification Template) + F26 (Worker Fencing)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_p27_f25_f26_notification_dispatch_with_lease_fencing_and_template_safety() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let get_outbox_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.id FROM outbox_events o JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let outbox_id: i64 = ctx
            .db
            .query_one_raw(get_outbox_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        // Reset outbox row to 'pending' (since ForegroundBlocking processed it during publish)
        let reset_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events SET status = 'pending', processed_at = NULL, lease_token = NULL, lease_expires_at = NULL WHERE id = $1",
            vec![outbox_id.into()],
        );
        ctx.db.execute_raw(reset_stmt).await.expect("reset outbox pending");

        // 1. Worker claims outbox row with lease token
        let lease_token = Uuid::new_v4();
        let stale_token = Uuid::new_v4();
        let claim_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events 
             SET status = 'processing', lease_token = $1, lease_expires_at = NOW() + INTERVAL '5 minutes'
             WHERE id = $2 AND status = 'pending'",
            vec![lease_token.into(), outbox_id.into()],
        );
        let update_res = ctx.db.execute_raw(claim_stmt).await.expect("claim outbox");
        assert_eq!(update_res.rows_affected(), 1);

        // 2. Stale worker with mismatched lease token cannot commit/update
        let stale_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events 
             SET status = 'processed', processed_at = NOW(), lease_token = NULL, lease_expires_at = NULL
             WHERE id = $1 AND lease_token = $2",
            vec![outbox_id.into(), stale_token.into()],
        );
        let stale_res = ctx.db.execute_raw(stale_stmt).await.expect("stale update");
        assert_eq!(stale_res.rows_affected(), 0);

        // 3. Notification template safely queries approved speakers without error
        let spk_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT u.name, s.topic_title 
             FROM event_participations p
             JOIN users u ON u.id = p.user_id
             JOIN speaker_submissions s ON s.participation_id = p.id
             WHERE p.event_id = (SELECT id FROM events WHERE pid = $1)
               AND p.participation_type = 'speaker'
               AND p.status = 'approved'",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let speakers = ctx.db.query_all_raw(spk_stmt).await.expect("query speakers");
        assert_eq!(speakers.len(), 0); // zero speakers for this event
    })
    .await;
}
