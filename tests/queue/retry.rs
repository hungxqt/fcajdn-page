//! TC-QUEUE-RETRY-01 and TC-AUTHMAIL-01: Loco's automatic retry of `AuthEmailWorker` on the
//! real PostgreSQL queue (verification item V1). `config/test_queue.yaml`: `max_retries 3`,
//! `retry_backoff_seconds 1`, so the retry delays are 1 s, 2 s, 4 s.

use std::time::Duration;

use chrono::Utc;
use event_platform::{
    services::tokens,
    workers::auth_email::{enqueue_auth_email, AuthEmailKind},
};
use serde_json::json;
use serial_test::serial;

use crate::{
    support::{
        create_user,
        fake_smtp::Reply,
        fetch_guest_csrf,
        queue_harness::{QueueHarness, QueueRow},
        TestRequestSessionExt, TEST_PASSWORD,
    },
    workers::auth_email::{args, open_request},
};

/// What the poller saw right after the n-th failed run.
struct AfterFailure {
    attempts: i32,
    status: String,
    delay_to_run_at: f64,
}

/// Poll the job row (every 20 ms) and snapshot it each time `attempts` changes and the job is
/// back in `queued`, plus the final `failed` row.
async fn watch_failures(
    h: &QueueHarness,
    key: &str,
    expected_snapshots: usize,
) -> Vec<AfterFailure> {
    let mut snapshots: Vec<AfterFailure> = Vec::new();
    let mut last_seen_attempts = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    loop {
        let rows = h.rows().await;
        let row = rows
            .iter()
            .find(|r| r.unique_key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("job {key} vanished: {rows:#?}"));
        let settled = row.status == "queued" || row.status == "failed";
        if row.attempts > last_seen_attempts && settled {
            let observed_at = Utc::now();
            last_seen_attempts = row.attempts;
            snapshots.push(AfterFailure {
                attempts: row.attempts,
                status: row.status.clone(),
                delay_to_run_at: (row.run_at - observed_at).num_milliseconds() as f64 / 1000.0,
            });
            if snapshots.len() == expected_snapshots {
                return snapshots;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out; snapshots so far: {:?}",
            snapshots
                .iter()
                .map(|s| (s.attempts, s.status.clone(), s.delay_to_run_at))
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// SMTP always answers `451`. Loco runs the job 4 times (the first run and 3 retries), then marks
/// it `failed`. After failure n the row is `queued` with `attempts = n` and
/// `run_at` about `1 s * 2^(n-1)` ahead.
#[tokio::test]
#[serial]
async fn tc_queue_retry_01_always_451_runs_four_times_then_fails() {
    let mut h = QueueHarness::boot(vec![Reply::Transient451]).await;
    let user = create_user(&h.ctx, "retry01@example.test", TEST_PASSWORD, false).await;
    open_request(&h.ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    let job = args(&user, AuthEmailKind::Verification, 1);
    let key = job.unique_key();

    enqueue_auth_email(&h.ctx, job).await.expect("enqueue");
    let before = h.rows().await;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].attempts, 0);
    assert_eq!(before[0].status, "queued");
    h.start_worker();

    let snapshots = watch_failures(&h, &key, 4).await;

    println!("\nTC-QUEUE-RETRY-01 snapshots (attempts, status, run_at - observed):");
    for s in &snapshots {
        println!(
            "  attempts={} status={} run_at-in={:.2}s",
            s.attempts, s.status, s.delay_to_run_at
        );
    }
    for (index, snap) in snapshots.iter().take(3).enumerate() {
        let n = index as i32 + 1;
        assert_eq!(snap.attempts, n);
        assert_eq!(snap.status, "queued", "failure {n} requeues the job");
        let expected = f64::from(1_u32 << (n - 1)); // 1 s * 2^(n-1)
        assert!(
            (snap.delay_to_run_at - expected).abs() <= 0.5,
            "failure {n}: run_at is {:.2}s ahead, expected {expected}s +- 0.5",
            snap.delay_to_run_at
        );
    }
    assert_eq!(snapshots[3].attempts, 4);
    assert_eq!(snapshots[3].status, "failed");

    // Four runs, four messages.
    let messages = h.smtp.messages();
    assert_eq!(messages.len(), 4, "one SMTP message per run");
    println!("  SMTP connections: {}", h.smtp.connection_count());
    assert!((1..=4).contains(&h.smtp.connection_count()));

    // The final row carries only the job arguments plus Loco's `error` text (a code, no PII).
    let rows = h.rows().await;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.status, "failed");
    assert_eq!(row.attempts, 4);
    assert_eq!(row.task_data["error"], "auth_email_retry:smtp_transient");
    assert!(!row.raw.contains("retry01@example.test"));
    for message in &messages {
        assert!(!row.raw.contains(&message.token()));
    }

    // No fifth run happens.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(h.smtp.messages().len(), 4);
    assert_eq!(h.row(&row.id).await.status, "failed");
    h.stop().await;
}

/// Register through the API; SMTP answers `451`, `451`, then `250`. The mail is delivered by the
/// third run; every earlier token is dead; the queue payload never contains a token.
#[tokio::test]
#[serial]
async fn tc_authmail_01_third_run_delivers_and_only_the_last_token_works() {
    let mut h = QueueHarness::boot(vec![
        Reply::Transient451,
        Reply::Transient451,
        Reply::Accept250,
    ])
    .await;
    h.start_worker();
    let guest = fetch_guest_csrf(&h.server).await;

    let response = h
        .server
        .post("/api/v1/auth/register")
        .with_guest_csrf(&guest)
        .json(&json!({
            "email": "authmail01@example.test",
            "password": TEST_PASSWORD,
            "name": "Auth Mail One"
        }))
        .await;
    assert_eq!(response.status_code(), 202, "{}", response.text());

    let rows = h
        .wait_until("the job to complete", Duration::from_secs(40), |rows| {
            rows.iter().any(|r| r.status == "completed")
        })
        .await;
    assert_eq!(rows.len(), 1);
    let row: &QueueRow = &rows[0];
    assert_eq!(row.name, "AuthEmailWorker");
    assert_eq!(row.attempts, 2, "two failed runs, third run succeeded");
    assert_eq!(row.priority, 100);

    // Payload: exactly the three job fields.
    let object = row.task_data.as_object().expect("object payload");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["generation", "kind", "user_id"]);
    assert_eq!(row.task_data["kind"], "verification");
    assert_eq!(row.task_data["generation"], 1);

    let messages = h.smtp.messages();
    assert_eq!(messages.len(), 3);
    let sent: Vec<String> = messages.iter().map(|m| m.token()).collect();
    assert!(sent[0] != sent[1] && sent[1] != sent[2] && sent[0] != sent[2]);
    for token in &sent {
        assert!(!row.raw.contains(token), "token in the queue row");
    }
    assert!(!row.raw.contains("authmail01@example.test"));

    let user = crate::support::by_email(&h.ctx, "authmail01@example.test").await;
    assert_eq!(
        user.email_verification_generation, 1,
        "retries never change the generation"
    );
    assert_eq!(
        user.email_verification_token.as_deref(),
        Some(tokens::hash(&sent[2]).as_str())
    );

    for old in &sent[..2] {
        let r = h
            .server
            .post("/api/v1/auth/verify-email")
            .with_guest_csrf(&guest)
            .json(&json!({"token": old}))
            .await;
        assert_eq!(r.status_code(), 400);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&r.text()).unwrap()["error"],
            "invalid_token"
        );
    }
    let ok = h
        .server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": sent[2]}))
        .await;
    assert_eq!(ok.status_code(), 200, "{}", ok.text());
    h.stop().await;
}
