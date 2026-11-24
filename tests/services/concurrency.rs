//! Authentication under concurrency (design 5.6, 7.2 to 7.7, 15.3): requests released together by
//! a `Barrier`, each on its own task and database connection (`database.max_connections: 25` in
//! `config/test.yaml`). No request may end in a 5xx: lock timeouts (`503`) and deadlocks
//! (`40P01`, `500`) would show up as such.

use std::{sync::Arc, time::Duration};

use chrono::Utc;
use event_platform::app::App;
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{
    app_server, by_email, create_admin, create_user, fetch_guest_csrf, login, plant_reset_token,
    plant_verification_token, reload, request_was_accepted_seconds_ago, TestRequestSessionExt,
    TEST_PASSWORD,
};
use event_platform::workers::auth_email::AuthEmailKind;

const NEW_PASSWORD: &str = "a different passphrase 42";

struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    fn error_code(&self) -> String {
        serde_json::from_str::<Value>(&self.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_default()
    }
}

/// Send these POSTs at the same moment. `TestServer` futures are not `Send`, so the requests run
/// as local tasks of one thread; the database work (own connection per request, Argon2 on the
/// blocking pool) is still concurrent.
async fn fire_all(server: &Arc<TestServer>, requests: Vec<(&'static str, Value)>) -> Vec<Reply> {
    let guest = Arc::new(fetch_guest_csrf(server.as_ref()).await);
    let local = tokio::task::LocalSet::new();
    let server = server.clone();
    local
        .run_until(async move {
            let barrier = Arc::new(Barrier::new(requests.len()));
            let handles: Vec<_> = requests
                .into_iter()
                .map(|(path, body)| {
                    let (server, barrier, guest) = (server.clone(), barrier.clone(), guest.clone());
                    tokio::task::spawn_local(async move {
                        barrier.wait().await;
                        let response = server
                            .post(path)
                            .with_guest_csrf(guest.as_ref())
                            .json(&body)
                            .await;
                        Reply {
                            status: response.status_code().as_u16(),
                            body: response.text(),
                        }
                    })
                })
                .collect();
            let mut replies = Vec::new();
            for handle in handles {
                replies.push(handle.await.expect("request task"));
            }
            replies
        })
        .await
}

/// Send `count` identical POSTs at the same moment.
async fn fire(
    server: &Arc<TestServer>,
    count: usize,
    path: &'static str,
    body: Value,
) -> Vec<Reply> {
    fire_all(server, (0..count).map(|_| (path, body.clone())).collect()).await
}
fn assert_no_server_errors(replies: &[Reply]) {
    for reply in replies {
        assert!(
            reply.status < 500,
            "5xx under concurrency ({}): {}",
            reply.status,
            reply.body
        );
    }
}

fn deliveries(ctx: &AppContext) -> usize {
    ctx.mailer
        .as_ref()
        .expect("mailer")
        .deliveries()
        .messages
        .len()
}

async fn count_users(ctx: &AppContext, email: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint AS n FROM users WHERE email = $1",
            [email.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_registrations_of_one_email_create_one_user_and_look_identical() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));

    let replies = fire(
        &server,
        10,
        "/api/v1/auth/register",
        json!({"email": "race@example.test", "password": TEST_PASSWORD, "name": "Race Runner"}),
    )
    .await;

    assert!(
        replies.iter().all(|r| r.status == 202),
        "{:?}",
        replies
            .iter()
            .map(|r| (r.status, &r.body))
            .collect::<Vec<_>>()
    );
    assert!(
        replies.windows(2).all(|w| w[0].body == w[1].body),
        "bodies must be identical"
    );
    assert_eq!(count_users(&ctx, "race@example.test").await, 1);
    let user = by_email(&ctx, "race@example.test").await;
    assert_eq!(user.email_verification_generation, 1);
    assert_eq!(deliveries(&ctx), 1, "exactly one verification mail");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_forgot_passwords_create_one_request_and_one_mail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "forgot-race@example.test", TEST_PASSWORD, true).await;

    let replies = fire(
        &server,
        10,
        "/api/v1/auth/forgot-password",
        json!({"email": "forgot-race@example.test"}),
    )
    .await;

    assert!(replies.iter().all(|r| r.status == 202));
    assert!(replies.windows(2).all(|w| w[0].body == w[1].body));
    let after = reload(&ctx, user.id).await;
    assert_eq!(
        after.password_reset_generation, 1,
        "only the first request counts"
    );
    assert_eq!(deliveries(&ctx), 1, "one job, one mail");
    assert!(after.reset_token.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_resends_create_one_new_request() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "resend-race@example.test", TEST_PASSWORD, false).await;
    // Registered a while ago: generation 1, outside the cooldown.
    execute_generation_one(&ctx, user.id).await;

    let replies = fire(
        &server,
        10,
        "/api/v1/auth/resend-verification",
        json!({"email": "resend-race@example.test"}),
    )
    .await;

    assert!(replies.iter().all(|r| r.status == 202));
    let after = reload(&ctx, user.id).await;
    assert_eq!(after.email_verification_generation, 2);
    assert_eq!(deliveries(&ctx), 1);
}

async fn execute_generation_one(ctx: &AppContext, user_id: i64) {
    crate::support::execute(
        ctx,
        "UPDATE users SET email_verification_generation = 1 WHERE id = $1",
        vec![user_id.into()],
    )
    .await;
    request_was_accepted_seconds_ago(ctx, user_id, AuthEmailKind::Verification, 120).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn five_concurrent_resets_with_one_token_succeed_exactly_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "reset-race@example.test", TEST_PASSWORD, true).await;
    let raw = plant_reset_token(&ctx, &user, 1).await;
    let before = reload(&ctx, user.id).await;

    let replies = fire(
        &server,
        5,
        "/api/v1/auth/reset-password",
        json!({"token": raw, "password": NEW_PASSWORD}),
    )
    .await;

    assert_no_server_errors(&replies);
    let ok = replies.iter().filter(|r| r.status == 200).count();
    assert_eq!(
        ok,
        1,
        "exactly one winner: {:?}",
        replies.iter().map(|r| r.status).collect::<Vec<_>>()
    );
    for loser in replies.iter().filter(|r| r.status != 200) {
        assert_eq!(loser.status, 400);
        assert_eq!(loser.error_code(), "invalid_token");
    }
    let after = reload(&ctx, user.id).await;
    assert_eq!(after.token_version, before.token_version + 1, "bumped once");
    assert_eq!(
        after.password_reset_generation,
        before.password_reset_generation + 1
    );
    assert!(after.reset_token.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn five_concurrent_verifications_with_one_token_succeed_exactly_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "verify-race@example.test", TEST_PASSWORD, false).await;
    let raw = plant_verification_token(&ctx, &user, 0).await;

    let replies = fire(
        &server,
        5,
        "/api/v1/auth/verify-email",
        json!({"token": raw}),
    )
    .await;

    assert_no_server_errors(&replies);
    assert_eq!(replies.iter().filter(|r| r.status == 200).count(), 1);
    for loser in replies.iter().filter(|r| r.status != 200) {
        assert_eq!(loser.error_code(), "invalid_token");
    }
    let after = reload(&ctx, user.id).await;
    assert!(after.email_verified_at.is_some());
    assert!(after.email_verification_token.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_wrong_passwords_lock_the_account_without_server_errors() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "lock-race@example.test", TEST_PASSWORD, true).await;

    let replies = fire(
        &server,
        10,
        "/api/v1/auth/login",
        json!({"email": "lock-race@example.test", "password": "definitely the wrong one"}),
    )
    .await;

    assert!(
        replies
            .iter()
            .all(|r| r.status == 401 && r.error_code() == "invalid_credentials"),
        "{:?}",
        replies
            .iter()
            .map(|r| (r.status, r.error_code()))
            .collect::<Vec<_>>()
    );
    let after = reload(&ctx, user.id).await;
    let locked_until = after.locked_until.expect("account is locked");
    assert!(locked_until > Utc::now().fixed_offset());
    assert!(
        (0..5).contains(&after.failed_login_attempts),
        "counter wraps at the limit, got {}",
        after.failed_login_attempts
    );

    // While locked, even the right password is refused with the same answer.
    let locked = fire(
        &server,
        1,
        "/api/v1/auth/login",
        json!({"email": "lock-race@example.test", "password": TEST_PASSWORD}),
    )
    .await;
    assert_eq!(locked[0].status, 401);
    assert_eq!(locked[0].error_code(), "invalid_credentials");
}

/// Logins that succeed while an unrelated password reset runs on the same row do not deadlock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn logins_and_a_reset_on_the_same_row_do_not_deadlock() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "mix-race@example.test", TEST_PASSWORD, true).await;
    let raw = plant_reset_token(&ctx, &user, 1).await;

    let mut requests: Vec<(&'static str, Value)> = vec![(
        "/api/v1/auth/reset-password",
        json!({"token": raw, "password": NEW_PASSWORD}),
    )];
    for _ in 0..4 {
        requests.push((
            "/api/v1/auth/login",
            json!({"email": "mix-race@example.test", "password": TEST_PASSWORD}),
        ));
    }
    for _ in 0..4 {
        requests.push((
            "/api/v1/auth/forgot-password",
            json!({"email": "mix-race@example.test"}),
        ));
    }
    let replies = fire_all(&server, requests).await;
    assert_no_server_errors(&replies);
}

const ADMIN_USERS: &str = "/api/v1/admin/users";

async fn hold_for_update(ctx: &AppContext, table: &str, id: i64) -> sea_orm::DatabaseTransaction {
    let holder = ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT id FROM {table} WHERE id = $1 FOR UPDATE"),
            [id.into()],
        ))
        .await
        .unwrap();
    holder
}

fn assert_service_unavailable_body(text: &str) {
    let body: Value = serde_json::from_str(text).expect("JSON body");
    assert_eq!(body["error"], "service_unavailable", "{text}");
    assert!(body["description"].is_string(), "{text}");
    for key in body.as_object().expect("object").keys() {
        assert!(
            ["error", "description", "errors"].contains(&key.as_str()),
            "unexpected key {key}: {text}"
        );
    }
    let lower = text.to_lowercase();
    for leak in [
        "55p03",
        "sqlstate",
        "lock_timeout",
        "lock timeout",
        "canceling",
        "postgres",
        "sqlx",
        "select ",
        "speaker_submissions",
        "users",
    ] {
        assert!(!lower.contains(leak), "`{leak}` leaked: {text}");
    }
}

#[tokio::test]
#[serial]
async fn suspend_on_a_locked_user_is_503_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        create_admin(&ctx, "boss@example.test").await;
        let token = login(&request, "boss@example.test", TEST_PASSWORD).await;
        let target = create_user(&ctx, "target@example.test", TEST_PASSWORD, true).await;
        let path = format!("{ADMIN_USERS}/{}/suspend", target.pid);

        let holder = hold_for_update(&ctx, "users", target.id).await;
        let started = std::time::Instant::now();
        let response = request
            .post(&path)
            .with_session(&token)
            .json(&json!({"reason": "Because."}))
            .await;
        let waited = started.elapsed();
        assert_eq!(response.status_code(), 503, "{}", response.text());
        assert_service_unavailable_body(&response.text());
        assert_eq!(
            response
                .maybe_header("retry-after")
                .map(|v| v.to_str().unwrap().to_string()),
            Some("1".to_string())
        );
        assert!(waited >= Duration::from_millis(2500), "waited {waited:?}");

        holder.rollback().await.unwrap();
        let after = reload(&ctx, target.id).await;
        assert_eq!(after.status, "active", "the timed-out call changed nothing");
        assert_eq!(after.token_version, target.token_version);
        assert_eq!(
            after.password_reset_generation,
            target.password_reset_generation
        );
        assert!(after.status_reason.is_none() && after.status_changed_at.is_none());
        let retry = request
            .post(&path)
            .with_session(&token)
            .json(&json!({"reason": "Because."}))
            .await;
        assert_eq!(retry.status_code(), 200, "{}", retry.text());
        assert_eq!(reload(&ctx, target.id).await.status, "suspended");
    })
    .await;
}
