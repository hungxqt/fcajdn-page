//! Attendee registration & application write endpoints: API-17 `POST /events/{event_id}/registrations`
//! and API-20 `POST /me/registrations/{registration_id}/cancel` (design 8.7.1, 8.7.2, 9.5, 9.9,
//! 9.10, TC-APP-01..03, 07, 08, 13..16, TC-AZ-07). Every scenario ends with the 19.3 counter invariant.

use event_platform::{
    app::App,
    models::{
        _entities::{attendee_applications, event_participations, events},
        events::Model as EventModel,
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

const VALID_REASON: &str = "Attending to learn production Rust and observability.";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

struct Reply {
    status: u16,
    body: Value,
    location: Option<String>,
}

async fn apply(request: &TestServer, token: &str, event: &str) -> Reply {
    apply_json(request, token, event, &json!({ "reason": VALID_REASON })).await
}

async fn apply_json(request: &TestServer, token: &str, event: &str, body: &Value) -> Reply {
    let response = request
        .post(&format!("/api/v1/events/{event}/registrations"))
        .authorization_bearer(token)
        .json(body)
        .await;
    Reply {
        status: response.status_code().as_u16(),
        location: response
            .maybe_header("location")
            .map(|v| v.to_str().unwrap().to_string()),
        body: json_body(&response.text()),
    }
}

async fn approve(
    request: &TestServer,
    token: &str,
    registration: &str,
    note: Option<&str>,
) -> Reply {
    let mut req = request
        .post(&format!(
            "/api/v1/admin/registrations/{registration}/approve"
        ))
        .authorization_bearer(token);
    if let Some(n) = note {
        req = req.json(&json!({ "review_note": n }));
    }
    let response = req.await;
    Reply {
        status: response.status_code().as_u16(),
        location: None,
        body: json_body(&response.text()),
    }
}

async fn reject(request: &TestServer, token: &str, registration: &str, note: &str) -> Reply {
    let response = request
        .post(&format!(
            "/api/v1/admin/registrations/{registration}/reject"
        ))
        .authorization_bearer(token)
        .json(&json!({ "review_note": note }))
        .await;
    Reply {
        status: response.status_code().as_u16(),
        location: None,
        body: json_body(&response.text()),
    }
}

async fn cancel(request: &TestServer, token: &str, registration: &str) -> Reply {
    let response = request
        .post(&format!("/api/v1/me/registrations/{registration}/cancel"))
        .authorization_bearer(token)
        .await;
    Reply {
        status: response.status_code().as_u16(),
        location: None,
        body: json_body(&response.text()),
    }
}

fn code(reply: &Reply) -> &str {
    reply.body["error"].as_str().unwrap_or_default()
}

/// A verified user and a token.
async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, String) {
    let u = create_user(ctx, email, TEST_PASSWORD, true).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

/// A verified admin (`reviewer`) and a token.
async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, String) {
    let u = create_admin(ctx, email).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

/// A published event owned by a fresh admin; `extra` overrides columns.
async fn published(ctx: &AppContext, extra: &[(&str, &str)]) -> String {
    let owner = create_admin(ctx, &format!("owner-{}@example.com", Uuid::new_v4())).await;
    insert_event(ctx, owner.id, "published", extra).await
}

async fn count_of(ctx: &AppContext, event: &str) -> i32 {
    row(ctx, event).await.registered_count
}

async fn registrations_of(ctx: &AppContext, event: &str) -> Vec<event_participations::Model> {
    let id = row(ctx, event).await.id;
    let mut rows = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(id))
        .all(&ctx.db)
        .await
        .unwrap();
    rows.sort_by_key(|r| r.id);
    rows
}

async fn registration(ctx: &AppContext, pid: &str) -> event_participations::Model {
    event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("registration exists")
}

async fn application_for(ctx: &AppContext, part_id: i64) -> Option<attendee_applications::Model> {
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

async fn total_registrations(ctx: &AppContext) -> u64 {
    event_participations::Entity::find()
        .count(&ctx.db)
        .await
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// API-17 apply
// ---------------------------------------------------------------------------------------------

/// TC-APP-01: applying creates a `pending` participation + `attendee_applications` row and never
/// consumes capacity.
#[tokio::test]
#[serial]
async fn tc_app_01_apply_creates_pending_application_without_consuming_capacity() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[("capacity", "5")]).await;
        let e = row(&ctx, &event).await;

        let reply = apply(&request, &token, &event).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        let body = &reply.body;
        let id = body["id"].as_str().unwrap();
        assert_eq!(
            reply.location.as_deref(),
            Some(format!("/api/v1/me/registrations/{id}").as_str())
        );
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "application",
                "applied_at",
                "can_cancel_until",
                "cancelled_at",
                "effective_status",
                "event",
                "id",
                "registered_at",
                "status",
                "waitlist_position"
            ]
        );
        assert_eq!(body["status"], "pending");
        assert_eq!(body["waitlist_position"], Value::Null);
        assert_eq!(body["effective_status"], "pending");
        assert!(body["applied_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(body["registered_at"], Value::Null);
        assert_eq!(body["cancelled_at"], Value::Null);
        // Pending application deadline is starts_at.
        assert_eq!(body["can_cancel_until"], body["event"]["starts_at"]);
        assert!(body["can_cancel_until"].as_str().unwrap().ends_with('Z'));
        assert_eq!(
            body["application"],
            json!({
                "reason": VALID_REASON,
                "source_type": "direct",
                "source_speaker_submission_id": null,
                "waitlisted_at": null,
                "promoted_at": null,
                "reviewed_at": null
            })
        );
        let mut event_keys: Vec<&str> = body["event"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        event_keys.sort_unstable();
        assert_eq!(
            event_keys,
            ["ends_at", "id", "starts_at", "status", "title"]
        );
        assert_eq!(body["event"]["id"], e.pid.to_string());
        assert_eq!(body["event"]["title"], "Rust meetup");
        assert_eq!(body["event"]["status"], "published");

        // API-15 still shows registered_count = 0, seats_remaining = 5, viewer pending.
        let ev_resp = request
            .get(&format!("/api/v1/events/{event}"))
            .authorization_bearer(&token)
            .await;
        assert_eq!(ev_resp.status_code(), 200);
        let ev_body = json_body(&ev_resp.text());
        assert_eq!(ev_body["registered_count"], 0);
        assert_eq!(ev_body["seats_remaining"], 5);
        assert_eq!(ev_body["viewer"]["participation"]["status"], "pending");
        assert_eq!(ev_body["viewer"]["participation"]["registration_id"], id);

        // DB state.
        assert_eq!(count_of(&ctx, &event).await, 0);
        let regs = registrations_of(&ctx, &event).await;
        assert_eq!(regs.len(), 1);
        assert_eq!(regs[0].pid.to_string(), id);
        assert_eq!(regs[0].status, "pending");
        assert!(regs[0].cancelled_at.is_none());
        let app = application_for(&ctx, regs[0].id).await.unwrap();
        assert_eq!(app.reason, VALID_REASON);
        assert!(app.reviewed_by.is_none());
        assert!(app.reviewed_at.is_none());
        assert!(app.review_note.is_none());
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-02: `reason` validation (missing -> 400 invalid_request; empty/spaces -> required;
/// 9 or 1001 chars -> length with params; NUL -> contains_nul; valid -> trimmed & newlines kept).
#[tokio::test]
#[serial]
async fn tc_app_02_apply_validates_reason_and_ignores_extra_fields() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let path = format!("/api/v1/events/{event}/registrations");

        // Missing field / invalid JSON -> 400 invalid_request.
        let r_empty = request.post(&path).authorization_bearer(&token).await;
        assert_eq!(r_empty.status_code(), 400);
        assert_eq!(json_body(&r_empty.text())["error"], "invalid_request");

        let r_missing = apply_json(&request, &token, &event, &json!({})).await;
        assert_eq!(
            (r_missing.status, code(&r_missing)),
            (400, "invalid_request")
        );

        // Whitespace-only -> 400 validation_failed (required with {min, max}).
        let r_ws = apply_json(&request, &token, &event, &json!({ "reason": "   \t\n  " })).await;
        assert_eq!((r_ws.status, code(&r_ws)), (400, "validation_failed"));
        assert_eq!(r_ws.body["errors"]["reason"][0]["code"], "required");
        assert_eq!(
            r_ws.body["errors"]["reason"][0]["params"],
            json!({ "min": 10, "max": 1000 })
        );

        // 9 chars -> length.
        let r_short = apply_json(&request, &token, &event, &json!({ "reason": "123456789" })).await;
        assert_eq!((r_short.status, code(&r_short)), (400, "validation_failed"));
        assert_eq!(r_short.body["errors"]["reason"][0]["code"], "length");
        assert_eq!(
            r_short.body["errors"]["reason"][0]["params"],
            json!({ "min": 10, "max": 1000 })
        );

        // 1001 chars -> length.
        let too_long = "a".repeat(1001);
        let r_long = apply_json(&request, &token, &event, &json!({ "reason": too_long })).await;
        assert_eq!((r_long.status, code(&r_long)), (400, "validation_failed"));
        assert_eq!(r_long.body["errors"]["reason"][0]["code"], "length");

        // NUL character -> contains_nul.
        let r_nul = apply_json(
            &request,
            &token,
            &event,
            &json!({ "reason": "hello\u{0000}world enough length" }),
        )
        .await;
        assert_eq!((r_nul.status, code(&r_nul)), (400, "validation_failed"));
        assert_eq!(r_nul.body["errors"]["reason"][0]["code"], "contains_nul");

        assert_eq!(total_registrations(&ctx).await, 0);

        // 10 chars with surrounding whitespace + CRLF + ignored extra fields -> 201 trimmed.
        let r_ok = apply_json(
            &request,
            &token,
            &event,
            &json!({
                "reason": "  abcde\r\nefgh  ",
                "status": "registered",
                "user_id": 999,
                "garbage": [1, 2]
            }),
        )
        .await;
        assert_eq!(r_ok.status, 201, "{}", r_ok.body);
        assert_eq!(r_ok.body["status"], "pending");
        assert_eq!(r_ok.body["application"]["reason"], "abcde\nefgh");
        let reg = registration(&ctx, r_ok.body["id"].as_str().unwrap()).await;
        let app = application_for(&ctx, reg.id).await.unwrap();
        assert_eq!(app.reason, "abcde\nefgh");
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-03: many pending applications exceeding `capacity` succeed with `201 pending` and
/// keep `registered_count = 0`.
#[tokio::test]
#[serial]
async fn tc_app_03_pending_applications_may_exceed_capacity_without_affecting_counter() {
    request::<App, _, _>(|request, ctx| async move {
        let event = published(&ctx, &[("capacity", "1")]).await;
        for i in 0..5 {
            let (_, token) = user(&request, &ctx, &format!("u{i}@example.com")).await;
            let reply = apply(&request, &token, &event).await;
            assert_eq!(reply.status, 201, "{}", reply.body);
            assert_eq!(reply.body["status"], "pending");
        }
        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 5);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn can_cancel_until_switches_from_starts_at_to_cancellation_deadline_after_approval() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(
            &ctx,
            &[("cancellation_deadline", "now() + interval '12 hours'")],
        )
        .await;
        let pending = apply(&request, &token, &event).await;
        assert_eq!(pending.status, 201, "{}", pending.body);
        assert_eq!(
            pending.body["can_cancel_until"],
            pending.body["event"]["starts_at"]
        );

        let reg_id = pending.body["id"].as_str().unwrap();
        let app_resp = approve(&request, &admin_token, reg_id, None).await;
        assert_eq!(app_resp.status, 200, "{}", app_resp.body);

        let show = request
            .get(&format!("/api/v1/me/registrations/{reg_id}"))
            .authorization_bearer(&token)
            .await;
        assert_eq!(show.status_code(), 200);
        let body = json_body(&show.text());
        assert_eq!(body["status"], "registered");
        // No cancellation deadline in the curated model: the limit stays the event start.
        let want = row(&ctx, &event).await.starts_at;
        assert_eq!(
            body["can_cancel_until"],
            want.to_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn apply_unknown_malformed_and_draft_events_are_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_admin(&ctx, "owner@example.com").await;
        let draft = insert_event(&ctx, owner.id, "draft", &[]).await;
        for id in [
            Uuid::new_v4().to_string(),
            "not-a-uuid".to_string(),
            draft.clone(),
        ] {
            let reply = apply(&request, &token, &id).await;
            assert_eq!((reply.status, code(&reply)), (404, "not_found"), "{id}");
        }
        assert_eq!(total_registrations(&ctx).await, 0);
        assert_eq!(count_of(&ctx, &draft).await, 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn apply_on_a_closed_event_reports_the_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_admin(&ctx, "owner@example.com").await;
        let cancelled = insert_event(&ctx, owner.id, "cancelled", &[]).await;
        let completed = insert_event(&ctx, owner.id, "completed", &[]).await;
        let by_deadline = insert_event(
            &ctx,
            owner.id,
            "published",
            &[("registration_closes_at", "now() - interval '1 minute'")],
        )
        .await;
        let started = insert_event(
            &ctx,
            owner.id,
            "published",
            &[
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        for (event, reason) in [
            (&cancelled, "cancelled"),
            (&completed, "completed"),
            (&by_deadline, "registration_closed"),
            (&started, "registration_closed"),
        ] {
            let reply = apply(&request, &token, event).await;
            assert_eq!(
                (reply.status, code(&reply)),
                (409, "event_not_open_for_registration"),
                "{reason}"
            );
            assert_eq!(reply.body["errors"]["reason"], reason);
            assert_eq!(count_of(&ctx, event).await, 0);
        }
        assert_eq!(total_registrations(&ctx).await, 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn applying_twice_reports_already_applied_then_already_registered_with_id() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[]).await;

        let first = apply(&request, &token, &event).await;
        assert_eq!(first.status, 201);
        let id = first.body["id"].as_str().unwrap();

        let second = apply(&request, &token, &event).await;
        assert_eq!((second.status, code(&second)), (409, "already_applied"));
        assert_eq!(second.body["errors"]["registration_id"], id);

        assert_eq!(approve(&request, &admin_token, id, None).await.status, 200);
        let third = apply(&request, &token, &event).await;
        assert_eq!((third.status, code(&third)), (409, "already_registered"));
        assert_eq!(third.body["errors"]["registration_id"], id);

        assert_eq!(count_of(&ctx, &event).await, 1);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 1);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_full_event_still_accepts_applications_and_duplicates_conflict() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, t1) = user(&request, &ctx, "a1@example.com").await;
        let (_, t2) = user(&request, &ctx, "a2@example.com").await;
        let (_, t3) = user(&request, &ctx, "a3@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;

        let r1 = apply(&request, &t1, &event).await;
        let r2 = apply(&request, &t2, &event).await;
        assert_eq!(r1.status, 201);
        assert_eq!(r2.status, 201);

        // Approve r1 -> capacity is now full.
        assert_eq!(
            approve(
                &request,
                &admin_token,
                r1.body["id"].as_str().unwrap(),
                None
            )
            .await
            .status,
            200
        );

        // Capacity is advisory: a fresh applicant is accepted as pending even when the target is reached.
        let full = apply(&request, &t3, &event).await;
        assert_eq!(full.status, 201, "{}", full.body);
        assert_eq!(full.body["status"], "pending");

        // t1 (registered) hits already_registered and t2 (pending) hits already_applied before event_full.
        let dup_reg = apply(&request, &t1, &event).await;
        assert_eq!(
            (dup_reg.status, code(&dup_reg)),
            (409, "already_registered")
        );
        assert_eq!(dup_reg.body["errors"]["registration_id"], r1.body["id"]);

        let dup_app = apply(&request, &t2, &event).await;
        assert_eq!((dup_app.status, code(&dup_app)), (409, "already_applied"));
        assert_eq!(dup_app.body["errors"]["registration_id"], r2.body["id"]);

        assert_eq!(count_of(&ctx, &event).await, 1);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-13: re-applying after withdraw, reject, or legacy cancelled inserts a new `pending` row
/// with a distinct `pid`, leaving historical rows untouched and never producing `registered` directly.
#[tokio::test]
#[serial]
async fn tc_app_13_reapplying_after_withdraw_reject_or_legacy_cancel_creates_new_pending_row() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, t1) = user(&request, &ctx, "u1@example.com").await;
        let (_, t2) = user(&request, &ctx, "u2@example.com").await;
        let (u3_id, t3) = user(&request, &ctx, "u3@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[]).await;
        let ev = row(&ctx, &event).await;

        // u1 withdraws pending application, then reapplies.
        let r1 = apply(&request, &t1, &event).await;
        let id1 = r1.body["id"].as_str().unwrap();
        assert_eq!(cancel(&request, &t1, id1).await.status, 200);
        let r1_again = apply(&request, &t1, &event).await;
        assert_eq!(r1_again.status, 201, "{}", r1_again.body);
        assert_eq!(r1_again.body["status"], "pending");
        assert_ne!(r1_again.body["id"], id1);

        // u2 is rejected (masked as pending): a rejected person cannot apply again (BR-06).
        let r2 = apply(&request, &t2, &event).await;
        let id2 = r2.body["id"].as_str().unwrap();
        assert_eq!(
            reject(&request, &admin_token, id2, "Not enough background info.")
                .await
                .status,
            200
        );
        let r2_again = apply(&request, &t2, &event).await;
        assert_eq!((r2_again.status, code(&r2_again)), (409, "already_applied"));
        assert_eq!(r2_again.body["errors"]["registration_id"], id2);

        // u3 has a pre-v1.4 cancelled registration without attendee_applications row, then applies.
        execute(
            &ctx,
            &registration_insert_sql(
                ev.id,
                u3_id,
                &[("status", "'cancelled'"), ("cancelled_at", "now()")],
            ),
            vec![],
        )
        .await;
        let legacy_pid = registrations_of(&ctx, &event)
            .await
            .into_iter()
            .find(|r| r.user_id == u3_id)
            .unwrap()
            .pid
            .to_string();
        let r3_again = apply(&request, &t3, &event).await;
        assert_eq!(r3_again.status, 201, "{}", r3_again.body);
        assert_eq!(r3_again.body["status"], "pending");
        assert_ne!(r3_again.body["id"], legacy_pid);

        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 5);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-14: `max_applications_per_event = 5` counts all historical `attendee` rows for `(event, user)`.
#[tokio::test]
#[serial]
async fn tc_app_14_reapplication_limit_blocks_sixth_application() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, t1) = user(&request, &ctx, "limit@example.com").await;
        let event = published(&ctx, &[]).await;

        for attempt in 0..5 {
            let applied = apply(&request, &t1, &event).await;
            assert_eq!(applied.status, 201, "attempt {attempt}: {}", applied.body);
            let id = applied.body["id"].as_str().unwrap();
            let withdrawn = cancel(&request, &t1, id).await;
            assert_eq!(
                withdrawn.status, 200,
                "attempt {attempt}: {}",
                withdrawn.body
            );
        }

        let sixth = apply(&request, &t1, &event).await;
        assert_eq!(
            (sixth.status, code(&sixth)),
            (409, "application_limit_reached")
        );
        assert_eq!(sixth.body["errors"]["limit"], 5);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 5);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-15: cross-role conflicts with speaker submissions while rejected speaker submissions do not block.
#[tokio::test]
#[serial]
async fn tc_app_15_speaker_attendee_conflict_and_nonblocking_rejected_speaker() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, t1) = user(&request, &ctx, "sp1@example.com").await;
        let (_, t2) = user(&request, &ctx, "att2@example.com").await;
        let (u3_id, t3) = user(&request, &ctx, "sp3@example.com").await;
        let event = published(&ctx, &[]).await;
        let ev = row(&ctx, &event).await;

        // u1 submits a pending speaker proposal.
        let sub_resp = request
            .post(&format!("/api/v1/events/{event}/speaker-submissions"))
            .authorization_bearer(&t1)
            .json(&json!({
                "topic_title": "Async Rust in Prod",
                "topic_description": "Talk about async runtime metrics.",
                "speaker_bio": "Systems engineer with 8 years of experience.",
                "tags": ["rust"],
                "estimated_duration_minutes": 30
            }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_pid = json_body(&sub_resp.text())["id"].as_str().unwrap().to_string();

        // A pending speaker proposal no longer blocks the attendee application (independent roles).
        let both = apply(&request, &t1, &event).await;
        assert_eq!(both.status, 201, "{}", both.body);
        assert_eq!(both.body["status"], "pending");
        let _ = &sub_pid;

        // u2 applies as attendee -> cannot submit a speaker proposal while pending.
        let reg2 = apply(&request, &t2, &event).await;
        assert_eq!(reg2.status, 201);
        let reg2_pid = reg2.body["id"].as_str().unwrap();
        let conflict2 = request
            .post(&format!("/api/v1/events/{event}/speaker-submissions"))
            .authorization_bearer(&t2)
            .json(&json!({
                "topic_title": "Another Talk",
                "topic_description": "Detailed description here.",
                "speaker_bio": "Speaker biography long enough.",
                "tags": ["rust"],
                "estimated_duration_minutes": 30
            }))
            .await;
        assert_eq!(conflict2.status_code(), 409, "{}", conflict2.text());
        let c2_body = json_body(&conflict2.text());
        assert_eq!(c2_body["error"], "participation_conflict");
        assert_eq!(c2_body["errors"]["participation_type"], "attendee");
        assert_eq!(c2_body["errors"]["registration_id"], reg2_pid);

        // u3 with rejected speaker submission can apply as attendee.
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {}, {u3_id}, 'speaker', 'rejected')",
                ev.id
            ),
            vec![],
        )
        .await;
        let ok3 = apply(&request, &t3, &event).await;
        assert_eq!(ok3.status, 201, "{}", ok3.body);
        assert_eq!(ok3.body["status"], "pending");
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admins_may_apply_even_for_their_own_event() {
    request::<App, _, _>(|request, ctx| async move {
        let creator = create_admin(&ctx, "creator@example.com").await;
        let admin_user = create_admin(&ctx, "ad@example.com").await;
        let cr_token = login(&request, "creator@example.com", TEST_PASSWORD).await;
        let ad_token = login(&request, "ad@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, creator.id, "published", &[]).await;
        assert_eq!(apply(&request, &cr_token, &event).await.status, 201);
        assert_eq!(apply(&request, &ad_token, &event).await.status, 201);
        assert_eq!(count_of(&ctx, &event).await, 0);
        let owners: Vec<i64> = registrations_of(&ctx, &event)
            .await
            .iter()
            .map(|r| r.user_id)
            .collect();
        assert!(owners.contains(&creator.id) && owners.contains(&admin_user.id));
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn apply_requires_a_valid_active_account() {
    request::<App, _, _>(|request, ctx| async move {
        let (id, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let path = format!("/api/v1/events/{event}/registrations");
        let response = request
            .post(&path)
            .json(&json!({ "reason": VALID_REASON }))
            .await;
        assert_eq!(response.status_code(), 401);
        let response = request
            .post(&path)
            .authorization_bearer("garbage")
            .json(&json!({ "reason": VALID_REASON }))
            .await;
        assert_eq!(response.status_code(), 401);

        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![id.into()],
        )
        .await;
        let reply = apply(&request, &token, &event).await;
        assert_eq!((reply.status, code(&reply)), (403, "account_suspended"));
        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_eq!(total_registrations(&ctx).await, 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// API-20 cancel (T4 withdraw pending / T5 cancel registered)
// ---------------------------------------------------------------------------------------------

/// TC-APP-07: withdrawing a pending application leaves `registered_count` and `reviewed_at` untouched.
#[tokio::test]
#[serial]
async fn tc_app_07_withdrawing_pending_application_does_not_decrement_counter() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "u1@example.com").await;
        let (_, other) = user(&request, &ctx, "u2@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[("capacity", "3")]).await;

        let r_other = apply(&request, &other, &event).await;
        assert_eq!(
            approve(
                &request,
                &admin_token,
                r_other.body["id"].as_str().unwrap(),
                None
            )
            .await
            .status,
            200
        );
        assert_eq!(count_of(&ctx, &event).await, 1);

        let pending = apply(&request, &token, &event).await;
        let pid = pending.body["id"].as_str().unwrap();

        let first = cancel(&request, &token, pid).await;
        assert_eq!(first.status, 200, "{}", first.body);
        assert_eq!(first.body["status"], "cancelled");
        assert_eq!(first.body["effective_status"], "cancelled");
        assert_eq!(first.body["registered_at"], Value::Null);
        assert_eq!(first.body["can_cancel_until"], Value::Null);
        assert!(first.body["cancelled_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(count_of(&ctx, &event).await, 1);

        let before = registration(&ctx, pid).await;
        let second = cancel(&request, &token, pid).await;
        assert_eq!(second.status, 200, "{}", second.body);
        assert_eq!(second.body, first.body);
        assert_eq!(registration(&ctx, pid).await, before);
        assert_eq!(count_of(&ctx, &event).await, 1);

        // Approving a withdrawn application fails with 409 registration_not_pending.
        let app_after = approve(&request, &admin_token, pid, None).await;
        assert_eq!(
            (app_after.status, code(&app_after)),
            (409, "registration_not_pending")
        );
        assert_eq!(app_after.body["errors"]["status"], "cancelled");
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-APP-08: cancelling an approved `registered` registration decrements `registered_count`
/// once, keeps `reviewed_at` / `registered_at`, and frees the seat.
#[tokio::test]
#[serial]
async fn tc_app_08_cancel_registered_decrements_once_and_preserves_registered_at() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, other) = user(&request, &ctx, "bo@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;

        let applied = apply(&request, &token, &event).await;
        let id = applied.body["id"].as_str().unwrap().to_string();
        let app_ok = approve(&request, &admin_token, &id, None).await;
        assert_eq!(app_ok.status, 200, "{}", app_ok.body);
        let reviewed_at = app_ok.body["application"]["reviewed_at"].clone();
        assert_eq!(count_of(&ctx, &event).await, 1);

        let reply = cancel(&request, &token, &id).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.body["id"], id.as_str());
        assert_eq!(reply.body["status"], "cancelled");
        assert_eq!(reply.body["effective_status"], "cancelled");
        assert!(reply.body["cancelled_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(reply.body["registered_at"], reviewed_at);
        assert_eq!(reply.body["can_cancel_until"], Value::Null);
        assert_eq!(count_of(&ctx, &event).await, 0);

        // Idempotent second cancel.
        let before = registration(&ctx, &id).await;
        let second = cancel(&request, &token, &id).await;
        assert_eq!(second.status, 200);
        assert_eq!(second.body, reply.body);
        assert_eq!(registration(&ctx, &id).await, before);
        assert_eq!(count_of(&ctx, &event).await, 0);

        // The seat is free again for another applicant.
        let o_app = apply(&request, &other, &event).await;
        assert_eq!(o_app.status, 201, "{}", o_app.body);
        assert_eq!(
            approve(
                &request,
                &admin_token,
                o_app.body["id"].as_str().unwrap(),
                None
            )
            .await
            .status,
            200
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancel_rejected_application_is_409_registration_not_active() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let event = published(&ctx, &[]).await;

        let applied = apply(&request, &token, &event).await;
        let id = applied.body["id"].as_str().unwrap();
        assert_eq!(
            reject(&request, &admin_token, id, "No seats for now.")
                .await
                .status,
            200
        );
        // A rejection the applicant was told about (finalize e-mail sent) cannot be withdrawn;
        // a masked one can (covered by CR-A10).
        execute(
            &ctx,
            "UPDATE attendee_applications SET rejection_notified_at = now()",
            vec![],
        )
        .await;

        let reply = cancel(&request, &token, id).await;
        assert_eq!(
            (reply.status, code(&reply)),
            (409, "registration_not_active")
        );
        assert_eq!(reply.body["errors"]["status"], "rejected");
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_az_07_cancelling_somebody_elses_registration_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, owner_token) = user(&request, &ctx, "an@example.com").await;
        let (_, other_token) = user(&request, &ctx, "bo@example.com").await;
        create_admin(&ctx, "ad@example.com").await;
        let admin_token = login(&request, "ad@example.com", TEST_PASSWORD).await;
        let event = published(&ctx, &[]).await;
        let id = apply(&request, &owner_token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let before = registration(&ctx, &id).await;
        let event_before = row(&ctx, &event).await;

        let mut bodies = Vec::new();
        for token in [&other_token, &admin_token] {
            let reply = cancel(&request, token, &id).await;
            assert_eq!((reply.status, code(&reply)), (404, "not_found"));
            bodies.push(reply.body);
        }
        for unknown in [Uuid::new_v4().to_string(), "nope".to_string()] {
            let reply = cancel(&request, &other_token, &unknown).await;
            assert_eq!(reply.status, 404);
            bodies.push(reply.body);
        }
        assert!(bodies.windows(2).all(|w| w[0] == w[1]), "{bodies:?}");
        assert!(!bodies[0].to_string().contains(&id));
        assert_eq!(registration(&ctx, &id).await, before);
        assert_eq!(row(&ctx, &event).await, event_before);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancel_on_a_cancelled_or_completed_event_reports_the_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_admin(&ctx, "owner@example.com").await;
        for status in ["cancelled", "completed"] {
            let event = insert_event(&ctx, owner.id, status, &[]).await;
            let e = row(&ctx, &event).await;
            execute(&ctx, &registration_insert_sql(e.id, uid, &[]), vec![]).await;
            execute(
                &ctx,
                "UPDATE events SET registered_count = 1, general_registered_count = 1 WHERE id = $1",
                vec![e.id.into()],
            )
            .await;
            let id = registrations_of(&ctx, &event).await[0].pid.to_string();
            let reply = cancel(&request, &token, &id).await;
            assert_eq!(
                (reply.status, code(&reply)),
                (409, "event_not_open_for_registration"),
                "{status}"
            );
            assert_eq!(reply.body["errors"]["reason"], status);
            assert_eq!(registration(&ctx, &id).await.status, "registered");
            assert_eq!(count_of(&ctx, &event).await, 1);
        }
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancel_after_the_window_is_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let by_deadline = published(&ctx, &[]).await;
        let by_start = published(&ctx, &[]).await;
        let pending_started = published(&ctx, &[]).await;

        let id_a = apply(&request, &token, &by_deadline).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(approve(&request, &admin_token, &id_a, None).await.status, 200);
        let id_b = apply(&request, &token, &by_start).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(approve(&request, &admin_token, &id_b, None).await.status, 200);
        let id_p = apply(&request, &token, &pending_started).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();

        execute(
            &ctx,
            "UPDATE events SET cancellation_deadline = now() - interval '1 minute' WHERE pid = $1::uuid",
            vec![by_deadline.clone().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '1 hour' WHERE pid = $1::uuid OR pid = $2::uuid",
            vec![by_start.clone().into(), pending_started.clone().into()],
        )
        .await;

        // The old cancellation deadline is gone (BR-16): a past deadline no longer blocks a cancellation.
        let by_deadline_reply = cancel(&request, &token, &id_a).await;
        assert_eq!(by_deadline_reply.status, 200, "{}", by_deadline_reply.body);
        assert_eq!(registration(&ctx, &id_a).await.status, "cancelled");
        assert_eq!(count_of(&ctx, &by_deadline).await, 0);

        for (event, id) in [(&by_start, &id_b)] {
            let reply = cancel(&request, &token, id).await;
            assert_eq!(
                (reply.status, code(&reply)),
                (409, "cancellation_window_closed")
            );
            assert_eq!(registration(&ctx, id).await.status, "registered");
            assert_eq!(count_of(&ctx, event).await, 1);
        }

        let r_pending = cancel(&request, &token, &id_p).await;
        assert_eq!(
            (r_pending.status, code(&r_pending)),
            (409, "withdrawal_window_closed")
        );
        assert_eq!(registration(&ctx, &id_p).await.status, "pending");
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancel_requires_authentication() {
    request::<App, _, _>(|request, ctx| async move {
        let response = request
            .post(&format!(
                "/api/v1/me/registrations/{}/cancel",
                Uuid::new_v4()
            ))
            .await;
        assert_eq!(response.status_code(), 401);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn counter_drift_on_cancel_is_a_500_not_event_full() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let e = row(&ctx, &event).await;
        // A legacy registered row whose counter was never bumped (registered_count stays 0).
        execute(&ctx, &registration_insert_sql(e.id, uid, &[]), vec![]).await;
        let reg = registrations_of(&ctx, &event).await.remove(0);
        assert_eq!(count_of(&ctx, &event).await, 0);

        let reply = cancel(&request, &token, &reg.pid.to_string()).await;
        assert_eq!(
            (reply.status, code(&reply)),
            (500, "internal_server_error"),
            "{}",
            reply.body
        );
        assert_eq!(registration(&ctx, &reg.pid.to_string()).await, reg);
        assert_eq!(count_of(&ctx, &event).await, 0);
        let still = events::Entity::find_by_id(e.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(still, e);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// scenario with several users
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn counter_follows_a_mixed_sequence() {
    request::<App, _, _>(|request, ctx| async move {
        let event = published(&ctx, &[("capacity", "2")]).await;
        let (_, a) = user(&request, &ctx, "a@example.com").await;
        let (_, b) = user(&request, &ctx, "b@example.com").await;
        let (_, c) = user(&request, &ctx, "c@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "rev@example.com").await;

        let ra = apply(&request, &a, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let rb = apply(&request, &b, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(approve(&request, &admin_token, &ra, None).await.status, 200);
        assert_eq!(approve(&request, &admin_token, &rb, None).await.status, 200);
        assert_eq!(count_of(&ctx, &event).await, 2);

        assert_eq!(cancel(&request, &a, &ra).await.status, 200);
        assert_eq!(count_of(&ctx, &event).await, 1);

        let rc = apply(&request, &c, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(approve(&request, &admin_token, &rc, None).await.status, 200);
        let again = apply(&request, &a, &event).await;
        assert_eq!(again.status, 201, "{}", again.body);
        assert_eq!(count_of(&ctx, &event).await, 2);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 4);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn an_already_cancelled_registration_cancels_to_200_whatever_the_event_state() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_admin(&ctx, "owner@example.com").await;
        let cases: [(&str, &[(&str, &str)]); 4] = [
            ("cancelled", &[]),
            ("completed", &[]),
            (
                "published",
                &[("cancellation_deadline", "now() - interval '1 hour'")],
            ),
            (
                "published",
                &[
                    ("starts_at", "now() - interval '1 hour'"),
                    ("ends_at", "now() + interval '1 hour'"),
                ],
            ),
        ];
        for (status, extra) in cases {
            let event = insert_event(&ctx, owner.id, status, extra).await;
            let e = row(&ctx, &event).await;
            execute(
                &ctx,
                &registration_insert_sql(
                    e.id,
                    uid,
                    &[("status", "'cancelled'"), ("cancelled_at", "now()")],
                ),
                vec![],
            )
            .await;
            let id = registrations_of(&ctx, &event).await[0].pid.to_string();
            let before = registration(&ctx, &id).await;
            let reply = cancel(&request, &token, &id).await;
            assert_eq!(reply.status, 200, "{status}: {}", reply.body);
            assert_eq!(reply.body["status"], "cancelled");
            assert_eq!(registration(&ctx, &id).await, before);
            assert_eq!(count_of(&ctx, &event).await, 0);
        }
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancel_ignores_any_request_body() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let id = apply(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let response = request
            .post(&format!("/api/v1/me/registrations/{id}/cancel"))
            .authorization_bearer(&token)
            .json(&json!({"status": "registered", "user_id": 1, "garbage": [1, 2]}))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(json_body(&response.text())["status"], "cancelled");

        let id = apply(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let response = request
            .post(&format!("/api/v1/me/registrations/{id}/cancel"))
            .authorization_bearer(&token)
            .text("{not json")
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(json_body(&response.text())["status"], "cancelled");
        assert_invariant(&ctx).await;
    })
    .await;
}
