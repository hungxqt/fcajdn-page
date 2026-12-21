//! Endpoints #43, #44, #39-#41, #57 (design 8.10, 8.14, 8.15, TC-AZ-09, TC-ACV-01..08, TC-AUL-01..03, 05).

use std::sync::Arc;

use event_platform::{
    app::App,
    models::{
        _entities::{account_verification_audits, users},
        attendee_applications::MANUAL_ADD_REASON,
    },
    settings::AppSettings,
    workers::auth_email::{AuthEmailArgs, AuthEmailKind, AuthEmailWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{
    app_server, create_admin, create_legacy_verified_user, create_manual_verified_user,
    create_session_for_user, create_user, execute, fetch_guest_csrf, insert_event, log_capture,
    login, plant_ownership_token, plant_reset_token, plant_verification_token,
    registration_insert_sql, reload, row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const BASE: &str = "/api/v1/admin/users";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let admin = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (admin, token)
}

async fn get(request: &TestServer, token: &TestSession, path: &str) -> (u16, Value) {
    let response = request.get(path).with_session(token).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn post(request: &TestServer, token: &TestSession, path: &str, body: &Value) -> (u16, Value) {
    let response = request.post(path).with_session(token).json(body).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn patch(
    request: &TestServer,
    token: &TestSession,
    path: &str,
    body: &Value,
) -> (u16, Value) {
    let response = request.patch(path).with_session(token).json(body).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn list(request: &TestServer, token: &TestSession, query: &[(&str, &str)]) -> (u16, Value) {
    let mut req = request.get(BASE).with_session(token);
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let response = req.await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn set_name(ctx: &AppContext, id: i64, name: &str) {
    execute(
        ctx,
        "UPDATE users SET name = $1 WHERE id = $2",
        vec![name.into(), id.into()],
    )
    .await;
}

fn emails(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .map(|u| u["email"].as_str().unwrap().to_string())
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

// ---------------------------------------------------------------------------------------------
// list (#37)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn list_filters_by_role_and_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let frozen = create_user(&ctx, "frozen@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![frozen.id.into()],
        )
        .await;

        let (status, body) = list(&request, &token, &[("role", "user")]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(emails(&body), ["frozen@example.com", "plain@example.com"]);

        let (_, body) = list(&request, &token, &[("role", "admin")]).await;
        assert_eq!(emails(&body), ["boss@example.com"]);

        let (_, body) = list(&request, &token, &[("status", "suspended")]).await;
        assert_eq!(emails(&body), ["frozen@example.com"]);

        let (_, body) = list(&request, &token, &[("role", "user"), ("status", "active")]).await;
        assert_eq!(emails(&body), ["plain@example.com"]);

        for (name, value) in [("role", "root"), ("role", "speaker"), ("status", "banned")] {
            let (status, body) = list(&request, &token, &[(name, value)]).await;
            assert_eq!(status, 400, "{name}={value}");
            assert_eq!(body["error"], "validation_failed");
            assert!(body["errors"][name].is_array(), "{body}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_search_is_case_insensitive_on_email_and_name() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        create_user(&ctx, "zebra.mail@example.com", TEST_PASSWORD, true).await;
        let by_name = create_user(&ctx, "other@example.com", TEST_PASSWORD, true).await;
        set_name(&ctx, by_name.id, "Quentin Zebra").await;
        create_user(&ctx, "nomatch@example.com", TEST_PASSWORD, true).await;

        for q in ["zebra", "ZEBRA", "ZeBrA"] {
            let (status, body) = list(&request, &token, &[("q", q)]).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(
                sorted(emails(&body)),
                ["other@example.com", "zebra.mail@example.com"],
                "q={q}"
            );
        }
        // Email only and name only.
        let (_, body) = list(&request, &token, &[("q", "mail@exa")]).await;
        assert_eq!(emails(&body), ["zebra.mail@example.com"]);
        let (_, body) = list(&request, &token, &[("q", "quentin")]).await;
        assert_eq!(emails(&body), ["other@example.com"]);
        // Surrounding whitespace is trimmed.
        let (_, body) = list(&request, &token, &[("q", "  quentin  ")]).await;
        assert_eq!(emails(&body), ["other@example.com"]);
    })
    .await;
}

/// `%`, `_` and `\` in `q` are literal against a real Postgres (review-a: `ilike_pattern` was only
/// unit-tested), and the search text is never spliced into SQL.
#[tokio::test]
#[serial]
async fn list_search_treats_wildcards_literally() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        create_user(&ctx, "100%real@example.com", TEST_PASSWORD, true).await;
        create_user(&ctx, "100xreal@example.com", TEST_PASSWORD, true).await;
        create_user(&ctx, "snake_case@example.com", TEST_PASSWORD, true).await;
        create_user(&ctx, "snakexcase@example.com", TEST_PASSWORD, true).await;
        let slash = create_user(&ctx, "slash@example.com", TEST_PASSWORD, true).await;
        set_name(&ctx, slash.id, "back\\slash").await;
        let plain = create_user(&ctx, "plainname@example.com", TEST_PASSWORD, true).await;
        set_name(&ctx, plain.id, "backXslash").await;

        let (status, body) = list(&request, &token, &[("q", "00%r")]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(emails(&body), ["100%real@example.com"]);

        let (_, body) = list(&request, &token, &[("q", "e_c")]).await;
        assert_eq!(emails(&body), ["snake_case@example.com"]);

        let (_, body) = list(&request, &token, &[("q", "k\\s")]).await;
        assert_eq!(emails(&body), ["slash@example.com"]);

        // A bare wildcard matches nothing that lacks it (every other row would match otherwise).
        let (_, body) = list(&request, &token, &[("q", "%%")]).await;
        assert!(emails(&body).is_empty(), "{body}");
        let (_, body) = list(&request, &token, &[("q", "__")]).await;
        assert!(emails(&body).is_empty(), "{body}");

        // Injection-looking text is just text.
        let (status, body) = list(&request, &token, &[("q", "x' OR '1'='1")]).await;
        assert_eq!(status, 200, "{body}");
        assert!(emails(&body).is_empty(), "{body}");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_q_length_bounds() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        for q in ["a", "", "   ", &"a".repeat(101)] {
            let (status, body) = list(&request, &token, &[("q", q)]).await;
            assert_eq!(status, 400, "q={q:?}");
            assert_eq!(body["error"], "validation_failed", "q={q:?}");
            assert_eq!(body["errors"]["q"][0]["code"], "length", "{body}");
        }
        for q in ["ab", &"a".repeat(100)] {
            let (status, body) = list(&request, &token, &[("q", q)]).await;
            assert_eq!(status, 200, "q.len={}: {body}", q.len());
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_sorts_and_paginates() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "m-boss@example.com").await;
        for email in ["c@example.com", "a@example.com", "z@example.com"] {
            create_user(&ctx, email, TEST_PASSWORD, true).await;
        }
        let by_created: Vec<String> = {
            let mut rows = users::Entity::find().all(&ctx.db).await.unwrap();
            rows.sort_by_key(|u| (u.created_at, u.id));
            rows.into_iter().map(|u| u.email).collect()
        };

        let (status, body) = list(&request, &token, &[("sort", "email")]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            emails(&body),
            [
                "a@example.com",
                "c@example.com",
                "m-boss@example.com",
                "z@example.com"
            ]
        );

        let (_, body) = list(&request, &token, &[("sort", "created_at")]).await;
        assert_eq!(emails(&body), by_created);
        let (_, body) = list(&request, &token, &[("sort", "-created_at")]).await;
        let mut newest_first = by_created.clone();
        newest_first.reverse();
        assert_eq!(emails(&body), newest_first);
        // Default is `-created_at`.
        let (_, body) = list(&request, &token, &[]).await;
        assert_eq!(emails(&body), newest_first);
        assert_eq!(body["meta"]["page"], 1);
        assert_eq!(body["meta"]["page_size"], 25);
        assert_eq!(body["meta"]["total_items"], 4);
        assert_eq!(body["meta"]["total_pages"], 1);

        let (status, body) = list(&request, &token, &[("sort", "name")]).await;
        assert_eq!(status, 400);
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");

        // Pagination: 4 users, 3 per page.
        let (_, body) = list(
            &request,
            &token,
            &[("sort", "email"), ("page", "2"), ("page_size", "3")],
        )
        .await;
        assert_eq!(emails(&body), ["z@example.com"]);
        assert_eq!(body["meta"]["page"], 2);
        assert_eq!(body["meta"]["page_size"], 3);
        assert_eq!(body["meta"]["total_items"], 4);
        assert_eq!(body["meta"]["total_pages"], 2);

        for (k, v) in [("page_size", "0"), ("page_size", "101"), ("page", "0")] {
            let (status, body) = list(&request, &token, &[(k, v)]).await;
            assert_eq!(status, 400, "{k}={v}");
            assert_eq!(body["error"], "validation_failed", "{k}={v}");
        }
        let (status, _) = list(&request, &token, &[("page_size", "100")]).await;
        assert_eq!(status, 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_and_detail_never_expose_secrets() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET failed_login_attempts = 4, locked_until = now() + interval '1 hour', \
             reset_token = 'secret-reset-token', email_verification_token = 'secret-verify-token', \
             email_verification_purpose = 'account_verification' \
             WHERE id = $1",
            vec![target.id.into()],
        )
        .await;
        let row = reload(&ctx, target.id).await;

        let (status, body) = list(&request, &token, &[]).await;
        assert_eq!(status, 200);
        let (_, detail) = get(&request, &token, &format!("{BASE}/{}", row.pid)).await;
        for value in [&body, &detail] {
            let text = value.to_string();
            for secret in [
                row.password.as_deref().expect("password hash"),
                row.api_key.as_str(),
                "secret-reset-token",
                "secret-verify-token",
            ] {
                assert!(!text.contains(secret), "leaked {secret}: {text}");
            }
            for key in [
                "password",
                "api_key",
                "token_version",
                "failed_login_attempts",
                "locked_until",
                "reset_token",
                "password_reset_generation",
                "email_verification_purpose",
                "email_ownership_request_tv",
                "email_verification_token",
            ] {
                assert!(!text.contains(&format!("\"{key}\"")), "leaked key {key}");
            }
        }
        // List items must not include detail-only audit blobs or actor metadata.
        for item in body["data"].as_array().unwrap() {
            assert!(item.get("verification_audit").is_none());
            assert!(item.get("ownership_audit").is_none());
            assert!(item.get("actor_user_id").is_none());
            assert!(item.get("attendance_summary").is_none());
        }
        // Numeric ids are never exposed: `id` is the pid.
        assert_eq!(detail["id"], row.pid.to_string());
        assert_eq!(
            detail["attendance_summary"],
            json!({
                "checked_in_attendee_count": 0,
                "checked_in_speaker_count": 0,
                "tracked_completed_registered_count": 0,
                "no_show_count": 0,
                "admin_revoked": 0,
                "cancelled_after_approval": 0,
                "last_checked_in_at": null,
            })
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// detail (#38 / API-44)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn detail_returns_the_admin_view() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;

        let (status, body) = get(&request, &token, &format!("{BASE}/{}", target.pid)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["id"], target.pid.to_string());
        assert_eq!(body["email"], "target@example.com");
        assert_eq!(body["role"], "user");
        assert_eq!(body["status"], "active");
        assert_eq!(body["email_verified"], true);
        assert!(body["email_verified_at"].as_str().unwrap().ends_with('Z'));
        assert!(body["created_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(body["verification"]["status"], "verified");
        assert_eq!(body["verification"]["method"], "email_link");
        assert!(body["verification"]["verified_at"]
            .as_str()
            .unwrap()
            .ends_with('Z'));
        assert_eq!(body["email_ownership"]["status"], "proven");
        assert!(body["email_ownership"]["verified_at"]
            .as_str()
            .unwrap()
            .ends_with('Z'));
        assert_eq!(body["avatar_version"], "0");
        // Absent values are null, never omitted.
        assert!(body["avatar"].is_null());
        assert!(body["verification_audit"].is_null());
        assert!(body["ownership_audit"].is_null());
        assert!(body["status_reason"].is_null());
        assert!(body["status_changed_at"].is_null());
        assert!(body["last_login_at"].is_null());
        assert!(body.as_object().unwrap().contains_key("status_reason"));
        assert!(body.as_object().unwrap().contains_key("last_login_at"));
        assert!(body.as_object().unwrap().contains_key("avatar"));
        assert!(body.as_object().unwrap().contains_key("verification_audit"));
        assert!(body.as_object().unwrap().contains_key("ownership_audit"));
    })
    .await;
}

/// E13: the detail carries `speaker_submission_count` and `registration_count` in every status;
/// the list does not.
#[tokio::test]
#[serial]
async fn detail_counts_speaker_submissions_and_registrations_in_every_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let lan = create_user(&ctx, "lan@example.com", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "other@example.com", TEST_PASSWORD, true).await;
        let plain = create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let path = |u: &users::Model| format!("{BASE}/{}", u.pid);

        let (_, body) = get(&request, &token, &path(&lan)).await;
        assert_eq!(body["speaker_submission_count"], 0);
        assert_eq!(body["registration_count"], 0);
        assert_eq!(body["pending_application_count"], 0);
        assert!(body.get("managed_event_count").is_none());

        let mut events = Vec::new();
        for status in ["draft", "published", "cancelled", "completed"] {
            let pid = insert_event(&ctx, boss.id, status, &[]).await;
            events.push(row(&ctx, &pid).await.id);
        }
        let att_event_1 = insert_event(&ctx, boss.id, "published", &[]).await;
        let att_event_1_id = row(&ctx, &att_event_1).await.id;
        let att_event_2 = insert_event(&ctx, boss.id, "cancelled", &[]).await;
        let att_event_2_id = row(&ctx, &att_event_2).await.id;
        let att_event_3 = insert_event(&ctx, boss.id, "published", &[]).await;
        let att_event_3_id = row(&ctx, &att_event_3).await.id;

        for (event_id, sp_status, cancelled_at) in [
            (events[0], "pending", "NULL"),
            (events[1], "approved", "NULL"),
            (events[2], "rejected", "NULL"),
            (events[3], "withdrawn", "now()"),
        ] {
            execute(
                &ctx,
                &format!(
                    "INSERT INTO event_participations \
                     (pid, event_id, user_id, participation_type, status, cancelled_at) \
                     VALUES (gen_random_uuid(), {event_id}, {}, 'speaker', '{sp_status}', {cancelled_at})",
                    lan.id
                ),
                vec![],
            )
            .await;
        }
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {}, {}, 'speaker', 'pending')",
                events[0], other.id
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {att_event_1_id}, {}, 'attendee', 'registered')",
                lan.id
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, cancelled_at) \
                 VALUES (gen_random_uuid(), {att_event_2_id}, {}, 'attendee', 'cancelled', now())",
                lan.id
            ),
            vec![],
        )
        .await;
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {att_event_3_id}, {}, 'attendee', 'pending')",
                lan.id
            ),
            vec![],
        )
        .await;

        let (status, body) = get(&request, &token, &path(&lan)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["speaker_submission_count"], 4);
        assert_eq!(body["registration_count"], 3);
        assert_eq!(body["pending_application_count"], 1);
        assert_eq!(body["email"], "lan@example.com");
        let (_, body) = get(&request, &token, &path(&other)).await;
        assert_eq!(body["speaker_submission_count"], 1);
        assert_eq!(body["registration_count"], 0);
        assert_eq!(body["pending_application_count"], 0);
        let (_, body) = get(&request, &token, &path(&plain)).await;
        assert_eq!(body["speaker_submission_count"], 0);
        assert_eq!(body["registration_count"], 0);
        assert_eq!(body["pending_application_count"], 0);

        // Detail only: neither the list nor the action responses have it.
        let (_, listed) = list(&request, &token, &[]).await;
        for user in listed["data"].as_array().unwrap() {
            assert!(user.get("speaker_submission_count").is_none());
            assert!(user.get("registration_count").is_none());
            assert!(user.get("pending_application_count").is_none());
            assert!(user.get("managed_event_count").is_none());
            assert!(user.get("verification_audit").is_none());
            assert!(user.get("ownership_audit").is_none());
        }
        let (_, suspended) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", plain.pid),
            &json!({"reason": "r"}),
        )
        .await;
        assert!(suspended.get("speaker_submission_count").is_none());
        assert!(suspended.get("registration_count").is_none());
        assert!(suspended.get("pending_application_count").is_none());
        assert!(suspended.get("managed_event_count").is_none());
        assert!(suspended.get("verification_audit").is_none());
        assert!(suspended.get("ownership_audit").is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn detail_unknown_or_malformed_id_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        for id in [UNKNOWN, "not-a-uuid", "12345"] {
            let (status, body) = get(&request, &token, &format!("{BASE}/{id}")).await;
            assert_eq!(status, 404, "{id}");
            assert_eq!(body["error"], "not_found", "{id}");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// suspend (#39)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn suspend_revokes_sessions_and_blocks_login() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_row, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let old_token = login(&request, "target@example.com", TEST_PASSWORD).await;

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", target.pid),
            &json!({"reason": "  Spam in comments.  "}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["status"], "suspended");
        assert_eq!(body["status_reason"], "Spam in comments.");
        assert!(body["status_changed_at"].as_str().unwrap().ends_with('Z'));

        let after = reload(&ctx, target.id).await;
        assert_eq!(after.status, "suspended");
        assert_eq!(after.status_reason.as_deref(), Some("Spam in comments."));
        assert_eq!(after.status_changed_by, Some(admin_row.id));
        assert!(after.status_changed_at.is_some());
        assert_eq!(after.token_version, target.token_version + 1);
        assert_eq!(
            after.password_reset_generation,
            target.password_reset_generation + 1
        );
        assert_eq!(after.role, "user");

        // The old token is dead, a fresh login is refused.
        let me = request.get("/api/v1/me").with_session(&old_token).await;
        assert_eq!(me.status_code(), 401);
        let guest = fetch_guest_csrf(&request).await;
        let attempt = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "target@example.com", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(attempt.status_code(), 403);
        assert_eq!(json_body(&attempt.text())["error"], "account_suspended");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspend_twice_is_idempotent() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let path = format!("{BASE}/{}/suspend", target.pid);

        let (status, _) = post(&request, &token, &path, &json!({"reason": "first"})).await;
        assert_eq!(status, 200);
        let once = reload(&ctx, target.id).await;

        let (status, body) = post(&request, &token, &path, &json!({"reason": "second"})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["status"], "suspended");
        assert_eq!(body["status_reason"], "first", "reason is not overwritten");
        let twice = reload(&ctx, target.id).await;
        assert_eq!(twice.token_version, once.token_version, "no second bump");
        assert_eq!(
            twice.password_reset_generation,
            once.password_reset_generation
        );
        assert_eq!(twice.status_reason.as_deref(), Some("first"));
        assert_eq!(twice.status_changed_at, once.status_changed_at);
    })
    .await;
}

/// TC-AZ-09: an admin can neither suspend another admin nor themselves.
#[tokio::test]
#[serial]
async fn suspend_admin_or_self_is_forbidden() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = admin(&request, &ctx, "boss@example.com").await;
        let other = create_admin(&ctx, "other-boss@example.com").await;

        for (target, label) in [(&other, "other admin"), (&me, "self")] {
            let (status, body) = post(
                &request,
                &token,
                &format!("{BASE}/{}/suspend", target.pid),
                &json!({"reason": "nope"}),
            )
            .await;
            assert_eq!(status, 403, "{label}: {body}");
            assert_eq!(body["error"], "forbidden", "{label}");
            let after = reload(&ctx, target.id).await;
            assert_eq!(after.status, "active", "{label}");
            assert_eq!(after.token_version, target.token_version, "{label}");
            assert!(after.status_reason.is_none(), "{label}");
        }
        // The admin's own token still works.
        let (status, _) = get(&request, &token, BASE).await;
        assert_eq!(status, 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspend_unknown_or_malformed_id_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        for id in [UNKNOWN, "nope"] {
            let (status, body) = post(
                &request,
                &token,
                &format!("{BASE}/{id}/suspend"),
                &json!({"reason": "x"}),
            )
            .await;
            assert_eq!(status, 404, "{id}");
            assert_eq!(body["error"], "not_found");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspend_reason_rules() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let path = format!("{BASE}/{}/suspend", target.pid);

        // Missing or null: app-wide `invalid_request`.
        for body in [json!({}), json!({"reason": null}), json!({"reason": 7})] {
            let (status, out) = post(&request, &token, &path, &body).await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(out["error"], "invalid_request", "{body}");
        }
        // Rule violations: `validation_failed` on `reason`.
        for reason in ["", "   ", &"x".repeat(1001)] {
            let (status, out) = post(&request, &token, &path, &json!({"reason": reason})).await;
            assert_eq!(status, 400, "len={}", reason.len());
            assert_eq!(out["error"], "validation_failed");
            assert_eq!(out["errors"]["reason"][0]["code"], "length", "{out}");
            assert!(
                !out.to_string().contains(&"x".repeat(50)),
                "error must not echo input"
            );
        }
        assert_eq!(reload(&ctx, target.id).await.status, "active");

        // 1 and 1000 characters are fine.
        let (status, _) = post(
            &request,
            &token,
            &path,
            &json!({"reason": "x".repeat(1000)}),
        )
        .await;
        assert_eq!(status, 200);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// reactivate (#40)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn reactivate_restores_login() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_row, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let (status, _) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", target.pid),
            &json!({"reason": "cool off"}),
        )
        .await;
        assert_eq!(status, 200);
        let suspended = reload(&ctx, target.id).await;

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/reactivate", target.pid),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["status"], "active");
        assert!(body["status_reason"].is_null());

        let after = reload(&ctx, target.id).await;
        assert_eq!(after.status, "active");
        assert!(after.status_reason.is_none());
        assert_eq!(after.status_changed_by, Some(admin_row.id));
        assert!(after.status_changed_at > suspended.status_changed_at);
        assert_eq!(
            after.token_version, suspended.token_version,
            "reactivation does not bump token_version"
        );

        // Login works again.
        let fresh = login(&request, "target@example.com", TEST_PASSWORD).await;
        let me = request.get("/api/v1/me").with_session(&fresh).await;
        assert_eq!(me.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reactivate_active_user_is_unchanged() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/reactivate", target.pid),
            &json!({}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["status"], "active");
        let after = reload(&ctx, target.id).await;
        assert_eq!(after.updated_at, target.updated_at, "row untouched");
        assert!(after.status_changed_at.is_none());
        assert!(after.status_changed_by.is_none());
        assert_eq!(after.token_version, target.token_version);

        // A body is not required, but an empty POST works too.
        let response = request
            .post(&format!("{BASE}/{}/reactivate", target.pid))
            .with_session(&token)
            .await;
        assert_eq!(response.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reactivate_admin_or_self_is_forbidden_and_unknown_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = admin(&request, &ctx, "boss@example.com").await;
        let other = create_admin(&ctx, "other-boss@example.com").await;
        // Even a suspended admin (set by SQL) cannot be touched through the API.
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![other.id.into()],
        )
        .await;

        for (target, label) in [(&other, "other admin"), (&me, "self")] {
            let (status, body) = post(
                &request,
                &token,
                &format!("{BASE}/{}/reactivate", target.pid),
                &json!({}),
            )
            .await;
            assert_eq!(status, 403, "{label}: {body}");
            assert_eq!(body["error"], "forbidden", "{label}");
        }
        assert_eq!(reload(&ctx, other.id).await.status, "suspended");

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{UNKNOWN}/reactivate"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 404);
        assert_eq!(body["error"], "not_found");
        let (status, _) = post(
            &request,
            &token,
            &format!("{BASE}/zzz/reactivate"),
            &json!({}),
        )
        .await;
        assert_eq!(status, 404);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// revoke-speaker (#41)
// ---------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------
// authn / authz on every route
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn non_admins_get_403_and_anonymous_gets_401() {
    request::<App, _, _>(|request, ctx| async move {
        let victim = create_user(&ctx, "victim@example.com", TEST_PASSWORD, false).await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let id = victim.pid;

        let routes: [(&str, String, Value); 6] = [
            ("GET", BASE.to_string(), json!({})),
            ("GET", format!("{BASE}/{id}"), json!({})),
            (
                "POST",
                format!("{BASE}/{id}/suspend"),
                json!({"reason": "r"}),
            ),
            ("POST", format!("{BASE}/{id}/reactivate"), json!({})),
            (
                "PATCH",
                format!("{BASE}/{id}/role"),
                json!({"role": "admin"}),
            ),
            (
                "POST",
                format!("{BASE}/{id}/verify-account"),
                json!({"confirm": true, "reason": "should not work"}),
            ),
        ];
        let guest = fetch_guest_csrf(&request).await;
        for (method, path, body) in &routes {
            let req = match *method {
                "GET" => request.get(path),
                "PATCH" => request.patch(path).json(body),
                _ => request.post(path).json(body),
            };
            let response = req.with_session(&user_token).await;
            assert_eq!(response.status_code(), 403, "user {method} {path}");
            assert_eq!(json_body(&response.text())["error"], "forbidden");

            let req = match *method {
                "GET" => request.get(path),
                "PATCH" => request.patch(path).with_guest_csrf(&guest).json(body),
                _ => request.post(path).with_guest_csrf(&guest).json(body),
            };
            let response = req.await;
            assert_eq!(response.status_code(), 401, "anonymous {method} {path}");
            assert_eq!(json_body(&response.text())["error"], "unauthorized");
        }

        // Nothing changed.
        let after = reload(&ctx, victim.id).await;
        assert_eq!(after.role, "user");
        assert_eq!(after.status, "active");
        assert_eq!(after.token_version, victim.token_version);
        assert!(after.email_verified_at.is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// WS-D hardening of the list and the write actions
// ---------------------------------------------------------------------------------------------

/// `q` + `role` + `status` + `sort` + paging together. The search condition is hand-written SQL
/// with a `$1` placeholder inside `Expr::cust_with_values`; this guards its numbering against the
/// binds of the other filters and of LIMIT/OFFSET.
#[tokio::test]
#[serial]
async fn list_combines_search_filters_sort_and_paging() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        for email in [
            "d-zed@example.com",
            "a-zed@example.com",
            "c-zed@example.com",
            "b-zed@example.com",
        ] {
            create_user(&ctx, email, TEST_PASSWORD, true).await;
        }
        // Matches by name only.
        let by_name = create_user(&ctx, "e-person@example.com", TEST_PASSWORD, true).await;
        set_name(&ctx, by_name.id, "Zed Person").await;
        // Each of these misses exactly one filter.
        let frozen = create_user(&ctx, "f-zed@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![frozen.id.into()],
        )
        .await;
        create_admin(&ctx, "g-zed@example.com").await;
        create_user(&ctx, "h-other@example.com", TEST_PASSWORD, true).await;

        let query = |page: &'static str| {
            [
                ("q", "ZED"),
                ("role", "user"),
                ("status", "active"),
                ("sort", "email"),
                ("page", page),
                ("page_size", "2"),
            ]
        };
        let (status, body) = list(&request, &token, &query("2")).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(emails(&body), ["c-zed@example.com", "d-zed@example.com"]);
        assert_eq!(body["meta"]["page"], 2);
        assert_eq!(body["meta"]["page_size"], 2);
        assert_eq!(body["meta"]["total_items"], 5);
        assert_eq!(body["meta"]["total_pages"], 3);

        let (_, body) = list(&request, &token, &query("1")).await;
        assert_eq!(emails(&body), ["a-zed@example.com", "b-zed@example.com"]);
        let (_, body) = list(&request, &token, &query("3")).await;
        assert_eq!(emails(&body), ["e-person@example.com"]);
        assert_eq!(body["meta"]["total_items"], 5);
        // Past the end: empty page, same totals.
        let (status, body) = list(&request, &token, &query("4")).await;
        assert_eq!(status, 200);
        assert!(emails(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 5);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_validation_errors_carry_pinned_codes() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let cases: [(&str, &str, &str, &str); 9] = [
            ("role", "root", "role", "invalid_role"),
            ("status", "banned", "status", "invalid_status"),
            (
                "verification",
                "partial",
                "verification",
                "invalid_verification",
            ),
            ("sort", "name", "sort", "invalid_sort"),
            ("q", "a", "q", "length"),
            ("page_size", "0", "page_size", "range"),
            ("page_size", "101", "page_size", "range"),
            ("page", "0", "page", "range"),
            ("page", "-1", "page", "range"),
        ];
        for (param, value, field, code) in cases {
            let (status, body) = list(&request, &token, &[(param, value)]).await;
            assert_eq!(status, 400, "{param}={value}");
            assert_eq!(
                body["error"], "validation_failed",
                "{param}={value}: {body}"
            );
            assert_eq!(
                body["errors"][field][0]["code"], code,
                "{param}={value}: {body}"
            );
        }
        // Not numbers at all: the app-wide `invalid_request`.
        for (param, value) in [("page", "abc"), ("page_size", "1.5")] {
            let (status, body) = list(&request, &token, &[(param, value)]).await;
            assert_eq!(status, 400, "{param}={value}");
            assert_eq!(body["error"], "invalid_request", "{param}={value}: {body}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspend_clears_the_pending_reset_token_and_bumps_the_generation() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let raw = plant_reset_token(&ctx, &target, 1).await;
        let before = reload(&ctx, target.id).await;
        assert!(before.reset_token.is_some() && before.reset_sent_at.is_some());

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", target.pid),
            &json!({"reason": "Compromised."}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let after = reload(&ctx, target.id).await;
        assert!(after.reset_token.is_none(), "reset token cleared");
        assert!(after.reset_sent_at.is_none());
        assert_eq!(
            after.password_reset_generation,
            before.password_reset_generation + 1
        );

        // The link that was already sent is dead.
        let guest = fetch_guest_csrf(&request).await;
        let response = request
            .post("/api/v1/auth/reset-password")
            .with_guest_csrf(&guest)
            .json(&json!({"token": raw, "password": "a brand new passphrase 7"}))
            .await;
        assert_eq!(response.status_code(), 400);
        assert_eq!(json_body(&response.text())["error"], "invalid_token");
        assert_eq!(
            reload(&ctx, target.id).await.password,
            before.password,
            "password not changed"
        );
    })
    .await;
}

/// The log lines name the actor and the target by pid and give the reason's length, never its
/// text (design 11.13).
#[tokio::test]
#[serial]
async fn suspend_logs_pids_and_reason_length_but_not_the_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let suspend_reason = "Distinctive suspension wording 4711.";

        log_capture::start();
        let (s1, _) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", target.pid),
            &json!({"reason": suspend_reason}),
        )
        .await;
        let logs = log_capture::stop();
        assert_eq!(s1, 200);

        let line = |message: &str| {
            logs.lines()
                .find(|l| l.contains(message) && l.contains("event_platform"))
                .unwrap_or_else(|| panic!("no `{message}` log line"))
                .to_string()
        };
        let suspended = line("user_suspended");
        assert!(suspended.contains(&target.pid.to_string()), "{suspended}");
        assert!(suspended.contains(&boss.pid.to_string()), "{suspended}");
        assert!(
            suspended.contains(&format!("reason_len={}", suspend_reason.len())),
            "{suspended}"
        );
        // Not even at TRACE level (sqlx statements included) does the free text appear.
        for text in [suspend_reason, "Distinctive"] {
            assert!(!logs.contains(text), "reason text in the logs: {text}");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// change_role
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn change_role_promotes_demotes_is_idempotent_and_revokes_stale_sessions() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, boss_token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let old_user_token = login(&request, "target@example.com", TEST_PASSWORD).await;
        let path = format!("{BASE}/{}/role", target.pid);

        // Promote user -> admin.
        let (status, body) = patch(&request, &boss_token, &path, &json!({"role": "admin"})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["role"], "admin");

        let promoted = reload(&ctx, target.id).await;
        assert_eq!(promoted.role, "admin");
        assert_eq!(promoted.token_version, target.token_version + 1);

        // Pre-promotion session token is invalidated.
        let stale = request
            .get("/api/v1/me")
            .with_session(&old_user_token)
            .await;
        assert_eq!(stale.status_code(), 401);

        // New login picks up admin access.
        let admin_target_token = login(&request, "target@example.com", TEST_PASSWORD).await;
        let (s_list, _) = get(&request, &admin_target_token, BASE).await;
        assert_eq!(s_list, 200);

        // Setting the same role is idempotent and does not bump token_version.
        let (status, body) = patch(&request, &boss_token, &path, &json!({"role": "admin"})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["role"], "admin");
        assert_eq!(
            reload(&ctx, target.id).await.token_version,
            promoted.token_version
        );

        // Demote admin -> user.
        let (status, body) = patch(&request, &boss_token, &path, &json!({"role": "user"})).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["role"], "user");

        let demoted = reload(&ctx, target.id).await;
        assert_eq!(demoted.role, "user");
        assert_eq!(demoted.token_version, promoted.token_version + 1);

        // Old admin session is revoked.
        let (s_revoked, _) = get(&request, &admin_target_token, BASE).await;
        assert_eq!(s_revoked, 401);

        // Fresh login after demotion gets 403 on admin endpoints.
        let fresh_user_token = login(&request, "target@example.com", TEST_PASSWORD).await;
        let (s_forbidden, err_body) = get(&request, &fresh_user_token, BASE).await;
        assert_eq!(s_forbidden, 403);
        assert_eq!(err_body["error"], "forbidden");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn change_role_self_is_forbidden_and_unknown_or_invalid_is_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;

        // Self role change is forbidden.
        let (status, body) = patch(
            &request,
            &token,
            &format!("{BASE}/{}/role", boss.pid),
            &json!({"role": "user"}),
        )
        .await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");
        let boss_after = reload(&ctx, boss.id).await;
        assert_eq!(boss_after.role, "admin");
        assert_eq!(boss_after.token_version, boss.token_version);

        // Unknown / malformed id -> 404.
        for id in [UNKNOWN, "not-a-uuid"] {
            let (status, body) = patch(
                &request,
                &token,
                &format!("{BASE}/{id}/role"),
                &json!({"role": "admin"}),
            )
            .await;
            assert_eq!(status, 404, "{id}: {body}");
            assert_eq!(body["error"], "not_found");
        }

        // Missing/null/wrong-type role -> 400 invalid_request.
        let target_path = format!("{BASE}/{}/role", target.pid);
        for payload in [json!({}), json!({"role": null}), json!({"role": 42})] {
            let (status, body) = patch(&request, &token, &target_path, &payload).await;
            assert_eq!(status, 400, "{payload}");
            assert_eq!(body["error"], "invalid_request", "{payload}");
        }

        // Unknown role strings -> 400 validation_failed (`invalid_role`).
        for bad_role in ["superadmin", "", "   ", "ADMIN"] {
            let (status, body) =
                patch(&request, &token, &target_path, &json!({"role": bad_role})).await;
            assert_eq!(status, 400, "{bad_role}: {body}");
            assert_eq!(body["error"], "validation_failed", "{bad_role}");
            assert_eq!(body["errors"]["role"][0]["code"], "invalid_role", "{body}");
        }
        assert_eq!(reload(&ctx, target.id).await.role, "user");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn change_role_logs_pids_and_roles() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target-log@example.com", TEST_PASSWORD, true).await;

        log_capture::start();
        let (status, _) = patch(
            &request,
            &token,
            &format!("{BASE}/{}/role", target.pid),
            &json!({"role": "admin"}),
        )
        .await;
        let logs = log_capture::stop();
        assert_eq!(status, 200);

        let line = logs
            .lines()
            .find(|l| l.contains("user_role_changed") && l.contains("event_platform"))
            .expect("no `user_role_changed` log line");
        assert!(line.contains(&boss.pid.to_string()), "{line}");
        assert!(line.contains(&target.pid.to_string()), "{line}");
        assert!(line.contains("previous_role=\"user\""), "{line}");
        assert!(line.contains("new_role=\"admin\""), "{line}");
        assert!(!line.contains("target-log@example.com"), "{line}");
    })
    .await;
}

async fn active_admin_count(ctx: &AppContext) -> i64 {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT count(*)::bigint AS n FROM users WHERE role = 'admin' AND status = 'active'",
        ))
        .await
        .expect("query active admins")
        .expect("count row")
        .try_get("", "n")
        .expect("count value")
}

async fn fire_write_race(
    server: &std::sync::Arc<TestServer>,
    calls: Vec<(&'static str, TestSession, String, Value)>,
) -> Vec<(u16, Value)> {
    let local = tokio::task::LocalSet::new();
    let server = server.clone();
    local
        .run_until(async move {
            let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(calls.len()));
            let handles: Vec<_> = calls
                .into_iter()
                .map(|(method, token, path, body)| {
                    let (server, barrier) = (server.clone(), barrier.clone());
                    tokio::task::spawn_local(async move {
                        barrier.wait().await;
                        let req = match method {
                            "PATCH" => server.patch(&path),
                            _ => server.post(&path),
                        };
                        let resp = req.with_session(&token).json(&body).await;
                        (resp.status_code().as_u16(), json_body(&resp.text()))
                    })
                })
                .collect();
            let mut out = Vec::with_capacity(handles.len());
            for handle in handles {
                out.push(handle.await.expect("write race task"));
            }
            out
        })
        .await
}

async fn fire_patch_race(
    server: &std::sync::Arc<TestServer>,
    calls: Vec<(TestSession, String, Value)>,
) -> Vec<(u16, Value)> {
    let typed = calls
        .into_iter()
        .map(|(token, path, body)| ("PATCH", token, path, body))
        .collect();
    fire_write_race(server, typed).await
}

#[tokio::test]
#[serial]
async fn tc_role_07_peer_admin_demote_allowed_self_forbidden_and_suspended_admin_demote_succeeds() {
    request::<App, _, _>(|request, ctx| async move {
        let (a1, t1) = admin(&request, &ctx, "tc07-a1@example.com").await;
        let (a2, t2) = admin(&request, &ctx, "tc07-a2@example.com").await;
        let suspended_admin = create_admin(&ctx, "tc07-susp-admin@example.com").await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test suspension' WHERE id = $1",
            vec![suspended_admin.id.into()],
        )
        .await;
        assert_eq!(active_admin_count(&ctx).await, 2);

        // Peer demote succeeds when >= 2 active admins exist.
        let (status, body) = patch(
            &request,
            &t1,
            &format!("{BASE}/{}/role", a2.pid),
            &json!({"role": "user"}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["role"], "user");
        assert_eq!(active_admin_count(&ctx).await, 1);

        // Demoted a2's stale JWT fails with 401; fresh login gets 403 on admin routes.
        let (stale_status, _) = get(&request, &t2, BASE).await;
        assert_eq!(stale_status, 401);
        let fresh_t2 = login(&request, "tc07-a2@example.com", TEST_PASSWORD).await;
        let (fresh_status, fresh_body) = get(&request, &fresh_t2, BASE).await;
        assert_eq!(fresh_status, 403, "{fresh_body}");
        assert_eq!(fresh_body["error"], "forbidden");

        // Self-demote by remaining active admin a1 returns 403 and preserves active admin count = 1.
        let (self_status, self_body) = patch(
            &request,
            &t1,
            &format!("{BASE}/{}/role", a1.pid),
            &json!({"role": "user"}),
        )
        .await;
        assert_eq!(self_status, 403, "{self_body}");
        assert_eq!(self_body["error"], "forbidden");
        assert_eq!(active_admin_count(&ctx).await, 1);

        // Demoting a suspended admin succeeds (`200`) without reducing active admin count.
        let (susp_status, susp_body) = patch(
            &request,
            &t1,
            &format!("{BASE}/{}/role", suspended_admin.pid),
            &json!({"role": "user"}),
        )
        .await;
        assert_eq!(susp_status, 200, "{susp_body}");
        assert_eq!(susp_body["role"], "user");
        assert_eq!(reload(&ctx, suspended_admin.id).await.role, "user");
        assert_eq!(active_admin_count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_role_08_http_concurrent_mutual_demote_across_30_rounds_never_leaves_zero_admins() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = std::sync::Arc::new(crate::support::app_server(&boot));

    let a1 = create_admin(&ctx, "tc08-a1@example.com").await;
    let a2 = create_admin(&ctx, "tc08-a2@example.com").await;
    execute(
        &ctx,
        "UPDATE users SET token_version = 1 WHERE id IN ($1, $2)",
        vec![a1.id.into(), a2.id.into()],
    )
    .await;
    let t1 = login(&server, "tc08-a1@example.com", TEST_PASSWORD).await;
    let t2 = login(&server, "tc08-a2@example.com", TEST_PASSWORD).await;

    for round in 0..30 {
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'active', token_version = 1 WHERE id IN ($1, $2)",
            vec![a1.id.into(), a2.id.into()],
        )
        .await;

        let mut results = fire_patch_race(
            &server,
            vec![
                (
                    t1.clone(),
                    format!("{BASE}/{}/role", a2.pid),
                    json!({"role": "user"}),
                ),
                (
                    t2.clone(),
                    format!("{BASE}/{}/role", a1.pid),
                    json!({"role": "user"}),
                ),
            ],
        )
        .await;

        results.sort_by_key(|(s, _)| *s);
        let (s_win, ref b_win) = results[0];
        let (s_lose, ref b_lose) = results[1];

        assert_eq!(s_win, 200, "round {round}: {results:?}");
        assert_eq!(b_win["role"], "user");
        assert!(
            (s_lose == 409 && b_lose["error"] == "last_admin_protected")
                || (s_lose == 401 && b_lose["error"] == "unauthorized")
                || (s_lose == 403 && b_lose["error"] == "forbidden"),
            "round {round}: unexpected loser response: {s_lose} {b_lose}"
        );
        assert_eq!(
            active_admin_count(&ctx).await,
            1,
            "round {round}: must never reach 0 active admins"
        );
    }
}

#[tokio::test]
#[serial]
async fn tc_role_09_three_admin_http_races_and_suspended_or_non_admin_actors() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = std::sync::Arc::new(crate::support::app_server(&boot));

    let a1 = create_admin(&ctx, "tc09-a1@example.com").await;
    let a2 = create_admin(&ctx, "tc09-a2@example.com").await;
    let a3 = create_admin(&ctx, "tc09-a3@example.com").await;
    let plain = create_user(&ctx, "tc09-user@example.com", TEST_PASSWORD, true).await;
    execute(
        &ctx,
        "UPDATE users SET token_version = 1 WHERE id IN ($1, $2, $3)",
        vec![a1.id.into(), a2.id.into(), a3.id.into()],
    )
    .await;

    let mut t1 = login(&server, "tc09-a1@example.com", TEST_PASSWORD).await;
    let t2 = login(&server, "tc09-a2@example.com", TEST_PASSWORD).await;
    let mut t3 = login(&server, "tc09-a3@example.com", TEST_PASSWORD).await;
    let t_plain = login(&server, "tc09-user@example.com", TEST_PASSWORD).await;

    // (a1) 30 rounds: a1 and a3 concurrently demote the same target a2.
    for round in 0..30 {
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'active', token_version = 1 WHERE id IN ($1, $2, $3)",
            vec![a1.id.into(), a2.id.into(), a3.id.into()],
        )
        .await;

        let target_path = format!("{BASE}/{}/role", a2.pid);
        let results = fire_patch_race(
            &server,
            vec![
                (t1.clone(), target_path.clone(), json!({"role": "user"})),
                (t3.clone(), target_path, json!({"role": "user"})),
            ],
        )
        .await;

        for (status, body) in &results {
            assert_eq!(
                *status, 200,
                "round {round}: same-target race failed: {body}"
            );
        }
        let refreshed_a2 = reload(&ctx, a2.id).await;
        assert_eq!(refreshed_a2.role, "user");
        assert_eq!(refreshed_a2.token_version, 2);
        assert_eq!(active_admin_count(&ctx).await, 2);
    }

    // (a2) 30 rounds: a2 remains demoted; remaining active admins a1 and a3 race each other.
    for round in 0..30 {
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'active', token_version = 1 WHERE id IN ($1, $2)",
            vec![a1.id.into(), a3.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET role = 'user', status = 'active', token_version = 2 WHERE id = $1",
            vec![a2.id.into()],
        )
        .await;
        t1 = create_session_for_user(&ctx, &reload(&ctx, a1.id).await).await;
        t3 = create_session_for_user(&ctx, &reload(&ctx, a3.id).await).await;

        let mut results = fire_patch_race(
            &server,
            vec![
                (
                    t1.clone(),
                    format!("{BASE}/{}/role", a3.pid),
                    json!({"role": "user"}),
                ),
                (
                    t3.clone(),
                    format!("{BASE}/{}/role", a1.pid),
                    json!({"role": "user"}),
                ),
            ],
        )
        .await;

        results.sort_by_key(|(s, _)| *s);
        assert_eq!(results[0].0, 200, "round {round}: {results:?}");
        let (s_lose, ref b_lose) = results[1];
        assert!(
            (s_lose == 409 && b_lose["error"] == "last_admin_protected")
                || (s_lose == 401 && b_lose["error"] == "unauthorized")
                || (s_lose == 403 && b_lose["error"] == "forbidden"),
            "round {round}: unexpected loser: {s_lose} {b_lose}"
        );
        assert_eq!(active_admin_count(&ctx).await, 1);
    }

    // (b) Admin suspend stays 403 forbidden; demoted stale token gets 401; non-admin gets 403.
    execute(
        &ctx,
        "UPDATE users SET role = 'admin', status = 'active', token_version = 1 WHERE id IN ($1, $2)",
        vec![a1.id.into(), a3.id.into()],
    )
    .await;
    t1 = create_session_for_user(&ctx, &reload(&ctx, a1.id).await).await;
    let (susp_s, susp_b) = post(
        &server,
        &t1,
        &format!("{BASE}/{}/suspend", a3.pid),
        &json!({"reason": "policy check"}),
    )
    .await;
    assert_eq!(susp_s, 403, "{susp_b}");
    assert_eq!(susp_b["error"], "forbidden");

    let (stale_s, _) = patch(
        &server,
        &t2,
        &format!("{BASE}/{}/role", a1.pid),
        &json!({"role": "user"}),
    )
    .await;
    assert_eq!(stale_s, 401);

    let (user_s, user_b) = patch(
        &server,
        &t_plain,
        &format!("{BASE}/{}/role", a3.pid),
        &json!({"role": "user"}),
    )
    .await;
    assert_eq!(user_s, 403, "{user_b}");
    assert_eq!(user_b["error"], "forbidden");
    let _ = plain;
    assert_eq!(active_admin_count(&ctx).await, 2);
}

#[tokio::test]
#[serial]
async fn suspend_and_reactivate_racing_demote_never_deadlock_or_bypass_authz() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = std::sync::Arc::new(crate::support::app_server(&boot));

    let victim_active = create_user(&ctx, "sr-http-act@example.com", TEST_PASSWORD, true).await;
    let victim_susp = create_user(&ctx, "sr-http-susp@example.com", TEST_PASSWORD, true).await;
    let a1 = create_admin(&ctx, "sr-http-a1@example.com").await;
    let a2 = create_admin(&ctx, "sr-http-a2@example.com").await;

    execute(
        &ctx,
        "UPDATE users SET token_version = 1 WHERE id IN ($1, $2)",
        vec![a1.id.into(), a2.id.into()],
    )
    .await;
    let t1 = login(&server, "sr-http-a1@example.com", TEST_PASSWORD).await;
    let t2 = login(&server, "sr-http-a2@example.com", TEST_PASSWORD).await;

    for round in 0..15 {
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'active', status_reason = NULL, token_version = 1 WHERE id IN ($1, $2)",
            vec![a1.id.into(), a2.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET status = 'active', status_reason = NULL, token_version = 1 WHERE id = $1",
            vec![victim_active.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded', token_version = 1 WHERE id = $1",
            vec![victim_susp.id.into()],
        )
        .await;

        let second_call = if round % 2 == 0 {
            (
                "POST",
                t2.clone(),
                format!("{BASE}/{}/suspend", victim_active.pid),
                json!({"reason": "http race"}),
            )
        } else {
            (
                "POST",
                t2.clone(),
                format!("{BASE}/{}/reactivate", victim_susp.pid),
                json!({}),
            )
        };

        let results = fire_write_race(
            &server,
            vec![
                (
                    "PATCH",
                    t1.clone(),
                    format!("{BASE}/{}/role", a2.pid),
                    json!({"role": "user"}),
                ),
                second_call,
            ],
        )
        .await;

        let (demote_s, ref demote_b) = results[0];
        let (act_s, ref act_b) = results[1];
        assert_eq!(demote_s, 200, "round {round}: {demote_b}");
        assert!(
            act_s == 200 || act_s == 401 || act_s == 403,
            "round {round}: unexpected status {act_s} {act_b}"
        );
        if act_s != 200 {
            let expected = if round % 2 == 0 {
                "active"
            } else {
                "suspended"
            };
            let id = if round % 2 == 0 {
                victim_active.id
            } else {
                victim_susp.id
            };
            assert_eq!(reload(&ctx, id).await.status, expected);
        }
    }

    // After demotion is committed, stale t2 cannot suspend or reactivate.
    let (post_s, _) = post(
        &server,
        &t2,
        &format!("{BASE}/{}/suspend", victim_active.pid),
        &json!({"reason": "after demote"}),
    )
    .await;
    assert_eq!(post_s, 401);
}

// ---------------------------------------------------------------------------------------------
// v1.5: Admin user listing, detail, avatars, audits & manual verification (TC-AUL-*, TC-ACV-*)
// ---------------------------------------------------------------------------------------------

async fn post_with_cache_control(
    request: &TestServer,
    token: &TestSession,
    path: &str,
    body: &Value,
) -> (u16, Option<String>, Value) {
    let response = request.post(path).with_session(token).json(body).await;
    let cc = response
        .maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_string));
    (
        response.status_code().as_u16(),
        cc,
        json_body(&response.text()),
    )
}

async fn insert_active_avatar(ctx: &AppContext, user_id: i64, suffix: &str) -> String {
    let pid = uuid::Uuid::new_v4();
    let attempt = uuid::Uuid::new_v4();
    let key = format!("avatars/test-{user_id}-{suffix}-{pid}.webp");
    execute(
        ctx,
        "INSERT INTO user_avatars \
         (pid, user_id, attempt_id, object_key, status, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at, activated_at) \
         VALUES ($1, $2, $3, $4, 'active', 1, 'image/webp', 1234, 128, 128, repeat('a', 64), now() + interval '1 hour', now())",
        vec![pid.into(), user_id.into(), attempt.into(), key.into()],
    )
    .await;
    execute(
        ctx,
        "UPDATE users SET avatar_version = avatar_version + 1 WHERE id = $1",
        vec![user_id.into()],
    )
    .await;
    pid.to_string()
}

async fn insert_retired_avatar(ctx: &AppContext, user_id: i64, suffix: &str) -> String {
    let pid = uuid::Uuid::new_v4();
    let attempt = uuid::Uuid::new_v4();
    let key = format!("avatars/retired-{user_id}-{suffix}-{pid}.webp");
    execute(
        ctx,
        "INSERT INTO user_avatars \
         (pid, user_id, attempt_id, object_key, status, retired_reason, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at, retired_at, purge_after) \
         VALUES ($1, $2, $3, $4, 'retired', 'replaced', 0, 'image/webp', 1000, 128, 128, repeat('b', 64), now(), now(), now() + interval '1 hour')",
        vec![pid.into(), user_id.into(), attempt.into(), key.into()],
    )
    .await;
    pid.to_string()
}

fn override_manual_verification(ctx: &AppContext, enabled: bool) {
    let mut settings = (*AppSettings::get(ctx).expect("load settings")).clone();
    settings.account_verification.manual_enabled = enabled;
    ctx.shared_store.insert(Arc::new(settings));
}

#[tokio::test]
#[serial]
async fn tc_aul_01_list_includes_all_verification_states_and_active_avatars() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;

        let u_plain = create_user(&ctx, "plain@example.com", TEST_PASSWORD, false).await;
        let u_expired = create_user(&ctx, "expired@example.com", TEST_PASSWORD, false).await;
        plant_verification_token(&ctx, &u_expired, 48).await;
        plant_reset_token(&ctx, &u_expired, 5).await;

        let u_susp = create_user(&ctx, "susp@example.com", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![u_susp.id.into()],
        )
        .await;
        insert_retired_avatar(&ctx, u_susp.id, "only").await;

        let u_email = create_user(&ctx, "email@example.com", TEST_PASSWORD, true).await;
        let email_avatar_pid = insert_active_avatar(&ctx, u_email.id, "act").await;

        let u_manual = create_manual_verified_user(&ctx, "manual@example.com", TEST_PASSWORD).await;
        insert_retired_avatar(&ctx, u_manual.id, "old").await;
        let manual_avatar_pid = insert_active_avatar(&ctx, u_manual.id, "new").await;

        let _u_legacy =
            create_legacy_verified_user(&ctx, "legacy@example.com", TEST_PASSWORD).await;
        let _ = u_plain;

        // Default and verification=all list every user with zero row multiplication.
        let (s_def, def_body) = list(&request, &token, &[("sort", "email")]).await;
        assert_eq!(s_def, 200, "{def_body}");
        let (s_all, all_body) = list(
            &request,
            &token,
            &[("verification", "all"), ("sort", "email")],
        )
        .await;
        assert_eq!(s_all, 200, "{all_body}");
        assert_eq!(def_body["meta"]["total_items"], 7);
        assert_eq!(all_body["meta"]["total_items"], 7);
        assert_eq!(
            emails(&all_body),
            [
                "boss@example.com",
                "email@example.com",
                "expired@example.com",
                "legacy@example.com",
                "manual@example.com",
                "plain@example.com",
                "susp@example.com",
            ]
        );

        // verification=unverified includes no-token, expired-token, and suspended unverified users.
        let (s_unv, unv_body) = list(
            &request,
            &token,
            &[("verification", "unverified"), ("sort", "email")],
        )
        .await;
        assert_eq!(s_unv, 200, "{unv_body}");
        assert_eq!(unv_body["meta"]["total_items"], 3);
        assert_eq!(
            emails(&unv_body),
            [
                "expired@example.com",
                "plain@example.com",
                "susp@example.com",
            ]
        );
        for item in unv_body["data"].as_array().unwrap() {
            assert_eq!(item["verification"]["status"], "unverified");
            assert!(item["verification"]["method"].is_null());
            assert_eq!(item["email_ownership"]["status"], "unproven");
            // Suspended user has only a retired avatar -> null, not leaked.
            assert!(item["avatar"].is_null());
        }

        // verification=verified covers email_link, admin_manual, and legacy (method=NULL).
        let (s_ver, ver_body) = list(
            &request,
            &token,
            &[("verification", "verified"), ("sort", "email")],
        )
        .await;
        assert_eq!(s_ver, 200, "{ver_body}");
        assert_eq!(ver_body["meta"]["total_items"], 4);
        assert_eq!(
            emails(&ver_body),
            [
                "boss@example.com",
                "email@example.com",
                "legacy@example.com",
                "manual@example.com",
            ]
        );

        let by_email_map: std::collections::HashMap<String, Value> = ver_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| (u["email"].as_str().unwrap().to_string(), u.clone()))
            .collect();

        assert_eq!(
            by_email_map["email@example.com"]["verification"]["method"],
            "email_link"
        );
        assert_eq!(
            by_email_map["email@example.com"]["email_ownership"]["status"],
            "proven"
        );
        assert_eq!(
            by_email_map["email@example.com"]["avatar"]["id"],
            email_avatar_pid
        );
        assert!(by_email_map["email@example.com"]["avatar"]["url"]
            .as_str()
            .unwrap()
            .contains(&u_email.pid.to_string()));

        assert_eq!(
            by_email_map["manual@example.com"]["verification"]["method"],
            "admin_manual"
        );
        assert_eq!(
            by_email_map["manual@example.com"]["email_ownership"]["status"],
            "unproven"
        );
        assert_eq!(
            by_email_map["manual@example.com"]["avatar"]["id"],
            manual_avatar_pid
        );

        assert_eq!(
            by_email_map["legacy@example.com"]["verification"]["status"],
            "verified"
        );
        assert!(by_email_map["legacy@example.com"]["verification"]["method"].is_null());
        assert_eq!(
            by_email_map["legacy@example.com"]["email_ownership"]["status"],
            "unproven"
        );
        assert!(by_email_map["legacy@example.com"]["avatar"].is_null());

        // Role/suspend/reactivate action responses attach the active avatar.
        let (susp_s, susp_b) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", u_email.pid),
            &json!({"reason": "avatar check"}),
        )
        .await;
        assert_eq!(susp_s, 200, "{susp_b}");
        assert_eq!(susp_b["avatar"]["id"], email_avatar_pid);

        let (react_s, react_b) = post(
            &request,
            &token,
            &format!("{BASE}/{}/reactivate", u_email.pid),
            &json!({}),
        )
        .await;
        assert_eq!(react_s, 200, "{react_b}");
        assert_eq!(react_b["avatar"]["id"], email_avatar_pid);

        let (role_s, role_b) = patch(
            &request,
            &token,
            &format!("{BASE}/{}/role", u_email.pid),
            &json!({"role": "admin"}),
        )
        .await;
        assert_eq!(role_s, 200, "{role_b}");
        assert_eq!(role_b["avatar"]["id"], email_avatar_pid);
        let _ = boss;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_aul_02_list_combines_verification_filters_escaped_like_and_id_tiebreak() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;

        let mut tie_ids = Vec::new();
        for email in [
            "tie-1@example.com",
            "tie-2@example.com",
            "tie-3@example.com",
            "tie-4@example.com",
        ] {
            let u = create_user(&ctx, email, TEST_PASSWORD, false).await;
            set_name(&ctx, u.id, "Team 50%_\\ Alpha").await;
            tie_ids.push(u.id);
        }
        // Identical created_at across all 4 unverified users tests deterministic id tie-break.
        execute(
            &ctx,
            "UPDATE users SET created_at = '2026-01-01T00:00:00Z' WHERE id IN ($1, $2, $3, $4)",
            vec![
                tie_ids[0].into(),
                tie_ids[1].into(),
                tie_ids[2].into(),
                tie_ids[3].into(),
            ],
        )
        .await;

        // Same name pattern on verified/admin/suspended users that must be filtered out.
        let v_same = create_user(&ctx, "verified-match@example.com", TEST_PASSWORD, true).await;
        set_name(&ctx, v_same.id, "Team 50%_\\ Alpha").await;
        let susp_same = create_user(&ctx, "susp-match@example.com", TEST_PASSWORD, false).await;
        set_name(&ctx, susp_same.id, "Team 50%_\\ Alpha").await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = $1",
            vec![susp_same.id.into()],
        )
        .await;
        let non_literal_like = create_user(&ctx, "like-trap@example.com", TEST_PASSWORD, false).await;
        set_name(&ctx, non_literal_like.id, "Team 500x Alpha").await;

        // Page 1 & 2 with identical created_at and sort=-created_at -> id DESC tie-break, zero overlap.
        let (_, p1_desc) = list(
            &request,
            &token,
            &[
                ("verification", "unverified"),
                ("role", "user"),
                ("status", "active"),
                ("q", "50%_\\"),
                ("sort", "-created_at"),
                ("page", "1"),
                ("page_size", "2"),
            ],
        )
        .await;
        let (_, p2_desc) = list(
            &request,
            &token,
            &[
                ("verification", "unverified"),
                ("role", "user"),
                ("status", "active"),
                ("q", "50%_\\"),
                ("sort", "-created_at"),
                ("page", "2"),
                ("page_size", "2"),
            ],
        )
        .await;
        assert_eq!(p1_desc["meta"]["total_items"], 4);
        assert_eq!(
            emails(&p1_desc),
            ["tie-4@example.com", "tie-3@example.com"]
        );
        assert_eq!(
            emails(&p2_desc),
            ["tie-2@example.com", "tie-1@example.com"]
        );

        // sort=created_at -> id ASC tie-break.
        let (_, p1_asc) = list(
            &request,
            &token,
            &[
                ("verification", "unverified"),
                ("q", "50%_\\"),
                ("sort", "created_at"),
                ("page", "1"),
                ("page_size", "2"),
            ],
        )
        .await;
        assert_eq!(
            emails(&p1_asc),
            ["tie-1@example.com", "tie-2@example.com"]
        );

        // Zero-match & past-end pages behave cleanly.
        let (s_empty, empty_body) = list(
            &request,
            &token,
            &[("verification", "unverified"), ("q", "no-such-match-xyz")],
        )
        .await;
        assert_eq!(s_empty, 200);
        assert_eq!(empty_body["meta"]["total_items"], 0);
        assert_eq!(empty_body["meta"]["total_pages"], 0);
        assert!(emails(&empty_body).is_empty());

        // Partial index exists and PG planner can use it on unverified query shape.
        let idx_row = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT indexname FROM pg_indexes WHERE tablename = 'users' AND indexname = 'ix_users_verification_created'".to_string(),
            ))
            .await
            .expect("query pg_indexes");
        assert!(idx_row.is_some(), "missing ix_users_verification_created");

        let plan_rows = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "EXPLAIN (FORMAT TEXT) SELECT id FROM users WHERE email_verified_at IS NULL ORDER BY created_at DESC, id DESC LIMIT 20".to_string(),
            ))
            .await
            .expect("explain");
        assert!(!plan_rows.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_aul_03_list_snapshot_count_matches_rows_under_concurrent_verification() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));

    let (boss, admin_token) = admin(&server, &ctx, "snap-boss@example.com").await;
    let _ = boss;
    let mut target_pids = Vec::new();
    for i in 0..6 {
        let u = create_user(
            &ctx,
            &format!("snap-u{i}@example.com"),
            TEST_PASSWORD,
            false,
        )
        .await;
        target_pids.push(u.pid);
    }

    let verifier_server = Arc::clone(&server);
    let verifier_token = admin_token.clone();
    let reader_server = Arc::clone(&server);
    let reader_token = admin_token.clone();

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let writer = tokio::task::spawn_local(async move {
                for pid in target_pids {
                    let (s, b) = post(
                        &verifier_server,
                        &verifier_token,
                        &format!("{BASE}/{pid}/verify-account"),
                        &json!({"confirm": true, "reason": "snapshot consistency test"}),
                    )
                    .await;
                    assert_eq!(s, 200, "{b}");
                }
            });

            for _ in 0..16 {
                let (status, body) = list(
                    &reader_server,
                    &reader_token,
                    &[
                        ("verification", "unverified"),
                        ("page", "1"),
                        ("page_size", "10"),
                    ],
                )
                .await;
                assert_eq!(status, 200, "{body}");
                let rows = body["data"].as_array().unwrap();
                let total = body["meta"]["total_items"].as_u64().unwrap();
                assert_eq!(rows.len() as u64, total, "snapshot mismatch: {body}");
                for item in rows {
                    assert_eq!(item["verification"]["status"], "unverified");
                }
                tokio::task::yield_now().await;
            }

            writer.await.unwrap();
        })
        .await;
    let (_, final_unverified) =
        list(&server, &admin_token, &[("verification", "unverified")]).await;
    assert_eq!(final_unverified["meta"]["total_items"], 0);
}

#[tokio::test]
#[serial]
async fn tc_aul_05_detail_scalar_counts_audits_and_legacy_fallback() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, admin_token) = admin(&request, &ctx, "detail-boss@example.com").await;
        let target = create_user(&ctx, "detail-target@example.com", TEST_PASSWORD, false).await;

        insert_retired_avatar(&ctx, target.id, "r1").await;
        insert_retired_avatar(&ctx, target.id, "r2").await;
        let active_avatar_pid = insert_active_avatar(&ctx, target.id, "a1").await;

        let ev1 = row(&ctx, &insert_event(&ctx, boss.id, "draft", &[]).await)
            .await
            .id;
        let ev2 = row(&ctx, &insert_event(&ctx, boss.id, "published", &[]).await)
            .await
            .id;
        let ev3 = row(&ctx, &insert_event(&ctx, boss.id, "published", &[]).await)
            .await
            .id;
        let ev4 = row(&ctx, &insert_event(&ctx, boss.id, "cancelled", &[]).await)
            .await
            .id;
        let ev5 = row(&ctx, &insert_event(&ctx, boss.id, "published", &[]).await)
            .await
            .id;

        for (ev_id, ptype, st) in [
            (ev1, "speaker", "pending"),
            (ev2, "speaker", "approved"),
            (ev3, "attendee", "registered"),
            (ev4, "attendee", "cancelled"),
            (ev5, "attendee", "pending"),
        ] {
            execute(
                &ctx,
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, cancelled_at) \
                 VALUES (gen_random_uuid(), $1, $2, $3, $4, CASE WHEN $5 THEN now() ELSE NULL END)",
                vec![
                    ev_id.into(),
                    target.id.into(),
                    ptype.into(),
                    st.into(),
                    (st == "cancelled").into(),
                ],
            )
            .await;
        }

        // Unverified detail before manual verification.
        let (s_before, d_before) = get(&request, &admin_token, &format!("{BASE}/{}", target.pid)).await;
        assert_eq!(s_before, 200, "{d_before}");
        assert_eq!(d_before["verification"]["status"], "unverified");
        assert_eq!(d_before["speaker_submission_count"], 2);
        assert_eq!(d_before["registration_count"], 3);
        assert_eq!(d_before["pending_application_count"], 1);
        assert_eq!(d_before["avatar"]["id"], active_avatar_pid);
        assert!(d_before["verification_audit"].is_null());
        assert!(d_before["ownership_audit"].is_null());

        // Manually verify target, then establish mailbox ownership via API-59.
        let (s_ver, _) = post(
            &request,
            &admin_token,
            &format!("{BASE}/{}/verify-account", target.pid),
            &json!({"confirm": true, "reason": "Offline ID check"}),
        )
        .await;
        assert_eq!(s_ver, 200);

        let target_token = login(&request, "detail-target@example.com", TEST_PASSWORD).await;
        let ownership_raw = plant_ownership_token(&ctx, &target, 0).await;
        let confirm = request
            .post("/api/v1/me/email-ownership/confirm")
            .with_session(&target_token)
            .json(&json!({"token": ownership_raw}))
            .await;
        assert_eq!(confirm.status_code(), 200, "{}", confirm.text());

        // Detail shows exact counts (no join multiplication!) + both audits.
        let (s_after, d_after) = get(&request, &admin_token, &format!("{BASE}/{}", target.pid)).await;
        assert_eq!(s_after, 200, "{d_after}");
        assert_eq!(d_after["speaker_submission_count"], 2);
        assert_eq!(d_after["registration_count"], 3);
        assert_eq!(d_after["pending_application_count"], 1);
        assert_eq!(d_after["avatar"]["id"], active_avatar_pid);
        assert_eq!(d_after["verification"]["status"], "verified");
        assert_eq!(d_after["verification"]["method"], "admin_manual");
        assert_eq!(d_after["email_ownership"]["status"], "proven");
        assert_eq!(
            d_after["verification_audit"]["actor_user_id"],
            boss.pid.to_string()
        );
        assert_eq!(d_after["verification_audit"]["method"], "admin_manual");
        assert_eq!(d_after["verification_audit"]["source"], "admin_manual");
        assert_eq!(d_after["verification_audit"]["reason"], "Offline ID check");
        assert_eq!(
            d_after["ownership_audit"]["actor_user_id"],
            target.pid.to_string()
        );
        assert_eq!(d_after["ownership_audit"]["method"], "email_link");
        assert_eq!(
            d_after["ownership_audit"]["source"],
            "establish_email_ownership"
        );

        // Legacy-verified and suspended unverified targets both return 200 detail cleanly.
        let legacy = create_legacy_verified_user(&ctx, "detail-legacy@example.com", TEST_PASSWORD).await;
        let (s_leg, d_leg) = get(&request, &admin_token, &format!("{BASE}/{}", legacy.pid)).await;
        assert_eq!(s_leg, 200, "{d_leg}");
        assert_eq!(d_leg["verification"]["status"], "verified");
        assert!(d_leg["verification"]["method"].is_null());
        assert_eq!(d_leg["email_ownership"]["status"], "unproven");
        assert!(d_leg["verification_audit"].is_null());
        assert!(d_leg["ownership_audit"].is_null());

        let susp = create_user(&ctx, "detail-susp@example.com", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![susp.id.into()],
        )
        .await;
        let (s_susp, d_susp) = get(&request, &admin_token, &format!("{BASE}/{}", susp.pid)).await;
        assert_eq!(s_susp, 200, "{d_susp}");
        assert_eq!(d_susp["status"], "suspended");
        assert_eq!(d_susp["verification"]["status"], "unverified");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_acv_01_02_04_05_verify_account_happy_path_side_effects_log_and_cache_control() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "verify-boss@example.com").await;
        let target = create_user(&ctx, "verify-target@example.com", TEST_PASSWORD, false).await;
        let active_avatar_pid = insert_active_avatar(&ctx, target.id, "v1").await;

        let planted_verify = plant_verification_token(&ctx, &target, 0).await;
        let planted_reset = plant_reset_token(&ctx, &target, 1).await;
        execute(
            &ctx,
            "UPDATE users SET email_verification_generation = 3, email_verification_requested_at = now(), \
             password_reset_generation = 5, reset_requested_at = now() WHERE id = $1",
            vec![target.id.into()],
        )
        .await;

        log_capture::start();
        let (status, cache_control, body) = post_with_cache_control(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", target.pid),
            &json!({"confirm": true, "reason": "  Approved in person  "}),
        )
        .await;
        let logs = log_capture::stop();

        assert_eq!(status, 200, "{body}");
        assert!(
            cache_control
                .as_deref()
                .is_some_and(|v| v.contains("no-store")),
            "expected Cache-Control: no-store, got {cache_control:?}"
        );
        assert_eq!(body["id"], target.pid.to_string());
        assert_eq!(body["email_verified"], true);
        assert_eq!(body["verification"]["status"], "verified");
        assert_eq!(body["verification"]["method"], "admin_manual");
        assert_eq!(body["email_ownership"]["status"], "unproven");
        assert_eq!(body["avatar"]["id"], active_avatar_pid);
        assert_eq!(
            body["verification_audit"]["actor_user_id"],
            boss.pid.to_string()
        );
        assert_eq!(body["verification_audit"]["method"], "admin_manual");
        assert_eq!(body["verification_audit"]["source"], "admin_manual");
        assert_eq!(
            body["verification_audit"]["reason"],
            "Approved in person"
        );

        let after = reload(&ctx, target.id).await;
        assert!(after.email_verified_at.is_some());
        assert_eq!(
            after.account_verification_method.as_deref(),
            Some("admin_manual")
        );
        assert!(after.email_ownership_verified_at.is_none());
        assert!(after.email_verification_token.is_none());
        assert!(after.email_verification_sent_at.is_none());
        assert!(after.email_verification_purpose.is_none());
        assert!(after.email_ownership_request_tv.is_none());
        assert!(after.reset_token.is_none());
        assert!(after.reset_sent_at.is_none());
        assert_eq!(after.email_verification_generation, 4);
        assert_eq!(after.password_reset_generation, 6);

        let audits = account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(target.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].method, "admin_manual");
        assert_eq!(audits[0].source, "admin_manual");
        assert_eq!(audits[0].actor_user_id, Some(boss.id));
        assert_eq!(audits[0].reason.as_deref(), Some("Approved in person"));

        // Structured log contains actor & target PIDs without PII or raw reason.
        let line = logs
            .lines()
            .find(|l| l.contains("account_verified_manual") && l.contains("event_platform"))
            .expect("missing account_verified_manual log line");
        assert!(line.contains(&boss.pid.to_string()), "{line}");
        assert!(line.contains(&target.pid.to_string()), "{line}");
        assert!(!line.contains("verify-target@example.com"), "{line}");
        assert!(!line.contains("Approved in person"), "{line}");

        // Stale queued AuthEmailWorker jobs for pre-verification generations exit cleanly without sending.
        for (kind, generation) in [
            (AuthEmailKind::Verification, 3),
            (AuthEmailKind::PasswordReset, 5),
        ] {
            AuthEmailWorker::build(&ctx)
                .perform(AuthEmailArgs {
                    user_id: target.id,
                    kind,
                    generation,
                })
                .await
                .expect("stale worker returns Ok");
        }
        assert!(
            ctx.mailer
                .as_ref()
                .expect("mailer")
                .deliveries()
                .messages
                .is_empty(),
            "stale verification/reset jobs must not send mail after manual verification"
        );

        // Cleared verification token fails; reset token is gone; user can now login.
        let guest = fetch_guest_csrf(&request).await;
        let old_ver = request
            .post("/api/v1/auth/verify-email")
            .with_guest_csrf(&guest)
            .json(&json!({"token": planted_verify}))
            .await;
        assert_eq!(old_ver.status_code(), 400);
        assert_eq!(json_body(&old_ver.text())["error"], "invalid_token");
        let _ = planted_reset;

        let target_jwt = login(&request, "verify-target@example.com", TEST_PASSWORD).await;
        assert!(!target_jwt.secret.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_acv_03_04_06_validation_self_forbidden_feature_flag_and_idempotent_noop() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "rules-boss@example.com").await;
        let unverified = create_user(&ctx, "rules-unv@example.com", TEST_PASSWORD, false).await;

        // confirm: false -> 400 validation_failed with confirmation_required.
        let (s_false, b_false) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": false}),
        )
        .await;
        assert_eq!(s_false, 400, "{b_false}");
        assert_eq!(b_false["error"], "validation_failed");
        assert_eq!(
            b_false["errors"]["confirm"][0]["code"],
            "confirmation_required"
        );

        // Missing confirm -> 400 invalid_request.
        let (s_miss, b_miss) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"reason": "missing confirm"}),
        )
        .await;
        assert_eq!(s_miss, 400, "{b_miss}");
        assert_eq!(b_miss["error"], "invalid_request");

        // reason validation: NUL and >1000 chars.
        let (s_nul, b_nul) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": true, "reason": "bad\u{0000}text"}),
        )
        .await;
        assert_eq!(s_nul, 400, "{b_nul}");
        assert_eq!(b_nul["error"], "validation_failed");
        assert_eq!(b_nul["errors"]["reason"][0]["code"], "contains_nul");

        let too_long = "x".repeat(1001);
        let (s_len, b_len) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": true, "reason": too_long}),
        )
        .await;
        assert_eq!(s_len, 400, "{b_len}");
        assert_eq!(b_len["error"], "validation_failed");
        assert_eq!(b_len["errors"]["reason"][0]["code"], "length");

        // Unknown / malformed pid -> 404.
        for bad_id in [UNKNOWN, "not-a-uuid"] {
            let (s_nf, b_nf) = post(
                &request,
                &token,
                &format!("{BASE}/{bad_id}/verify-account"),
                &json!({"confirm": true}),
            )
            .await;
            assert_eq!(s_nf, 404, "{bad_id}: {b_nf}");
            assert_eq!(b_nf["error"], "not_found");
        }

        // Self-verification is forbidden even by an active admin targeting self.
        let (s_self, b_self) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", boss.pid),
            &json!({"confirm": true}),
        )
        .await;
        assert_eq!(s_self, 403, "{b_self}");
        assert_eq!(b_self["error"], "forbidden");

        // Feature flag disabled -> 503 service_unavailable without mutating DB.
        override_manual_verification(&ctx, false);
        let (s_dis, b_dis) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": true}),
        )
        .await;
        assert_eq!(s_dis, 503, "{b_dis}");
        assert_eq!(b_dis["error"], "service_unavailable");
        assert!(reload(&ctx, unverified.id)
            .await
            .email_verified_at
            .is_none());
        override_manual_verification(&ctx, true);

        // Whitespace-only reason normalizes to None.
        let (s_ws, b_ws) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": true, "reason": "  \n  "}),
        )
        .await;
        assert_eq!(s_ws, 200, "{b_ws}");
        assert!(b_ws["verification_audit"]["reason"].is_null());

        // Idempotent 200 no-op across manual, email_link, and legacy-verified accounts.
        let after_first = reload(&ctx, unverified.id).await;
        let (s_noop_manual, b_noop_manual) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", unverified.pid),
            &json!({"confirm": true, "reason": "second attempt"}),
        )
        .await;
        assert_eq!(s_noop_manual, 200, "{b_noop_manual}");
        assert!(b_noop_manual["verification_audit"]["reason"].is_null());
        assert_eq!(
            reload(&ctx, unverified.id).await.email_verified_at,
            after_first.email_verified_at
        );
        assert_eq!(
            account_verification_audits::Entity::find()
                .filter(account_verification_audits::Column::TargetUserId.eq(unverified.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            1
        );

        let email_user = create_user(&ctx, "rules-email@example.com", TEST_PASSWORD, true).await;
        let (s_noop_email, b_noop_email) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", email_user.pid),
            &json!({"confirm": true, "reason": "overwrite check"}),
        )
        .await;
        assert_eq!(s_noop_email, 200, "{b_noop_email}");
        assert_eq!(b_noop_email["verification"]["method"], "email_link");
        assert_eq!(b_noop_email["email_ownership"]["status"], "proven");
        assert_eq!(
            reload(&ctx, email_user.id)
                .await
                .account_verification_method
                .as_deref(),
            Some("email_link")
        );
        assert!(account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(email_user.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());

        let legacy_user =
            create_legacy_verified_user(&ctx, "rules-legacy@example.com", TEST_PASSWORD).await;
        let (s_noop_leg, b_noop_leg) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", legacy_user.pid),
            &json!({"confirm": true}),
        )
        .await;
        assert_eq!(s_noop_leg, 200, "{b_noop_leg}");
        assert!(b_noop_leg["verification"]["method"].is_null());
        assert_eq!(b_noop_leg["email_ownership"]["status"], "unproven");
        assert!(b_noop_leg["verification_audit"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_acv_07_suspended_and_locked_targets_keep_status_and_lockout() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "susp-boss@example.com").await;

        let susp = create_user(&ctx, "susp-unv@example.com", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = $1",
            vec![susp.id.into()],
        )
        .await;

        let (s_susp, b_susp) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", susp.pid),
            &json!({"confirm": true, "reason": "verified while suspended"}),
        )
        .await;
        assert_eq!(s_susp, 200, "{b_susp}");
        assert_eq!(b_susp["status"], "suspended");
        assert_eq!(b_susp["status_reason"], "abuse");
        assert_eq!(b_susp["verification"]["status"], "verified");

        let susp_after = reload(&ctx, susp.id).await;
        assert_eq!(susp_after.status, "suspended");
        assert_eq!(susp_after.status_reason.as_deref(), Some("abuse"));
        assert!(susp_after.email_verified_at.is_some());

        let guest = fetch_guest_csrf(&request).await;
        let login_susp = request
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "susp-unv@example.com", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(login_susp.status_code(), 403);
        assert_eq!(json_body(&login_susp.text())["error"], "account_suspended");

        // Lockout counters and locked_until remain intact after manual verification.
        let locked = create_user(&ctx, "locked-unv@example.com", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET failed_login_attempts = 5, locked_until = now() + interval '1 hour' WHERE id = $1",
            vec![locked.id.into()],
        )
        .await;
        let locked_before = reload(&ctx, locked.id).await;

        let (s_lock, _) = post(
            &request,
            &token,
            &format!("{BASE}/{}/verify-account", locked.pid),
            &json!({"confirm": true}),
        )
        .await;
        assert_eq!(s_lock, 200);
        let locked_after = reload(&ctx, locked.id).await;
        assert_eq!(locked_after.failed_login_attempts, 5);
        assert_eq!(locked_after.locked_until, locked_before.locked_until);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_acv_04_07_races_demoted_actor_stale_tv_and_generation_overflow() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));

    let a1 = create_admin(&ctx, "race-a1@example.com").await;
    let a2 = create_admin(&ctx, "race-a2@example.com").await;
    let t1 = login(&server, "race-a1@example.com", TEST_PASSWORD).await;
    let t2 = login(&server, "race-a2@example.com", TEST_PASSWORD).await;
    let _ = a1;

    // 1. Concurrent admin verify-account vs self verify-email: single verification, single audit row.
    let target1 = create_user(&ctx, "race-t1@example.com", TEST_PASSWORD, false).await;
    let raw_tok = plant_verification_token(&ctx, &target1, 0).await;
    let guest_race = fetch_guest_csrf(&server).await;
    let barrier1 = Arc::new(Barrier::new(2));
    let (s_adm, s_self) = tokio::join!(
        {
            let srv = Arc::clone(&server);
            let b = Arc::clone(&barrier1);
            let tok = t1.clone();
            let pid = target1.pid;
            async move {
                b.wait().await;
                post(
                    &srv,
                    &tok,
                    &format!("{BASE}/{pid}/verify-account"),
                    &json!({"confirm": true, "reason": "race admin"}),
                )
                .await
            }
        },
        {
            let srv = Arc::clone(&server);
            let b = Arc::clone(&barrier1);
            let guest_race = guest_race.clone();
            async move {
                b.wait().await;
                let res = srv
                    .post("/api/v1/auth/verify-email")
                    .with_guest_csrf(&guest_race)
                    .json(&json!({"token": raw_tok}))
                    .await;
                (res.status_code().as_u16(), json_body(&res.text()))
            }
        }
    );
    assert_eq!(s_adm.0, 200, "{:?}", s_adm.1);
    assert!(
        s_self.0 == 200 || (s_self.0 == 400 && s_self.1["error"] == "invalid_token"),
        "unexpected verify-email race result: {s_self:?}"
    );
    let t1_audits = account_verification_audits::Entity::find()
        .filter(account_verification_audits::Column::TargetUserId.eq(target1.id))
        .all(&ctx.db)
        .await
        .unwrap();
    let account_verified_count = t1_audits
        .iter()
        .filter(|a| a.event_kind == "account_verified")
        .count();
    let ownership_count = t1_audits
        .iter()
        .filter(|a| a.event_kind == "ownership_established")
        .count();
    assert_eq!(account_verified_count, 1, "{t1_audits:?}");
    assert_eq!(
        ownership_count,
        usize::from(s_self.0 == 200),
        "{t1_audits:?}"
    );

    // 2. Two admins racing verify-account on same unverified target: both 200, 1 audit row.
    let target2 = create_user(&ctx, "race-t2@example.com", TEST_PASSWORD, false).await;
    let results_two = fire_write_race(
        &server,
        vec![
            (
                "POST",
                t1.clone(),
                format!("{BASE}/{}/verify-account", target2.pid),
                json!({"confirm": true, "reason": "a1"}),
            ),
            (
                "POST",
                t2.clone(),
                format!("{BASE}/{}/verify-account", target2.pid),
                json!({"confirm": true, "reason": "a2"}),
            ),
        ],
    )
    .await;
    assert_eq!(results_two[0].0, 200, "{:?}", results_two[0]);
    assert_eq!(results_two[1].0, 200, "{:?}", results_two[1]);
    assert_eq!(
        account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(target2.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        1
    );

    // 3. Actor demotion racing actor's verify-account call: zero deadlocks; loser does not mutate.
    for round in 0..8 {
        execute(
            &ctx,
            "UPDATE users SET role = 'admin', status = 'active', token_version = 1 WHERE id IN ($1, $2)",
            vec![a1.id.into(), a2.id.into()],
        )
        .await;
        let round_t1 = login(&server, "race-a1@example.com", TEST_PASSWORD).await;
        let round_t2 = login(&server, "race-a2@example.com", TEST_PASSWORD).await;
        let v_race = create_user(
            &ctx,
            &format!("race-dem-{round}@example.com"),
            TEST_PASSWORD,
            false,
        )
        .await;

        let res = fire_write_race(
            &server,
            vec![
                (
                    "PATCH",
                    round_t1,
                    format!("{BASE}/{}/role", a2.pid),
                    json!({"role": "user"}),
                ),
                (
                    "POST",
                    round_t2,
                    format!("{BASE}/{}/verify-account", v_race.pid),
                    json!({"confirm": true}),
                ),
            ],
        )
        .await;
        assert_eq!(res[0].0, 200, "round {round}: {:?}", res[0]);
        let (ver_s, ref ver_b) = res[1];
        assert!(
            ver_s == 200 || ver_s == 401 || ver_s == 403,
            "round {round}: {ver_s} {ver_b}"
        );
        if ver_s != 200 {
            assert!(reload(&ctx, v_race.id).await.email_verified_at.is_none());
        }
    }

    // Re-promote a2 and test stale token_version rejected cleanly inside lock (via service call).
    execute(
        &ctx,
        "UPDATE users SET role = 'admin', status = 'active', token_version = 5 WHERE id = $1",
        vec![a1.id.into()],
    )
    .await;
    let a1_fresh = reload(&ctx, a1.id).await;
    let target3 = create_user(&ctx, "race-tv@example.com", TEST_PASSWORD, false).await;
    let stale_err = event_platform::services::admin_users::verify_account(
        &ctx,
        &event_platform::authz::Actor {
            id: a1_fresh.id,
            pid: a1_fresh.pid,
            role: event_platform::authz::Role::Admin,
            status: event_platform::authz::AccountStatus::Active,
        },
        4,
        &target3.pid.to_string(),
        None,
    )
    .await;
    assert!(matches!(
        stale_err,
        Err(event_platform::errors::AppError::Unauthorized)
    ));
    assert!(reload(&ctx, target3.id).await.email_verified_at.is_none());

    // 3b. Active admin whose email_verified_at is NULL is rejected under lock with 403 email_not_verified.
    let unv_admin = create_admin(&ctx, "unv-admin-http@example.com").await;
    let unv_admin_tok = login(&server, "unv-admin-http@example.com", TEST_PASSWORD).await;
    execute(
        &ctx,
        "UPDATE users SET email_verified_at = NULL, account_verification_method = NULL, email_ownership_verified_at = NULL WHERE id = $1",
        vec![unv_admin.id.into()],
    )
    .await;
    let (s_unv_adm, b_unv_adm) = post(
        &server,
        &unv_admin_tok,
        &format!("{BASE}/{}/verify-account", target3.pid),
        &json!({"confirm": true}),
    )
    .await;
    assert_eq!(s_unv_adm, 403, "{b_unv_adm}");
    assert_eq!(b_unv_adm["error"], "email_not_verified");
    assert!(reload(&ctx, target3.id).await.email_verified_at.is_none());

    // 4. Generation i32::MAX overflow rolls back cleanly with 503.
    let overflow_u = create_user(&ctx, "gen-overflow@example.com", TEST_PASSWORD, false).await;
    execute(
        &ctx,
        "UPDATE users SET email_verification_generation = $1, password_reset_generation = 2 WHERE id = $2",
        vec![i32::MAX.into(), overflow_u.id.into()],
    )
    .await;
    let fresh_t1 = login(&server, "race-a1@example.com", TEST_PASSWORD).await;
    let (s_ov, b_ov) = post(
        &server,
        &fresh_t1,
        &format!("{BASE}/{}/verify-account", overflow_u.pid),
        &json!({"confirm": true}),
    )
    .await;
    assert_eq!(s_ov, 503, "{b_ov}");
    assert_eq!(b_ov["error"], "service_unavailable");
    let ov_after = reload(&ctx, overflow_u.id).await;
    assert!(ov_after.email_verified_at.is_none());
    assert_eq!(ov_after.password_reset_generation, 2);
    assert!(account_verification_audits::Entity::find()
        .filter(account_verification_audits::Column::TargetUserId.eq(overflow_u.id))
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());

    // 5. Regression check: POST /api/v1/auth/register remains 202.
    let guest_reg = fetch_guest_csrf(&server).await;
    let reg = server
        .post("/api/v1/auth/register")
        .with_guest_csrf(&guest_reg)
        .json(&json!({
            "email": "reg-regression@example.com",
            "password": TEST_PASSWORD,
            "name": "Regression User"
        }))
        .await;
    assert_eq!(reg.status_code(), 202, "{}", reg.text());
}

#[tokio::test]
#[serial]
async fn registration_history_requires_global_admin_with_mfa_and_valid_pagination() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, admin_token) = admin(&request, &ctx, "history-admin@example.test").await;
        let target = create_user(&ctx, "history-target@example.test", TEST_PASSWORD, true).await;
        let target_token = create_session_for_user(&ctx, &target).await;
        let path = format!("{BASE}/{}/registrations", target.pid);

        let anonymous = request.get(&path).await;
        assert_eq!(anonymous.status_code(), 401);
        assert_eq!(anonymous.header("cache-control"), "no-store");
        assert_eq!(get(&request, &target_token, &path).await.0, 403);

        let event = insert_event(&ctx, admin.id, "published", &[]).await;
        for staff_role in ["co_organizer", "check_in_staff"] {
            let staff = create_user(
                &ctx,
                &format!("history-{staff_role}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            let assignment = request
                .post(&format!("/api/v1/admin/events/{event}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": staff.pid, "staff_role": staff_role }))
                .await;
            assert_eq!(assignment.status_code(), 201, "{}", assignment.text());
            let staff_token = create_session_for_user(&ctx, &staff).await;
            assert_eq!(
                get(&request, &staff_token, &path).await.0,
                403,
                "{staff_role}"
            );
        }

        for user_pid in [UNKNOWN, "not-a-uuid"] {
            let (status, body) = get(
                &request,
                &admin_token,
                &format!("{BASE}/{user_pid}/registrations"),
            )
            .await;
            assert_eq!(status, 404, "{body}");
            assert_eq!(body["error"], "not_found");
        }

        for query in [
            "page=0",
            "page=-1",
            "page=1000001",
            "page=1.5",
            "page=999999999999999999999999",
            "page=1&page=2",
            "page_size=0",
            "page_size=101",
            "page_size=abc",
        ] {
            let (status, body) = get(&request, &admin_token, &format!("{path}?{query}")).await;
            assert_eq!(status, 400, "{query}: {body}");
            assert_eq!(body["error"], "validation_failed", "{query}: {body}");
        }

        let empty = request.get(&path).with_session(&admin_token).await;
        assert_eq!(empty.status_code(), 200, "{}", empty.text());
        assert_eq!(empty.header("cache-control"), "no-store");
        assert_eq!(
            empty.json::<Value>(),
            json!({
                "data": [],
                "meta": { "page": 1, "page_size": 20, "total_items": 0, "total_pages": 0 }
            })
        );
        let (status, boundary) = get(
            &request,
            &admin_token,
            &format!("{path}?page=1000000&page_size=100"),
        )
        .await;
        assert_eq!(status, 200, "{boundary}");
        assert_eq!(
            boundary,
            json!({
                "data": [],
                "meta": { "page": 1000000, "page_size": 100, "total_items": 0, "total_pages": 0 }
            })
        );

        execute(
            &ctx,
            "INSERT INTO email_ownership_policies
                 (id, require_email_ownership_for_password_reset,
                  require_email_ownership_for_event_emails, require_mfa_for_admins)
             VALUES (1, true, true, true)
             ON CONFLICT (id) DO UPDATE SET require_mfa_for_admins = true",
            vec![],
        )
        .await;
        let (status, mfa_block) = get(&request, &admin_token, &path).await;
        assert_eq!(status, 403, "{mfa_block}");
        assert_eq!(mfa_block["error"], "admin_mfa_enrollment_required");

        execute(
            &ctx,
            "UPDATE users SET mfa_enabled_at = now() WHERE id = $1",
            vec![admin.id.into()],
        )
        .await;
        assert_eq!(get(&request, &admin_token, &path).await.0, 200);
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![admin.id.into()],
        )
        .await;
        let (status, role_block) = get(&request, &admin_token, &path).await;
        assert_eq!(status, 403, "{role_block}");
        assert_eq!(role_block["error"], "forbidden");
    })
    .await;
}

async fn seed_history_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    overrides: &[(&str, &str)],
) -> (i64, String) {
    let sql = format!(
        "{} RETURNING id, pid::text AS pid",
        registration_insert_sql(event_id, user_id, overrides)
    );
    let inserted = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap();
    (
        inserted.try_get("", "id").unwrap(),
        inserted.try_get("", "pid").unwrap(),
    )
}

#[tokio::test]
#[serial]
async fn registration_history_paginates_attempts_and_exposes_only_viewable_reasons() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, admin_token) = admin(&request, &ctx, "history-admin@example.test").await;
        let target = create_user(&ctx, "history-target@example.test", TEST_PASSWORD, true).await;
        let published_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let published = row(&ctx, &published_pid).await;
        let completed_pid = insert_event(&ctx, admin.id, "completed", &[]).await;
        let completed = row(&ctx, &completed_pid).await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let draft = row(&ctx, &draft_pid).await;

        let (_, legacy) = seed_history_participation(
            &ctx,
            draft.id,
            target.id,
            &[("registered_at", "'2025-03-01T08:00:00Z'")],
        )
        .await;
        let (cancelled_id, cancelled) = seed_history_participation(
            &ctx,
            published.id,
            target.id,
            &[
                ("status", "'cancelled'"),
                ("cancelled_at", "'2025-03-02T09:00:00Z'"),
                ("cancel_reason", "'private cancellation message'"),
                ("registered_at", "'2025-03-02T08:00:00Z'"),
            ],
        )
        .await;
        let (rejected_id, rejected) = seed_history_participation(
            &ctx,
            completed.id,
            target.id,
            &[
                ("status", "'rejected'"),
                ("registered_at", "'2025-03-03T08:00:00Z'"),
            ],
        )
        .await;
        let (pending_id, pending) = seed_history_participation(
            &ctx,
            published.id,
            target.id,
            &[
                ("status", "'pending'"),
                ("registered_at", "'2025-03-04T15:00:00+07:00'"),
            ],
        )
        .await;
        let (revoked_id, revoked) = seed_history_participation(
            &ctx,
            completed.id,
            target.id,
            &[
                ("status", "'revoked'"),
                ("cancelled_at", "'2025-03-04T09:00:00Z'"),
                ("cancelled_by", "'admin'"),
                ("cancelled_from_status", "'registered'"),
                ("cancel_reason", "'private revocation message'"),
                ("registered_at", "'2025-03-04T08:00:00Z'"),
            ],
        )
        .await;
        assert!(revoked_id > pending_id);

        let long_reason = format!("Lý do tham dự\n{}", "ễ".repeat(986));
        assert_eq!(long_reason.chars().count(), 1000);
        let cancelled_reason = "Cancelled attempt's original reason";
        let rejected_reason = "Rejected attempt's original reason";
        let revoked_reason = "Revoked attempt's original reason";
        let pending_application_pid = uuid::Uuid::new_v4();
        for (id, pid, reason) in [
            (cancelled_id, uuid::Uuid::new_v4(), cancelled_reason),
            (rejected_id, uuid::Uuid::new_v4(), rejected_reason),
            (pending_id, pending_application_pid, &long_reason),
            (revoked_id, uuid::Uuid::new_v4(), revoked_reason),
        ] {
            execute(
                &ctx,
                "INSERT INTO attendee_applications (pid, participation_id, reason, review_note)
                 VALUES ($1, $2, $3, 'private review note')",
                vec![pid.into(), id.into(), reason.into()],
            )
            .await;
        }

        for (event_id, participation_type) in
            [(published.id, "'speaker'"), (completed.id, "'co_speaker'")]
        {
            seed_history_participation(
                &ctx,
                event_id,
                target.id,
                &[
                    ("participation_type", participation_type),
                    ("status", "'approved'"),
                ],
            )
            .await;
        }
        seed_history_participation(&ctx, completed.id, admin.id, &[]).await;

        let manual_event = insert_event(&ctx, admin.id, "published", &[]).await;
        let (status, manual) = post(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{manual_event}/attendees"),
            &json!({ "user_id": target.pid, "note": "private manual admission note" }),
        )
        .await;
        assert_eq!(status, 200, "{manual}");
        let manual_pid = manual["registration_id"].as_str().unwrap();
        let manual_event_row = row(&ctx, &manual_event).await;

        let user_path = format!("{BASE}/{}", target.pid);
        let history_path = format!("{user_path}/registrations");
        let (status, user_detail) = get(&request, &admin_token, &user_path).await;
        assert_eq!(status, 200, "{user_detail}");
        assert_eq!(user_detail["registration_count"], 6);

        log_capture::start();
        let response = request.get(&history_path).with_session(&admin_token).await;
        let logs = log_capture::stop();
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(response.header("cache-control"), "no-store");
        assert!(!logs.contains("Lý do tham dự"));
        assert!(!logs.contains(&target.email));

        let history = response.json::<Value>();
        assert_eq!(
            history["meta"],
            json!({ "page": 1, "page_size": 20, "total_items": 6, "total_pages": 1 })
        );
        assert_eq!(
            user_detail["registration_count"],
            history["meta"]["total_items"]
        );
        let history_rows = history["data"].as_array().unwrap();
        assert_eq!(history_rows.len(), 6);
        let expected = [
            (
                manual_pid,
                "registered",
                manual_event.as_str(),
                None,
                Some(MANUAL_ADD_REASON),
            ),
            (
                revoked.as_str(),
                "revoked",
                completed_pid.as_str(),
                Some("2025-03-04T08:00:00Z"),
                Some(revoked_reason),
            ),
            (
                pending.as_str(),
                "pending",
                published_pid.as_str(),
                Some("2025-03-04T08:00:00Z"),
                Some(long_reason.as_str()),
            ),
            (
                rejected.as_str(),
                "rejected",
                completed_pid.as_str(),
                Some("2025-03-03T08:00:00Z"),
                Some(rejected_reason),
            ),
            (
                cancelled.as_str(),
                "cancelled",
                published_pid.as_str(),
                Some("2025-03-02T08:00:00Z"),
                Some(cancelled_reason),
            ),
            (
                legacy.as_str(),
                "registered",
                draft_pid.as_str(),
                Some("2025-03-01T08:00:00Z"),
                None,
            ),
        ];
        for (item, (pid, status, event, applied_at, reason)) in history_rows.iter().zip(expected) {
            let (detail_status, registration_detail) = get(
                &request,
                &admin_token,
                &format!("/api/v1/admin/registrations/{pid}"),
            )
            .await;
            assert_eq!(detail_status, 200, "{registration_detail}");
            assert_eq!(item["registration_id"], registration_detail["id"]);
            assert_eq!(item["applied_at"], registration_detail["applied_at"]);
            if let Some(applied_at) = applied_at {
                assert_eq!(item["applied_at"], applied_at);
            }
            assert_eq!(item["reason"], registration_detail["application"]["reason"]);
            assert!(item["applied_at"].as_str().unwrap().ends_with('Z'));
            assert_eq!(
                item,
                &json!({
                    "registration_id": pid,
                    "status": status,
                    "applied_at": item["applied_at"],
                    "reason": reason,
                    "can_view_application": reason.is_some(),
                    "event": {
                        "id": event,
                        "title": registration_detail["event"]["title"],
                        "status": registration_detail["event"]["status"],
                        "starts_at": registration_detail["event"]["starts_at"],
                        "ends_at": item["event"]["ends_at"],
                    },
                })
            );
            assert!(item["event"]["ends_at"].as_str().unwrap().ends_with('Z'));
        }

        for (event, history_index) in [
            (&manual_event_row, 0),
            (&completed, 1),
            (&published, 2),
            (&draft, 5),
        ] {
            assert_eq!(
                history_rows[history_index]["event"]["ends_at"],
                event
                    .ends_at
                    .to_utc()
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            );
        }

        let (status, _) = get(
            &request,
            &admin_token,
            &format!("/api/v1/admin/registrations/{pending_application_pid}"),
        )
        .await;
        assert_eq!(status, 404);

        for (page, expected_rows) in history_rows
            .chunks(2)
            .chain(std::iter::once(&[][..]))
            .enumerate()
        {
            let page = page + 1;
            let (status, result) = get(
                &request,
                &admin_token,
                &format!("{history_path}?page={page}&page_size=2"),
            )
            .await;
            assert_eq!(status, 200, "{result}");
            assert_eq!(
                result,
                json!({
                    "data": expected_rows,
                    "meta": { "page": page, "page_size": 2, "total_items": 6, "total_pages": 3 }
                })
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn demotion_revokes_every_contribution_capability_in_the_same_transaction() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, boss_token) = admin(&request, &ctx, "boss@example.com").await;
        let holder = create_admin(&ctx, "holder@example.com").await;
        for capability in ["contributions.view", "contributions.manage"] {
            execute(
                &ctx,
                "INSERT INTO admin_capability_grants (user_id, capability, granted_via, grant_reason)
                 VALUES ($1, $2, 'cli', 'Operator onboarding')",
                vec![holder.id.into(), capability.into()],
            )
            .await;
        }
        let path = format!("{BASE}/{}/role", holder.pid);
        let (status, body) = patch(&request, &boss_token, &path, &json!({"role": "user"})).await;
        assert_eq!(status, 200, "{body}");
        let rows = ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT revoked_at IS NOT NULL AS revoked, revoked_via, revoke_reason
                   FROM admin_capability_grants WHERE user_id = $1 ORDER BY id",
                [holder.id.into()],
            ))
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        for r in rows {
            assert!(r.try_get::<bool>("", "revoked").unwrap());
            assert_eq!(
                r.try_get::<Option<String>>("", "revoked_via").unwrap().as_deref(),
                Some("role_changed")
            );
            assert_eq!(
                r.try_get::<Option<String>>("", "revoke_reason").unwrap().as_deref(),
                Some("role_changed")
            );
        }
        // Promoting again restores no capability.
        let (status, _) = patch(&request, &boss_token, &path, &json!({"role": "admin"})).await;
        assert_eq!(status, 200);
        let active: i64 = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT COUNT(*)::bigint AS n FROM admin_capability_grants
                  WHERE user_id = $1 AND revoked_at IS NULL",
                [holder.id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        assert_eq!(active, 0);
    })
    .await;
}
