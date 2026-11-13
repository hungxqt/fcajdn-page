//! Endpoints #37 to #41 (design 8.2, 7.9, 7.10.1, TC-AZ-09).

use event_platform::{
    app::App,
    models::_entities::{speaker_applications, speaker_profiles, users},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, create_with_role, execute, insert_event,
    log_capture, login, plant_reset_token, reload, valid_application, TEST_PASSWORD,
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
        create_speaker(&ctx, "talker@example.com").await;
        let frozen = create_user(&ctx, "frozen@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![frozen.id.into()],
        )
        .await;

        let (status, body) = list(&request, &token, &[("role", "speaker")]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(emails(&body), ["talker@example.com"]);

        let (_, body) = list(&request, &token, &[("role", "admin")]).await;
        assert_eq!(emails(&body), ["boss@example.com"]);

        let (_, body) = list(&request, &token, &[("status", "suspended")]).await;
        assert_eq!(emails(&body), ["frozen@example.com"]);

        let (_, body) = list(&request, &token, &[("role", "user"), ("status", "active")]).await;
        assert_eq!(emails(&body), ["plain@example.com"]);

        for (name, value) in [("role", "root"), ("status", "banned")] {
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

/// E13: the detail carries `managed_event_count` (speaker_id = user, any status); the list does not.
#[tokio::test]
#[serial]
async fn detail_counts_managed_events_in_every_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let lan = create_speaker(&ctx, "lan@example.com").await;
        let other = create_speaker(&ctx, "other@example.com").await;
        let plain = create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let path = |u: &users::Model| format!("{BASE}/{}", u.pid);

        let (_, body) = get(&request, &token, &path(&lan)).await;
        assert_eq!(body["managed_event_count"], 0);
        assert_eq!(body["registration_count"], 0);

        for status in ["draft", "published", "cancelled", "completed"] {
            insert_event(&ctx, boss.id, Some(lan.id), status, &[]).await;
        }
        // Created by Lan for someone else, and one with no speaker: not counted for Lan.
        insert_event(&ctx, lan.id, Some(other.id), "published", &[]).await;
        insert_event(&ctx, boss.id, None, "draft", &[]).await;

        let (status, body) = get(&request, &token, &path(&lan)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["managed_event_count"], 4);
        assert_eq!(body["email"], "lan@example.com");
        let (_, body) = get(&request, &token, &path(&other)).await;
        assert_eq!(body["managed_event_count"], 1);
        let (_, body) = get(&request, &token, &path(&plain)).await;
        assert_eq!(body["managed_event_count"], 0);

        // The count stays after the speaker is revoked.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![lan.id.into()],
        )
        .await;
        let (_, body) = get(&request, &token, &path(&lan)).await;
        assert_eq!(body["managed_event_count"], 4);

        // Detail only: neither the list nor the action responses have it.
        let (_, listed) = list(&request, &token, &[]).await;
        for user in listed["data"].as_array().unwrap() {
            assert!(user.get("managed_event_count").is_none());
            assert!(user.get("registration_count").is_none());
        }
        let (_, suspended) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", plain.pid),
            &json!({"reason": "r"}),
        )
        .await;
        assert!(suspended.get("managed_event_count").is_none());
        assert!(suspended.get("registration_count").is_none());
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

#[tokio::test]
#[serial]
async fn revoke_speaker_demotes_and_keeps_the_profile() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let speaker = create_speaker(&ctx, "talker@example.com").await;
        let old_token = login(&request, "talker@example.com", TEST_PASSWORD).await;
        // Sanity: the speaker is public before the revocation.
        let public = request
            .get(&format!("/api/v1/speakers/{}", speaker.pid))
            .await;
        assert_eq!(public.status_code(), 200);

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/revoke-speaker", speaker.pid),
            &json!({"reason": "  Code of conduct breach.  "}),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["role"], "user");
        assert_eq!(body["status"], "active");

        let after = reload(&ctx, speaker.id).await;
        assert_eq!(after.role, "user");
        assert_eq!(after.status, "active");
        assert_eq!(after.token_version, speaker.token_version + 1);
        // The reason is validated but not stored (PLAN D4).
        assert!(after.status_reason.is_none());

        // Profile row survives.
        let profiles = speaker_profiles::Entity::find()
            .filter(speaker_profiles::Column::UserId.eq(speaker.id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(profiles, 1);

        // Old token is dead.
        let me = request
            .get("/api/v1/me")
            .authorization_bearer(&old_token)
            .await;
        assert_eq!(me.status_code(), 401);

        // Re-login: no longer a speaker.
        let fresh = login(&request, "talker@example.com", TEST_PASSWORD).await;
        let me = request.get("/api/v1/me").authorization_bearer(&fresh).await;
        assert_eq!(json_body(&me.text())["role"], "user");
        let own = request
            .get("/api/v1/me/speaker-profile")
            .authorization_bearer(&fresh)
            .await;
        assert_eq!(own.status_code(), 403);
        assert_eq!(json_body(&own.text())["error"], "forbidden");
        let public = request
            .get(&format!("/api/v1/speakers/{}", speaker.pid))
            .await;
        assert_eq!(public.status_code(), 404, "D6: no longer a speaker");

        // And may apply again.
        let submitted = request
            .post("/api/v1/me/speaker-applications")
            .authorization_bearer(&fresh)
            .json(&valid_application())
            .await;
        assert_eq!(submitted.status_code(), 201, "{}", submitted.text());
        let pending = speaker_applications::Entity::find()
            .filter(speaker_applications::Column::UserId.eq(speaker.id))
            .filter(speaker_applications::Column::Status.eq("pending"))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(pending, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn revoke_non_speaker_is_an_invalid_transition() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let plain = create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let other = create_admin(&ctx, "other-boss@example.com").await;

        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/revoke-speaker", plain.pid),
            &json!({"reason": "why not"}),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["error"], "invalid_state_transition");
        assert_eq!(body["errors"]["from"], "user");
        assert_eq!(body["errors"]["to"], "user");
        assert_eq!(
            reload(&ctx, plain.id).await.token_version,
            plain.token_version
        );

        // An admin target reports its own role.
        let (status, body) = post(
            &request,
            &token,
            &format!("{BASE}/{}/revoke-speaker", other.pid),
            &json!({"reason": "why not"}),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["errors"]["from"], "admin");
        assert_eq!(reload(&ctx, other.id).await.role, "admin");

        // A second revocation of the same speaker is the same transition error.
        let speaker = create_speaker(&ctx, "talker@example.com").await;
        let path = format!("{BASE}/{}/revoke-speaker", speaker.pid);
        let (status, _) = post(&request, &token, &path, &json!({"reason": "r"})).await;
        assert_eq!(status, 200);
        let (status, body) = post(&request, &token, &path, &json!({"reason": "r"})).await;
        assert_eq!(status, 409);
        assert_eq!(body["errors"]["from"], "user");
        assert_eq!(
            reload(&ctx, speaker.id).await.token_version,
            speaker.token_version + 1,
            "no second bump"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn revoke_reason_rules_and_unknown_id() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        let speaker = create_speaker(&ctx, "talker@example.com").await;
        let path = format!("{BASE}/{}/revoke-speaker", speaker.pid);

        for body in [json!({}), json!({"reason": null})] {
            let (status, out) = post(&request, &token, &path, &body).await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(out["error"], "invalid_request", "{body}");
        }
        for reason in ["", &"y".repeat(1001)] {
            let (status, out) = post(&request, &token, &path, &json!({"reason": reason})).await;
            assert_eq!(status, 400, "len={}", reason.len());
            assert_eq!(out["error"], "validation_failed");
            assert_eq!(out["errors"]["reason"][0]["code"], "length");
        }
        assert_eq!(reload(&ctx, speaker.id).await.role, "speaker");

        for id in [UNKNOWN, "garbage"] {
            let (status, out) = post(
                &request,
                &token,
                &format!("{BASE}/{id}/revoke-speaker"),
                &json!({"reason": "r"}),
            )
            .await;
            assert_eq!(status, 404, "{id}");
            assert_eq!(out["error"], "not_found");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// authn / authz on every route
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn non_admins_get_403_and_anonymous_gets_401() {
    request::<App, _, _>(|request, ctx| async move {
        let victim = create_speaker(&ctx, "victim@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        create_with_role(&ctx, "talker@example.com", "speaker").await;
        let user_token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let speaker_token = login(&request, "talker@example.com", TEST_PASSWORD).await;
        let id = victim.pid;
        let body = json!({"reason": "r"});

        let routes: [(&str, String); 5] = [
            ("GET", BASE.to_string()),
            ("GET", format!("{BASE}/{id}")),
            ("POST", format!("{BASE}/{id}/suspend")),
            ("POST", format!("{BASE}/{id}/reactivate")),
            ("POST", format!("{BASE}/{id}/revoke-speaker")),
        ];
        for (method, path) in &routes {
            for (label, token) in [("user", &user_token), ("speaker", &speaker_token)] {
                let req = if *method == "GET" {
                    request.get(path)
                } else {
                    request.post(path).json(&body)
                };
                let response = req.authorization_bearer(token).await;
                assert_eq!(response.status_code(), 403, "{label} {method} {path}");
                assert_eq!(json_body(&response.text())["error"], "forbidden");
            }
            let req = if *method == "GET" {
                request.get(path)
            } else {
                request.post(path).json(&body)
            };
            let response = req.await;
            assert_eq!(response.status_code(), 401, "anonymous {method} {path}");
            assert_eq!(json_body(&response.text())["error"], "unauthorized");
        }

        // Nothing changed.
        let after = reload(&ctx, victim.id).await;
        assert_eq!(after.role, "speaker");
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
        create_with_role(&ctx, "g-zed@example.com", "speaker").await;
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
async fn suspend_and_revoke_log_pids_and_reason_length_but_not_the_reason() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let target = create_user(&ctx, "target@example.com", TEST_PASSWORD, true).await;
        let speaker = create_speaker(&ctx, "talker@example.com").await;
        let suspend_reason = "Distinctive suspension wording 4711.";
        let revoke_reason = "Distinctive revocation wording 4712.";

        log_capture::start();
        let (s1, _) = post(
            &request,
            &token,
            &format!("{BASE}/{}/suspend", target.pid),
            &json!({"reason": suspend_reason}),
        )
        .await;
        let (s2, _) = post(
            &request,
            &token,
            &format!("{BASE}/{}/revoke-speaker", speaker.pid),
            &json!({"reason": revoke_reason}),
        )
        .await;
        let logs = log_capture::stop();
        assert_eq!((s1, s2), (200, 200));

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
        let revoked = line("speaker_revoked");
        assert!(revoked.contains(&speaker.pid.to_string()), "{revoked}");
        assert!(revoked.contains(&boss.pid.to_string()), "{revoked}");
        assert!(
            revoked.contains(&format!("reason_len={}", revoke_reason.len())),
            "{revoked}"
        );
        // Not even at TRACE level (sqlx statements included) does the free text appear.
        for text in [suspend_reason, revoke_reason, "Distinctive"] {
            assert!(!logs.contains(text), "reason text in the logs: {text}");
        }
    })
    .await;
}
