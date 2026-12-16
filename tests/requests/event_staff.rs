//! Integration tests for Scoped Event Staff Roles (`Finding 23`, `API-118..121`, `API-15`, `API-33`).

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{
            admin_audit_logs, event_feedbacks, event_participations, event_staff_assignments,
            event_tickets, speaker_submissions,
        },
        events::EventStatus,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row as event_row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const BOGUS_TICKET: &str = "00000000000000000000";

#[allow(clippy::too_many_arguments)]
async fn issue_ticket_for_attendee(
    request: &axum_test::TestServer,
    admin_session: &TestSession,
    user_session: &TestSession,
    user_id: i64,
    event_pid: &str,
    event_id: i64,
    db: &sea_orm::DatabaseConnection,
) -> (String, String) {
    let reg_res = request
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(user_session)
        .json(&json!({
            "reason": "Attending the community event and participating in workshops."
        }))
        .await;
    assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
    let reg_pid = reg_res.json::<Value>()["id"].as_str().unwrap().to_string();

    let app_res = request
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(app_res.status_code(), 200, "{}", app_res.text());

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let ticket = event_tickets::Entity::find()
        .filter(event_tickets::Column::ParticipationId.eq(part.id))
        .one(db)
        .await
        .unwrap()
        .expect("issued ticket");
    (reg_pid, ticket.ticket_code)
}

#[tokio::test]
#[serial]
async fn api118_120_121_staff_lifecycle_limits_audit_logs_and_api33_retirement() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "staff-boss@example.test").await;
        let second_admin = create_admin(&ctx, "staff-second-admin@example.test").await;
        let vol_a = create_user(&ctx, "vol.upper@example.test", TEST_PASSWORD, true).await;
        let vol_b = create_user(&ctx, "vol-b@example.test", TEST_PASSWORD, true).await;
        let unverified =
            create_user(&ctx, "unverified-staff@example.test", TEST_PASSWORD, true).await;
        let suspended = create_user(&ctx, "suspended-staff@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'Suspended in staff test', status_changed_at = now() WHERE id = $1",
            vec![suspended.id.into()],
        )
        .await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let vol_a_token = login(&request, &vol_a.email, TEST_PASSWORD).await;
        let vol_b_token = login(&request, &vol_b.email, TEST_PASSWORD).await;
        let unverified_token = login(&request, &unverified.email, TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users \
                SET email_verified_at = NULL, \
                    email_ownership_verified_at = NULL, \
                    account_verification_method = NULL \
              WHERE id = $1",
            vec![unverified.id.into()],
        )
        .await;
        let draft_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Draft.as_str(),
            &[("location_type", "'online'"), ("online_url", "'https://meet.example.test/secret'")],
        )
        .await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[("location_type", "'hybrid'"), ("online_url", "'https://meet.example.test/hybrid-secret'")],
        )
        .await;
        let cancelled_pid =
            insert_event(&ctx, admin.id, EventStatus::Cancelled.as_str(), &[]).await;

        // 1. Non-Admin (and co_organizer) cannot access API-118..120 (403).
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&vol_a_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&vol_a_token)
                .json(&json!({ "user_id": vol_b.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            403
        );

        // 2. API-119 input & target validation.
        let both_ids = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "email": vol_a.email, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(both_ids.status_code(), 400);

        let bad_role = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "staff_role": "super_admin" }))
            .await;
        assert_eq!(bad_role.status_code(), 400);

        let unknown_user = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "email": "nobody@example.test", "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(unknown_user.status_code(), 404);
        assert_eq!(unknown_user.json::<Value>()["error"], "user_not_found");

        for (payload, expected_reason) in [
            (
                json!({ "user_id": suspended.pid, "staff_role": "check_in_staff" }),
                "not_active",
            ),
            (
                json!({ "user_id": unverified.pid, "staff_role": "check_in_staff" }),
                "email_not_verified",
            ),
            (
                json!({ "user_id": second_admin.pid, "staff_role": "co_organizer" }),
                "already_global_admin",
            ),
        ] {
            let res = request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_token)
                .json(&payload)
                .await;
            assert_eq!(res.status_code(), 409, "{expected_reason}: {}", res.text());
            let body: Value = res.json();
            assert_eq!(body["error"], "staff_user_ineligible");
            assert_eq!(body["errors"]["reason"], expected_reason);
        }

        let on_cancelled = request
            .post(&format!("/api/v1/admin/events/{cancelled_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(on_cancelled.status_code(), 409);
        assert_eq!(
            on_cancelled.json::<Value>()["error"],
            "invalid_state_transition"
        );

        // 3. Assign by case-insensitive email (201) -> idempotent repeat (200) -> upgrade to co_organizer (200).
        let create_a = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "email": "  vol.upper@EXAMPLE.TEST  ", "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(create_a.status_code(), 201, "{}", create_a.text());
        let create_body: Value = create_a.json();
        assert_eq!(create_body["staff_role"], "check_in_staff");
        assert_eq!(create_body["status"], "active");
        assert_eq!(create_body["is_currently_eligible"], true);
        let assign_a_pid = create_body["id"].as_str().unwrap().to_string();

        let idempotent_a = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(idempotent_a.status_code(), 200);

        // Assign vol_b as check_in_staff, vol_a upgraded to co_organizer.
        let upgrade_a = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(upgrade_a.status_code(), 200);
        assert_eq!(upgrade_a.json::<Value>()["staff_role"], "co_organizer");

        let create_b = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_b.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(create_b.status_code(), 201);
        let assign_b_pid = create_b.json::<Value>()["id"].as_str().unwrap().to_string();

        // Co-organizer STILL gets 403 on API-118..120.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&vol_a_token)
                .await
                .status_code(),
            403
        );

        // 4. Draft assignment is allowed for Admin, hidden from API-121 and API-15 until published.
        let draft_assign = request
            .post(&format!("/api/v1/admin/events/{draft_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_a.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(draft_assign.status_code(), 201);
        let draft_assign_pid = draft_assign.json::<Value>()["id"].as_str().unwrap().to_string();
        let draft_list = request
            .get(&format!("/api/v1/admin/events/{draft_pid}/staff"))
            .with_session(&admin_token)
            .await;
        assert_eq!(draft_list.status_code(), 200);
        assert_eq!(draft_list.json::<Value>()["data"][0]["ineligible_reason"], "event_is_draft");

        // 5. API-121 returns only published non-draft assignments, zero `online_url` anywhere.
        let my_a = request
            .get("/api/v1/me/staff-events")
            .with_session(&vol_a_token)
            .await;
        assert_eq!(my_a.status_code(), 200, "{}", my_a.text());
        assert!(!my_a.text().contains("online_url"));
        assert!(!my_a.text().contains("hybrid-secret"));
        let my_a_body: Value = my_a.json();
        assert_eq!(my_a_body["meta"]["total_items"], 1);
        assert_eq!(my_a_body["data"][0]["id"], pub_pid);
        assert_eq!(my_a_body["data"][0]["staff_role"], "co_organizer");
        assert!(my_a_body["data"][0]["pending_application_count"].is_number());

        let my_b = request
            .get("/api/v1/me/staff-events")
            .with_session(&vol_b_token)
            .await;
        assert_eq!(my_b.status_code(), 200);
        assert_eq!(my_b.json::<Value>()["data"][0]["staff_role"], "check_in_staff");
        assert!(my_b.json::<Value>()["data"][0]["pending_application_count"].is_null());

        let my_unverified = request
            .get("/api/v1/me/staff-events")
            .with_session(&unverified_token)
            .await;
        assert_eq!(my_unverified.status_code(), 200);
        assert_eq!(my_unverified.json::<Value>()["data"], json!([]));

        // 6. API-15 ViewerView.staff_role without online_url or can_manage.
        let ev_view_a = request
            .get(&format!("/api/v1/events/{pub_pid}"))
            .with_session(&vol_a_token)
            .await;
        assert_eq!(ev_view_a.status_code(), 200);
        let ev_body_a: Value = ev_view_a.json();
        assert_eq!(ev_body_a["viewer"]["staff_role"], "co_organizer");
        assert_eq!(ev_body_a["viewer"]["can_manage"], false);
        assert!(ev_body_a["location"]["online_url"].is_null());

        // 7. API-120 revoke (200 + idempotent repeat) & re-assign (201) + audit logs.
        let rev_b = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff/{assign_b_pid}/revoke"))
            .with_session(&admin_token)
            .json(&json!({}))
            .await;
        assert_eq!(rev_b.status_code(), 200);
        assert_eq!(rev_b.json::<Value>()["status"], "revoked");
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff/{assign_b_pid}/revoke"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );
        // Re-assign creates a fresh active row while preserving revoked history in API-118.
        let reassign_b = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": vol_b.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(reassign_b.status_code(), 201);

        let list_all = request
            .get(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .await;
        assert_eq!(list_all.status_code(), 200);
        let list_body: Value = list_all.json();
        assert_eq!(list_body["summary"]["active_co_organizers"], 2);
        assert_eq!(list_body["summary"]["active_check_in_staff"], 0);
        assert_eq!(list_body["summary"]["revoked"], 1);
        assert_eq!(list_body["meta"]["total_items"], 3);

        let audits = admin_audit_logs::Entity::find().all(&ctx.db).await.unwrap();
        assert!(audits.iter().any(|a| a.action == "event.staff_assigned"));
        assert!(audits.iter().any(|a| a.action == "event.staff_revoked"));
        for audit in audits {
            let meta_str = audit.metadata.to_string();
            assert!(!meta_str.contains("example.test"));
            assert!(!meta_str.contains("secret"));
        }

        // 8. API-119 StaffLimitReached (50 max) check.
        // Event already has 2 active rows; add 48 more via SQL to hit 50, then expect 409 on #51.
        let pub_ev = event_row(&ctx, &pub_pid).await;
        for idx in 0..48 {
            let extra = create_user(&ctx, &format!("cap-staff-{idx}@example.test"), TEST_PASSWORD, true).await;
            event_staff_assignments::ActiveModel {
                pid: Set(Uuid::new_v4()),
                event_id: Set(Some(pub_ev.id)),
                event_pid: Set(pub_ev.pid),
                user_id: Set(extra.id),
                staff_role: Set("check_in_staff".to_string()),
                status: Set("active".to_string()),
                granted_by: Set(admin.id),
                ..Default::default()
            }
            .insert(&ctx.db)
            .await
            .unwrap();
        }
        let extra_51 = create_user(&ctx, "cap-staff-51@example.test", TEST_PASSWORD, true).await;
        let limit_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": extra_51.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(limit_res.status_code(), 409, "{}", limit_res.text());
        assert_eq!(limit_res.json::<Value>()["error"], "staff_limit_reached");
        assert_eq!(limit_res.json::<Value>()["errors"]["limit"], 50);

        // 9. API-33 delete retires draft assignments cleanly with event_id = NULL and preserved event_pid.
        let del_res = request
            .delete(&format!("/api/v1/admin/events/{draft_pid}"))
            .with_session(&admin_token)
            .await;
        assert_eq!(del_res.status_code(), 204);
        let retired_row = event_staff_assignments::Entity::find()
            .filter(event_staff_assignments::Column::Pid.eq(Uuid::parse_str(&draft_assign_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("historical staff row kept after event delete");
        assert_eq!(retired_row.status, "revoked");
        assert!(retired_row.event_id.is_none());
        assert_eq!(retired_row.event_pid.to_string(), draft_pid);
        assert!(retired_row.revoked_by.is_some());
        assert!(retired_row.revoked_at.is_some());
        let _ = assign_a_pid;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn scoped_check_in_self_block_and_no_ticket_oracle_and_mfa_parity() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ci-boss@example.test").await;
        let staff_ci = create_user(&ctx, "ci-vol@example.test", TEST_PASSWORD, true).await;
        let attendee = create_user(&ctx, "ci-att@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "ci-other@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let staff_token = login(&request, &staff_ci.email, TEST_PASSWORD).await;
        let att_token = login(&request, &attendee.email, TEST_PASSWORD).await;
        let other_token = login(&request, &other.email, TEST_PASSWORD).await;

        let window_overrides = [
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '3 hours'"),
        ];
        let ev_a_pid =
            insert_event(&ctx, admin.id, EventStatus::Published.as_str(), &window_overrides).await;
        let ev_b_pid =
            insert_event(&ctx, admin.id, EventStatus::Published.as_str(), &window_overrides).await;
        let draft_pid =
            insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &window_overrides).await;
        let ev_a = event_row(&ctx, &ev_a_pid).await;
        let ev_b = event_row(&ctx, &ev_b_pid).await;

        // Assign staff_ci as check_in_staff ONLY on Event A.
        let assign_res = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "user_id": staff_ci.pid, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(assign_res.status_code(), 201);
        let assign_pid = assign_res.json::<Value>()["id"].as_str().unwrap().to_string();

        // Issue tickets for attendee, staff_ci on Event A, and attendee on Event B.
        let (_, att_code_a) = issue_ticket_for_attendee(
            &request,
            &admin_token,
            &att_token,
            attendee.id,
            &ev_a_pid,
            ev_a.id,
            &ctx.db,
        )
        .await;
        let (_, self_code_a) = issue_ticket_for_attendee(
            &request,
            &admin_token,
            &staff_token,
            staff_ci.id,
            &ev_a_pid,
            ev_a.id,
            &ctx.db,
        )
        .await;
        let (_, att_code_b) = issue_ticket_for_attendee(
            &request,
            &admin_token,
            &att_token,
            attendee.id,
            &ev_b_pid,
            ev_b.id,
            &ctx.db,
        )
        .await;

        // Unassigned user / cross-event bogus ticket check: MUST return 403 forbidden, never 404 ticket_not_found.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
                .with_session(&other_token)
                .json(&json!({ "method": "manual", "ticket_id": att_code_a }))
                .await
                .status_code(),
            403
        );
        let oracle_res = request
            .post(&format!("/api/v1/admin/events/{ev_b_pid}/check-ins"))
            .with_session(&staff_token)
            .json(&json!({ "method": "manual", "ticket_id": BOGUS_TICKET }))
            .await;
        assert_eq!(oracle_res.status_code(), 403, "{}", oracle_res.text());
        let cross_ev_ticket = request
            .post(&format!("/api/v1/admin/events/{ev_b_pid}/check-ins"))
            .with_session(&staff_token)
            .json(&json!({ "method": "manual", "ticket_id": att_code_b }))
            .await;
        assert_eq!(cross_ev_ticket.status_code(), 403);
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_b_pid}/check-ins"))
                .with_session(&staff_token)
                .await
                .status_code(),
            403
        );

        // Draft event stays hidden (404) from non-Admin even if assigned on draft.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{draft_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": staff_ci.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{draft_pid}/check-ins"))
                .with_session(&staff_token)
                .await
                .status_code(),
            404
        );

        // Self-check-in by check_in_staff MUST return 403 cannot_check_in_own_ticket!
        let self_ci = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&staff_token)
            .json(&json!({ "method": "manual", "ticket_id": self_code_a }))
            .await;
        assert_eq!(self_ci.status_code(), 403, "{}", self_ci.text());
        assert_eq!(self_ci.json::<Value>()["error"], "cannot_check_in_own_ticket");

        // Global Admin CAN check in another holder or check in staff_ci's ticket.
        let ok_ci = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&staff_token)
            .json(&json!({ "method": "manual", "ticket_id": att_code_a }))
            .await;
        assert_eq!(ok_ci.status_code(), 201, "{}", ok_ci.text());
        let hist = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&staff_token)
            .await;
        assert_eq!(hist.status_code(), 200);
        assert!(!hist.text().contains("@example.test"));

        // Global Admin checks in staff_ci's own ticket (201).
        let admin_ci_staff = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": self_code_a }))
            .await;
        assert_eq!(admin_ci_staff.status_code(), 201);

        // Revocation immediately blocks API-71 & API-72 (403).
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff/{assign_pid}/revoke"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
                .with_session(&staff_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
                .with_session(&staff_token)
                .json(&json!({ "method": "manual", "ticket_id": BOGUS_TICKET }))
                .await
                .status_code(),
            403
        );

        // Wave 3 MFA parity on StaffOrAdmin: enabling require_mfa_for_admins blocks un-enrolled Admin.
        execute(
            &ctx,
            "INSERT INTO email_ownership_policies \
             (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails, require_mfa_for_admins) \
             VALUES (1, true, true, true) \
             ON CONFLICT (id) DO UPDATE SET require_mfa_for_admins = true",
            vec![],
        )
        .await;

        let mfa_block = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/check-ins"))
            .with_session(&admin_token)
            .await;
        assert_eq!(mfa_block.status_code(), 403, "{}", mfa_block.text());
        assert_eq!(mfa_block.json::<Value>()["error"], "admin_mfa_enrollment_required");
        let _ = reload(&ctx, admin.id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn scoped_co_organizer_matrix_cross_event_isolation_and_self_review_guards() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "co-boss@example.test").await;
        let co_org = create_user(&ctx, "co-org@example.test", TEST_PASSWORD, true).await;
        let co_org_spk = create_user(&ctx, "co-org-spk@example.test", TEST_PASSWORD, true).await;
        let check_in = create_user(&ctx, "co-ci@example.test", TEST_PASSWORD, true).await;
        let plain = create_user(&ctx, "co-plain@example.test", TEST_PASSWORD, true).await;
        let applicant = create_user(&ctx, "co-applicant@example.test", TEST_PASSWORD, true).await;
        let spk_a = create_user(&ctx, "co-spk@example.test", TEST_PASSWORD, true).await;
        let wait_user = create_user(&ctx, "co-waitlist@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_token = login(&request, &co_org.email, TEST_PASSWORD).await;
        let co_spk_token = login(&request, &co_org_spk.email, TEST_PASSWORD).await;
        let ci_token = login(&request, &check_in.email, TEST_PASSWORD).await;
        let plain_token = login(&request, &plain.email, TEST_PASSWORD).await;
        let app_token = login(&request, &applicant.email, TEST_PASSWORD).await;
        let spk_token = login(&request, &spk_a.email, TEST_PASSWORD).await;
        let wait_token = login(&request, &wait_user.email, TEST_PASSWORD).await;

        let draft_unused_ = (
            admin_token,
            co_token,
            co_spk_token,
            ci_token,
            plain_token,
            app_token,
            spk_token,
            wait_token,
        );
        let (
            admin_token,
            co_token,
            co_spk_token,
            ci_token,
            plain_token,
            app_token,
            spk_token,
            wait_token,
        ) = draft_unused_;

        let ev_a_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("capacity", "1"),
                ("starts_at", "now() + interval '1 day'"),
                ("ends_at", "now() + interval '2 days'"),
            ],
        )
        .await;
        let ev_b_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("capacity", "5"),
                ("starts_at", "now() + interval '1 day'"),
                ("ends_at", "now() + interval '2 days'"),
            ],
        )
        .await;
        let ev_a = event_row(&ctx, &ev_a_pid).await;

        // Assign co_org, co_org_spk (co_organizer), and check_in (check_in_staff) on Event A only.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": co_org_spk.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": check_in.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        // Seed Event A applications: pending by applicant & co_org (for self-review check), speaker by applicant & co_org.
        let reg_a_app = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .with_session(&app_token)
            .json(&json!({ "reason": "Excited to join Event A as attendee!" }))
            .await;
        assert_eq!(reg_a_app.status_code(), 201);
        let reg_a_app_pid = reg_a_app.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let reg_a_self = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .with_session(&co_token)
            .json(&json!({ "reason": "Co-organizer also registered to test self-review." }))
            .await;
        assert_eq!(reg_a_self.status_code(), 201);
        let reg_a_self_pid = reg_a_self.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Seed second pending application on Event A for CoOrganizer approval testing.
        let wait_res = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .with_session(&wait_token)
            .json(&json!({ "reason": "Second pending application for Event A approval testing." }))
            .await;
        assert_eq!(wait_res.status_code(), 201, "{}", wait_res.text());
        let wait_a_pid = wait_res.json::<Value>()["id"].as_str().unwrap().to_string();
        let _ = ev_a.id;

        // Seed speaker submission on Event A (for API-38..41/73) and Event B (cross-event isolation).
        let sub_a_res = request
            .post(&format!("/api/v1/events/{ev_a_pid}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({ "topic_title": "Rust Zero-Copy Networking Talk" }))
            .await;
        assert_eq!(sub_a_res.status_code(), 201, "{}", sub_a_res.text());
        let sub_a_pid = sub_a_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub_a_self_res = request
            .post(&format!("/api/v1/events/{ev_a_pid}/speaker-submissions"))
            .with_session(&co_spk_token)
            .json(&json!({ "topic_title": "Co-org Own Talk Submission" }))
            .await;
        assert_eq!(
            sub_a_self_res.status_code(),
            201,
            "{}",
            sub_a_self_res.text()
        );
        let sub_a_self_pid = sub_a_self_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let reg_b_res = request
            .post(&format!("/api/v1/events/{ev_b_pid}/registrations"))
            .with_session(&app_token)
            .json(&json!({ "reason": "Event B registration isolated from Event A." }))
            .await;
        assert_eq!(reg_b_res.status_code(), 201);
        let reg_b_pid = reg_b_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub_b_res = request
            .post(&format!("/api/v1/events/{ev_b_pid}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({ "topic_title": "Event B Talk Isolated" }))
            .await;
        assert_eq!(sub_b_res.status_code(), 201);
        let sub_b_pid = sub_b_res.json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 1. CheckInStaff & plain user get 403 on every organizer endpoint.
        for sess in [&plain_token, &ci_token] {
            for path in [
                "/api/v1/admin/registrations",
                "/api/v1/admin/speaker-submissions",
                &format!("/api/v1/admin/events/{ev_a_pid}/registrations"),
                &format!("/api/v1/admin/registrations/{reg_a_app_pid}"),
                &format!("/api/v1/admin/speaker-submissions/{sub_a_pid}"),
                &format!("/api/v1/admin/events/{ev_a_pid}/feedback-summary"),
                &format!("/api/v1/admin/events/{ev_a_pid}/feedback"),
            ] {
                assert_eq!(
                    request.get(path).with_session(sess).await.status_code(),
                    403,
                    "GET {path}"
                );
            }
            for path in [
                format!("/api/v1/admin/registrations/{reg_a_app_pid}/approve"),
                format!("/api/v1/admin/registrations/{wait_a_pid}/approve"),
                format!("/api/v1/admin/speaker-submissions/{sub_a_pid}/approve"),
            ] {
                assert_eq!(
                    request
                        .post(&path)
                        .with_session(sess)
                        .json(&json!({}))
                        .await
                        .status_code(),
                    403,
                    "POST {path}"
                );
            }
        }

        // 2. CoOrganizer omitting ?event_id= on cross-event lists gets 400 event_id_required; Event B -> 403; Event A -> 200.
        for list_path in [
            "/api/v1/admin/registrations",
            "/api/v1/admin/speaker-submissions",
        ] {
            let missing = request.get(list_path).with_session(&co_token).await;
            assert_eq!(
                missing.status_code(),
                400,
                "{list_path}: {}",
                missing.text()
            );
            assert_eq!(
                missing.json::<Value>()["errors"]["event_id"][0]["code"],
                "event_id_required"
            );
            assert_eq!(
                request
                    .get(&format!("{list_path}?event_id={ev_b_pid}"))
                    .with_session(&co_token)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get(&format!("{list_path}?event_id={ev_a_pid}"))
                    .with_session(&co_token)
                    .await
                    .status_code(),
                200
            );
        }

        // 3. Single-item & single-event Event B isolation (403) + Event A success (200).
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/registrations/{reg_b_pid}"))
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_b_pid}/approve"))
                .with_session(&co_token)
                .json(&json!({}))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/speaker-submissions/{sub_b_pid}"))
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_b_pid}/approve"
                ))
                .with_session(&co_token)
                .json(&json!({}))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_b_pid}/feedback-summary"))
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );

        // Self-review blocks on Event A for CoOrganizer!
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/registrations/{reg_a_self_pid}/approve"
                ))
                .with_session(&co_token)
                .json(&json!({}))
                .await
                .status_code(),
            403
        );
        let self_sub = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_a_self_pid}/approve"
            ))
            .with_session(&co_spk_token)
            .json(&json!({}))
            .await;
        assert_eq!(self_sub.status_code(), 403);
        assert_eq!(self_sub.json::<Value>()["error"], "forbidden");
        let self_sub_rc = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_a_self_pid}/request-changes"
            ))
            .with_session(&co_spk_token)
            .json(&json!({ "review_note": "Self change request" }))
            .await;
        assert_eq!(self_sub_rc.status_code(), 403);
        assert_eq!(
            self_sub_rc.json::<Value>()["error"],
            "cannot_review_own_submission"
        );

        // CoOrganizer approves Event A application & speaker submission, lists Event A attendees, promotes waitlist, updates schedule, reads feedback.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/registrations/{reg_a_app_pid}/approve"
                ))
                .with_session(&co_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let co_att_list = request
            .get(&format!("/api/v1/admin/events/{ev_a_pid}/registrations"))
            .with_session(&co_token)
            .await;
        assert_eq!(co_att_list.status_code(), 200);
        assert!(co_att_list.text().contains(&applicant.email));
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{wait_a_pid}/approve"))
                .with_session(&co_token)
                .json(&json!({ "confirm_over_limit": true }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_a_pid}/approve"
                ))
                .with_session(&co_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_a_pid}/schedule"
                ))
                .with_session(&co_token)
                .json(&json!({ "display_order": 1 }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_a_pid}/feedback-summary"))
                .with_session(&co_token)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_a_pid}/feedback"))
                .with_session(&co_token)
                .await
                .status_code(),
            200
        );

        // 4. Global-Admin-only routes still block CoOrganizer (403).
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_a_pid}/roster.csv"))
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{ev_a_pid}"))
                .with_session(&co_token)
                .json(&json!({ "capacity": 10 }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .delete(&format!("/api/v1/admin/events/{ev_a_pid}"))
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get("/api/v1/admin/users")
                .with_session(&co_token)
                .await
                .status_code(),
            403
        );
        let _ = (
            speaker_submissions::Entity::find(),
            event_feedbacks::Entity::find(),
            Utc::now(),
            Duration::hours(1),
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn check_in_priority_orders_only_staff_assignments_before_pagination() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "priority-staff-admin@example.test").await;
        let staff = create_user(&ctx, "priority-staff@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "priority-other@example.test", TEST_PASSWORD, true).await;
        let session = login(&request, &staff.email, TEST_PASSWORD).await;
        let fixtures = [
            ("'Priority gate old'", "published", "now() - interval '1 day'", "now() + interval '5 hours'", "check_in_staff", "active", staff.id),
            ("'Priority gate A'", "published", "date_trunc('hour', now())", "now() + interval '5 hours'", "check_in_staff", "active", staff.id),
            ("'Priority gate B'", "published", "date_trunc('hour', now())", "now() + interval '5 hours'", "co_organizer", "active", staff.id),
            ("'Priority upcoming near'", "published", "now() + interval '5 hours'", "now() + interval '6 hours'", "check_in_staff", "active", staff.id),
            ("'Priority upcoming far'", "published", "now() + interval '25 hours'", "now() + interval '26 hours'", "check_in_staff", "active", staff.id),
            ("'Priority cancelled'", "cancelled", "now() + interval '30 hours'", "now() + interval '31 hours'", "check_in_staff", "active", staff.id),
            ("'Priority ended'", "published", "now() - interval '6 hours'", "now() - interval '5 hours'", "check_in_staff", "active", staff.id),
            ("'Priority draft'", "draft", "now() + interval '1 hour'", "now() + interval '3 hours'", "check_in_staff", "active", staff.id),
            ("'Priority other'", "published", "now() + interval '1 hour'", "now() + interval '3 hours'", "check_in_staff", "active", other.id),
            ("'Priority revoked'", "published", "now() + interval '1 hour'", "now() + interval '3 hours'", "check_in_staff", "revoked", staff.id),
        ];
        let mut pids = Vec::new();
        for (title, status, start, end, role, assignment, assignee) in fixtures {
            let pid = insert_event(&ctx, admin.id, status, &[
                ("title", title), ("starts_at", start), ("ends_at", end),
            ]).await;
            execute(&ctx, "INSERT INTO event_staff_assignments
                (pid, event_id, event_pid, user_id, staff_role, status, granted_by, revoked_by, revoked_at)
                SELECT gen_random_uuid(), id, pid, $2, $3, $4, $5,
                       CASE WHEN $4 = 'revoked' THEN $5 END,
                       CASE WHEN $4 = 'revoked' THEN now() END
                FROM events WHERE pid = $1",
                vec![Uuid::parse_str(&pid).unwrap().into(), assignee.into(), role.into(), assignment.into(), admin.id.into()],
            ).await;
            pids.push(pid);
        }

        let path = "/api/v1/me/staff-events";
        let mut seen = Vec::new();
        let mut default_order = Vec::new();
        for page in 1..=4 {
            for (sort, output) in [("check_in_priority", &mut seen), ("", &mut default_order)] {
                let mut req = request.get(path).with_session(&session)
                    .add_query_param("page", page).add_query_param("page_size", 2);
                if !sort.is_empty() {
                    req = req.add_query_param("sort", sort);
                }
                let response = req.await;
                assert_eq!(response.status_code(), 200, "{}", response.text());
                let body = response.json::<Value>();
                assert_eq!(body["meta"], json!({"page":page, "page_size":2, "total_pages":4, "total_items":7}));
                for row in body["data"].as_array().unwrap() {
                    let id = row["id"].as_str().unwrap().to_owned();
                    assert_eq!(row["pending_application_count"].is_number(), id == pids[2]);
                    output.push(id);
                }
            }
        }
        assert_eq!(seen, [0, 2, 1, 3, 4, 5, 6].map(|i| pids[i].clone()));
        assert_eq!(default_order[0], pids[5]);
        assert!(default_order.iter().position(|id| id == &pids[0]).unwrap() >= 4);

        let filtered = request.get(path).with_session(&session)
            .add_query_param("sort", "check_in_priority").add_query_param("q", "Priority gate")
            .add_query_param("status", "published").add_query_param("staff_role", "co_organizer").await;
        assert_eq!(filtered.status_code(), 200, "{}", filtered.text());
        let body = filtered.json::<Value>();
        assert_eq!(body["meta"]["total_items"], 1);
        assert_eq!(body["data"][0]["id"], pids[2]);
        assert_eq!(request.get(path).with_session(&session).add_query_param("sort", "bad_priority").await.status_code(), 400);

        execute(&ctx, "UPDATE users SET email_verified_at = NULL, email_ownership_verified_at = NULL, account_verification_method = NULL WHERE id = $1",
            vec![staff.id.into()]).await;
        let unverified = request.get(path).with_session(&session).add_query_param("sort", "check_in_priority").await;
        assert_eq!(unverified.status_code(), 200);
        assert_eq!(unverified.json::<Value>()["data"], json!([]));
    }).await;
}
