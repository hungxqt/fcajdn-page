//! Endpoints #37 to #41 (design 8.2, 7.9, 7.10.1, TC-AZ-09).

use event_platform::{app::App, models::_entities::users};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::EntityTrait;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, log_capture, login, plant_reset_token,
    reload, row, TEST_PASSWORD,
};

const BASE: &str = "/api/v1/admin/users";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let admin = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (admin, token)
}

async fn get(request: &TestServer, token: &str, path: &str) -> (u16, Value) {
    let response = request.get(path).authorization_bearer(token).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn post(request: &TestServer, token: &str, path: &str, body: &Value) -> (u16, Value) {
    let response = request
        .post(path)
        .authorization_bearer(token)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn patch(request: &TestServer, token: &str, path: &str, body: &Value) -> (u16, Value) {
    let response = request
        .patch(path)
        .authorization_bearer(token)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn list(request: &TestServer, token: &str, query: &[(&str, &str)]) -> (u16, Value) {
    let mut req = request.get(BASE).authorization_bearer(token);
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
             reset_token = 'secret-reset-token', email_verification_token = 'secret-verify-token' \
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
                row.password.as_str(),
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
            ] {
                assert!(!text.contains(&format!("\"{key}\"")), "leaked key {key}");
            }
        }
        // Numeric ids are never exposed: `id` is the pid.
        assert_eq!(detail["id"], row.pid.to_string());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// detail (#38)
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
        // Absent values are null, never omitted.
        assert!(body["status_reason"].is_null());
        assert!(body["status_changed_at"].is_null());
        assert!(body["last_login_at"].is_null());
        assert!(body.as_object().unwrap().contains_key("status_reason"));
        assert!(body.as_object().unwrap().contains_key("last_login_at"));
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
        let me = request
            .get("/api/v1/me")
            .authorization_bearer(&old_token)
            .await;
        assert_eq!(me.status_code(), 401);
        let attempt = request
            .post("/api/v1/auth/login")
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
        let me = request.get("/api/v1/me").authorization_bearer(&fresh).await;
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
            .authorization_bearer(&token)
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
        let victim = create_user(&ctx, "victim@example.com", TEST_PASSWORD, true).await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let user_token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let id = victim.pid;

        let routes: [(&str, String, Value); 5] = [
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
        ];
        for (method, path, body) in &routes {
            let req = match *method {
                "GET" => request.get(path),
                "PATCH" => request.patch(path).json(body),
                _ => request.post(path).json(body),
            };
            let response = req.authorization_bearer(&user_token).await;
            assert_eq!(response.status_code(), 403, "user {method} {path}");
            assert_eq!(json_body(&response.text())["error"], "forbidden");

            let req = match *method {
                "GET" => request.get(path),
                "PATCH" => request.patch(path).json(body),
                _ => request.post(path).json(body),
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
        let cases: [(&str, &str, &str, &str); 8] = [
            ("role", "root", "role", "invalid_role"),
            ("status", "banned", "status", "invalid_status"),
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
        let response = request
            .post("/api/v1/auth/reset-password")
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
            .authorization_bearer(&old_user_token)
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
    calls: Vec<(&'static str, String, String, Value)>,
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
                        let resp = req.authorization_bearer(&token).json(&body).await;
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
    calls: Vec<(String, String, Value)>,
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

    let t1 = login(&server, "tc09-a1@example.com", TEST_PASSWORD).await;
    let t2 = login(&server, "tc09-a2@example.com", TEST_PASSWORD).await;
    let t3 = login(&server, "tc09-a3@example.com", TEST_PASSWORD).await;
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
