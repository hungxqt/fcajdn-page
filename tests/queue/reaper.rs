//! Loco's reaper (`queue.reaper`: `age_minutes 1`, `interval_seconds 5` in `test_queue.yaml`)
//! with auth jobs: TC-AUTH-STALE-04 and V16 (`requeue_unless_twin` with generation keys).
//!
//! A worker crash is simulated the way Loco sees it: the row is `processing` and its
//! `updated_at` is older than `age_minutes`.

use std::time::Duration;

use event_platform::{
    services::identity,
    workers::auth_email::{enqueue_auth_email, AuthEmailKind},
};
use serial_test::serial;

use crate::{
    support::{
        create_user, execute,
        fake_smtp::Reply,
        fetch_guest_csrf,
        queue_harness::{QueueHarness, QueueRow},
        reload, TestRequestSessionExt, TEST_PASSWORD,
    },
    workers::auth_email::{args, open_request},
};

const NEW_PASSWORD: &str = "a different passphrase 42";

/// Make the row look like it belongs to a worker that died two minutes ago.
async fn simulate_dead_worker(h: &QueueHarness, id: &str) {
    execute(
        &h.ctx,
        "UPDATE pg_loco_queue SET status = 'processing', updated_at = NOW() - INTERVAL '2 minutes' \
         WHERE id = $1",
        vec![id.into()],
    )
    .await;
}

fn by_key<'a>(rows: &'a [QueueRow], key: &str) -> &'a QueueRow {
    rows.iter()
        .find(|r| r.unique_key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no row with key {key}: {rows:#?}"))
}

/// TC-AUTH-STALE-04: the reaper puts a stuck reset job back in the queue; by then the user has
/// changed the password, so the job ends as stale: `completed`, no token, no mail.
#[tokio::test]
#[serial]
async fn tc_auth_stale_04_reaped_job_finishes_as_stale() {
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    let user = create_user(&h.ctx, "stale04@example.test", TEST_PASSWORD, true).await;

    // Accepted request, job enqueued by the API.
    let guest = fetch_guest_csrf(&h.server).await;
    let response = h
        .server
        .post("/api/v1/auth/forgot-password")
        .with_guest_csrf(&guest)
        .json(&serde_json::json!({"email": "stale04@example.test"}))
        .await;
    assert_eq!(response.status_code(), 202);
    let rows = h.rows().await;
    assert_eq!(rows.len(), 1);
    let job_id = rows[0].id.clone();
    let key = rows[0].unique_key.clone().expect("unique key");
    assert_eq!(key, format!("auth:password_reset:{}:1", user.id));

    // The worker "died" while running it; meanwhile the user changed the password (generation 2).
    simulate_dead_worker(&h, &job_id).await;
    // `change_password` takes the calling session (INV-14, D5): a session of this user.
    let calling = event_platform::models::user_sessions::create(&h.ctx.db, user.id, 3600)
        .await
        .unwrap();
    identity::change_password(
        &h.ctx,
        &user.to_actor().unwrap(),
        calling.session.id,
        TEST_PASSWORD,
        NEW_PASSWORD,
    )
    .await
    .unwrap();
    assert_eq!(reload(&h.ctx, user.id).await.password_reset_generation, 2);

    h.start_worker();
    let done = h
        .wait_for_status(&key, "completed", Duration::from_secs(30))
        .await;
    assert_eq!(done.id, job_id, "the same row was requeued and finished");
    // F5: the reaper requeues without counting an attempt.
    assert_eq!(done.attempts, 0);

    let after = reload(&h.ctx, user.id).await;
    assert!(after.reset_token.is_none());
    assert!(after.reset_sent_at.is_none());
    assert_eq!(after.password_reset_generation, 2);
    assert!(h.smtp.messages().is_empty(), "the stale job sent nothing");
    h.stop().await;
}

/// V16: a stuck job whose twin (same key) is queued is cancelled by the reaper; the twin does the
/// work.
#[tokio::test]
#[serial]
async fn v16_reaper_cancels_a_stuck_job_when_its_twin_is_queued() {
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    let user = create_user(&h.ctx, "v16twin@example.test", TEST_PASSWORD, false).await;
    open_request(&h.ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    let a = args(&user, AuthEmailKind::Verification, 1);
    let key = a.unique_key();

    enqueue_auth_email(&h.ctx, a.clone()).await.unwrap();
    let stuck_id = h.rows().await[0].id.clone();
    simulate_dead_worker(&h, &stuck_id).await;

    // With the first job no longer `queued`, the same key can be enqueued again (the unique index
    // only covers queued rows). Keep the twin queued for an hour so only the reaper acts.
    enqueue_auth_email(&h.ctx, a).await.unwrap();
    let rows = h.rows().await;
    assert_eq!(rows.len(), 2, "{rows:#?}");
    let twin_id = rows.iter().find(|r| r.id != stuck_id).unwrap().id.clone();
    execute(
        &h.ctx,
        "UPDATE pg_loco_queue SET run_at = NOW() + INTERVAL '1 hour' WHERE id = $1",
        vec![twin_id.clone().into()],
    )
    .await;

    h.start_worker();
    h.wait_until("stuck job cancelled", Duration::from_secs(30), |rows| {
        rows.iter()
            .any(|r| r.id == stuck_id && r.status == "cancelled")
    })
    .await;
    let rows = h.rows().await;
    assert_eq!(by_key(&rows, &key).id, stuck_id.clone());
    let twin = rows.iter().find(|r| r.id == twin_id).unwrap();
    assert_eq!(twin.status, "queued", "the twin stays queued");
    assert!(h.smtp.messages().is_empty());
    h.stop().await;
}

/// V16: stuck jobs of different generations never cancel each other. The stuck generation-1 job
/// is requeued (not cancelled) although a generation-2 job is queued for the same user and kind.
#[tokio::test]
#[serial]
async fn v16_reaper_does_not_cancel_a_stuck_job_because_of_another_generation() {
    let mut h = QueueHarness::boot(vec![Reply::Accept250]).await;
    let user = create_user(&h.ctx, "v16gen@example.test", TEST_PASSWORD, false).await;
    open_request(&h.ctx, &user, AuthEmailKind::Verification, 2, 0).await;
    let job1 = args(&user, AuthEmailKind::Verification, 1);
    let job2 = args(&user, AuthEmailKind::Verification, 2);

    enqueue_auth_email(&h.ctx, job1.clone()).await.unwrap();
    let stuck_id = h.rows().await[0].id.clone();
    simulate_dead_worker(&h, &stuck_id).await;
    enqueue_auth_email(&h.ctx, job2.clone()).await.unwrap();
    let rows = h.rows().await;
    assert_eq!(rows.len(), 2);
    let second_id = rows.iter().find(|r| r.id != stuck_id).unwrap().id.clone();
    execute(
        &h.ctx,
        "UPDATE pg_loco_queue SET run_at = NOW() + INTERVAL '1 hour' WHERE id = $1",
        vec![second_id.clone().into()],
    )
    .await;

    h.start_worker();
    // The reaper requeues the stuck job and the worker finishes it (stale: generation 1 < 2).
    let done = h
        .wait_for_status(&job1.unique_key(), "completed", Duration::from_secs(30))
        .await;
    assert_eq!(done.id, stuck_id);
    let rows = h.rows().await;
    assert!(rows.iter().all(|r| r.status != "cancelled"), "{rows:#?}");
    assert_eq!(
        rows.iter().find(|r| r.id == second_id).unwrap().status,
        "queued"
    );
    assert!(h.smtp.messages().is_empty());
    h.stop().await;
}
