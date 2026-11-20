//! Shared helpers for the v1.7 request tests (`waitlist.rs`, `speaker_fallback.rs`).
#![allow(dead_code)]

use event_platform::models::events::Model as EventModel;
use loco_rs::{app::AppContext, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::Value;
use uuid::Uuid;

use crate::support::{create_admin, create_user, insert_event, login, row, TEST_PASSWORD};

pub(crate) const REASON: &str = "Tôi muốn tham dự để học hỏi kinh nghiệm vận hành thực tế.";

/// One HTTP reply.
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) body: Value,
    pub(crate) location: Option<String>,
}

impl Reply {
    pub(crate) fn code(&self) -> &str {
        self.body["error"].as_str().unwrap_or_default()
    }
}

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

pub(crate) async fn post(
    request: &TestServer,
    token: Option<&str>,
    path: &str,
    body: Option<Value>,
) -> Reply {
    let mut req = request.post(path);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    if let Some(b) = body {
        req = req.json(&b);
    }
    let response = req.await;
    Reply {
        status: response.status_code().as_u16(),
        location: response
            .maybe_header("location")
            .map(|v| v.to_str().unwrap().to_string()),
        body: json_body(&response.text()),
    }
}

pub(crate) async fn patch(request: &TestServer, token: &str, path: &str, body: Value) -> Reply {
    let response = request
        .patch(path)
        .authorization_bearer(token)
        .json(&body)
        .await;
    Reply {
        status: response.status_code().as_u16(),
        location: None,
        body: json_body(&response.text()),
    }
}

pub(crate) async fn get(
    request: &TestServer,
    token: Option<&str>,
    path: &str,
    query: &[(&str, &str)],
) -> Reply {
    let mut req = request.get(path);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let response = req.await;
    Reply {
        status: response.status_code().as_u16(),
        location: None,
        body: json_body(&response.text()),
    }
}

/// A verified active user: `(id, pid, token)`.
pub(crate) async fn user(
    request: &TestServer,
    ctx: &AppContext,
    email: &str,
) -> (i64, String, String) {
    let u = create_user(ctx, email, TEST_PASSWORD, true).await;
    (
        u.id,
        u.pid.to_string(),
        login(request, email, TEST_PASSWORD).await,
    )
}

/// A verified active admin: `(id, pid, token)`.
pub(crate) async fn admin(
    request: &TestServer,
    ctx: &AppContext,
    email: &str,
) -> (i64, String, String) {
    let u = create_admin(ctx, email).await;
    (
        u.id,
        u.pid.to_string(),
        login(request, email, TEST_PASSWORD).await,
    )
}

/// A published event (owned by a fresh admin); `extra` overrides columns (SQL literals).
pub(crate) async fn published(ctx: &AppContext, extra: &[(&str, &str)]) -> String {
    let owner = create_admin(ctx, &format!("owner-{}@example.com", Uuid::new_v4())).await;
    insert_event(ctx, owner.id, "published", extra).await
}

pub(crate) async fn event_row(ctx: &AppContext, pid: &str) -> EventModel {
    row(ctx, pid).await
}

pub(crate) async fn exec(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub(crate) async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    let r = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .expect("one row");
    r.try_get_by_index::<i64>(0).unwrap()
}

pub(crate) async fn text(ctx: &AppContext, sql: &str) -> Option<String> {
    let r = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))?;
    r.try_get_by_index::<Option<String>>(0).unwrap()
}

/// Seed `n` confirmed attendees (registered rows + counter bump) so the event is full or nearly.
pub(crate) async fn seed_registered(ctx: &AppContext, event_pid: &str, n: usize) {
    let e = row(ctx, event_pid).await;
    for _ in 0..n {
        let u = create_user(
            ctx,
            &format!("seat-{}@example.com", Uuid::new_v4()),
            TEST_PASSWORD,
            true,
        )
        .await;
        exec(
            ctx,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, capacity_source, registered_at) \
                 VALUES (gen_random_uuid(), {}, {}, 'attendee', 'registered', 'general', now())",
                e.id, u.id
            ),
        )
        .await;
        exec(
            ctx,
            &format!(
                "UPDATE events SET registered_count = registered_count + 1, general_registered_count = general_registered_count + 1 WHERE id = {}",
                e.id
            ),
        )
        .await;
    }
}

/// Seed `n` historical `cancelled` attendee rows of a user (application quota).
pub(crate) async fn seed_cancelled_attempts(
    ctx: &AppContext,
    event_pid: &str,
    user_id: i64,
    n: usize,
) {
    let e = row(ctx, event_pid).await;
    for _ in 0..n {
        exec(
            ctx,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, cancelled_at) \
                 VALUES (gen_random_uuid(), {}, {user_id}, 'attendee', 'cancelled', now(), now())",
                e.id
            ),
        )
        .await;
    }
}

pub(crate) async fn suspend(ctx: &AppContext, user_id: i64) {
    exec(
        ctx,
        &format!(
            "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = {user_id}"
        ),
    )
    .await;
}

/// Two-ledger invariants: `general_registered_count <= capacity`, `registered_count = general + extra`,
/// and all 6 §19.3.10 checks hold for every event.
pub(crate) async fn assert_invariant(ctx: &AppContext) {
    let bad = EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap();
    assert!(bad.is_empty(), "counter mismatch: {bad:?}");
    let over = scalar(
        ctx,
        "SELECT count(*)::bigint FROM events WHERE general_registered_count > capacity",
    )
    .await;
    assert_eq!(over, 0, "general_registered_count > capacity");
    let v110 = EventModel::reconcile_v110_invariants(&ctx.db)
        .await
        .unwrap();
    assert!(v110.is_clean(), "19.3.10 invariant violation: {v110:?}");
}

pub(crate) async fn status_of(ctx: &AppContext, registration_pid: &str) -> String {
    text(
        ctx,
        &format!("SELECT status::text FROM event_participations WHERE pid = '{registration_pid}'"),
    )
    .await
    .expect("registration exists")
}

pub(crate) async fn outbox_count(ctx: &AppContext, event_type: &str) -> i64 {
    scalar(
        ctx,
        &format!("SELECT count(*)::bigint FROM outbox_events WHERE event_type = '{event_type}'"),
    )
    .await
}

pub(crate) async fn email_count(ctx: &AppContext, notification_type: &str) -> i64 {
    scalar(
        ctx,
        &format!(
            "SELECT count(*)::bigint FROM email_notifications WHERE notification_type = '{notification_type}'"
        ),
    )
    .await
}

pub(crate) fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v
        .as_object()
        .unwrap_or_else(|| panic!("not an object: {v}"))
        .keys()
        .cloned()
        .collect();
    k.sort_unstable();
    k
}
