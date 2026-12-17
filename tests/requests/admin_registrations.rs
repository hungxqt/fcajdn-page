//! Admin attendee application review & queue endpoints (API-50..53, design 8.12, 9.10,
//! TC-APP-04..06, 17, 19..23, 26). Every scenario verifies the §19.3 counter invariant.

use event_platform::{
    app::App,
    models::{
        _entities::{attendee_applications, event_participations},
        events::Model as EventModel,
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const BASE: &str = "/api/v1/admin/registrations";
const REASON: &str = "Attending to learn production Rust patterns.";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn sorted_keys(v: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

struct Reply {
    status: u16,
    body: Value,
}

async fn get(
    request: &TestServer,
    token: Option<&TestSession>,
    path: &str,
    query: &[(&str, &str)],
) -> Reply {
    let mut req = request.get(path);
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    if let Some(t) = token {
        req = req.with_session(t);
    }
    let resp = req.await;
    Reply {
        status: resp.status_code().as_u16(),
        body: json_body(&resp.text()),
    }
}

async fn apply(request: &TestServer, token: &TestSession, event: &str) -> String {
    let resp = request
        .post(&format!("/api/v1/events/{event}/registrations"))
        .with_session(token)
        .json(&json!({ "reason": REASON }))
        .await;
    assert_eq!(resp.status_code(), 201, "{}", resp.text());
    json_body(&resp.text())["id"].as_str().unwrap().to_string()
}

async fn approve(
    request: &TestServer,
    token: Option<&TestSession>,
    id: &str,
    body: Option<&Value>,
) -> Reply {
    let mut req = request.post(&format!("{BASE}/{id}/approve"));
    if let Some(t) = token {
        req = req.with_session(t);
    } else {
        req = req.with_csrf_origin();
    }
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req.await;
    Reply {
        status: resp.status_code().as_u16(),
        body: json_body(&resp.text()),
    }
}

async fn reject(
    request: &TestServer,
    token: Option<&TestSession>,
    id: &str,
    body: &Value,
) -> Reply {
    let mut req = request.post(&format!("{BASE}/{id}/reject")).json(body);
    if let Some(t) = token {
        req = req.with_session(t);
    } else {
        req = req.with_csrf_origin();
    }
    let resp = req.await;
    Reply {
        status: resp.status_code().as_u16(),
        body: json_body(&resp.text()),
    }
}

async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_user(ctx, email, TEST_PASSWORD, true).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_admin(ctx, email).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn reg_by_pid(ctx: &AppContext, pid: &str) -> event_participations::Model {
    event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap()
}

async fn app_for(ctx: &AppContext, part_id: i64) -> Option<attendee_applications::Model> {
    attendee_applications::Entity::find()
        .filter(attendee_applications::Column::ParticipationId.eq(part_id))
        .one(&ctx.db)
        .await
        .unwrap()
}

async fn assert_invariant(ctx: &AppContext) {
    let bad = EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap();
    assert!(bad.is_empty(), "counter mismatch: {bad:?}");
}

// ---------------------------------------------------------------------------------------------
// TC-APP-04, TC-APP-05, TC-APP-06: approve & reject transitions, shape, validation, idempotency
// ---------------------------------------------------------------------------------------------

/// TC-APP-04: approving transitions `pending -> registered`, sets `reviewed_*`, consumes 1 seat,
/// and aligns `RegistrationView.registered_at` with `application.reviewed_at`.
#[tokio::test]
#[serial]
async fn tc_app_04_approve_transitions_pending_and_consumes_one_seat() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner_id, owner_token) = admin(&request, &ctx, "owner@example.com").await;
        let (_, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let (_, u2_token) = user(&request, &ctx, "u2@example.com").await;
        let event = insert_event(&ctx, owner_id, "published", &[("capacity", "10")]).await;

        let reg1 = apply(&request, &u1_token, &event).await;
        let reg2 = apply(&request, &u2_token, &event).await;

        // Approve reg1 with optional review_note (newlines kept, trimmed).
        let r1 = approve(
            &request,
            Some(&owner_token),
            &reg1,
            Some(&json!({ "review_note": "  Welcome\r\naboard!  " })),
        )
        .await;
        assert_eq!(r1.status, 200, "{}", r1.body);
        assert_eq!(
            sorted_keys(&r1.body),
            [
                "active_restriction",
                "applicant",
                "applicant_attendance",
                "application",
                "applied_at",
                "cancelled_at",
                "effective_status",
                "event",
                "has_checked_in",
                "id",
                "pending_age_seconds",
                "registered_at",
                "review",
                "status",
            ]
        );
        assert_eq!(
            sorted_keys(&r1.body["applicant_attendance"]),
            [
                "admin_revoked",
                "cancelled_after_approval",
                "checked_in_count",
                "no_show_count",
                "tracked_completed_registered_count",
            ]
        );
        assert_eq!(
            sorted_keys(&r1.body["applicant"]),
            [
                "cloud_experience_band",
                "company_name",
                "email",
                "facebook_url",
                "id",
                "job_title",
                "linkedin_url",
                "name",
                "occupation_status",
                "school_name",
                "status"
            ]
        );
        assert_eq!(
            sorted_keys(&r1.body["event"]),
            [
                "capacity",
                "id",
                "registered_count",
                "seats_remaining",
                "starts_at",
                "status",
                "title",
            ]
        );
        assert_eq!(
            sorted_keys(&r1.body["application"]),
            [
                "answers",
                "approval_note",
                "approved_at",
                "approved_by",
                "reason",
                "review_note",
                "reviewed_at",
                "reviewed_by",
                "reviewed_from_status"
            ]
        );
        assert_eq!(
            sorted_keys(&r1.body["review"]),
            [
                "approve_blocked_reason",
                "can_approve",
                "can_reject",
                "can_revoke",
                "reject_blocked_reason",
                "revoke_blocked_reason"
            ]
        );
        assert_eq!(r1.body["status"], "registered");
        assert_eq!(r1.body["effective_status"], "registered");
        assert_eq!(r1.body["cancelled_at"], Value::Null);
        assert_eq!(
            r1.body["registered_at"],
            r1.body["application"]["reviewed_at"]
        );
        assert_eq!(r1.body["application"]["review_note"], "Welcome\naboard!");
        assert_eq!(r1.body["event"]["registered_count"], 1);
        assert_eq!(r1.body["event"]["seats_remaining"], 9);
        assert_eq!(r1.body["review"]["can_approve"], false);
        assert_eq!(r1.body["review"]["can_reject"], true);
        assert_eq!(r1.body["review"]["can_revoke"], true);
        assert_eq!(r1.body["review"]["approve_blocked_reason"], "not_pending");

        let detail = get(&request, Some(&owner_token), &format!("{BASE}/{reg1}"), &[]).await;
        assert_eq!(detail.status, 200);
        assert_eq!(r1.body, detail.body);

        // Owner's API-19 view mirrors registered_at = reviewed_at and review_note without reviewed_by.
        let mine = get(
            &request,
            Some(&u1_token),
            &format!("/api/v1/me/registrations/{reg1}"),
            &[],
        )
        .await;
        assert_eq!(mine.status, 200);
        assert_eq!(mine.body["registered_at"], r1.body["registered_at"]);
        // The applicant never receives the internal review note (INV-08).
        assert!(mine.body["application"].get("review_note").is_none());
        assert!(mine.body["application"].get("reviewed_by").is_none());

        // Empty body approve on reg2 works; whitespace-only review_note normalizes to None.
        let r2 = approve(&request, Some(&owner_token), &reg2, None).await;
        assert_eq!(r2.status, 200, "{}", r2.body);
        assert_eq!(r2.body["status"], "registered");
        assert_eq!(r2.body["application"]["review_note"], Value::Null);
        assert_eq!(row(&ctx, &event).await.registered_count, 2);

        // Overlong / NUL review_note validation on approve.
        let r_bad_len = approve(
            &request,
            Some(&owner_token),
            &reg2,
            Some(&json!({ "review_note": "x".repeat(1001) })),
        )
        .await;
        assert_eq!(r_bad_len.status, 400);
        assert_eq!(r_bad_len.body["error"], "validation_failed");
        assert_eq!(r_bad_len.body["errors"]["review_note"][0]["code"], "length");

        let r_nul = approve(
            &request,
            Some(&owner_token),
            &reg2,
            Some(&json!({ "review_note": "bad\u{0000}note" })),
        )
        .await;
        assert_eq!(r_nul.status, 400);
        assert_eq!(
            r_nul.body["errors"]["review_note"][0]["code"],
            "contains_nul"
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-05: repeating approve by the same or another admin is `200` idempotent without mutating
/// reviewer, timestamps, note, or `registered_count`.
#[tokio::test]
#[serial]
async fn tc_app_05_approve_is_idempotent_for_any_other_admin() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin1_id, admin1_token) = admin(&request, &ctx, "a1@example.com").await;
        let (_, admin2_token) = admin(&request, &ctx, "a2@example.com").await;
        let (_, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let event = insert_event(&ctx, admin1_id, "published", &[]).await;
        let reg = apply(&request, &u1_token, &event).await;

        let first = approve(
            &request,
            Some(&admin1_token),
            &reg,
            Some(&json!({ "review_note": "First approval note" })),
        )
        .await;
        assert_eq!(first.status, 200);
        let part_before = reg_by_pid(&ctx, &reg).await;
        let app_before = app_for(&ctx, part_before.id).await.unwrap();

        let second_same = approve(
            &request,
            Some(&admin1_token),
            &reg,
            Some(&json!({ "review_note": "Ignored second note" })),
        )
        .await;
        assert_eq!(second_same.status, 200);

        let second_other = approve(
            &request,
            Some(&admin2_token),
            &reg,
            Some(&json!({ "review_note": "Ignored admin2 note" })),
        )
        .await;
        assert_eq!(second_other.status, 200);
        assert_eq!(
            second_other.body["application"]["review_note"],
            "First approval note"
        );
        assert_eq!(
            second_other.body["application"]["reviewed_by"]["id"],
            first.body["application"]["reviewed_by"]["id"]
        );
        assert_eq!(row(&ctx, &event).await.registered_count, 1);
        assert_eq!(reg_by_pid(&ctx, &reg).await, part_before);
        assert_eq!(app_for(&ctx, part_before.id).await.unwrap(), app_before);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-06: rejecting requires valid `review_note`, leaves capacity unchanged, repeats as `200`,
/// and conflicts (`409 registration_not_pending`) against opposite transitions.
#[tokio::test]
#[serial]
async fn tc_app_06_reject_transitions_pending_without_changing_capacity() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner_id, admin1_token) = admin(&request, &ctx, "a1@example.com").await;
        let (_, admin2_token) = admin(&request, &ctx, "a2@example.com").await;
        let (seeded_u, _) = user(&request, &ctx, "seeded@example.com").await;
        let (_, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let (_, u2_token) = user(&request, &ctx, "u2@example.com").await;

        let event = insert_event(&ctx, owner_id, "published", &[("capacity", "10")]).await;
        let ev = row(&ctx, &event).await;
        for _ in 0..1 {
            execute(&ctx, &registration_insert_sql(ev.id, seeded_u, &[]), vec![]).await;
            execute(
                &ctx,
                "UPDATE events SET registered_count = 1 WHERE id = $1",
                vec![ev.id.into()],
            )
            .await;
        }

        let reg = apply(&request, &u1_token, &event).await;
        let reg_approved = apply(&request, &u2_token, &event).await;

        // Invalid reject payloads.
        let r_missing = reject(&request, Some(&admin1_token), &reg, &json!({})).await;
        assert_eq!(r_missing.status, 400);
        assert_eq!(r_missing.body["error"], "invalid_request");

        let r_empty = reject(
            &request,
            Some(&admin1_token),
            &reg,
            &json!({ "review_note": "   " }),
        )
        .await;
        assert_eq!(r_empty.status, 400);
        assert_eq!(r_empty.body["error"], "validation_failed");
        assert_eq!(r_empty.body["errors"]["review_note"][0]["code"], "required");

        let r_long = reject(
            &request,
            Some(&admin1_token),
            &reg,
            &json!({ "review_note": "a".repeat(1001) }),
        )
        .await;
        assert_eq!(r_long.status, 400);
        assert_eq!(r_long.body["errors"]["review_note"][0]["code"], "length");

        let r_nul = reject(
            &request,
            Some(&admin1_token),
            &reg,
            &json!({ "review_note": "bad\u{0000}" }),
        )
        .await;
        assert_eq!(r_nul.status, 400);
        assert_eq!(
            r_nul.body["errors"]["review_note"][0]["code"],
            "contains_nul"
        );

        // Valid reject.
        let ok = reject(
            &request,
            Some(&admin1_token),
            &reg,
            &json!({ "review_note": "  Prerequisite check failed.  " }),
        )
        .await;
        assert_eq!(ok.status, 200, "{}", ok.body);
        assert_eq!(ok.body["status"], "rejected");
        assert_eq!(ok.body["effective_status"], "rejected");
        assert_eq!(ok.body["registered_at"], Value::Null);
        assert_eq!(ok.body["cancelled_at"], Value::Null);
        assert_eq!(
            ok.body["application"]["review_note"],
            "Prerequisite check failed."
        );
        assert_eq!(row(&ctx, &event).await.registered_count, 1);

        let detail = get(&request, Some(&admin1_token), &format!("{BASE}/{reg}"), &[]).await;
        assert_eq!(detail.status, 200);
        assert_eq!(ok.body, detail.body);

        // Idempotent second reject by another admin preserves original note & reviewer.
        let again = reject(
            &request,
            Some(&admin2_token),
            &reg,
            &json!({ "review_note": "Different note ignored" }),
        )
        .await;
        assert_eq!(again.status, 200, "{}", again.body);
        assert_eq!(
            again.body["application"]["review_note"],
            "Prerequisite check failed."
        );
        assert_eq!(
            again.body["application"]["reviewed_by"]["id"],
            ok.body["application"]["reviewed_by"]["id"]
        );

        // Approving a rejected application fails with 409 registration_not_pending.
        let app_rejected = approve(&request, Some(&admin2_token), &reg, None).await;
        assert_eq!(app_rejected.status, 409);
        assert_eq!(app_rejected.body["error"], "registration_not_pending");
        assert_eq!(app_rejected.body["errors"]["status"], "rejected");

        // Post-approval rejection of a registered application succeeds (200), releases the seat,
        // and preserves prior approval history; rejecting an already-rejected one is idempotent.
        assert_eq!(
            approve(&request, Some(&admin1_token), &reg_approved, None)
                .await
                .status,
            200
        );
        let rej_approved = reject(
            &request,
            Some(&admin2_token),
            &reg_approved,
            &json!({ "review_note": "Post-approval capacity cut" }),
        )
        .await;
        assert_eq!(rej_approved.status, 200, "{}", rej_approved.body);
        assert_eq!(rej_approved.body["status"], "rejected");
        assert_eq!(row(&ctx, &event).await.registered_count, 1);
        assert_eq!(
            rej_approved.body["application"]["reviewed_from_status"],
            "registered"
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-APP-17: authorization matrix & strict self-review 403 precedence
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_app_17_review_authorization_and_self_review_precedence() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin1_id, admin1_token) = admin(&request, &ctx, "admin1@example.com").await;
        let (_, admin2_token) = admin(&request, &ctx, "admin2@example.com").await;
        let (_, plain_token) = user(&request, &ctx, "u1@example.com").await;
        let (sp_id, sp_token) = user(&request, &ctx, "sp@example.com").await;
        let (demoted_id, demoted_token) = admin(&request, &ctx, "demoted@example.com").await;

        let event = insert_event(&ctx, admin1_id, "published", &[]).await;
        let ev = row(&ctx, &event).await;
        // Seed approved speaker participation for sp_id to prove speaker status confers no review authz.
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {}, {sp_id}, 'speaker', 'approved')",
                ev.id
            ),
            vec![],
        )
        .await;

        let own_reg = apply(&request, &admin1_token, &event).await;

        // Guest -> 401 on all 4 endpoints.
        assert_eq!(get(&request, None, BASE, &[]).await.status, 401);
        assert_eq!(
            get(&request, None, &format!("{BASE}/{own_reg}"), &[])
                .await
                .status,
            401
        );
        assert_eq!(approve(&request, None, &own_reg, None).await.status, 401);
        assert_eq!(
            reject(
                &request,
                None,
                &own_reg,
                &json!({ "review_note": "Nope" }),
            )
            .await
            .status,
            401
        );

        // Demote admin -> live 403 even with valid JWT.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![demoted_id.into()],
        )
        .await;

        for tok in [&plain_token, &sp_token, &demoted_token] {
            assert_eq!(get(&request, Some(tok), BASE, &[]).await.status, 403);
            assert_eq!(
                get(&request, Some(tok), &format!("{BASE}/{own_reg}"), &[])
                    .await
                    .status,
                403
            );
            assert_eq!(approve(&request, Some(tok), &own_reg, None).await.status, 403);
            assert_eq!(
                reject(
                    &request,
                    Some(tok),
                    &own_reg,
                    &json!({ "review_note": "Nope" }),
                )
                .await
                .status,
                403
            );
        }

        // Admin1 cannot self-approve or self-reject while pending.
        let self_app = approve(&request, Some(&admin1_token), &own_reg, None).await;
        assert_eq!(self_app.status, 403);
        assert_eq!(self_app.body["error"], "forbidden");
        let self_rej = reject(
            &request,
            Some(&admin1_token),
            &own_reg,
            &json!({ "review_note": "Self reject" }),
        )
        .await;
        assert_eq!(self_rej.status, 403);
        assert_eq!(self_rej.body["error"], "forbidden");
        assert_eq!(reg_by_pid(&ctx, &own_reg).await.status, "pending");

        // Admin2 approves Admin1's application -> 200.
        let ok = approve(&request, Some(&admin2_token), &own_reg, None).await;
        assert_eq!(ok.status, 200, "{}", ok.body);

        // Even after approval (idempotency branch), Admin1 calling approve STILL gets 403 (check order!).
        let self_idemp = approve(&request, Some(&admin1_token), &own_reg, None).await;
        assert_eq!(self_idemp.status, 403);
        assert_eq!(self_idemp.body["error"], "forbidden");
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-APP-19..23: event time/status, full capacity, suspended applicant, capacity patch
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_app_19_20_time_windows_and_event_states() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner_id, admin_token) = admin(&request, &ctx, "admin@example.com").await;
        let (_, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let (_, u2_token) = user(&request, &ctx, "u2@example.com").await;

        // Event 1: registration_closes_at passed, starts_at in future (TC-APP-20).
        let e_closed_reg = insert_event(
            &ctx,
            owner_id,
            "published",
            &[("registration_closes_at", "now() + interval '1 hour'")],
        )
        .await;
        let r_before_close = apply(&request, &u1_token, &e_closed_reg).await;
        execute(
            &ctx,
            "UPDATE events SET registration_closes_at = now() - interval '1 minute' WHERE pid = $1::uuid",
            vec![e_closed_reg.clone().into()],
        )
        .await;
        let r_new_apply = request
            .post(&format!("/api/v1/events/{e_closed_reg}/registrations"))
            .with_session(&u2_token)
            .json(&json!({ "reason": REASON }))
            .await;
        assert_eq!(r_new_apply.status_code(), 409);
        assert_eq!(
            json_body(&r_new_apply.text())["errors"]["reason"],
            "registration_closed"
        );
        // Existing pending application CAN still be approved after registration_closes_at!
        let app_closed_reg = approve(&request, Some(&admin_token), &r_before_close, None).await;
        assert_eq!(app_closed_reg.status, 200, "{}", app_closed_reg.body);

        // Event 2: published but starts_at passed (TC-APP-19 E_started).
        let e_started = insert_event(&ctx, owner_id, "published", &[]).await;
        let r_started_approve = apply(&request, &u1_token, &e_started).await;
        let r_started_reject = apply(&request, &u2_token, &e_started).await;
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '2 hours' WHERE pid = $1::uuid",
            vec![e_started.clone().into()],
        )
        .await;
        // effective_status is application_expired.
        let det = get(&request, Some(&admin_token), &format!("{BASE}/{r_started_approve}"), &[]).await;
        assert_eq!(det.status, 200);
        assert_eq!(det.body["effective_status"], "application_expired");
        assert_eq!(det.body["review"]["approve_blocked_reason"], "started");
        assert_eq!(det.body["review"]["can_reject"], true);

        let app_started = approve(&request, Some(&admin_token), &r_started_approve, None).await;
        assert_eq!(app_started.status, 409);
        assert_eq!(app_started.body["error"], "event_not_open_for_registration");
        assert_eq!(app_started.body["errors"]["reason"], "started");

        // Reject on started published event succeeds (close out backlog).
        let rej_started = reject(
            &request,
            Some(&admin_token),
            &r_started_reject,
            &json!({ "review_note": "Event already started." }),
        )
        .await;
        assert_eq!(rej_started.status, 200, "{}", rej_started.body);

        // Cancelled & Completed events reject both approve and reject.
        for final_status in ["cancelled", "completed"] {
            let e_term = insert_event(&ctx, owner_id, "published", &[]).await;
            let reg = apply(&request, &u1_token, &e_term).await;
            let update_sql = if final_status == "cancelled" {
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Closed' WHERE pid = $1::uuid"
            } else {
                "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '3 hours', ends_at = now() - interval '1 hour' WHERE pid = $1::uuid"
            };
            execute(&ctx, update_sql, vec![e_term.clone().into()]).await;
            let a = approve(&request, Some(&admin_token), &reg, None).await;
            assert_eq!(a.status, 409, "{final_status}: {}", a.body);
            assert_eq!(a.body["errors"]["reason"], final_status);
            let r = reject(
                &request,
                Some(&admin_token),
                &reg,
                &json!({ "review_note": "Event ended." }),
            )
            .await;
            assert_eq!(r.status, 409, "{final_status}: {}", r.body);
            assert_eq!(r.body["errors"]["reason"], final_status);
        }
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_app_21_22_23_capacity_suspension_and_capacity_edits() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner_id, admin_token) = admin(&request, &ctx, "admin@example.com").await;
        let (u1_id, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let (u2_id, u2_token) = user(&request, &ctx, "u2@example.com").await;
        let (_, u3_token) = user(&request, &ctx, "u3@example.com").await;
        let event = insert_event(&ctx, owner_id, "published", &[("capacity", "2")]).await;

        let r1 = apply(&request, &u1_token, &event).await;
        let r2 = apply(&request, &u2_token, &event).await;
        let r3 = apply(&request, &u3_token, &event).await;

        assert_eq!(approve(&request, Some(&admin_token), &r1, None).await.status, 200);
        // Suspend u2 while pending (TC-APP-22), also suspend already-registered u1.
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = $1 OR id = $2",
            vec![u1_id.into(), u2_id.into()],
        )
        .await;
        assert_eq!(row(&ctx, &event).await.registered_count, 1);

        let app_susp = approve(&request, Some(&admin_token), &r2, None).await;
        assert_eq!(app_susp.status, 409);
        assert_eq!(app_susp.body["error"], "applicant_not_active");
        // Reactivate u2 -> approve succeeds.
        execute(
            &ctx,
            "UPDATE users SET status = 'active', status_reason = NULL WHERE id = $1",
            vec![u2_id.into()],
        )
        .await;
        assert_eq!(approve(&request, Some(&admin_token), &r2, None).await.status, 200);
        assert_eq!(row(&ctx, &event).await.registered_count, 2);

        // Event now at its target (TC-APP-21): approving r3 needs an explicit confirmation, stays pending.
        let full = approve(&request, Some(&admin_token), &r3, None).await;
        assert_eq!(full.status, 409);
        assert_eq!(full.body["error"], "confirmation_required");
        assert_eq!(full.body["errors"]["warnings"], json!(["over_target"]));
        assert_eq!(reg_by_pid(&ctx, &r3).await.status, "pending");

        // Admin PATCHes capacity below 2 -> 409 capacity_below_registrations; up to 3 -> 200 (TC-APP-23).
        let p_low = request
            .patch(&format!("/api/v1/admin/events/{event}"))
            .with_session(&admin_token)
            .json(&json!({ "capacity": 1 }))
            .await;
        assert_eq!(p_low.status_code(), 409);

        let p_up = request
            .patch(&format!("/api/v1/admin/events/{event}"))
            .with_session(&admin_token)
            .json(&json!({ "capacity": 3 }))
            .await;
        assert_eq!(p_up.status_code(), 200);
        // Pending application is NEVER auto-approved when capacity increases.
        assert_eq!(reg_by_pid(&ctx, &r3).await.status, "pending");

        // Manual approve succeeds now.
        assert_eq!(approve(&request, Some(&admin_token), &r3, None).await.status, 200);
        assert_eq!(row(&ctx, &event).await.registered_count, 3);
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-APP-26: Admin queue list & detail (API-52, API-53)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_app_26_admin_queue_and_detail_filters_block_reasons_and_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin1_id, admin1_token) = admin(&request, &ctx, "a1@example.com").await;
        let (_, admin2_token) = admin(&request, &ctx, "a2@example.com").await;
        let (u1_id, u1_token) = user(&request, &ctx, "u1@example.com").await;
        let (sp_id, _) = user(&request, &ctx, "sp@example.com").await;
        let (legacy_u_id, _) = user(&request, &ctx, "legacy@example.com").await;

        let e_open = insert_event(&ctx, admin1_id, "published", &[("capacity", "10")]).await;
        let e_full = insert_event(&ctx, admin1_id, "published", &[("capacity", "1")]).await;
        let (_, u2_token) = user(&request, &ctx, "u2@example.com").await;

        // Apply u1 first so p_ok has FIFO priority rank 1; admin1's own application follows at rank 2.
        let p_ok = apply(&request, &u1_token, &e_open).await;
        let p_own = apply(&request, &admin1_token, &e_open).await;
        // Both u1 and u2 apply before u1 is approved, so p_full remains pending on a full event.
        let r_seed = apply(&request, &u1_token, &e_full).await;
        let p_full = apply(&request, &u2_token, &e_full).await;
        assert_eq!(
            approve(&request, Some(&admin1_token), &r_seed, None)
                .await
                .status,
            200
        );

        // Legacy pre-v1.4 row without attendee_applications (separate user to respect uq_event_participations_active).
        let ev_open = row(&ctx, &e_open).await;
        execute(
            &ctx,
            &registration_insert_sql(ev_open.id, legacy_u_id, &[]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET registered_count = 1 WHERE id = $1",
            vec![ev_open.id.into()],
        )
        .await;

        // Seed speaker participation for 404 privacy check on API-53.
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {}, {sp_id}, 'speaker', 'pending')",
                ev_open.id
            ),
            vec![],
        )
        .await;
        let speaker_part: String = event_participations::Entity::find()
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .pid
            .to_string();

        // API-52 default: status=pending, sort=applied_at ascending, no summary object.
        let list = get(&request, Some(&admin1_token), BASE, &[]).await;
        assert_eq!(list.status, 200, "{}", list.body);
        assert_eq!(
            sorted_keys(&list.body),
            ["data", "meta", "stale_pending_count"]
        );
        assert_eq!(list.body["meta"]["total_items"], 3);
        let ids: Vec<&str> = list.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, [p_ok.as_str(), p_own.as_str(), p_full.as_str()]);

        // Block reasons in queue for admin1 vs admin2:
        let items = list.body["data"].as_array().unwrap();
        assert_eq!(items[0]["review"]["approve_blocked_reason"], Value::Null);
        assert_eq!(items[0]["review"]["can_approve"], true);
        assert_eq!(items[0]["review"]["can_reject"], true);
        assert_eq!(items[1]["review"]["approve_blocked_reason"], "own_application");
        assert_eq!(items[1]["review"]["can_approve"], false);
        assert_eq!(items[1]["review"]["can_reject"], false);
        // Capacity never blocks approval (it only needs a confirmation): no block reason.
        assert_eq!(items[2]["review"]["approve_blocked_reason"], Value::Null);
        assert_eq!(items[2]["review"]["can_approve"], true);

        // For admin2, p_own is NOT own_application; there is no review order any more.
        let d_own_a2 = get(&request, Some(&admin2_token), &format!("{BASE}/{p_own}"), &[]).await;
        assert_eq!(d_own_a2.status, 200);
        assert_eq!(
            d_own_a2.body["review"]["approve_blocked_reason"],
            Value::Null
        );
        assert_eq!(d_own_a2.body["review"]["can_approve"], true);
        assert!(d_own_a2.body["review"]
            .get("can_approve_with_priority_override")
            .is_none());

        // Filter by event_id and -applied_at + status=registered (shows legacy & approved rows).
        let by_ev = get(
            &request,
            Some(&admin1_token),
            BASE,
            &[("event_id", &e_open), ("sort", "-applied_at")],
        )
        .await;
        assert_eq!(by_ev.status, 200);
        let ev_ids: Vec<&str> = by_ev.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ev_ids, [p_own.as_str(), p_ok.as_str()]);

        let reg_list = get(
            &request,
            Some(&admin1_token),
            BASE,
            &[("status", "registered"), ("event_id", &e_open)],
        )
        .await;
        assert_eq!(reg_list.status, 200);
        assert_eq!(reg_list.body["meta"]["total_items"], 1);
        assert_eq!(reg_list.body["data"][0]["application"], Value::Null);
        assert!(reg_list.body["data"][0]["registered_at"].is_string());
        assert_eq!(
            reg_list.body["data"][0]["review"]["approve_blocked_reason"],
            "not_pending"
        );

        for status in ["'rejected'", "'revoked'", "'cancelled'"] {
            let mut fields = vec![
                ("status", status),
                ("registered_at", "now() - interval '1 day'"),
            ];
            if status != "'rejected'" {
                fields.push(("cancelled_at", "now()"));
            }
            if status == "'revoked'" {
                fields.extend([
                    ("cancelled_from_status", "'registered'"),
                    ("cancelled_by", "'admin'"),
                    ("cancel_reason", "'Test revocation'"),
                ]);
            }
            execute(
                &ctx,
                &registration_insert_sql(ev_open.id, sp_id, &fields),
                vec![],
            )
            .await;
        }

        // "All" includes every attendee status and excludes the speaker participation.
        let all = get(&request, Some(&admin1_token), BASE, &[("status", "all")]).await;
        assert_eq!(all.status, 200, "{}", all.body);
        let mut statuses: Vec<&str> = all.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["status"].as_str().unwrap())
            .collect();
        statuses.sort_unstable();
        assert_eq!(
            statuses,
            [
                "cancelled",
                "pending",
                "pending",
                "pending",
                "registered",
                "registered",
                "rejected",
                "revoked",
            ]
        );

        let all_page = get(
            &request,
            Some(&admin1_token),
            BASE,
            &[
                ("status", "all"),
                ("event_id", &e_open),
                ("sort", "-applied_at"),
                ("page", "2"),
                ("page_size", "1"),
            ],
        )
        .await;
        assert_eq!(all_page.status, 200, "{}", all_page.body);
        assert_eq!(all_page.body["meta"]["total_items"], 6);
        assert_eq!(all_page.body["data"][0]["id"], p_own);

        let all_stale = get(
            &request,
            Some(&admin1_token),
            BASE,
            &[("status", "all"), ("stale_hours", "48")],
        )
        .await;
        assert_eq!(all_stale.status, 400);
        assert_eq!(
            all_stale.body["errors"]["status"][0]["code"],
            "requires_pending_status"
        );

        // Applicant suspended -> `applicant_not_active` block hint.
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'x' WHERE id = $1",
            vec![u1_id.into()],
        )
        .await;
        let det_susp = get(&request, Some(&admin1_token), &format!("{BASE}/{p_ok}"), &[]).await;
        assert_eq!(
            det_susp.body["review"]["approve_blocked_reason"],
            "applicant_not_active"
        );

        // Invalid queries -> 400 validation_failed.
        let bad_ev = get(&request, Some(&admin1_token), BASE, &[("event_id", "not-uuid")]).await;
        assert_eq!(bad_ev.status, 400);
        assert_eq!(bad_ev.body["errors"]["event_id"][0]["code"], "invalid_event_id");

        let bad_st = get(&request, Some(&admin1_token), BASE, &[("status", "bogus")]).await;
        assert_eq!(bad_st.status, 400);
        assert_eq!(bad_st.body["errors"]["status"][0]["code"], "invalid_status");

        let bad_sort = get(&request, Some(&admin1_token), BASE, &[("sort", "starts_at")]).await;
        assert_eq!(bad_sort.status, 400);
        assert_eq!(bad_sort.body["errors"]["sort"][0]["code"], "invalid_sort");

        // Speaker pid and malformed/unknown ids -> 404 on API-53, API-50, API-51.
        for bad_id in [speaker_part, Uuid::new_v4().to_string(), "bad-id".to_string()] {
            assert_eq!(
                get(&request, Some(&admin1_token), &format!("{BASE}/{bad_id}"), &[])
                    .await
                    .status,
                404
            );
            assert_eq!(
                approve(&request, Some(&admin1_token), &bad_id, None)
                    .await
                    .status,
                404
            );
            assert_eq!(
                reject(
                    &request,
                    Some(&admin1_token),
                    &bad_id,
                    &json!({ "review_note": "no" }),
                )
                .await
                .status,
                404
            );
        }
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// API-52 / API-53: applicant selection profile for reviewers (admin only)
// ---------------------------------------------------------------------------------------------

const PROFILE_KEYS: [&str; 7] = [
    "occupation_status",
    "school_name",
    "job_title",
    "company_name",
    "cloud_experience_band",
    "linkedin_url",
    "facebook_url",
];

fn queue_ids(reply: &Reply) -> Vec<String> {
    assert_eq!(reply.status, 200, "{}", reply.body);
    reply.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn admin_queue_and_detail_show_the_applicant_profile_with_filters() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "profile-admin@example.com").await;
        let (student_id, student_token) = user(&request, &ctx, "student@example.com").await;
        let (full_id, full_token) = user(&request, &ctx, "full@example.com").await;
        let (partial_id, partial_token) = user(&request, &ctx, "partial@example.com").await;
        let event = insert_event(&ctx, admin_id, "published", &[("capacity", "10")]).await;

        let p_student = apply(&request, &student_token, &event).await;
        let p_full = apply(&request, &full_token, &event).await;
        let p_partial = apply(&request, &partial_token, &event).await;

        execute(
            &ctx,
            "UPDATE users SET occupation_status = 'student', school_name = 'Uni X', \
             job_title = NULL, cloud_experience_band = 'lt_1', linkedin_url = 'https://n/a', \
             facebook_url = 'https://facebook.com/groups' WHERE id = $1",
            vec![student_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET company_name = 'Acme Cloud' WHERE id = $1",
            vec![full_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET cloud_experience_band = 'gt_5', facebook_url = NULL WHERE id = $1",
            vec![partial_id.into()],
        )
        .await;

        // Admin sees the profile and links on the queue and on the detail.
        let list = get(&request, Some(&admin_token), BASE, &[]).await;
        assert_eq!(list.status, 200, "{}", list.body);
        let items = list.body["data"].as_array().unwrap();
        let full_item = items.iter().find(|i| i["id"] == p_full.as_str()).unwrap();
        let applicant = &full_item["applicant"];
        for key in PROFILE_KEYS {
            assert!(applicant.get(key).is_some(), "missing {key}: {applicant}");
        }
        assert_eq!(applicant["occupation_status"], "working");
        assert_eq!(applicant["job_title"], "Cloud Engineer");
        assert_eq!(applicant["company_name"], "Acme Cloud");
        assert_eq!(applicant["cloud_experience_band"], "1_3");
        assert_eq!(
            applicant["linkedin_url"],
            "https://www.linkedin.com/in/test-user"
        );
        assert_eq!(
            applicant["facebook_url"],
            "https://www.facebook.com/test.user"
        );
        let detail = get(
            &request,
            Some(&admin_token),
            &format!("{BASE}/{p_student}"),
            &[],
        )
        .await;
        assert_eq!(detail.status, 200, "{}", detail.body);
        assert_eq!(detail.body["applicant"]["occupation_status"], "student");
        assert_eq!(detail.body["applicant"]["school_name"], "Uni X");
        assert_eq!(detail.body["applicant"]["linkedin_url"], Value::Null);
        assert_eq!(detail.body["applicant"]["facebook_url"], Value::Null);
        assert_eq!(detail.body["applicant"]["invalid_linkedin_url"], true);
        assert_eq!(detail.body["applicant"]["invalid_facebook_url"], true);
        assert_eq!(detail.body["status"], "pending");
        assert_eq!(detail.body["review"]["can_approve"], true);
        assert_eq!(items[0]["applied_at"], detail.body["applied_at"]);

        let people = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/people-lookup"),
            &[("q", "student@example.com")],
        )
        .await;
        assert_eq!(people.status, 200, "{}", people.body);
        let matching = &people.body["data"][0];
        assert_eq!(matching["linkedin_url"], Value::Null);
        assert_eq!(matching["facebook_url"], Value::Null);
        assert_eq!(matching["invalid_linkedin_url"], true);
        assert_eq!(matching["invalid_facebook_url"], true);

        // Non-admins are refused on both endpoints.
        for token in [&student_token, &full_token] {
            let denied = get(&request, Some(token), BASE, &[]).await;
            assert_eq!(denied.status, 403, "{}", denied.body);
            let denied = get(&request, Some(token), &format!("{BASE}/{p_full}"), &[]).await;
            assert_eq!(denied.status, 403, "{}", denied.body);
        }
        assert_eq!(get(&request, None, BASE, &[]).await.status, 401);

        // Filters.
        let by = |query: &'static [(&'static str, &'static str)]| {
            let request = &request;
            let token = admin_token.clone();
            async move { queue_ids(&get(request, Some(&token), BASE, query).await) }
        };
        assert_eq!(
            by(&[("occupation_status", "student")]).await,
            [p_student.as_str()]
        );
        assert_eq!(
            by(&[("occupation_status", "working")]).await,
            [p_full.clone(), p_partial.clone()]
        );
        assert_eq!(
            by(&[("cloud_experience_band", "gt_5")]).await,
            [p_partial.as_str()]
        );
        assert_eq!(
            by(&[("cloud_experience_band", "lt_1")]).await,
            [p_student.as_str()]
        );
        assert_eq!(
            by(&[("has_links", "true")]).await,
            [p_full.clone(), p_partial.clone()]
        );
        assert_eq!(by(&[("has_links", "false")]).await, [p_student.as_str()]);
        assert_eq!(
            by(&[
                ("occupation_status", "working"),
                ("has_links", "true"),
                ("cloud_experience_band", "1_3")
            ])
            .await,
            [p_full.as_str()]
        );

        // "Links first": applicants with a link, then the rest, each by application time.
        assert_eq!(
            by(&[("sort", "links_first")]).await,
            [p_full.clone(), p_partial.clone(), p_student.clone()]
        );
        let links_first = get(
            &request,
            Some(&admin_token),
            BASE,
            &[("sort", "links_first"), ("page_size", "1")],
        )
        .await;
        assert_eq!(queue_ids(&links_first), [p_full.as_str()]);
        assert_eq!(links_first.body["meta"]["total_items"], 3);
        let with_links = get(
            &request,
            Some(&admin_token),
            BASE,
            &[("has_links", "true"), ("page", "2"), ("page_size", "1")],
        )
        .await;
        assert_eq!(queue_ids(&with_links), [p_partial.as_str()]);
        assert_eq!(with_links.body["meta"]["total_items"], 2);
        assert!(by(&[("q", "student@example.com"), ("has_links", "true")])
            .await
            .is_empty());
        // The default order stays by application time.
        assert_eq!(
            by(&[]).await,
            [p_student.clone(), p_full.clone(), p_partial.clone()]
        );

        // Invalid filter values are rejected.
        for (key, value) in [
            ("occupation_status", "retired"),
            ("cloud_experience_band", "5_10"),
            ("has_links", "maybe"),
        ] {
            let bad = get(&request, Some(&admin_token), BASE, &[(key, value)]).await;
            assert_eq!(bad.status, 400, "{key}: {}", bad.body);
            assert_eq!(bad.body["errors"][key][0]["code"], "invalid_value");
        }

        // Applicant, public and program payloads never carry the selection profile.
        let mut payloads = Vec::new();
        for path in [
            "/api/v1/me/registrations".to_string(),
            format!("/api/v1/me/registrations/{p_full}"),
            format!("/api/v1/events/{event}"),
            format!("/api/v1/events/{event}/program"),
            "/api/v1/events".to_string(),
        ] {
            let resp = request.get(&path).with_session(&full_token).await;
            assert_eq!(resp.status_code(), 200, "{path}: {}", resp.text());
            payloads.push((path, resp.text()));
        }
        let guest = request.get(&format!("/api/v1/events/{event}")).await;
        payloads.push(("guest event".to_string(), guest.text()));
        for (path, text) in payloads {
            for key in PROFILE_KEYS {
                assert!(!text.contains(key), "{path} leaks {key}");
            }
            assert!(!text.contains("linkedin.com"), "{path} leaks a link");
            assert!(!text.contains("facebook.com"), "{path} leaks a link");
        }

        let approved = approve(&request, Some(&admin_token), &p_student, None).await;
        assert_eq!(approved.status, 200, "{}", approved.body);
        assert_eq!(approved.body["status"], "registered");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn perf_06_counter_records_transaction_queries_and_only_the_attached_context() {
    use crate::support::ux5_sql_counter::SqlCounter;
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

    let boot = boot_test::<App>().await.unwrap();
    let mut measured = boot.app_context.clone();
    let counter = SqlCounter::attach(&mut measured.db);
    let select = |sql: &str| Statement::from_string(DbBackend::Postgres, sql);
    measured
        .db
        .query_one_raw(select("SELECT 1 AS before_capture"))
        .await
        .unwrap();

    counter.start();
    boot.app_context
        .db
        .query_one_raw(select("SELECT 2 AS other_context"))
        .await
        .unwrap();
    measured
        .db
        .query_one_raw(select("SELECT 3 AS attached_context"))
        .await
        .unwrap();
    let transaction = measured.db.begin().await.unwrap();
    transaction
        .query_one_raw(select("SELECT 4 AS inside_transaction"))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let recorded = counter.stop();

    assert_eq!(
        recorded
            .iter()
            .map(|statement| statement.sql.as_str())
            .collect::<Vec<_>>(),
        [
            "SELECT 3 AS attached_context",
            "SELECT 4 AS inside_transaction"
        ]
    );
    assert!(recorded.iter().all(|statement| !statement.failed));
}

async fn measure_review_transition(
    action: &str,
    initial: &str,
    expected: &str,
    max_statements: usize,
    max_selects: usize,
) {
    use crate::support::{mock_server, ux5_sql_counter::SqlCounter};
    use loco_rs::boot::{run_app, StartMode};

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let setup = mock_server(&boot);
    let (owner, admin_session) = admin(&setup, ctx, "perf-admin@example.test").await;
    let (_, applicant) = user(&setup, ctx, "perf-applicant@example.test").await;
    let event = insert_event(ctx, owner, "published", &[]).await;
    let pid = apply(&setup, &applicant, &event).await;
    if initial == "registered" {
        assert_eq!(
            approve(&setup, Some(&admin_session), &pid, None)
                .await
                .status,
            200
        );
    }
    assert_eq!(reg_by_pid(ctx, &pid).await.status, initial);

    let mut measured = ctx.clone();
    let counter = SqlCounter::attach(&mut measured.db);
    let measured_app = run_app::<App>(&StartMode::ServerOnly, measured)
        .await
        .unwrap();
    let request = mock_server(&measured_app);
    let body = json!({"review_note": "Independent review measurement"});
    let call = request
        .post(&format!("{BASE}/{pid}/{action}"))
        .with_session(&admin_session)
        .json(&body);

    counter.start();
    let response = call.await;
    let recorded = counter.stop();

    assert_eq!(response.status_code(), 200, "{}", response.text());
    let participation = reg_by_pid(ctx, &pid).await;
    assert_eq!(participation.status, expected);
    let application = app_for(ctx, participation.id).await.unwrap();
    assert_eq!(application.reviewed_by, Some(owner));
    assert_eq!(
        row(ctx, &event).await.registered_count,
        i32::from(expected == "registered")
    );
    assert_invariant(ctx).await;

    let selects = recorded
        .iter()
        .filter(|s| s.sql.starts_with("SELECT"))
        .count();
    let review_selects = recorded
        .iter()
        .filter(|s| s.sql.starts_with("SELECT") && s.sql.contains("FROM \"attendee_applications\""))
        .count();
    eprintln!(
        "PERF-06 {action}: {} statements, {selects} SELECTs, {review_selects} application SELECTs",
        recorded.len()
    );
    assert!(recorded.iter().all(|s| !s.failed), "{recorded:#?}");
    assert_eq!(
        review_selects, 1,
        "expected one application read: {recorded:#?}"
    );
    assert!(
        recorded.len() <= max_statements,
        "{action} exceeded the {max_statements}-statement budget: {recorded:#?}"
    );
    assert!(
        selects <= max_selects,
        "{action} exceeded the {max_selects}-SELECT budget: {recorded:#?}"
    );
}

// #89 adds one SELECT per transition to find user_notifications recipients
// for SSE invalidation after outbox dispatch.
#[tokio::test]
#[serial]
async fn perf_06_approve_pending_sql_budget() {
    measure_review_transition("approve", "pending", "registered", 35, 20).await;
}

#[tokio::test]
#[serial]
async fn perf_06_reject_pending_sql_budget() {
    measure_review_transition("reject", "pending", "rejected", 32, 17).await;
}

#[tokio::test]
#[serial]
async fn perf_06_revoke_approved_sql_budget() {
    measure_review_transition("revoke", "registered", "revoked", 39, 21).await;
}
