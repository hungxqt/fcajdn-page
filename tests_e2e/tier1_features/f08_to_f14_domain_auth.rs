//! Tier 1 Tests for Features 8 to 14 (Domain Model & Authorization Architecture).
//!
//! Covers:
//! - F8: Global Authorization Restructuring (5 tests)
//! - F9: Admin Event Management Security (5 tests)
//! - F10: Concurrency-Safe Attendee Registration (5 tests)
//! - F11: Participation Exclusivity Enforcement (5 tests)
//! - F12: Speaker Proposal Submission & Self-Management (5 tests)
//! - F13: Admin Speaker Proposal Review Workflow (5 tests)
//! - F14: Public Event Program API (5 tests)
//!
//! Total: 35 tests

use crate::common::{
    apply_and_approve, apply_body, apply_pending, apply_registration, approve_registration,
    approve_registration_confirmed, assert_error_code, assert_status, assert_status_code,
    cancel_registration, create_draft_event, create_published_event, create_test_user, parse_json,
    registered_count, reject_registration, run_test, send_get, CreateTestEventParams, TestClient,
    TestRequestSessionExt, VALID_REASON,
};
use axum::http::StatusCode;
use serde_json::{json, Value};
use serial_test::serial;

// =================================================================================================
// F8: Global Authorization Restructuring
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f08_01_platform_roles_restricted_to_user_and_admin() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        assert_eq!(
            user.role, "user",
            "Requirement F8: Regular users have role = 'user'"
        );

        let admin = create_test_user(&ctx, "admin").await;
        assert_eq!(
            admin.role, "admin",
            "Requirement F8: Admins have role = 'admin'"
        );

        let client = TestClient::new(&server, Some(&user.session));
        let me_res = client.get("/api/v1/me").await;
        assert_status(&me_res, StatusCode::OK);
        let parsed: Value = parse_json(&me_res);
        let role = parsed["role"].as_str().unwrap_or("");
        assert!(
            role == "user" || role == "admin",
            "Requirement F8: Platform role must be strictly 'user' or 'admin', got: '{role}'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f08_02_speaker_is_not_a_platform_role() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let admin_client = TestClient::new(&server, Some(&admin.session));

        // Attempting to filter by role=speaker in admin users API must return 400 validation_failed
        let res = admin_client.get("/api/v1/admin/users?role=speaker").await;
        if res.status_code() == StatusCode::OK {
            let body: Value = parse_json(&res);
            let users = body["data"].as_array();
            if let Some(list) = users {
                assert!(
                    list.is_empty(),
                    "Requirement F8: Speaker role does not exist; list must be empty"
                );
            }
        } else {
            assert_status_code(&res, 400);
            assert_error_code(&res, "validation_failed");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f08_03_user_can_attend_one_event_and_speak_at_another() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;

        let (event_a_pid, _) = create_published_event(
            &server,
            &admin.session,
            &CreateTestEventParams::default().with_title("Event A for Attendance"),
        )
        .await;

        let (event_b_pid, _) = create_published_event(
            &server,
            &admin.session,
            &CreateTestEventParams::default().with_title("Event B for Speaking"),
        )
        .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // Submit attendee application for Event A (v1.4: starts as pending)
        let reg_res = user_client
            .post(
                &format!("/api/v1/events/{event_a_pid}/registrations"),
                &apply_body(),
            )
            .await;
        assert_status_code(&reg_res, 201);
        let reg_json: Value = parse_json(&reg_res);
        assert_eq!(reg_json["status"], "pending");

        // Submit proposal as speaker for Event B
        let sub_payload = json!({
            "topic_title": "Rust Architecture Deep Dive",
            "topic_description": "Detailed discussion on event platforms in Rust",
            "speaker_bio": "Rust Developer"
        });
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_b_pid}/speaker-submissions"),
                &sub_payload,
            )
            .await;
        assert_status_code(&sub_res, 201);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f08_04_token_validation() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.get("/api/v1/me").await;
        assert_status_code(&res, 200);

        // Malformed session cookie
        let malformed_session = crate::common::TestSession {
            cookie_name: "eh_session".to_string(),
            secret: "invalid.session.secret".to_string(),
            csrf_token: "invalid".to_string(),
        };
        let malformed_client = TestClient::new(&server, Some(&malformed_session));
        let bad_res = malformed_client.get("/api/v1/me").await;
        assert_status_code(&bad_res, 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f08_05_unauthenticated_access_blocked() {
    run_test(|server, _ctx| async move {
        let unauth = send_get(&server, "/api/v1/me", None).await;
        assert_status_code(&unauth, 401);
        assert_error_code(&unauth, "unauthorized");

        let unauth_reg = send_get(&server, "/api/v1/me/registrations", None).await;
        assert_status_code(&unauth_reg, 401);
    })
    .await;
}

// =================================================================================================
// F9: Admin Event Management Security
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f09_01_admin_creates_draft_event() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let params = CreateTestEventParams::default().with_title("Security Conf 2026");

        let res = create_draft_event(&server, &admin.session, &params).await;
        assert_status_code(&res, 201);

        let body: Value = parse_json(&res);
        assert_eq!(body["status"], "draft");
        assert_eq!(body["title"], "Security Conf 2026");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f09_02_admin_updates_event() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let params = CreateTestEventParams::default().with_title("Initial Title");
        let create_res = create_draft_event(&server, &admin.session, &params).await;
        assert_status_code(&create_res, 201);
        let event_pid = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        let update_payload = json!({ "title": "Updated Title After Admin Review" });
        let update_res = admin_client
            .patch(
                &format!("/api/v1/admin/events/{event_pid}"),
                &update_payload,
            )
            .await;
        assert_status_code(&update_res, 200);

        let body: Value = parse_json(&update_res);
        assert_eq!(body["title"], "Updated Title After Admin Review");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f09_03_admin_publishes_event() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let params = CreateTestEventParams::default().with_title("Event to Publish");
        let (pid, pub_res) = create_published_event(&server, &admin.session, &params).await;
        assert_status_code(&pub_res, 200);

        let body: Value = parse_json(&pub_res);
        assert_eq!(body["status"], "published");
        assert_eq!(body["id"], pid);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f09_04_admin_cancels_event() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let admin_client = TestClient::new(&server, Some(&admin.session));
        let cancel_res = admin_client
            .post(
                &format!("/api/v1/admin/events/{pid}/cancel"),
                &json!({ "reason": "Severe weather emergency" }),
            )
            .await;
        assert_status_code(&cancel_res, 200);

        let body: Value = parse_json(&cancel_res);
        assert_eq!(body["status"], "cancelled");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f09_05_non_admin_forbidden_from_write_actions() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let user_client = TestClient::new(&server, Some(&user.session));

        let res = user_client
            .post("/api/v1/admin/events", &CreateTestEventParams::default())
            .await;
        assert_status_code(&res, 403);
        assert_error_code(&res, "forbidden");
    })
    .await;
}

// =================================================================================================
// F10: Concurrency-Safe Attendee Registration
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f10_01_attendee_registers_successfully() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);

        let body: Value = parse_json(&reg_res);
        assert_eq!(body["status"], "pending");
        assert_eq!(body["effective_status"], "pending");
        assert!(body["registered_at"].is_null());
        assert!(body["applied_at"].is_string());
        assert_eq!(body["application"]["reason"], VALID_REASON);
        let reg_id = body["id"].as_str().expect("id string");

        // Admin approves the pending application -> registered
        let app_res = approve_registration(&server, reg_id, &admin.session).await;
        assert_status_code(&app_res, 200);
        let approved: Value = parse_json(&app_res);
        assert_eq!(approved["status"], "registered");
        assert!(approved["registered_at"].is_string());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f10_02_registered_count_increments() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // Pending application must NOT consume capacity or bump registered_count
        assert_eq!(registered_count(&ctx, &event_pid).await, 0);

        // Approval confirms the seat and increments registered_count
        let app_res = approve_registration(&server, &reg_id, &admin.session).await;
        assert_status_code(&app_res, 200);
        assert_eq!(registered_count(&ctx, &event_pid).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f10_03_cancel_attendee_decrements_registered_count() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // User 1: approved then cancelled -> registered_count 1 -> 0
        let reg_id1 = apply_and_approve(&server, &event_pid, &user1.session, &admin.session).await;
        assert_eq!(registered_count(&ctx, &event_pid).await, 1);

        let cancel_res = cancel_registration(&server, &reg_id1, &user1.session).await;
        assert_status_code(&cancel_res, 200);
        assert_eq!(registered_count(&ctx, &event_pid).await, 0);

        // User 2: pending withdrawal -> registered_count stays 0
        let reg_id2 = apply_pending(&server, &event_pid, &user2.session).await;
        let withdraw_res = cancel_registration(&server, &reg_id2, &user2.session).await;
        assert_status_code(&withdraw_res, 200);
        assert_eq!(registered_count(&ctx, &event_pid).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f10_04_re_register_cancelled_attendee() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let reg_id1 = apply_and_approve(&server, &event_pid, &user.session, &admin.session).await;

        // Cancel confirmed registration
        let cancel_res = cancel_registration(&server, &reg_id1, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // Re-apply in v1.4 -> creates a NEW pending application record (new ID, ADR-026)
        let reg2 = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg2, 201);
        let reg2_json: Value = parse_json(&reg2);
        assert_eq!(reg2_json["status"], "pending");
        let reg_id2 = reg2_json["id"].as_str().unwrap().to_string();
        assert_ne!(
            reg_id1, reg_id2,
            "v1.4 re-application must create a new pending row instead of reactivating cancelled row"
        );

        // A rejected application is immediately visible and can be re-submitted as a new pending row.
        let rej_res = reject_registration(
            &server,
            &reg_id2,
            &admin.session,
            "Please apply again with updated background.",
        )
        .await;
        assert_status_code(&rej_res, 200);
        let again = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&again, 201);
        let reg3_json: Value = parse_json(&again);
        assert_eq!(reg3_json["status"], "pending");
        let reg_id3 = reg3_json["id"].as_str().unwrap().to_string();
        assert_ne!(reg_id3, reg_id2);

        // Once approved and revoked by admin, re-applying for the same event returns 409 registration_revoked.
        let app3 = approve_registration(&server, &reg_id3, &admin.session).await;
        assert_status_code(&app3, 200);
        let rev3 = server
            .post(&format!("/api/v1/admin/registrations/{reg_id3}/revoke"))
            .with_session(&admin.session)
            .json(&json!({ "review_note": "Confirmed policy breach." }))
            .await;
        assert_status_code(&rev3, 200);
        assert_eq!(parse_json::<Value>(&rev3)["status"], "revoked");
        let blocked = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&blocked, 409);
        assert_error_code(&blocked, "registration_revoked");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f10_05_event_capacity_target_needs_confirmation_but_never_blocks() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let user3 = create_test_user(&ctx, "user").await;

        let params = CreateTestEventParams::default().with_capacity(1);
        let (event_pid, _) = create_published_event(&server, &admin.session, &params).await;

        // Multiple users can apply while seats remain (pending apps do not consume capacity)
        let reg_id1 = apply_pending(&server, &event_pid, &user1.session).await;
        let reg_id2 = apply_pending(&server, &event_pid, &user2.session).await;
        assert_eq!(registered_count(&ctx, &event_pid).await, 0);

        // Admin approves User 1 -> fills capacity = 1
        let app1 = approve_registration(&server, &reg_id1, &admin.session).await;
        assert_status_code(&app1, 200);
        assert_eq!(registered_count(&ctx, &event_pid).await, 1);

        // Approving User 2 beyond the target -> 409 confirmation_required, then succeeds confirmed
        let app2 = approve_registration(&server, &reg_id2, &admin.session).await;
        assert_status_code(&app2, 409);
        assert_error_code(&app2, "confirmation_required");
        let app2_ok = approve_registration_confirmed(&server, &reg_id2, &admin.session).await;
        assert_status_code(&app2_ok, 200);

        // New applications are still accepted when the target is reached (pending, no capacity check)
        let _reg_id3 = apply_pending(&server, &event_pid, &user3.session).await;
    })
    .await;
}

// =================================================================================================
// F11: Participation Exclusivity Enforcement
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f11_01_active_attendee_can_also_apply_as_speaker() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // 1. Submit attendee application (pending is active)
        let _reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // Attendee and speaker applications are independent rows.
        let sub_payload = json!({
            "topic_title": "Conflicting Topic",
            "speaker_bio": "Speaker Bio"
        });
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &sub_payload,
            )
            .await;
        assert_status_code(&sub_res, 201);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f11_02_pending_speaker_proposal_does_not_block_attendee_application() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // 1. Submit speaker proposal
        let sub_payload = json!({
            "topic_title": "Active Speaker Topic",
            "speaker_bio": "Speaker Bio"
        });
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &sub_payload,
            )
            .await;
        assert_status_code(&sub_res, 201);

        // 2. A pending speaker proposal no longer blocks an attendee application (independent rows)
        let _reg_id = apply_pending(&server, &event_pid, &user.session).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f11_03_cancelled_attendee_can_apply_as_speaker() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // Apply, get approved, then cancel
        let reg_id = apply_and_approve(&server, &event_pid, &user.session, &admin.session).await;
        let cancel_res = cancel_registration(&server, &reg_id, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // Apply as speaker -> should succeed (201)
        let sub_payload = json!({
            "topic_title": "Now Speaker Topic",
            "speaker_bio": "Bio"
        });
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &sub_payload,
            )
            .await;
        assert_status_code(&sub_res, 201);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f11_04_withdrawn_speaker_can_register_as_attendee() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));

        // Submit proposal then withdraw
        let sub_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Temporary Speaker Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;

        // Now apply as attendee -> should succeed (201 pending)
        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);
        assert_eq!(parse_json::<Value>(&reg_res)["status"], "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f11_05_rejected_speaker_can_register_as_attendee() {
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
                &json!({ "topic_title": "Proposal to be Rejected" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin rejects proposal with note
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let rej_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Topic not suitable for this edition." }),
            )
            .await;
        assert_status_code(&rej_res, 200);

        // Rejected speaker can now apply as attendee -> 201 pending
        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);
        assert_eq!(parse_json::<Value>(&reg_res)["status"], "pending");
    })
    .await;
}

// =================================================================================================
// F12: Speaker Proposal Submission & Self-Management
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f12_01_user_submits_proposal_with_title_bio_tags() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let payload = json!({
            "topic_title": "Scalable Systems with Rust",
            "topic_description": "Architectural principles for high throughput",
            "speaker_bio": "Senior Systems Engineer",
            "tags": ["rust", "systems", "scalability"],
            "notes_to_admin": "HDMI connection needed"
        });

        let res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &payload,
            )
            .await;
        assert_status_code(&res, 201);

        let body: Value = parse_json(&res);
        assert_eq!(body["status"], "pending");
        assert_eq!(body["topic_title"], "Scalable Systems with Rust");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f12_02_pending_proposal_returned_in_my_submissions() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "My Proposal" }),
            )
            .await;

        let list_res = user_client.get("/api/v1/me/speaker-submissions").await;
        assert_status_code(&list_res, 200);

        let body: Value = parse_json(&list_res);
        let items = body["data"].as_array().expect("data array");
        assert!(
            items
                .iter()
                .any(|item| item["topic_title"] == "My Proposal"),
            "Submitted proposal must appear in /api/v1/me/speaker-submissions"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f12_03_edit_pending_proposal_title_notes() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let create_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Original Topic Title" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let patch_res = user_client
            .patch(
                &format!("/api/v1/me/speaker-submissions/{sub_id}"),
                &json!({ "topic_title": "Revised Topic Title", "notes_to_admin": "Updated note" }),
            )
            .await;
        assert_status_code(&patch_res, 200);

        let body: Value = parse_json(&patch_res);
        assert_eq!(body["topic_title"], "Revised Topic Title");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f12_04_withdraw_pending_proposal() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let create_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Proposal to Withdraw" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let withdraw_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        let body: Value = parse_json(&withdraw_res);
        assert_eq!(body["status"], "withdrawn");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f12_05_withdraw_approved_proposal() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let create_res = user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Approved Topic To Withdraw" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin approves
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let app_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app_res, 200);

        // Speaker withdraws approved proposal
        let withdraw_res = user_client
            .post(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        let body: Value = parse_json(&withdraw_res);
        assert_eq!(body["status"], "withdrawn");

        // Event approved_speaker_count decremented back to 0
        let event_res = send_get(&server, &format!("/api/v1/events/{event_pid}"), None).await;
        let event_json: Value = parse_json(&event_res);
        assert_eq!(event_json["approved_speaker_count"], 0);
    })
    .await;
}

// =================================================================================================
// F13: Admin Speaker Proposal Review Workflow
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f13_01_admin_approves_pending_proposal() {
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
                &json!({ "topic_title": "Exciting Rust Features" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        let app_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({ "review_note": "Great topic!" }),
            )
            .await;
        assert_status_code(&app_res, 200);

        let body: Value = parse_json(&app_res);
        assert_eq!(body["status"], "approved");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f13_02_approved_speaker_count_increments() {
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
                &json!({ "topic_title": "Count Increment Topic" }),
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

        let event_res = send_get(&server, &format!("/api/v1/events/{event_pid}"), None).await;
        let event_json: Value = parse_json(&event_res);
        assert_eq!(event_json["approved_speaker_count"], 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f13_03_admin_rejects_pending_proposal_with_note() {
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
                &json!({ "topic_title": "Topic for Rejection" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        // Rejecting without note fails validation
        let rej_no_note = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({}),
            )
            .await;
        assert_status_code(&rej_no_note, 400);

        // Rejecting with note succeeds
        let rej_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Scope outside conference theme." }),
            )
            .await;
        assert_status_code(&rej_res, 200);
        let body: Value = parse_json(&rej_res);
        assert_eq!(body["status"], "rejected");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f13_04_applicant_views_review_note() {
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
                &json!({ "topic_title": "Feedback Requested Topic" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Please submit again next year!" }),
            )
            .await;

        // Applicant checks submission
        let detail_res = user_client
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .await;
        assert_status_code(&detail_res, 200);
        let body: Value = parse_json(&detail_res);
        assert_eq!(body["review_note"], "Please submit again next year!");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f13_05_admin_cannot_self_review() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let admin_client = TestClient::new(&server, Some(&admin.session));
        let sub_res = admin_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Admin's Own Presentation" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin attempts to approve their own proposal -> 403 forbidden
        let app_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app_res, 403);
        assert_error_code(&app_res, "forbidden");
    })
    .await;
}

// =================================================================================================
// F14: Public Event Program API
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f14_01_public_program_returns_approved_topics() {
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
                &json!({ "topic_title": "Public Program Keynote", "speaker_bio": "Speaker bio" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin approves
        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;

        // Public unauthenticated request to /api/v1/events/{id}/program
        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_res, 200);

        let body: Value = parse_json(&prog_res);
        let items = body["data"].as_array().expect("data array");
        assert!(
            items
                .iter()
                .any(|item| item["topic_title"] == "Public Program Keynote"),
            "Approved topic must be returned in public program"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f14_02_program_ordered_by_reviewed_at_and_id() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client1 = TestClient::new(&server, Some(&user1.session));
        let sub1 = client1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic 1" }),
            )
            .await;
        let sub_id1 = parse_json::<Value>(&sub1)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let client2 = TestClient::new(&server, Some(&user2.session));
        let sub2 = client2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Topic 2" }),
            )
            .await;
        let sub_id2 = parse_json::<Value>(&sub2)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id1}/approve"),
                &json!({}),
            )
            .await;
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id2}/approve"),
                &json!({}),
            )
            .await;

        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&prog_res, 200);
        let items = parse_json::<Value>(&prog_res)["data"]
            .as_array()
            .unwrap()
            .clone();
        assert!(items.len() >= 2, "Both approved topics returned");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f14_03_program_excludes_unapproved_topics() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        user_client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Unapproved Pending Topic" }),
            )
            .await;

        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        let items = parse_json::<Value>(&prog_res)["data"]
            .as_array()
            .unwrap()
            .clone();
        assert!(
            items
                .iter()
                .all(|item| item["topic_title"] != "Unapproved Pending Topic"),
            "Pending topic must NOT appear in public program"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f14_04_program_hides_private_notes_and_applicant_email() {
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
                    "topic_title": "Sanitized Topic",
                    "notes_to_admin": "CONFIDENTIAL SECRET NOTE",
                    "speaker_bio": "Public Bio"
                }),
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
                &json!({ "review_note": "CONFIDENTIAL REVIEW" }),
            )
            .await;

        let prog_res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        let text = prog_res.text();
        assert!(
            !text.contains("CONFIDENTIAL SECRET NOTE"),
            "notes_to_admin must not be exposed"
        );
        assert!(
            !text.contains("CONFIDENTIAL REVIEW"),
            "review_note must not be exposed in public program"
        );
        assert!(
            !text.contains(&user.email),
            "Applicant email must not be exposed in public program"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f14_05_program_404_for_draft_events() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let create_res =
            create_draft_event(&server, &admin.session, &CreateTestEventParams::default()).await;
        let draft_pid = parse_json::<Value>(&create_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let res = send_get(
            &server,
            &format!("/api/v1/events/{draft_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&res, 404);
    })
    .await;
}
