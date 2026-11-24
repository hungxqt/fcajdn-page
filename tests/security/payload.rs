//! Auth job payload and log security (design 10.4.6, 11.13): the one-time token, the link, the
//! recipient address and the passwords never appear in `pg_loco_queue`, in the `users` table in
//! clear, or in anything the process logs (TRACE level, every target, including `sqlx`, `lettre`
//! and `hyper`).

use std::time::Duration;

use event_platform::services::tokens;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::json;
use serial_test::serial;

use crate::support::{
    all_set_cookies, extract_cookie_value,
    fake_smtp::Reply,
    fetch_guest_csrf, log_capture,
    queue_harness::{QueueHarness, QueueRow},
    TestRequestSessionExt, TEST_PASSWORD,
};

const EMAIL: &str = "payload.check@example.test";
const NEW_PASSWORD: &str = "another long passphrase 99";

fn assert_absent(haystack: &str, needle: &str, what: &str, where_: &str) {
    assert!(!haystack.contains(needle), "{what} found in {where_}");
}

async fn users_table_text(h: &QueueHarness) -> String {
    h.ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COALESCE(string_agg(row_to_json(u)::text, ' '), '') AS t FROM users u",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "t")
        .unwrap()
}

fn assert_clean_rows(rows: &[QueueRow], secrets: &[(&str, &str)]) {
    for row in rows {
        let keys: Vec<&str> = row
            .task_data
            .as_object()
            .expect("object payload")
            .keys()
            .map(String::as_str)
            .collect();
        for key in &keys {
            assert!(
                ["user_id", "kind", "generation"].contains(key),
                "unexpected payload key {key} in {}",
                row.raw
            );
        }
        for (secret, what) in secrets {
            assert_absent(&row.raw, secret, what, "a pg_loco_queue row");
        }
    }
}

#[tokio::test]
#[serial]
async fn tokens_links_addresses_and_passwords_stay_out_of_the_queue_the_users_table_and_the_logs() {
    log_capture::start();
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    h.start_worker();

    let guest = fetch_guest_csrf(&h.server).await;

    // Registration -> verification mail.
    let response = h
        .server
        .post("/api/v1/auth/register")
        .with_guest_csrf(&guest)
        .json(&json!({"email": EMAIL, "password": TEST_PASSWORD, "name": "Payload Check"}))
        .await;
    assert_eq!(response.status_code(), 202, "{}", response.text());
    h.wait_until(
        "verification job completed",
        Duration::from_secs(20),
        |rows| rows.iter().any(|r| r.status == "completed"),
    )
    .await;
    let verification_token = h.smtp.wait_for_messages(1, Duration::from_secs(5)).await[0].token();

    // Verify, then ask for a password reset -> reset mail.
    let verify = h
        .server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": verification_token}))
        .await;
    assert_eq!(verify.status_code(), 200, "{}", verify.text());
    let forgot = h
        .server
        .post("/api/v1/auth/forgot-password")
        .with_guest_csrf(&guest)
        .json(&json!({"email": EMAIL}))
        .await;
    assert_eq!(forgot.status_code(), 202);
    let rows = h
        .wait_until("reset job completed", Duration::from_secs(20), |rows| {
            rows.len() == 2 && rows.iter().all(|r| r.status == "completed")
        })
        .await;
    let reset_token = h.smtp.wait_for_messages(2, Duration::from_secs(5)).await[1].token();
    let reset = h
        .server
        .post("/api/v1/auth/reset-password")
        .with_guest_csrf(&guest)
        .json(&json!({"token": reset_token, "password": NEW_PASSWORD}))
        .await;
    assert_eq!(reset.status_code(), 200, "{}", reset.text());
    let login = h
        .server
        .post("/api/v1/auth/login")
        .with_guest_csrf(&guest)
        .json(&json!({"email": EMAIL, "password": NEW_PASSWORD}))
        .await;
    assert_eq!(login.status_code(), 200);
    let set_cookies = all_set_cookies(&login);
    let session_secret =
        extract_cookie_value(&set_cookies, "eh_session").expect("eh_session cookie");
    let csrf_token = login.json::<serde_json::Value>()["csrf_token"]
        .as_str()
        .unwrap()
        .to_string();
    h.stop().await;
    let logs = log_capture::stop();

    assert_ne!(verification_token, reset_token);
    let secrets: Vec<(&str, &str)> = vec![
        (verification_token.as_str(), "verification token"),
        (reset_token.as_str(), "reset token"),
        (EMAIL, "recipient address"),
        (TEST_PASSWORD, "password"),
        (NEW_PASSWORD, "new password"),
    ];

    // 1. Queue rows: only user_id, kind, generation.
    assert_clean_rows(&rows, &secrets);
    assert_clean_rows(&h.rows().await, &secrets);
    for row in &rows {
        assert!(row.raw.contains("AuthEmailWorker"));
    }

    // 2. Users table: only SHA-256 hashes (cleared after use), never the raw tokens.
    let users = users_table_text(&h).await;
    assert_absent(&users, &verification_token, "verification token", "users");
    assert_absent(&users, &reset_token, "reset token", "users");
    assert!(
        tokens::hash(&verification_token).len() == 64,
        "sanity: the stored form is a 64 char SHA-256 hex digest"
    );

    // 3. Logs: the capture really ran (the worker's own line is in it) ...
    assert!(
        logs.len() > 10_000,
        "capture looks empty: {} bytes",
        logs.len()
    );
    assert!(logs.contains("AuthEmailWorker"), "worker log line missing");
    assert!(logs.contains("outcome"), "worker outcome field missing");
    // ... and none of the secrets is in it.
    for (secret, what) in &secrets {
        assert_absent(&logs, secret, what, "the captured logs");
    }
    assert_absent(
        &logs,
        "verify-email?token",
        "verification link",
        "the captured logs",
    );
    assert_absent(
        &logs,
        "reset-password?token",
        "reset link",
        "the captured logs",
    );
    assert_absent(
        &logs,
        &session_secret,
        "session cookie secret",
        "the captured logs",
    );
    assert_absent(&logs, &csrf_token, "CSRF token", "the captured logs");
    assert_absent(
        &logs,
        &guest.pre_id,
        "pre-auth CSRF cookie id",
        "the captured logs",
    );
}
