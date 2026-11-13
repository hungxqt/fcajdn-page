//! Endpoints #32 and #16 (design 8.7.1, 8.7.2, 9.6, 9.7, TC-AZ-07). Every scenario ends with the
//! 19.3 counter invariant.

use event_platform::{
    app::App,
    models::{
        _entities::{event_registrations, events},
        events::Model as EventModel,
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_speaker, create_user, execute, insert_event, login,
    registration_insert_sql, row, TEST_PASSWORD,
};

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

async fn register(request: &TestServer, token: &str, event: &str) -> Reply {
    let response = request
        .post(&format!("/api/v1/events/{event}/registrations"))
        .authorization_bearer(token)
        .await;
    Reply {
        status: response.status_code().as_u16(),
        location: response
            .maybe_header("location")
            .map(|v| v.to_str().unwrap().to_string()),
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

/// A published event owned by a fresh speaker; `extra` overrides columns.
async fn published(ctx: &AppContext, extra: &[(&str, &str)]) -> String {
    let owner = create_speaker(ctx, &format!("owner-{}@example.com", Uuid::new_v4())).await;
    insert_event(ctx, owner.id, Some(owner.id), "published", extra).await
}

async fn count_of(ctx: &AppContext, event: &str) -> i32 {
    row(ctx, event).await.registered_count
}

async fn registrations_of(ctx: &AppContext, event: &str) -> Vec<event_registrations::Model> {
    let id = row(ctx, event).await.id;
    event_registrations::Entity::find()
        .filter(event_registrations::Column::EventId.eq(id))
        .all(&ctx.db)
        .await
        .unwrap()
}

async fn registration(ctx: &AppContext, pid: &str) -> event_registrations::Model {
    event_registrations::Entity::find()
        .filter(event_registrations::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("registration exists")
}

async fn assert_invariant(ctx: &AppContext) {
    let bad = EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap();
    assert!(bad.is_empty(), "counter mismatch: {bad:?}");
}

async fn total_registrations(ctx: &AppContext) -> u64 {
    event_registrations::Entity::find()
        .count(&ctx.db)
        .await
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// register
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn register_creates_a_registration() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[("capacity", "5")]).await;
        let e = row(&ctx, &event).await;

        let reply = register(&request, &token, &event).await;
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
                "can_cancel_until",
                "cancelled_at",
                "effective_status",
                "event",
                "id",
                "registered_at",
                "status"
            ]
        );
        assert_eq!(body["status"], "registered");
        assert_eq!(body["effective_status"], "registered");
        assert_eq!(body["cancelled_at"], Value::Null);
        assert!(body["registered_at"].as_str().unwrap().ends_with('Z'));
        // No cancellation_deadline: falls back to starts_at.
        assert_eq!(body["can_cancel_until"], body["event"]["starts_at"]);
        assert!(body["can_cancel_until"].as_str().unwrap().ends_with('Z'));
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

        // DB.
        assert_eq!(count_of(&ctx, &event).await, 1);
        let regs = registrations_of(&ctx, &event).await;
        assert_eq!(regs.len(), 1);
        assert_eq!(regs[0].pid.to_string(), id);
        assert_eq!(regs[0].status, "registered");
        assert!(regs[0].cancelled_at.is_none());
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn can_cancel_until_uses_the_cancellation_deadline() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(
            &ctx,
            &[("cancellation_deadline", "now() + interval '12 hours'")],
        )
        .await;
        let reply = register(&request, &token, &event).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        assert_ne!(
            reply.body["can_cancel_until"],
            reply.body["event"]["starts_at"]
        );
        let want = row(&ctx, &event).await.cancellation_deadline.unwrap();
        assert_eq!(
            reply.body["can_cancel_until"],
            want.to_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn register_unknown_malformed_and_draft_events_are_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let draft = insert_event(&ctx, owner.id, Some(owner.id), "draft", &[]).await;
        for id in [
            Uuid::new_v4().to_string(),
            "not-a-uuid".to_string(),
            draft.clone(),
        ] {
            let reply = register(&request, &token, &id).await;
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
async fn register_on_a_closed_event_reports_the_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let cancelled = insert_event(&ctx, owner.id, Some(owner.id), "cancelled", &[]).await;
        let completed = insert_event(&ctx, owner.id, Some(owner.id), "completed", &[]).await;
        let by_deadline = insert_event(
            &ctx,
            owner.id,
            Some(owner.id),
            "published",
            &[("registration_closes_at", "now() - interval '1 minute'")],
        )
        .await;
        let started = insert_event(
            &ctx,
            owner.id,
            Some(owner.id),
            "published",
            &[
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        // Registration closes before the start, so a past start does not matter once the
        // deadline is in the future.
        for (event, reason) in [
            (&cancelled, "cancelled"),
            (&completed, "completed"),
            (&by_deadline, "registration_closed"),
            (&started, "registration_closed"),
        ] {
            let reply = register(&request, &token, event).await;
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
async fn registering_twice_is_already_registered_with_the_registration_id() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let first = register(&request, &token, &event).await;
        assert_eq!(first.status, 201);
        let second = register(&request, &token, &event).await;
        assert_eq!((second.status, code(&second)), (409, "already_registered"));
        assert_eq!(second.body["errors"]["registration_id"], first.body["id"]);
        assert_eq!(count_of(&ctx, &event).await, 1);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 1);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_full_event_rejects_registration() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, t1) = user(&request, &ctx, "a1@example.com").await;
        let (_, t2) = user(&request, &ctx, "a2@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        assert_eq!(register(&request, &t1, &event).await.status, 201);
        let reply = register(&request, &t2, &event).await;
        assert_eq!((reply.status, code(&reply)), (409, "event_full"));
        assert_eq!(count_of(&ctx, &event).await, 1);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 1);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn already_registered_wins_over_event_full() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let first = register(&request, &token, &event).await;
        assert_eq!(first.status, 201);
        let reply = register(&request, &token, &event).await;
        assert_eq!((reply.status, code(&reply)), (409, "already_registered"));
        assert_eq!(reply.body["errors"]["registration_id"], first.body["id"]);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reregistering_after_a_cancel_keeps_the_pid() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let first = register(&request, &token, &event).await;
        let id = first.body["id"].as_str().unwrap().to_string();
        assert_eq!(cancel(&request, &token, &id).await.status, 200);
        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_eq!(registration(&ctx, &id).await.status, "cancelled");

        let again = register(&request, &token, &event).await;
        assert_eq!(again.status, 201, "{}", again.body);
        assert_eq!(again.body["id"], id.as_str());
        assert_eq!(again.body["status"], "registered");
        assert_eq!(again.body["cancelled_at"], Value::Null);
        assert_eq!(count_of(&ctx, &event).await, 1);
        let regs = registrations_of(&ctx, &event).await;
        assert_eq!(regs.len(), 1);
        assert_eq!(regs[0].status, "registered");
        assert!(regs[0].cancelled_at.is_none());
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speakers_and_admins_may_register_even_for_their_own_event() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "sp@example.com").await;
        let admin = create_admin(&ctx, "ad@example.com").await;
        let sp_token = login(&request, "sp@example.com", TEST_PASSWORD).await;
        let ad_token = login(&request, "ad@example.com", TEST_PASSWORD).await;
        let event = insert_event(&ctx, speaker.id, Some(speaker.id), "published", &[]).await;
        assert_eq!(register(&request, &sp_token, &event).await.status, 201);
        assert_eq!(register(&request, &ad_token, &event).await.status, 201);
        assert_eq!(count_of(&ctx, &event).await, 2);
        let owners: Vec<i64> = registrations_of(&ctx, &event)
            .await
            .iter()
            .map(|r| r.user_id)
            .collect();
        assert!(owners.contains(&speaker.id) && owners.contains(&admin.id));
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn register_requires_a_valid_active_account() {
    request::<App, _, _>(|request, ctx| async move {
        let (id, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let path = format!("/api/v1/events/{event}/registrations");
        let response = request.post(&path).await;
        assert_eq!(response.status_code(), 401);
        let response = request.post(&path).authorization_bearer("garbage").await;
        assert_eq!(response.status_code(), 401);

        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![id.into()],
        )
        .await;
        let reply = register(&request, &token, &event).await;
        assert_eq!((reply.status, code(&reply)), (403, "account_suspended"));
        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_eq!(total_registrations(&ctx).await, 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn register_ignores_any_request_body() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[]).await;
        let response = request
            .post(&format!("/api/v1/events/{event}/registrations"))
            .authorization_bearer(&token)
            .json(&json!({"status": "cancelled", "user_id": 1, "garbage": [1, 2]}))
            .await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        assert_eq!(json_body(&response.text())["status"], "registered");
        let response = request
            .post(&format!("/api/v1/events/{}/registrations", Uuid::new_v4()))
            .authorization_bearer(&token)
            .text("{not json")
            .await;
        assert_eq!(response.status_code(), 404);
        assert_invariant(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// cancel
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn cancel_marks_the_registration_and_frees_the_seat() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let id = register(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(count_of(&ctx, &event).await, 1);

        let reply = cancel(&request, &token, &id).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.body["id"], id.as_str());
        assert_eq!(reply.body["status"], "cancelled");
        assert_eq!(reply.body["effective_status"], "cancelled");
        assert!(reply.body["cancelled_at"].as_str().unwrap().ends_with('Z'));
        let r = registration(&ctx, &id).await;
        assert_eq!(r.status, "cancelled");
        assert!(r.cancelled_at.is_some());
        assert_eq!(count_of(&ctx, &event).await, 0);
        assert_invariant(&ctx).await;

        // The seat is free again.
        let (_, other) = user(&request, &ctx, "bo@example.com").await;
        assert_eq!(register(&request, &other, &event).await.status, 201);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cancelling_twice_is_a_200_without_change() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "an@example.com").await;
        let (_, other) = user(&request, &ctx, "bo@example.com").await;
        let event = published(&ctx, &[]).await;
        let id = register(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(register(&request, &other, &event).await.status, 201);
        let first = cancel(&request, &token, &id).await;
        assert_eq!(first.status, 200);
        let before = registration(&ctx, &id).await;
        assert_eq!(count_of(&ctx, &event).await, 1);

        let second = cancel(&request, &token, &id).await;
        assert_eq!(second.status, 200, "{}", second.body);
        assert_eq!(second.body, first.body);
        assert_eq!(registration(&ctx, &id).await, before);
        assert_eq!(count_of(&ctx, &event).await, 1);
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
        let id = register(&request, &owner_token, &event).await.body["id"]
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
        // Same body as for an unknown id and a malformed one.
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
        let owner = create_speaker(&ctx, "owner@example.com").await;
        for status in ["cancelled", "completed"] {
            let event = insert_event(&ctx, owner.id, Some(owner.id), status, &[]).await;
            let e = row(&ctx, &event).await;
            execute(&ctx, &registration_insert_sql(e.id, uid, &[]), vec![]).await;
            execute(
                &ctx,
                "UPDATE events SET registered_count = 1 WHERE id = $1",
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
        // Deadline passed, event still in the future.
        let by_deadline = published(&ctx, &[]).await;
        // No deadline, start passed (event still running).
        let by_start = published(&ctx, &[]).await;
        let id_a = register(&request, &token, &by_deadline).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let id_b = register(&request, &token, &by_start).await.body["id"]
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
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '1 hour' WHERE pid = $1::uuid",
            vec![by_start.clone().into()],
        )
        .await;
        for (event, id) in [(&by_deadline, &id_a), (&by_start, &id_b)] {
            let reply = cancel(&request, &token, id).await;
            assert_eq!(
                (reply.status, code(&reply)),
                (409, "cancellation_window_closed")
            );
            assert_eq!(registration(&ctx, id).await.status, "registered");
            assert_eq!(count_of(&ctx, event).await, 1);
        }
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
        // A registered row whose counter was never bumped (registered_count stays 0).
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
        // Rolled back: the registration is still registered and the counter untouched.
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
        let ra = register(&request, &a, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(register(&request, &b, &event).await.status, 201);
        assert_eq!(code(&register(&request, &c, &event).await), "event_full");
        assert_eq!(count_of(&ctx, &event).await, 2);
        assert_eq!(cancel(&request, &a, &ra).await.status, 200);
        assert_eq!(register(&request, &c, &event).await.status, 201);
        let again = register(&request, &a, &event).await;
        assert_eq!((again.status, code(&again)), (409, "event_full"));
        assert_eq!(count_of(&ctx, &event).await, 2);
        assert_eq!(registrations_of(&ctx, &event).await.len(), 3);
        assert_invariant(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn an_already_cancelled_registration_cancels_to_200_whatever_the_event_state() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, token) = user(&request, &ctx, "an@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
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
            let event = insert_event(&ctx, owner.id, Some(owner.id), status, extra).await;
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
        let id = register(&request, &token, &event).await.body["id"]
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
        // A non-JSON body on a real own registration: re-register, then cancel with garbage.
        let id = register(&request, &token, &event).await.body["id"]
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
