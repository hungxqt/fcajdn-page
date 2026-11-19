//! Tier 4 Real-World Application Scenarios (15 complex multi-feature user journeys).
//!
//! Covers:
//! - Scenario 1: Complete Speaker Journey
//! - Scenario 2: Attendee Journey with Capacity Exclusivity
//! - Scenario 3: Participation Exclusivity & Type Switching
//! - Scenario 4: Speaker Proposal Lifecycle & Rejection Recovery
//! - Scenario 5: Admin Self-Review Prevention & Co-Admin Approval
//! - Scenario 6: Proposal Withdrawal & Slide Deletion
//! - Scenario 7: Atomic Event Publish & Outbox Notification Fan-Out
//! - Scenario 8: Malicious & Corrupted Slide Upload Defense
//! - Scenario 9: Upload Expiry & Hourly Rate Limit Enforcement
//! - Scenario 10: Multi-Speaker Event Quota
//! - Scenario 11: Global Authorization & Obsolete Route Lockdown
//! - Scenario 12: Same-Origin SPA Delivery & Strict Route Protection
//! - Scenario 13: Forward-Only Migration & Data Backfill Invariants
//! - Scenario 14: High-Concurrency Registration Race Simulation
//! - Scenario 15: Attendee Application Privacy, Self-Review Block, Queue & Expiration
//! - Scenario 16: Rejected Speaker Fallback, Waiting List, Promotion, Approval (v1.7)
//! - Scenario 17: Approved Speaker Never Receives an Attendee Application (v1.7)
//!
//! Total: 17 tests

use crate::common::{
    apply_and_approve, apply_body, apply_pending, apply_registration, approve_registration,
    assert_error_code, assert_status_code, cancel_registration, create_draft_event,
    create_published_event, create_test_user, parse_json, registered_count, run_test, send_get,
    send_post, CreateTestEventParams, TestClient,
};
use axum::http::StatusCode;
use axum_test::TestResponse;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

// =================================================================================================
// Scenario 1: Complete Speaker Journey
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s01_complete_speaker_journey() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker_user = create_test_user(&ctx, "user").await;

        // 1. Admin creates and publishes an event
        let (event_pid, pub_res) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;
        assert_status_code(&pub_res, 200);

        // 2. Speaker user submits a proposal
        let speaker_client = TestClient::new(&server, Some(&speaker_user.token));
        let sub_payload = json!({
            "topic_title": "Advanced Concurrency Patterns in Rust",
            "topic_description": "Exploring async runtimes, channels, and lock-free structures",
            "speaker_bio": "Staff Systems Engineer at RustCorp",
            "notes_to_admin": "I require a podium microphone."
        });
        let sub_res = speaker_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &sub_payload,
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 3. Speaker initiates slide deck upload, PUTs valid PDF bytes to presigned MinIO URL,
        //    and calls /complete so ETag + size_bytes are stored for V26 integrity verification.
        let mut pdf_bytes =
            b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n"
                .to_vec();
        pdf_bytes.resize(10240, b' ');
        let upload_res = speaker_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "concurrency_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": pdf_bytes.len()
                }),
            )
            .await;
        assert_status_code(&upload_res, 201);
        let upload_json: Value = parse_json(&upload_res);
        let file_id = upload_json["file"]["id"].as_str().unwrap().to_string();
        assert_eq!(upload_json["file"]["status"], "pending");
        assert_eq!(upload_json["upload"]["method"], "PUT");

        let upload_url = upload_json["upload"]["url"].as_str().expect("upload.url");
        let http = reqwest::Client::new();
        let mut put_req = http.put(upload_url);
        if let Some(headers) = upload_json["upload"]["headers"].as_object() {
            for (name, val) in headers {
                put_req = put_req.header(name.as_str(), val.as_str().expect("header value"));
            }
        }
        let put_res = put_req
            .body(pdf_bytes)
            .send()
            .await
            .expect("HTTP PUT slide to MinIO");
        assert_eq!(put_res.status().as_u16(), 200, "MinIO PUT failed");

        let complete_res = speaker_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                &json!({}),
            )
            .await;
        assert_status_code(&complete_res, 200);
        assert_eq!(parse_json::<Value>(&complete_res)["status"], "active");

        // 4. Admin reviews and approves the proposal
        let admin_client = TestClient::new(&server, Some(&admin.token));
        let review_view = admin_client
            .get(&format!("/api/v1/admin/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&review_view, 200);
        let view_json: Value = parse_json(&review_view);
        assert_eq!(
            view_json["notes_to_admin"],
            "I require a podium microphone."
        );

        let approve_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({ "review_note": "Excellent technical topic." }),
            )
            .await;
        assert_status_code(&approve_res, 200);

        // 5. Public event program listing
        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_res, 200);
        let prog_json: Value = parse_json(&prog_res);
        let items = prog_json["data"].as_array().expect("program items array");
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0]["topic_title"],
            "Advanced Concurrency Patterns in Rust"
        );
        assert_eq!(
            items[0]["speaker"]["bio"],
            "Staff Systems Engineer at RustCorp"
        );
        let prog_text = prog_res.text();
        assert!(!prog_text.contains("podium microphone"));
        assert!(!prog_text.contains("Excellent technical topic"));

        // 6. Presigned GET download: Speaker and Admin can download
        let speaker_download = speaker_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/download-url"
            ))
            .await;
        assert_status_code(&speaker_download, 200);
        let dl_json: Value = parse_json(&speaker_download);
        assert!(dl_json["download_url"]
            .as_str()
            .unwrap()
            .starts_with("http"));

        let admin_download = admin_client
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/files/{file_id}/download-url"
            ))
            .await;
        assert_status_code(&admin_download, 200);
    })
    .await;
}

// =================================================================================================
// Scenario 2: Attendee Journey with Capacity Exclusivity
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s02_attendee_journey_with_capacity_exclusivity() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user_a = create_test_user(&ctx, "user").await;
        let user_b = create_test_user(&ctx, "user").await;
        let user_c = create_test_user(&ctx, "user").await;
        let user_d = create_test_user(&ctx, "user").await;

        // 1. Admin creates event with capacity 2 and publishes it
        let params = CreateTestEventParams::default().with_capacity(2);
        let (event_pid, _) = create_published_event(&server, &admin.token, &params).await;

        // 2. Users A, B, and C all submit applications while seats remain -> all 201 pending, count still 0
        let reg_a_id = apply_pending(&server, &event_pid, &user_a.token).await;
        let reg_b_id = apply_pending(&server, &event_pid, &user_b.token).await;
        let reg_c_id = apply_pending(&server, &event_pid, &user_c.token).await;
        assert_eq!(registered_count(&server, &event_pid).await, 0);

        // 3. Admin approves A and B (capacity now 2/2)
        assert_status_code(
            &approve_registration(&server, &reg_a_id, &admin.token).await,
            200,
        );
        assert_status_code(
            &approve_registration(&server, &reg_b_id, &admin.token).await,
            200,
        );
        assert_eq!(registered_count(&server, &event_pid).await, 2);

        // 4. Approving C fails with 409 event_full; User D's new application also fails 409 event_full
        let app_c_fail = approve_registration(&server, &reg_c_id, &admin.token).await;
        assert_status_code(&app_c_fail, 409);
        assert_error_code(&app_c_fail, "event_full");

        let reg_d_fail = apply_registration(&server, &event_pid, &user_d.token).await;
        assert_status_code(&reg_d_fail, 409);
        assert_error_code(&reg_d_fail, "event_full");

        // 5. User A cancels confirmed registration -> capacity becomes 1/2
        let cancel_a = cancel_registration(&server, &reg_a_id, &user_a.token).await;
        assert_status_code(&cancel_a, 200);
        assert_eq!(registered_count(&server, &event_pid).await, 1);

        // 6. Admin can now approve C's waiting pending application -> 200 registered (capacity 2/2)
        let app_c_ok = approve_registration(&server, &reg_c_id, &admin.token).await;
        assert_status_code(&app_c_ok, 200);

        // 7. User D still gets 409 event_full
        let reg_d_fail2 = apply_registration(&server, &event_pid, &user_d.token).await;
        assert_status_code(&reg_d_fail2, 409);
        assert_error_code(&reg_d_fail2, "event_full");

        // Verify final registered_count is exactly 2
        assert_eq!(registered_count(&server, &event_pid).await, 2);
    })
    .await;
}

// =================================================================================================
// Scenario 3: Participation Exclusivity & Type Switching
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s03_participation_exclusivity_and_type_switching() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.token));

        // 1. User applies as Attendee -> 201 pending
        let reg_id = apply_pending(&server, &event_pid, &user.token).await;

        // 2. User attempts to submit speaker proposal while active attendee -> 409 participation_conflict
        let sub_fail = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Conflicting Talk" }),
            )
            .await;
        assert_status_code(&sub_fail, 409);
        assert_error_code(&sub_fail, "participation_conflict");

        // 3. User withdraws attendee application -> 200
        let cancel_res = cancel_registration(&server, &reg_id, &user.token).await;
        assert_status_code(&cancel_res, 200);

        // 4. User submits speaker proposal -> succeeds with 201
        let sub_success = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Now Allowed Talk" }),
            )
            .await;
        assert_status_code(&sub_success, 201);
        let sub_id = parse_json::<Value>(&sub_success)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 5. User attempts to re-apply as attendee while proposal is pending -> 409 participation_conflict
        let reg_conflict = apply_registration(&server, &event_pid, &user.token).await;
        assert_status_code(&reg_conflict, 409);
        assert_error_code(&reg_conflict, "participation_conflict");

        // 6. User withdraws proposal -> 200
        let withdraw_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        // 7. User can now re-apply as attendee -> 201 pending with new id
        let new_reg_id = apply_pending(&server, &event_pid, &user.token).await;
        assert_ne!(new_reg_id, reg_id);
    })
    .await;
}

// =================================================================================================
// Scenario 4: Speaker Proposal Lifecycle & Rejection Recovery
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s04_speaker_proposal_lifecycle_and_rejection_recovery() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.token));

        // 1. User submits initial proposal -> 201
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({
                    "topic_title": "Initial Draft Title",
                    "speaker_bio": "Junior Developer"
                }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. User edits pending proposal -> 200
        let edit_res = user_client
            .patch(
                &format!("/api/v1/me/speaker-submissions/{sub_id}"),
                &json!({
                    "topic_title": "Refined Title: Rust in Production",
                    "speaker_bio": "Senior Developer"
                }),
            )
            .await;
        assert_status_code(&edit_res, 200);

        // 3. Admin rejects proposal with required note
        let admin_client = TestClient::new(&server, Some(&admin.token));
        let reject_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Track already oversubscribed." }),
            )
            .await;
        assert_status_code(&reject_res, 200);

        // 4. User views rejection details
        let view_res = user_client
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&view_res, 200);
        let view_json: Value = parse_json(&view_res);
        assert_eq!(view_json["status"], "rejected");
        assert_eq!(view_json["review_note"], "Track already oversubscribed.");

        // 5. User applies as Attendee for that same event -> 201 pending (rejection clears lock)
        let _reg_id = apply_pending(&server, &event_pid, &user.token).await;
    })
    .await;
}

// =================================================================================================
// Scenario 5: Admin Self-Review Prevention & Co-Admin Approval
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s05_admin_self_review_prevention_and_co_admin_approval() {
    run_test(|server, ctx| async move {
        let admin_a = create_test_user(&ctx, "admin").await;
        let admin_b = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin_a.token, &CreateTestEventParams::default())
                .await;

        let client_a = TestClient::new(&server, Some(&admin_a.token));
        let client_b = TestClient::new(&server, Some(&admin_b.token));

        // 1. Admin A submits a speaker proposal -> 201
        let sub_res = client_a
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Admin A Presentation on Security" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. Admin A attempts to self-approve -> fails with 403 forbidden
        let self_approve = client_a
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&self_approve, 403);
        assert_error_code(&self_approve, "forbidden");

        // 3. Admin A attempts to self-reject -> fails with 403 forbidden
        let self_reject = client_a
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Self rejection test" }),
            )
            .await;
        assert_status_code(&self_reject, 403);
        assert_error_code(&self_reject, "forbidden");

        // 4. Admin B approves Admin A's proposal -> 200 OK
        let co_approve = client_b
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({ "review_note": "Approved by peer admin." }),
            )
            .await;
        assert_status_code(&co_approve, 200);

        // 5. Verify status is approved and approved_speaker_count is 1
        let event_res = send_get(&server, &format!("/api/v1/events/{event_pid}"), None).await;
        let event_json: Value = parse_json(&event_res);
        assert_eq!(event_json["approved_speaker_count"], 1);
    })
    .await;
}

// =================================================================================================
// Scenario 6: Proposal Withdrawal & Slide Deletion
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s06_proposal_withdrawal_and_slide_deletion() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.token));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Withdrawing Speaker Talk" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.token));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;

        // Verify approved_speaker_count is 1
        let event_before = send_get(&server, &format!("/api/v1/events/{event_pid}"), None).await;
        assert_eq!(
            parse_json::<Value>(&event_before)["approved_speaker_count"],
            1
        );

        // User initiates slide upload
        let upload_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 4096
                }),
            )
            .await;
        assert_status_code(&upload_res, 201);
        let file_id = parse_json::<Value>(&upload_res)["file"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Approved speaker withdraws proposal -> 200
        let withdraw_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        // Verify approved_speaker_count decrements to 0
        let event_after = send_get(&server, &format!("/api/v1/events/{event_pid}"), None).await;
        assert_eq!(
            parse_json::<Value>(&event_after)["approved_speaker_count"],
            0
        );

        // Verify slide is no longer active for downloads
        let download_res = user_client
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/download-url"
            ))
            .await;
        assert_status_code(&download_res, 404);
    })
    .await;
}

// =================================================================================================
// Scenario 7: Atomic Event Publish & Outbox Notification Fan-Out
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s07_atomic_event_publish_and_outbox_notification_fanout() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let u1 = create_test_user(&ctx, "user").await;
        let u2 = create_test_user(&ctx, "user").await;

        // Create and publish event (atomically writes event.published outbox row)
        let draft_res =
            create_draft_event(&server, &admin.token, &CreateTestEventParams::default()).await;
        assert_status_code(&draft_res, 201);
        let event_pid = parse_json::<Value>(&draft_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let pub_res = crate::common::publish_event(&server, &admin.token, &event_pid).await;
        assert_status_code(&pub_res, 200);

        let c1 = TestClient::new(&server, Some(&u1.token));
        let c2 = TestClient::new(&server, Some(&u2.token));
        let s1 = c1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic A" }),
            )
            .await;
        let s2 = c2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic B" }),
            )
            .await;
        assert_status_code(&s1, 201);
        assert_status_code(&s2, 201);
        let id1 = parse_json::<Value>(&s1)["id"].as_str().unwrap().to_string();
        let id2 = parse_json::<Value>(&s2)["id"].as_str().unwrap().to_string();

        let admin_client = TestClient::new(&server, Some(&admin.token));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id1}/approve"),
                &json!({}),
            )
            .await;
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id2}/approve"),
                &json!({}),
            )
            .await;

        // Verify outbox record inserted atomically
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.event_type, o.status, o.dedupe_key, o.fanout_cursor, o.fanout_upper_bound 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .unwrap()
            .expect("outbox row");
        let event_type: String = row.try_get_by_index(0).unwrap();
        let status: String = row.try_get_by_index(1).unwrap();
        let dedupe_key: String = row.try_get_by_index(2).unwrap();
        let fanout_cursor: i64 = row.try_get_by_index(3).unwrap_or(0);
        let fanout_upper_bound: Option<i64> = row.try_get_by_index(4).ok();

        assert_eq!(event_type, "event.published");
        assert!(
            status == "pending" || status == "processed",
            "expected pending or processed (ForegroundBlocking), got {status}"
        );
        assert!(dedupe_key.starts_with("event.published:"));
        assert!(fanout_cursor >= 0);
        assert!(fanout_upper_bound.is_some());
    })
    .await;
}

// =================================================================================================
// Scenario 8: Malicious & Corrupted Slide Upload Defense
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s08_malicious_and_corrupted_slide_upload_defense() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.token));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Defense Test Talk" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 1. Disallowed mime type (executable) -> 400 validation_failed
        let exe_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "payload.exe",
                    "content_type": "application/x-dosexec",
                    "size_bytes": 2048
                }),
            )
            .await;
        assert_status_code(&exe_res, 400);
        assert_error_code(&exe_res, "validation_failed");

        // 2. Disallowed size exceeding 100MB limit
        let huge_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "huge_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 104_857_601 // 100MB + 1 byte
                }),
            )
            .await;
        assert_status_code(&huge_res, 400);
        assert_error_code(&huge_res, "validation_failed");

        // 3. Initiate valid upload
        let init_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "valid_deck.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 5000
                }),
            )
            .await;
        assert_status_code(&init_res, 201);
        let file_id = parse_json::<Value>(&init_res)["file"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 4. Calling complete on un-uploaded or size-mismatched file fails validation
        let comp_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files/{file_id}/complete"),
                &json!({}),
            )
            .await;
        let code = comp_res.status_code().as_u16();
        assert!(code == 400 || code == 503);
    })
    .await;
}

// =================================================================================================
// Scenario 9: Upload Expiry & Hourly Rate Limit Enforcement
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s09_upload_expiry_and_hourly_rate_limit_enforcement() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.token, &CreateTestEventParams::default()).await;

        let user_client = TestClient::new(&server, Some(&user.token));
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Rate Limit Talk" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 5 uploads succeed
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

        // 6th upload fails with 409 upload_limit_reached
        let sixth_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/files"),
                &json!({
                    "filename": "deck_6.pdf",
                    "content_type": "application/pdf",
                    "size_bytes": 2048
                }),
            )
            .await;
        assert_status_code(&sixth_res, 409);
        assert_error_code(&sixth_res, "upload_limit_reached");
    })
    .await;
}

// =================================================================================================
// Scenario 10: Multi-Speaker Event Quota
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s10_multi_speaker_event_quota() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let u1 = create_test_user(&ctx, "user").await;
        let u2 = create_test_user(&ctx, "user").await;
        let u3 = create_test_user(&ctx, "user").await;

        // Create event with max_speakers = 2
        let params = CreateTestEventParams::default().with_max_speakers(Some(2));
        let (event_pid, _) = create_published_event(&server, &admin.token, &params).await;

        let c1 = TestClient::new(&server, Some(&u1.token));
        let c2 = TestClient::new(&server, Some(&u2.token));
        let c3 = TestClient::new(&server, Some(&u3.token));

        let s1 = c1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic One" }),
            )
            .await;
        let s2 = c2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic Two" }),
            )
            .await;
        let s3 = c3
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic Three" }),
            )
            .await;

        let id1 = parse_json::<Value>(&s1)["id"].as_str().unwrap().to_string();
        let id2 = parse_json::<Value>(&s2)["id"].as_str().unwrap().to_string();
        let id3 = parse_json::<Value>(&s3)["id"].as_str().unwrap().to_string();

        let admin_client = TestClient::new(&server, Some(&admin.token));

        // Approve 1 -> 200
        let a1 = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id1}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&a1, 200);

        // Approve 2 -> 200 (quota filled: 2/2)
        let a2 = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id2}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&a2, 200);

        // Approve 3 -> 409 speaker_limit_reached
        let a3 = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{id3}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&a3, 409);
        assert_error_code(&a3, "speaker_limit_reached");

        // Public program displays exactly 2 topics
        let prog = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog, 200);
        let items = parse_json::<Value>(&prog)["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(items.len(), 2);
    })
    .await;
}

// =================================================================================================
// Scenario 11: Global Authorization & Obsolete Route Lockdown
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s11_global_authorization_and_obsolete_route_lockdown() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let user_client = TestClient::new(&server, Some(&user.token));

        // 1. Obsolete legacy routes return 404 or 405
        let obs1 = user_client.get("/api/v1/me/events").await;
        let code1 = obs1.status_code();
        assert!(code1 == StatusCode::NOT_FOUND || code1 == StatusCode::METHOD_NOT_ALLOWED);

        let obs2 = user_client.get("/api/v1/me/speaker-profile").await;
        let code2 = obs2.status_code();
        assert!(code2 == StatusCode::NOT_FOUND || code2 == StatusCode::METHOD_NOT_ALLOWED);

        // 2. Non-admin accessing admin routes receives 403 Forbidden
        let admin_events = user_client.get("/api/v1/admin/events").await;
        assert_status_code(&admin_events, 403);

        let admin_users = user_client.get("/api/v1/admin/users").await;
        assert_status_code(&admin_users, 403);

        // 3. Unauthenticated requests to private routes receive 401 Unauthorized
        let unauth_me = send_get(&server, "/api/v1/me", None).await;
        assert_status_code(&unauth_me, 401);

        let unauth_regs = send_get(&server, "/api/v1/me/registrations", None).await;
        assert_status_code(&unauth_regs, 401);

        let unauth_admin = send_get(&server, "/api/v1/admin/events", None).await;
        assert_status_code(&unauth_admin, 401);
    })
    .await;
}

// =================================================================================================
// Scenario 12: Same-Origin SPA Delivery & Strict Route Protection
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s12_same_origin_spa_delivery_and_strict_route_protection() {
    run_test(|server, _ctx| async move {
        // 1. Root serves 200 (HTML or welcome)
        let root_res = send_get(&server, "/", None).await;
        assert!(
            root_res.status_code().is_success() || root_res.status_code() == StatusCode::NOT_FOUND
        );

        // 2. Client route serves 200 with HTML when static enabled
        let client_route = send_get(&server, "/events", None).await;
        if client_route.status_code() == StatusCode::OK {
            let ct = client_route
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(ct.contains("text/html"));
        }

        // 3. Nonexistent API route strictly returns JSON 404, NEVER HTML!
        let api_not_found = send_get(&server, "/api/v1/unknown_endpoint_route_xyz", None).await;
        assert_status_code(&api_not_found, 404);
        let ct_api = api_not_found
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            ct_api.contains("application/json"),
            "API routes must always return JSON, got: {ct_api}"
        );
        let json_body: Value = parse_json(&api_not_found);
        assert_eq!(json_body["error"], "not_found");
    })
    .await;
}

// =================================================================================================
// Scenario 13: Forward-Only Migration & Data Backfill Invariants
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s13_forward_only_migration_and_data_backfill_invariants() {
    run_test(|_server, ctx| async move {
        // 1. Table event_participations exists with all necessary columns
        let has_part = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "event_participations",
        )
        .await;
        assert!(has_part, "event_participations must exist");

        let has_type = crate::tier1_features::f01_to_f07_db_schema::check_column_exists(
            &ctx.db,
            "event_participations",
            "participation_type",
        )
        .await;
        assert!(has_type, "participation_type column must exist");

        // 2. Events table has schema expansion columns
        let has_enabled = crate::tier1_features::f01_to_f07_db_schema::check_column_exists(
            &ctx.db,
            "events",
            "speaker_applications_enabled",
        )
        .await;
        assert!(has_enabled, "speaker_applications_enabled must exist");

        let has_count = crate::tier1_features::f01_to_f07_db_schema::check_column_exists(
            &ctx.db,
            "events",
            "approved_speaker_count",
        )
        .await;
        assert!(has_count, "approved_speaker_count must exist");

        // 3. Speaker submissions table exists
        let has_sub = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "speaker_submissions",
        )
        .await;
        assert!(has_sub, "speaker_submissions must exist");

        // 4. Slide files table exists
        let has_files = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "speaker_submission_files",
        )
        .await;
        assert!(has_files, "speaker_submission_files must exist");

        // 5. User role invariant: zero users with role = 'speaker'
        let spk_user_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM users WHERE role = 'speaker'",
            vec![],
        );
        let spk_count: i64 = ctx
            .db
            .query_one_raw(spk_user_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(spk_count, 0, "No user can have platform role 'speaker'");
    })
    .await;
}

// =================================================================================================
// Scenario 14: High-Concurrency Registration Race Simulation
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s14_high_concurrency_registration_race_simulation() {
    run_test(|server, ctx| async move {
        let admin1 = create_test_user(&ctx, "admin").await;
        let admin2 = create_test_user(&ctx, "admin").await;

        // 1. Create event with capacity = 5
        let params = CreateTestEventParams::default().with_capacity(5);
        let (event_pid, _) = create_published_event(&server, &admin1.token, &params).await;

        // 2. Pre-create 20 distinct users
        let mut users = Vec::new();
        for _ in 0..20 {
            users.push(create_test_user(&ctx, "user").await);
        }

        // 3. Concurrently execute 20 attendee applications (`TC-CON-06`) -> ALL 20 succeed as pending
        let reg_path = format!("/api/v1/events/{event_pid}/registrations");
        let body = apply_body();
        let (
            r0,
            r1,
            r2,
            r3,
            r4,
            r5,
            r6,
            r7,
            r8,
            r9,
            r10,
            r11,
            r12,
            r13,
            r14,
            r15,
            r16,
            r17,
            r18,
            r19,
        ) = tokio::join!(
            server
                .post(&reg_path)
                .authorization_bearer(&users[0].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[1].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[2].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[3].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[4].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[5].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[6].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[7].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[8].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[9].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[10].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[11].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[12].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[13].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[14].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[15].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[16].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[17].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[18].token)
                .json(&body),
            server
                .post(&reg_path)
                .authorization_bearer(&users[19].token)
                .json(&body),
        );

        let reg_responses = vec![
            r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18,
            r19,
        ];
        let mut reg_ids = Vec::with_capacity(20);
        for res in reg_responses {
            assert_status_code(&res, 201);
            let parsed: Value = parse_json(&res);
            assert_eq!(parsed["status"], "pending");
            reg_ids.push(parsed["id"].as_str().unwrap().to_string());
        }
        assert_eq!(registered_count(&server, &event_pid).await, 0);

        // 4. Two Admins concurrently approve all 20 pending applications (`TC-APP-09` / `TC-CON-07`)
        let approve_paths: Vec<String> = reg_ids
            .iter()
            .map(|id| format!("/api/v1/admin/registrations/{id}/approve"))
            .collect();
        let empty = json!({
            "override_priority": true,
            "override_reason": "Concurrent capacity race simulation"
        });
        let (
            a0,
            a1,
            a2,
            a3,
            a4,
            a5,
            a6,
            a7,
            a8,
            a9,
            a10,
            a11,
            a12,
            a13,
            a14,
            a15,
            a16,
            a17,
            a18,
            a19,
        ) = tokio::join!(
            server
                .post(&approve_paths[0])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[1])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[2])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[3])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[4])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[5])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[6])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[7])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[8])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[9])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[10])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[11])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[12])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[13])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[14])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[15])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[16])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[17])
                .authorization_bearer(&admin2.token)
                .json(&empty),
            server
                .post(&approve_paths[18])
                .authorization_bearer(&admin1.token)
                .json(&empty),
            server
                .post(&approve_paths[19])
                .authorization_bearer(&admin2.token)
                .json(&empty),
        );

        let approve_responses = vec![
            a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, a16, a17, a18,
            a19,
        ];

        let mut success_count = 0;
        let mut conflict_count = 0;

        for res in approve_responses {
            let code = res.status_code().as_u16();
            if code == 200 {
                success_count += 1;
            } else if code == 409 {
                assert_error_code(&res, "event_full");
                conflict_count += 1;
            }
        }

        // 5. Assert exactly 5 approvals succeeded and 15 received 409 event_full
        assert_eq!(
            success_count, 5,
            "Exactly 5 concurrent approvals must succeed for capacity 5"
        );
        assert_eq!(
            conflict_count, 15,
            "Exactly 15 concurrent approvals must receive 409 event_full"
        );

        // 6. Verify database row lock ensured 5 registered and 15 pending rows in event_participations
        let count_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT
                COUNT(*) FILTER (WHERE p.status = 'registered'),
                COUNT(*) FILTER (WHERE p.status = 'pending')
             FROM event_participations p
             JOIN events e ON e.id = p.event_id
             WHERE e.pid = $1 AND p.participation_type = 'attendee'",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let counts_row = ctx.db.query_one_raw(count_stmt).await.unwrap().unwrap();
        let registered_rows: i64 = counts_row.try_get_by_index(0).unwrap();
        let pending_rows: i64 = counts_row.try_get_by_index(1).unwrap();
        assert_eq!(registered_rows, 5);
        assert_eq!(pending_rows, 15);

        // 7. Verify events.registered_count in DB is exactly 5
        let reg_count_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT registered_count FROM events WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let db_reg_count: i32 = ctx
            .db
            .query_one_raw(reg_count_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(db_reg_count, 5);
    })
    .await;
}

// =================================================================================================
// Scenario 15: Attendee Application Privacy, Self-Review Block, Admin Queue & Expiration
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s15_attendee_application_review_privacy_and_expiration() {
    run_test(|server, ctx| async move {
        let admin_a = create_test_user(&ctx, "admin").await;
        let admin_b = create_test_user(&ctx, "admin").await;
        let pending_user = create_test_user(&ctx, "user").await;
        let rejected_user = create_test_user(&ctx, "user").await;
        let approved_user = create_test_user(&ctx, "user").await;

        let secret_url = "https://meet.example.test/private-v14-room";
        let private_reason = "SECRET-APPLICANT-MOTIVATION-123";
        let private_note = "SECRET-ADMIN-FEEDBACK-456";

        // Create hybrid event with online_url
        let admin_a_client = TestClient::new(&server, Some(&admin_a.token));
        let create_res = admin_a_client
            .post(
                "/api/v1/admin/events",
                &json!({
                    "title": "Hybrid Attendee Approval Event",
                    "description": "Hybrid event for online_url and privacy verification.",
                    "starts_at": (chrono::Utc::now() + chrono::Duration::days(7)).to_rfc3339(),
                    "ends_at": (chrono::Utc::now() + chrono::Duration::days(7) + chrono::Duration::hours(2)).to_rfc3339(),
                    "timezone": "UTC",
                    "location": {
                        "type": "hybrid",
                        "venue_name": "Main Hall",
                        "venue_address": "123 Event St",
                        "online_url": secret_url
                    },
                    "capacity": 20
                }),
            )
            .await;
        assert_status_code(&create_res, 201);
        let event_pid = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_status_code(
            &crate::common::publish_event(&server, &admin_a.token, &event_pid).await,
            200,
        );

        // 1. Admin A applies; Admin A cannot self-approve/self-reject (403); Co-admin B can
        let admin_app_res = crate::common::send_post(
            &server,
            &format!("/api/v1/events/{event_pid}/registrations"),
            &json!({ "reason": private_reason }),
            Some(&admin_a.token),
        )
        .await;
        assert_status_code(&admin_app_res, 201);
        let admin_app_id = parse_json::<Value>(&admin_app_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        assert_status_code(
            &approve_registration(&server, &admin_app_id, &admin_a.token).await,
            403,
        );
        assert_status_code(
            &crate::common::reject_registration(
                &server,
                &admin_app_id,
                &admin_a.token,
                private_note,
            )
            .await,
            403,
        );
        // Queue detail marks own_application
        let queue_detail = TestClient::new(&server, Some(&admin_a.token))
            .get(&format!("/api/v1/admin/registrations/{admin_app_id}"))
            .await;
        assert_status_code(&queue_detail, 200);
        let queue_json: Value = parse_json(&queue_detail);
        assert_eq!(
            queue_json["review"]["approve_blocked_reason"],
            "own_application"
        );
        assert_eq!(queue_json["review"]["can_approve"], false);
        assert_eq!(queue_json["review"]["can_reject"], false);

        // Co-admin B approves Admin A
        assert_status_code(
            &approve_registration(&server, &admin_app_id, &admin_b.token).await,
            200,
        );

        // 2. Three regular users apply -> approved (first in queue, respecting FIFO priority),
        // pending, and rejected (with private note).
        let _approved_id =
            apply_and_approve(&server, &event_pid, &approved_user.token, &admin_a.token).await;
        let pending_id = apply_pending(&server, &event_pid, &pending_user.token).await;
        let rejected_id = apply_pending(&server, &event_pid, &rejected_user.token).await;

        assert_status_code(
            &crate::common::reject_registration(
                &server,
                &rejected_id,
                &admin_a.token,
                private_note,
            )
            .await,
            200,
        );

        // 3. online_url gating + privacy (`TC-APP-18`)
        let pending_ev =
            send_get(&server, &format!("/api/v1/events/{event_pid}"), Some(&pending_user.token))
                .await;
        assert_status_code(&pending_ev, 200);
        let rejected_ev = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}"),
            Some(&rejected_user.token),
        )
        .await;
        assert_status_code(&rejected_ev, 200);
        let approved_ev = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}"),
            Some(&approved_user.token),
        )
        .await;
        assert_status_code(&approved_ev, 200);

        assert!(pending_ev.text().find(secret_url).is_none());
        assert!(rejected_ev.text().find(secret_url).is_none());
        assert_eq!(
            parse_json::<Value>(&approved_ev)["location"]["online_url"],
            secret_url
        );
        assert!(pending_ev.text().find(private_reason).is_none());
        assert!(pending_ev.text().find(private_note).is_none());
        assert!(approved_ev.text().find(private_reason).is_none());
        assert!(approved_ev.text().find(private_note).is_none());

        // Public events list & program never expose pending count, online_url, reason, or review_note
        let public_list = send_get(&server, "/api/v1/events", None).await;
        assert_status_code(&public_list, 200);
        assert!(public_list.text().find("pending_application_count").is_none());
        assert!(public_list.text().find(secret_url).is_none());

        // 4. Event starts (`starts_at` < now) -> pending shows `effective_status = application_expired`,
        // approve blocked (`started`), reject still succeeds (`TC-APP-19`)
        let start_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET starts_at = $1 WHERE pid = $2",
            vec![
                (chrono::Utc::now() - chrono::Duration::minutes(5)).into(),
                Uuid::parse_str(&event_pid).unwrap().into(),
            ],
        );
        ctx.db.execute_raw(start_stmt).await.expect("start event");

        let me_pending = send_get(
            &server,
            &format!("/api/v1/me/registrations/{pending_id}"),
            Some(&pending_user.token),
        )
        .await;
        assert_status_code(&me_pending, 200);
        let me_pending_json: Value = parse_json(&me_pending);
        assert_eq!(me_pending_json["status"], "pending");
        assert_eq!(me_pending_json["effective_status"], "application_expired");

        let expired_app = approve_registration(&server, &pending_id, &admin_a.token).await;
        assert_status_code(&expired_app, 409);
        assert_error_code(&expired_app, "event_not_open_for_registration");

        let expired_rej = crate::common::reject_registration(
            &server,
            &pending_id,
            &admin_a.token,
            "Event already started before review.",
        )
        .await;
        assert_status_code(&expired_rej, 200);
    })
    .await;
}

// =================================================================================================
// Scenario 16: Rejected Speaker Fallback → Waiting List → Promotion → Approval (v1.7)
// =================================================================================================

fn json_of(response: &TestResponse) -> Value {
    serde_json::from_str(&response.text()).unwrap_or(Value::Null)
}

async fn count_sql(ctx: &loco_rs::app::AppContext, sql: String) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DatabaseBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64>("", "n")
        .unwrap()
}

#[tokio::test]
#[serial]
async fn test_s16_rejected_speaker_fallback_waitlist_promotion_and_approval() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker = create_test_user(&ctx, "user").await;
        let seat_holder = create_test_user(&ctx, "user").await;
        let newcomer = create_test_user(&ctx, "user").await;

        // 1. Event with one seat; the speaker opts into the attendee fallback (no attendee row).
        let params = CreateTestEventParams::default().with_capacity(1);
        let (event_pid, _) = create_published_event(&server, &admin.token, &params).await;
        let sub = send_post(
            &server,
            &format!("/api/v1/events/{event_pid}/speaker-submissions"),
            &json!({
                "topic_title": "Postgres outbox in practice",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Nếu không được trình bày tôi vẫn muốn tham dự sự kiện."
            }),
            Some(&speaker.token),
        )
        .await;
        assert_status_code(&sub, 201);
        let sub_id = json_of(&sub)["id"].as_str().unwrap().to_string();
        assert_eq!(
            json_of(&sub)["attendee_fallback"]["intent_status"],
            "requested"
        );

        // 2. The only seat is confirmed for someone else.
        let holder_reg =
            apply_and_approve(&server, &event_pid, &seat_holder.token, &admin.token).await;
        assert_eq!(registered_count(&server, &event_pid).await, 1);

        // 3. Admin rejects the proposal → fallback lands on the waiting list (Case B), no seat used.
        let rej = send_post(
            &server,
            &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
            &json!({ "review_note": "Chương trình đã đủ" }),
            Some(&admin.token),
        )
        .await;
        assert_status_code(&rej, 200);
        let fb = json_of(&rej)["attendee_fallback"].clone();
        assert_eq!(fb["outcome_reason"], "created_waitlisted");
        let reg = fb["activated_registration_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(registered_count(&server, &event_pid).await, 1);

        // 4. A newcomer cannot bypass: event_full with the waitlist hint.
        let bypass = apply_registration(&server, &event_pid, &newcomer.token).await;
        assert_status_code(&bypass, 409);
        assert_error_code(&bypass, "event_full");

        // 5. The holder cancels → the fallback entry is promoted to pending (not a seat).
        assert_status_code(
            &cancel_registration(&server, &holder_reg, &seat_holder.token).await,
            200,
        );
        assert_eq!(registered_count(&server, &event_pid).await, 0);
        let mine = send_get(
            &server,
            &format!("/api/v1/me/registrations/{reg}"),
            Some(&speaker.token),
        )
        .await;
        assert_eq!(json_of(&mine)["status"], "pending");
        assert_eq!(
            json_of(&mine)["application"]["source_type"],
            "speaker_fallback"
        );

        // 6. Only the admin approval consumes the seat.
        assert_status_code(
            &approve_registration(&server, &reg, &admin.token).await,
            200,
        );
        assert_eq!(registered_count(&server, &event_pid).await, 1);
        let detail = send_get(
            &server,
            &format!("/api/v1/me/speaker-submissions/{sub_id}"),
            Some(&speaker.token),
        )
        .await;
        assert_eq!(
            json_of(&detail)["attendee_fallback"]["activated_participation_status"],
            "registered"
        );

        // 7. Counter invariant.
        let drift = count_sql(
            &ctx,
            "SELECT count(*)::bigint AS n FROM events e WHERE e.registered_count <> \
             (SELECT count(*) FROM event_participations p WHERE p.event_id = e.id \
              AND p.participation_type = 'attendee' AND p.status = 'registered') \
             OR e.registered_count > e.capacity"
                .to_string(),
        )
        .await;
        assert_eq!(drift, 0);
    })
    .await;
}

// =================================================================================================
// Scenario 17: Approved Speaker Never Receives an Attendee Application (v1.7)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_s17_approved_speaker_never_gets_attendee_application() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker = create_test_user(&ctx, "user").await;
        let params = CreateTestEventParams::default().with_capacity(5);
        let (event_pid, _) = create_published_event(&server, &admin.token, &params).await;
        let sub = send_post(
            &server,
            &format!("/api/v1/events/{event_pid}/speaker-submissions"),
            &json!({
                "topic_title": "Async Rust",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Tôi vẫn muốn tham dự nếu không được chọn trình bày."
            }),
            Some(&speaker.token),
        )
        .await;
        assert_status_code(&sub, 201);
        let sub_id = json_of(&sub)["id"].as_str().unwrap().to_string();
        let ok = send_post(
            &server,
            &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
            &json!({}),
            Some(&admin.token),
        )
        .await;
        assert_status_code(&ok, 200);
        assert_eq!(
            json_of(&ok)["attendee_fallback"]["intent_status"],
            "superseded_approved"
        );
        let attendee_rows = count_sql(
            &ctx,
            format!(
                "SELECT count(*)::bigint AS n FROM event_participations \
                 WHERE user_id = {} AND participation_type = 'attendee'",
                speaker.id
            ),
        )
        .await;
        assert_eq!(attendee_rows, 0);
        assert_eq!(registered_count(&server, &event_pid).await, 0);
    })
    .await;
}
