//! Tier 2 Boundary & Corner Case Tests for Features 8 to 14 (Domain Model & Authorization Architecture).
//!
//! Covers:
//! - B8: Auth edge cases (5 tests)
//! - B9: Admin event management edge cases (5 tests)
//! - B10: Attendee registration boundary cases (5 tests)
//! - B11: Exclusivity edge cases (5 tests)
//! - B12: Speaker proposal self-management edge cases (5 tests)
//! - B13: Admin proposal review boundaries (5 tests)
//! - B14: Public program edge cases (5 tests)
//!
//! Total: 35 tests

use crate::common::{
    apply_and_approve, apply_pending, apply_registration, approve_registration, assert_error_code,
    assert_status_code, cancel_registration, create_draft_event, create_published_event,
    create_session_for_user, create_test_user, create_user, parse_json, registered_count, run_test,
    send_get, send_post, CreateTestEventParams, TestClient,
};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

// =================================================================================================
// B8: Auth edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b08_01_expired_session_cookie_rejected_401() {
    run_test(|server, ctx| async move {
        let (user, _) = create_user(&ctx, "user").await;
        let expired_session = create_session_for_user(&ctx, &user, 1).await;
        // Force expiry immediately in Postgres (keeping expires_at > created_at check intact).
        let exp_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE user_sessions SET created_at = now() - interval '2 hours', expires_at = now() - interval '1 minute' WHERE user_id = $1",
            vec![user.id.into()],
        );
        ctx.db.execute_raw(exp_stmt).await.expect("expire session");

        let client = TestClient::new(&server, Some(&expired_session));
        let res = client.get("/api/v1/me").await;
        assert_status_code(&res, 401);
        assert_error_code(&res, "unauthorized");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b08_02_malformed_session_cookie_and_bearer_rejected_401() {
    run_test(|server, _ctx| async move {
        let bad_cookie_res = server
            .get("/api/v1/me")
            .add_header("cookie", "eh_session=not-a-valid-session-secret")
            .await;
        assert_status_code(&bad_cookie_res, 401);
        assert_error_code(&bad_cookie_res, "unauthorized");

        // Legacy Authorization: Bearer must never authenticate anymore.
        let bearer_res = server
            .get("/api/v1/me")
            .authorization_bearer("eyMalFormatted.JwtTokenPayloadHeader.InvalidSignature123")
            .await;
        assert_status_code(&bearer_res, 401);
        assert_error_code(&bearer_res, "unauthorized");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b08_03_nonexistent_user_session_rejected_401() {
    run_test(|server, ctx| async move {
        let (user, session) = create_user(&ctx, "user").await;
        let del_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "DELETE FROM users WHERE id = $1",
            vec![user.id.into()],
        );
        ctx.db.execute_raw(del_stmt).await.expect("delete user");

        let client = TestClient::new(&server, Some(&session));
        let res = client.get("/api/v1/me").await;
        assert_status_code(&res, 401);
        assert_error_code(&res, "unauthorized");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b08_04_suspended_user_access_rejected() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        // Suspend user with status_reason satisfying ck_users_status_reason
        let suspend_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE users SET status = 'suspended', status_reason = 'Suspended for testing' WHERE id = $1",
            vec![user.id.into()],
        );
        ctx.db.execute_raw(suspend_stmt).await.expect("suspend user");

        let client = TestClient::new(&server, Some(&user.session));
        let res = client.get("/api/v1/me").await;
        let code = res.status_code().as_u16();
        assert!(
            code == 401 || code == 403,
            "Suspended user must be rejected with 401 or 403 (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b08_05_empty_session_cookie_rejected_401() {
    run_test(|server, _ctx| async move {
        let res = server
            .get("/api/v1/me")
            .add_header("cookie", "eh_session=")
            .await;
        assert_status_code(&res, 401);
        assert_error_code(&res, "unauthorized");
    })
    .await;
}

// =================================================================================================
// B9: Admin event management edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b09_01_create_event_empty_title_fails_validation_400() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let params = CreateTestEventParams::default().with_title("");
        let res = create_draft_event(&server, &admin.session, &params).await;
        assert_status_code(&res, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b09_02_create_event_starts_at_in_past_fails_validation_400() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let mut params = CreateTestEventParams::default();
        let past = Utc::now() - chrono::Duration::days(2);
        params.starts_at = past.to_rfc3339();
        params.ends_at = (past + chrono::Duration::hours(2)).to_rfc3339();

        let res = create_draft_event(&server, &admin.session, &params).await;
        assert_status_code(&res, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b09_03_create_event_zero_or_negative_capacity_fails_validation_400() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let params_zero = CreateTestEventParams::default().with_capacity(0);
        let res_zero = create_draft_event(&server, &admin.session, &params_zero).await;
        assert_status_code(&res_zero, 400);

        let params_neg = CreateTestEventParams::default().with_capacity(-10);
        let res_neg = create_draft_event(&server, &admin.session, &params_neg).await;
        assert_status_code(&res_neg, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b09_04_regular_user_cannot_create_event_403_forbidden() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));
        let params = CreateTestEventParams::default();
        let res = client.post("/api/v1/admin/events", &params).await;
        assert_status_code(&res, 403);
        assert_error_code(&res, "forbidden");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b09_05_regular_user_cannot_edit_event_403_forbidden() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let user_client = TestClient::new(&server, Some(&user.session));
        let update_body = json!({ "title": "Hacked Title" });
        let res = user_client
            .patch(&format!("/api/v1/admin/events/{event_pid}"), &update_body)
            .await;
        assert_status_code(&res, 403);
        assert_error_code(&res, "forbidden");
    })
    .await;
}

// =================================================================================================
// B10: Attendee registration boundary cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b10_01_registration_past_deadline_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let user_pending = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        // Reason validation boundary (`TC-APP-02`): missing/short reason rejected before deadline close
        let missing = send_post(
            &server,
            &format!("/api/v1/events/{event_pid}/registrations"),
            &json!({}),
            Some(&user.session),
        )
        .await;
        assert_status_code(&missing, 400);

        let too_short = send_post(
            &server,
            &format!("/api/v1/events/{event_pid}/registrations"),
            &json!({ "reason": "short" }),
            Some(&user.session),
        )
        .await;
        assert_status_code(&too_short, 400);
        assert_error_code(&too_short, "validation_failed");

        // Pre-deadline application can still be approved after registration_closes_at (< starts_at, Q54/TC-APP-20)
        let pending_id = apply_pending(&server, &event_pid, &user_pending.session).await;

        // Manually close registration in the past (while starts_at stays in future)
        let past = Utc::now() - chrono::Duration::hours(1);
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET registration_closes_at = $1, speaker_application_closes_at = LEAST(speaker_application_closes_at, $1) WHERE pid = $2",
            vec![past.into(), Uuid::parse_str(&event_pid).unwrap().into()],
        );
        ctx.db
            .execute_raw(update_stmt)
            .await
            .expect("close registration");

        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 409);
        assert_error_code(&reg_res, "event_not_open_for_registration");

        let late_app = approve_registration(&server, &pending_id, &admin.session).await;
        assert_status_code(&late_app, 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b10_02_registration_when_target_reached_still_creates_pending() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;

        // Event with capacity = 1
        let params = CreateTestEventParams::default().with_capacity(1);
        let (event_pid, _) = create_published_event(&server, &admin.session, &params).await;

        // User 1 applies and is approved -> capacity 1/1 reached
        let _reg1 = apply_and_approve(&server, &event_pid, &user1.session, &admin.session).await;
        assert_eq!(registered_count(&ctx, &event_pid).await, 1);

        // User 2 still applies when the target is already reached -> 201 pending (no capacity check)
        let _reg2 = apply_pending(&server, &event_pid, &user2.session).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b10_03_duplicate_registration_returns_409_already_registered() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // First application -> 201 pending
        let reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // Second application while pending -> 409 already_applied (`TC-APP-16`)
        let dup_pending = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&dup_pending, 409);
        assert_error_code(&dup_pending, "already_applied");

        // Admin approves -> registered; duplicate attempt -> 409 already_registered
        let app_res = approve_registration(&server, &reg_id, &admin.session).await;
        assert_status_code(&app_res, 200);

        let reg2 = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg2, 409);
        assert_error_code(&reg2, "already_registered");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b10_04_cancellation_allowed_past_old_deadline_until_start() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        // User 1 gets approved (`registered`), User 2 stays `pending`
        let reg_id = apply_and_approve(&server, &event_pid, &user.session, &admin.session).await;
        let pending_id = apply_pending(&server, &event_pid, &user2.session).await;

        // Curated flow: a registered attendee may cancel until `starts_at` (there is no cancellation deadline)
        let cancel_res = cancel_registration(&server, &reg_id, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // Withdraw a pending application before starts_at -> 200 OK (Q58)
        let withdraw_res = cancel_registration(&server, &pending_id, &user2.session).await;
        assert_status_code(&withdraw_res, 200);

        // Pending withdrawal after starts_at -> 409 withdrawal_window_closed (`TC-APP-19`)
        let user3 = create_test_user(&ctx, "user").await;
        let pending_id3 = apply_pending(&server, &event_pid, &user3.session).await;
        let past_start_ts = Utc::now() - chrono::Duration::minutes(30);
        let earlier_deadline = past_start_ts - chrono::Duration::hours(1);
        let past_start = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET starts_at = $1, ends_at = $2, registration_closes_at = $3, speaker_application_closes_at = $3, speaker_materials_closes_at = $3 WHERE pid = $4",
            vec![
                past_start_ts.into(),
                (Utc::now() + chrono::Duration::hours(2)).into(),
                earlier_deadline.into(),
                Uuid::parse_str(&event_pid).unwrap().into(),
            ],
        );
        ctx.db
            .execute_raw(past_start)
            .await
            .expect("move starts_at to past");

        let late_withdraw = cancel_registration(&server, &pending_id3, &user3.session).await;
        assert_status_code(&late_withdraw, 409);
        assert_error_code(&late_withdraw, "withdrawal_window_closed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b10_05_cancelled_registration_can_be_reactivated() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // 1. Apply + Approve -> registered
        let reg_id = apply_and_approve(&server, &event_pid, &user.session, &admin.session).await;

        // 2. Cancel
        let cancel_res = cancel_registration(&server, &reg_id, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // 3. Re-apply in v1.4 -> 201 pending with a NEW participation ID (no silent reactivation)
        let reapply_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reapply_res, 201);
        let new_reg_json: Value = parse_json(&reapply_res);
        assert_eq!(new_reg_json["status"], "pending");
        assert_ne!(new_reg_json["id"].as_str(), Some(reg_id.as_str()));
    })
    .await;
}

// =================================================================================================
// B11: Exclusivity edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b11_01_pending_speaker_proposal_does_not_block_attendee_application() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // User submits speaker proposal
        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Active Speaker Talk" }),
            )
            .await;
        assert_status_code(&sub_res, 201);

        // A pending speaker proposal does not block an attendee application (independent rows)
        let _reg_id = apply_pending(&server, &event_pid, &user.session).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b11_02_active_attendee_can_submit_speaker_proposal() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // User applies as attendee (`pending` is active)
        let _reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // An active attendee application does not block an independent speaker proposal.
        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Conflicting Proposal" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b11_03_rejected_speaker_can_register_as_attendee() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // 1. Submit proposal
        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Talk to Reject" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. Admin rejects proposal
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let reject_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Scope too broad for this event." }),
            )
            .await;
        assert_status_code(&reject_res, 200);

        // 3. User applies as attendee -> 201 OK (pending)
        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);
        assert_eq!(parse_json::<Value>(&reg_res)["status"], "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b11_04_withdrawn_speaker_can_register_as_attendee() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // 1. Submit proposal
        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Talk to Withdraw" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. Withdraw proposal
        let withdraw_res = client
            .post::<Value>(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 200);

        // 3. Apply as attendee -> 201 OK (pending)
        let reg_res = apply_registration(&server, &event_pid, &user.session).await;
        assert_status_code(&reg_res, 201);
        assert_eq!(parse_json::<Value>(&reg_res)["status"], "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b11_05_cancelled_attendee_can_submit_speaker_proposal() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // 1. Apply as attendee
        let reg_id = apply_pending(&server, &event_pid, &user.session).await;

        // 2. Withdraw/cancel registration
        let cancel_res = cancel_registration(&server, &reg_id, &user.session).await;
        assert_status_code(&cancel_res, 200);

        // 3. Submit speaker proposal -> 201 OK
        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Converted Attendee Talk" }),
            )
            .await;
        assert_status_code(&sub_res, 201);
    })
    .await;
}

// =================================================================================================
// B12: Speaker proposal self-management edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b12_01_proposal_past_speaker_application_closes_at_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // Expire speaker_application_closes_at
        let past = Utc::now() - chrono::Duration::hours(1);
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET speaker_application_closes_at = $1 WHERE pid = $2",
            vec![past.into(), Uuid::parse_str(&event_pid).unwrap().into()],
        );
        ctx.db
            .execute_raw(update_stmt)
            .await
            .expect("close speaker applications");

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Late Application" }),
            )
            .await;
        assert_status_code(&sub_res, 409);
        assert_error_code(&sub_res, "event_not_open_for_speaker_applications");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b12_02_proposal_when_speaker_applications_disabled_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // Disable speaker applications
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET speaker_applications_enabled = false WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        ctx.db
            .execute_raw(update_stmt)
            .await
            .expect("disable speaker applications");

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Disabled Application" }),
            )
            .await;
        assert_status_code(&sub_res, 409);
        assert_error_code(&sub_res, "event_not_open_for_speaker_applications");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b12_03_edit_proposal_after_approval_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Proposal to Approve" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin approves
        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;

        // User attempts edit -> 409 submission_not_pending
        let edit_res = client
            .patch(
                &format!("/api/v1/me/speaker-submissions/{sub_id}"),
                &json!({ "topic_title": "Edited Title Post Approval" }),
            )
            .await;
        assert_status_code(&edit_res, 409);
        assert_error_code(&edit_res, "submission_not_pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b12_04_edit_proposal_after_rejection_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Proposal to Reject" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin rejects
        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Rejection note" }),
            )
            .await;

        // User attempts edit -> 409 submission_not_pending
        let edit_res = client
            .patch(
                &format!("/api/v1/me/speaker-submissions/{sub_id}"),
                &json!({ "topic_title": "Edited Title Post Rejection" }),
            )
            .await;
        assert_status_code(&edit_res, 409);
        assert_error_code(&edit_res, "submission_not_pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b12_05_withdraw_rejected_proposal_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Talk for Withdraw Test" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin rejects
        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Not fitting the schedule." }),
            )
            .await;

        // User attempts to withdraw rejected proposal -> 409 submission_not_pending
        let withdraw_res = client
            .post::<Value>(
                &format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"),
                &json!({}),
            )
            .await;
        assert_status_code(&withdraw_res, 409);
        assert_error_code(&withdraw_res, "submission_not_pending");
    })
    .await;
}

// =================================================================================================
// B13: Admin proposal review boundaries (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b13_01_admin_self_review_approval_fails_403() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // Admin submits proposal
        let client = TestClient::new(&server, Some(&admin.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Admin Own Talk" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin attempts to approve own proposal -> 403 forbidden
        let approve_res = client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&approve_res, 403);
        assert_error_code(&approve_res, "forbidden");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b13_02_admin_self_review_rejection_fails_403() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&admin.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Admin Self Reject Talk" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin attempts to reject own proposal -> 403 forbidden
        let reject_res = client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": "Self rejecting" }),
            )
            .await;
        assert_status_code(&reject_res, 403);
        assert_error_code(&reject_res, "forbidden");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b13_03_rejection_without_review_note_fails_400() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Proposal for Missing Note Test" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin attempts reject without review_note -> 400 validation_failed
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let reject_res = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({}),
            )
            .await;
        assert_status_code(&reject_res, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b13_04_rejection_with_note_exceeding_1000_chars_fails_400() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let client = TestClient::new(&server, Some(&user.session));
        let sub_res = client
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Proposal for Long Note Test" }),
            )
            .await;
        let sub_id = parse_json::<Value>(&sub_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Note of 1001 chars (>1000)
        let long_note = "n".repeat(1001);
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let reject_res = admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
                &json!({ "review_note": long_note }),
            )
            .await;
        assert_status_code(&reject_res, 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b13_05_approve_when_max_speakers_reached_fails_409() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;

        // Event with max_speakers = 1
        let params = CreateTestEventParams::default().with_max_speakers(Some(1));
        let (event_pid, _) = create_published_event(&server, &admin.session, &params).await;

        // User 1 submits and is approved
        let client1 = TestClient::new(&server, Some(&user1.session));
        let sub1 = client1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "First Speaker" }),
            )
            .await;
        let sub1_id = parse_json::<Value>(&sub1)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        let app1 = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub1_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app1, 200);

        // User 2 submits proposal
        let client2 = TestClient::new(&server, Some(&user2.session));
        let sub2 = client2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Second Speaker" }),
            )
            .await;
        let sub2_id = parse_json::<Value>(&sub2)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin sees an advisory warning, then confirms the over-limit approval.
        let app2 = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub2_id}/approve"),
                &json!({}),
            )
            .await;
        assert_status_code(&app2, 409);
        assert_error_code(&app2, "confirmation_required");
        let app2_confirmed = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/speaker-submissions/{sub2_id}/approve"),
                &json!({ "confirm_over_limit": true }),
            )
            .await;
        assert_status_code(&app2_confirmed, 200);
    })
    .await;
}

// =================================================================================================
// B14: Public program edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b14_01_draft_event_program_returns_404() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let draft_res =
            create_draft_event(&server, &admin.session, &CreateTestEventParams::default()).await;
        assert_status_code(&draft_res, 201);
        let event_pid = parse_json::<Value>(&draft_res)["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Unauthenticated request to draft event program -> 404 not_found
        let res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&res, 404);
        assert_error_code(&res, "not_found");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b14_02_event_with_zero_approved_speakers_returns_empty_list() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&res, 200);
        let body: Value = parse_json(&res);
        // Expect empty array or list response with 0 items
        if let Some(items) = body.as_array() {
            assert_eq!(items.len(), 0);
        } else if let Some(items) = body["items"].as_array() {
            assert_eq!(items.len(), 0);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b14_03_pending_and_rejected_topics_excluded_from_program() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // User 1 submits pending proposal
        let client1 = TestClient::new(&server, Some(&user1.session));
        client1
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Pending Hidden Talk" }),
            )
            .await;

        // User 2 submits proposal, admin rejects it
        let client2 = TestClient::new(&server, Some(&user2.session));
        let sub2 = client2
            .post(
                &format!("/api/v1/events/{event_pid}/speaker-submissions"),
                &json!({ "topic_title": "Rejected Hidden Talk" }),
            )
            .await;
        let sub2_id = parse_json::<Value>(&sub2)["id"]
            .as_str()
            .unwrap()
            .to_string();

        let admin_client = TestClient::new(&server, Some(&admin.session));
        admin_client
            .post(
                &format!("/api/v1/admin/speaker-submissions/{sub2_id}/reject"),
                &json!({ "review_note": "Rejection note" }),
            )
            .await;

        // Public program should show neither talk
        let res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program"),
            None,
        )
        .await;
        assert_status_code(&res, 200);
        let text = res.text();
        assert!(
            !text.contains("Pending Hidden Talk"),
            "Pending topics must NOT appear in public program"
        );
        assert!(
            !text.contains("Rejected Hidden Talk"),
            "Rejected topics must NOT appear in public program"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b14_04_pagination_page_zero_or_negative_handled() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let res_zero = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program?page=0"),
            None,
        )
        .await;
        let code = res_zero.status_code().as_u16();
        assert!(
            code == 200 || code == 400,
            "page=0 should either be normalized or return 400 (got {code})"
        );

        let res_neg = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program?page=-1"),
            None,
        )
        .await;
        let code_neg = res_neg.status_code().as_u16();
        assert!(
            code_neg == 200 || code_neg == 400,
            "page=-1 should either be normalized or return 400 (got {code_neg})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b14_05_pagination_excessive_page_size_clamped_or_handled() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let res = send_get(
            &server,
            &format!("/api/v1/events/{event_pid}/program?page_size=10000"),
            None,
        )
        .await;
        let code = res.status_code().as_u16();
        assert!(
            code == 200 || code == 400,
            "Excessive page_size should either be clamped or return 400 (got {code})"
        );
    })
    .await;
}
