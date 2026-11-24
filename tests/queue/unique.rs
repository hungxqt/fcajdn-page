//! `Queue::enqueue_unique` through `enqueue_auth_email` (V13), generation-bearing unique keys
//! (TC-AUTH-STALE-02 (b)) and the retry path of `requeue_unless_twin` (V16).

use std::time::Duration;

use event_platform::{
    services::tokens,
    workers::auth_email::{enqueue_auth_email, AuthEmailKind, AuthEmailWorker},
};
use loco_rs::bgworker::BackgroundWorker;
use serde_json::json;
use serial_test::serial;

use crate::{
    support::{
        create_user, fake_smtp::Reply, fetch_guest_csrf, queue_harness::QueueHarness, reload,
        request_was_accepted_seconds_ago, TestRequestSessionExt, TEST_PASSWORD,
    },
    workers::auth_email::{args, open_request},
};

/// V13: row values written by `enqueue_auth_email`, de-duplication of an identical request, and
/// the priority that Loco's own `perform_later_unique` would have used.
#[tokio::test]
#[serial]
async fn v13_enqueue_auth_email_writes_class_priority_and_unique_key() {
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    let user = create_user(&h.ctx, "v13@example.test", TEST_PASSWORD, false).await;
    open_request(&h.ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    let job = args(&user, AuthEmailKind::Verification, 1);

    enqueue_auth_email(&h.ctx, job.clone()).await.unwrap();
    // The same request again while the first is still queued: no second row.
    enqueue_auth_email(&h.ctx, job.clone()).await.unwrap();
    let rows = h.rows().await;
    assert_eq!(rows.len(), 1, "duplicate enqueue is absorbed: {rows:#?}");
    let row = &rows[0];
    assert_eq!(row.name, "AuthEmailWorker");
    assert_eq!(AuthEmailWorker::class_name(), "AuthEmailWorker");
    assert_eq!(row.priority, 100);
    assert_eq!(row.status, "queued");
    assert_eq!(
        row.unique_key.as_deref(),
        Some(format!("auth:verification:{}:1", user.id).as_str())
    );
    assert_eq!(
        row.task_data,
        json!({"user_id": user.id, "kind": "verification", "generation": 1})
    );

    // Calling the queue directly returns the id of the already queued job.
    let same = h
        .queue()
        .enqueue_unique(
            AuthEmailWorker::class_name(),
            AuthEmailWorker::queue(),
            job.clone(),
            None,
            Some(100),
            job.unique_key(),
        )
        .await
        .unwrap();
    assert_eq!(same.as_deref(), Some(row.id.as_str()));
    assert_eq!(h.rows().await.len(), 1);

    // Another generation is another job.
    let next = event_platform::workers::auth_email::AuthEmailArgs {
        generation: 2,
        ..job.clone()
    };
    enqueue_auth_email(&h.ctx, next.clone()).await.unwrap();
    let rows = h.rows().await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].priority, 100);
    assert_eq!(
        rows[1].unique_key.as_deref(),
        Some(format!("auth:verification:{}:2", user.id).as_str())
    );

    // Loco's `perform_later_unique` has no priority parameter: it stores 0 (source:
    // bgworker/mod.rs `perform_later_unique` passes `None`). That is why the app calls
    // `Queue::enqueue_unique` itself.
    let id = AuthEmailWorker::perform_later_unique(&h.ctx, job, "v13-other-key".to_string())
        .await
        .unwrap();
    let loco_row = h.row(&id).await;
    assert_eq!(loco_row.priority, 0);
    assert_eq!(loco_row.unique_key.as_deref(), Some("v13-other-key"));

    // The registered worker consumes all of them (one of them is stale: generation 2).
    h.start_worker();
    h.wait_until("all jobs completed", Duration::from_secs(20), |rows| {
        rows.len() == 3 && rows.iter().all(|r| r.status == "completed")
    })
    .await;
    h.stop().await;
}

/// TC-AUTH-STALE-02 (b): two accepted reset requests before the worker runs are two queue jobs
/// (keys `...:1` and `...:2`); only the newer one sends.
#[tokio::test]
#[serial]
async fn tc_auth_stale_02b_two_reset_requests_become_two_jobs_and_only_the_newer_sends() {
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    let user = create_user(&h.ctx, "stale02b@example.test", TEST_PASSWORD, true).await;
    let guest = fetch_guest_csrf(&h.server).await;
    let forgot = |h: &QueueHarness| {
        h.server
            .post("/api/v1/auth/forgot-password")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "stale02b@example.test"}))
    };

    assert_eq!(forgot(&h).await.status_code(), 202);
    // Inside the 60 s cooldown: accepted (202), but no new request and no new job.
    assert_eq!(forgot(&h).await.status_code(), 202);
    assert_eq!(h.rows().await.len(), 1);
    request_was_accepted_seconds_ago(&h.ctx, user.id, AuthEmailKind::PasswordReset, 61).await;
    assert_eq!(forgot(&h).await.status_code(), 202);

    let rows = h.rows().await;
    assert_eq!(
        rows.len(),
        2,
        "request B was not merged into job A: {rows:#?}"
    );
    let keys: Vec<String> = rows.iter().filter_map(|r| r.unique_key.clone()).collect();
    assert_eq!(
        keys,
        [
            format!("auth:password_reset:{}:1", user.id),
            format!("auth:password_reset:{}:2", user.id)
        ]
    );
    assert!(rows
        .iter()
        .all(|r| r.status == "queued" && r.priority == 100));

    h.start_worker();
    h.wait_until("both jobs completed", Duration::from_secs(20), |rows| {
        rows.len() == 2 && rows.iter().all(|r| r.status == "completed")
    })
    .await;

    let messages = h.smtp.messages();
    assert_eq!(messages.len(), 1, "the generation-1 job sent nothing");
    let after = reload(&h.ctx, user.id).await;
    assert_eq!(after.password_reset_generation, 2);
    assert_eq!(
        after.reset_token.as_deref(),
        Some(tokens::hash(&messages[0].token()).as_str())
    );
    let reset = h
        .server
        .post("/api/v1/auth/reset-password")
        .with_guest_csrf(&guest)
        .json(&json!({"token": messages[0].token(), "password": "a different passphrase 42"}))
        .await;
    assert_eq!(reset.status_code(), 200, "{}", reset.text());
    h.stop().await;
}

/// V16 (retry path): a failing job whose twin (same unique key) was queued in the meantime is
/// `cancelled` instead of being requeued; a job with another generation key is never cancelled.
#[tokio::test]
#[serial]
async fn v16_retry_cancels_a_job_whose_twin_is_queued_but_not_other_generations() {
    // Every SMTP run hangs until the 2 s send timeout, which gives time to enqueue the twin.
    let mut h = QueueHarness::boot(vec![Reply::AcceptThenHang]).await;
    let user = create_user(&h.ctx, "v16retry@example.test", TEST_PASSWORD, false).await;
    open_request(&h.ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    let a = args(&user, AuthEmailKind::Verification, 1);
    let key = a.unique_key();
    enqueue_auth_email(&h.ctx, a.clone()).await.unwrap();
    h.start_worker();

    // Wait for the job to be picked up (it then sits in SMTP for ~2 s).
    h.wait_for_status(&key, "processing", Duration::from_secs(10))
        .await;
    let first_id = h.rows().await[0].id.clone();

    // While it runs: its twin (same key) and a job of another generation.
    enqueue_auth_email(&h.ctx, a.clone()).await.unwrap();
    let other_generation = event_platform::workers::auth_email::AuthEmailArgs {
        generation: 2,
        ..a.clone()
    };
    enqueue_auth_email(&h.ctx, other_generation.clone())
        .await
        .unwrap();
    let rows = h.rows().await;
    assert_eq!(
        rows.len(),
        3,
        "twin and other generation were inserted: {rows:#?}"
    );

    // The run times out, the retry finds the twin queued: the failing job is cancelled.
    h.wait_until("first job cancelled", Duration::from_secs(15), |rows| {
        rows.iter()
            .any(|r| r.id == first_id && r.status == "cancelled")
    })
    .await;
    let first = h.row(&first_id).await;
    assert_eq!(first.status, "cancelled");
    assert_eq!(first.attempts, 1);

    // The twin did not get cancelled, and the generation-2 job (stale for this user) finished.
    let rows = h.rows().await;
    let twin = rows
        .iter()
        .find(|r| r.id != first_id && r.unique_key.as_deref() == Some(key.as_str()))
        .expect("twin row");
    assert_ne!(twin.status, "cancelled");
    let gen2_key = other_generation.unique_key();
    let gen2 = h
        .wait_for_status(&gen2_key, "completed", Duration::from_secs(15))
        .await;
    assert_ne!(gen2.status, "cancelled");
    h.stop().await;
}
