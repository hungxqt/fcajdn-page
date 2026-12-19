//! Stale-job protection of `AuthEmailWorker` (design 10.4.6, 15.4.1): TC-AUTH-STALE-01, -02 (a),
//! -03, -05 (a)(b) and TC-AUTHMAIL-02. `ForegroundBlocking`; mail goes to the stub mailer or to the
//! scripted fake SMTP server. The queue-dependent cases (TC-AUTH-STALE-02 (b), -04) are in
//! `tests/queue`.

use std::sync::Arc;

use event_platform::{
    app::App,
    services::{begin_locking_tx, identity, tokens},
    workers::auth_email::{AuthEmailArgs, AuthEmailKind, AuthEmailWorker},
};
use loco_rs::{bgworker::BackgroundWorker, prelude::AppContext, testing::prelude::*};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, IntoActiveModel};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::{
    support::{
        app_server, by_email, create_user,
        fake_smtp::{FakeSmtp, Reply},
        fetch_guest_csrf, log_capture, plant_reset_token, reload, request_was_accepted_seconds_ago,
        TestRequestSessionExt, TEST_PASSWORD,
    },
    workers::auth_email::{args, open_request, with_smtp},
};

const NEW_PASSWORD: &str = "a different passphrase 42";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn stub_deliveries(ctx: &AppContext) -> usize {
    ctx.mailer
        .as_ref()
        .expect("mailer")
        .deliveries()
        .messages
        .len()
}

/// Accept a password-reset request through the service (`*_in_tx`, no enqueue) and return its job.
async fn reset_request(ctx: &AppContext, email: &str) -> AuthEmailArgs {
    identity::request_password_reset_in_tx(ctx, email)
        .await
        .expect("request")
        .expect("request accepted")
}

async fn resend_request(ctx: &AppContext, email: &str) -> AuthEmailArgs {
    identity::request_verification_resend_in_tx(ctx, email)
        .await
        .expect("request")
        .expect("request accepted")
}

// ---- TC-AUTH-STALE-01 -----------------------------------------------------------------------

/// A password change while a reset job is waiting revokes the job.
#[tokio::test]
#[serial]
async fn tc_auth_stale_01_password_change_invalidates_a_pending_reset_job() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let user = create_user(&ctx, "stale01@example.test", TEST_PASSWORD, true).await;

    let j1 = reset_request(&ctx, "stale01@example.test").await;
    assert_eq!(j1.generation, 1);
    assert_eq!(reload(&ctx, user.id).await.password_reset_generation, 1);

    // The user changes the password (FR-USER-03) before the job runs: generation 2.
    let actor = user.to_actor().unwrap();
    // `change_password` takes the calling session (INV-14, D5): a session of this user.
    let calling = event_platform::models::user_sessions::create(&ctx.db, user.id, 3600)
        .await
        .expect("calling session");
    identity::change_password(
        &ctx,
        &actor,
        calling.session.id,
        TEST_PASSWORD,
        NEW_PASSWORD,
    )
    .await
    .expect("change password");
    let mid = reload(&ctx, user.id).await;
    assert_eq!(mid.password_reset_generation, 2);

    log_capture::start();
    AuthEmailWorker::build(&ctx)
        .perform(j1)
        .await
        .expect("stale job ends Ok");
    let logs = log_capture::stop();

    let after = reload(&ctx, user.id).await;
    assert_eq!(after.password_reset_generation, 2);
    assert!(after.reset_token.is_none());
    assert!(after.reset_sent_at.is_none());
    assert_eq!(stub_deliveries(&ctx), 0, "no reset mail");
    assert!(
        logs.contains("stale_or_ineligible") && logs.contains("generation_mismatch"),
        "expected the stale outcome in the logs:\n{logs}"
    );
}

/// Scenario 5 of 10.4.6: a successful reset leaves older jobs of the same user inert.
#[tokio::test]
#[serial]
async fn successful_reset_invalidates_a_job_that_is_still_queued() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = app_server(&boot);
    let user = create_user(&ctx, "stale-reset@example.test", TEST_PASSWORD, true).await;

    let j1 = reset_request(&ctx, "stale-reset@example.test").await;
    let raw = plant_reset_token(&ctx, &user, 1).await;
    let guest = fetch_guest_csrf(&server).await;
    let reset = server
        .post("/api/v1/auth/reset-password")
        .with_guest_csrf(&guest)
        .json(&json!({"token": raw, "password": NEW_PASSWORD}))
        .await;
    assert_eq!(reset.status_code(), 200, "{}", reset.text());

    AuthEmailWorker::build(&ctx).perform(j1).await.unwrap();
    let after = reload(&ctx, user.id).await;
    assert!(
        after.reset_token.is_none(),
        "the old job must not issue a token"
    );
    assert_eq!(after.password_reset_generation, 2);
    assert_eq!(stub_deliveries(&ctx), 0);
}

/// Suspension bumps the generation and clears the token, so a waiting job does nothing.
#[tokio::test]
#[serial]
async fn suspension_invalidates_a_pending_reset_job() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let user = create_user(&ctx, "stale-susp@example.test", TEST_PASSWORD, true).await;

    let j1 = reset_request(&ctx, "stale-susp@example.test").await;
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    identity::suspend_in_tx(&tx, user.id, None, "abuse")
        .await
        .unwrap();
    tx.commit().await.unwrap();

    AuthEmailWorker::build(&ctx).perform(j1).await.unwrap();
    let after = reload(&ctx, user.id).await;
    assert!(after.reset_token.is_none());
    assert_eq!(after.password_reset_generation, 2);
    assert_eq!(stub_deliveries(&ctx), 0);
}

// ---- TC-AUTH-STALE-02 (a) ---------------------------------------------------------------------

/// Two reset requests 61 s apart: only the newer job issues a token, in either run order.
#[tokio::test]
#[serial]
async fn tc_auth_stale_02a_only_the_newer_job_issues_a_token_in_both_orders() {
    for newer_first in [true, false] {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let server = app_server(&boot);
        let email = format!("stale02a-{newer_first}@example.test");
        let user = create_user(&ctx, &email, TEST_PASSWORD, true).await;
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
        let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());
        let worker = AuthEmailWorker::build(&mail_ctx);

        let j1 = reset_request(&ctx, &email).await;
        request_was_accepted_seconds_ago(&ctx, user.id, AuthEmailKind::PasswordReset, 61).await;
        let j2 = reset_request(&ctx, &email).await;
        assert_eq!((j1.generation, j2.generation), (1, 2));

        if newer_first {
            worker.perform(j2.clone()).await.unwrap();
            worker.perform(j1.clone()).await.unwrap();
        } else {
            worker.perform(j1.clone()).await.unwrap();
            worker.perform(j2.clone()).await.unwrap();
        }

        let messages = smtp.messages();
        assert_eq!(
            messages.len(),
            1,
            "newer_first={newer_first}: exactly one mail"
        );
        let t2 = messages[0].token();
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.password_reset_generation, 2);
        assert_eq!(
            after.reset_token.as_deref(),
            Some(tokens::hash(&t2).as_str())
        );

        let guest = fetch_guest_csrf(&server).await;
        let reset = server
            .post("/api/v1/auth/reset-password")
            .with_guest_csrf(&guest)
            .json(&json!({"token": t2, "password": NEW_PASSWORD}))
            .await;
        assert_eq!(
            reset.status_code(),
            200,
            "newer_first={newer_first}: {}",
            reset.text()
        );
    }
}

// ---- TC-AUTH-STALE-03 -------------------------------------------------------------------------

/// The mail reached the user but the worker saw a timeout. The user resets with that token; the
/// retry of the same job must not issue a new one.
#[tokio::test]
#[serial]
async fn tc_auth_stale_03_retry_after_a_delivered_but_timed_out_mail_does_not_reissue() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = app_server(&boot);
    let user = create_user(&ctx, "stale03@example.test", TEST_PASSWORD, true).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::AcceptThenHang]).await;
    let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());
    let worker = AuthEmailWorker::build(&mail_ctx);

    let job = reset_request(&ctx, "stale03@example.test").await;
    // send_timeout_seconds is 2 in the test config: the server got the message, we time out.
    let err = worker
        .perform(job.clone())
        .await
        .expect_err("timeout is transient");
    assert_eq!(err.to_string(), "auth_email_retry:timeout");
    let messages = smtp.messages();
    assert_eq!(messages.len(), 1);
    let t1 = messages[0].token();

    let guest = fetch_guest_csrf(&server).await;
    let reset = server
        .post("/api/v1/auth/reset-password")
        .with_guest_csrf(&guest)
        .json(&json!({"token": t1, "password": NEW_PASSWORD}))
        .await;
    assert_eq!(reset.status_code(), 200, "{}", reset.text());

    // Loco retries the same job.
    worker
        .perform(job)
        .await
        .expect("retry ends Ok without sending");
    assert_eq!(smtp.messages().len(), 1, "no second message");
    let after = reload(&ctx, user.id).await;
    assert_eq!(after.password_reset_generation, 2);
    assert!(after.reset_token.is_none());
    assert!(after.reset_sent_at.is_none());
    // The password is the new one.
    let login = server
        .post("/api/v1/auth/login")
        .with_guest_csrf(&guest)
        .json(&json!({"email": "stale03@example.test", "password": NEW_PASSWORD}))
        .await;
    assert_eq!(login.status_code(), 200, "{}", login.text());
}

// ---- TC-AUTH-STALE-05 (a) (b) -----------------------------------------------------------------

/// Run `jobs` concurrently (released together by a barrier) on separate tasks.
async fn run_concurrently(ctx: &AppContext, jobs: Vec<AuthEmailArgs>) -> Vec<loco_rs::Result<()>> {
    let barrier = Arc::new(Barrier::new(jobs.len()));
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let barrier = barrier.clone();
            let worker = AuthEmailWorker::build(ctx);
            tokio::spawn(async move {
                barrier.wait().await;
                worker.perform(job).await
            })
        })
        .collect();
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.await.expect("task"));
    }
    results
}

/// Two jobs of different generations run at the same moment: only generation 2 sends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_auth_stale_05a_concurrent_jobs_of_different_generations_only_newer_sends() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let user = create_user(&ctx, "stale05a@example.test", TEST_PASSWORD, false).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());

    for round in 0..10 {
        let before = smtp.messages().len();
        // Generation 2 is current; the generation-1 job is stale. Reset the token each round.
        let mut am = open_request(&ctx, &user, AuthEmailKind::Verification, 2, 0)
            .await
            .into_active_model();
        am.email_verification_token = Set(None);
        am.email_verification_sent_at = Set(None);
        am.update(&ctx.db).await.unwrap();

        let results = run_concurrently(
            &mail_ctx,
            vec![
                args(&user, AuthEmailKind::Verification, 1),
                args(&user, AuthEmailKind::Verification, 2),
            ],
        )
        .await;
        for r in results {
            r.unwrap_or_else(|e| panic!("round {round}: {e}"));
        }

        let messages = smtp.messages();
        assert_eq!(
            messages.len(),
            before + 1,
            "round {round}: exactly one new mail"
        );
        let t2 = messages.last().unwrap().token();
        let after = reload(&ctx, user.id).await;
        assert_eq!(
            after.email_verification_token.as_deref(),
            Some(tokens::hash(&t2).as_str()),
            "round {round}"
        );
        assert_eq!(after.email_verification_generation, 2);
        assert!(after.email_verification_sent_at.is_some());
    }
}

/// Two jobs of the SAME generation (duplicate enqueue) both send; the token committed last is
/// the only valid one, and the token/`sent_at` pair stays consistent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_auth_stale_05b_concurrent_duplicate_jobs_leave_exactly_one_valid_token() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = app_server(&boot);
    let user = create_user(&ctx, "stale05b@example.test", TEST_PASSWORD, false).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());
    open_request(&ctx, &user, AuthEmailKind::Verification, 2, 0).await;

    let job = args(&user, AuthEmailKind::Verification, 2);
    let results = run_concurrently(&mail_ctx, vec![job.clone(), job]).await;
    for r in results {
        r.expect("no lock timeout, no deadlock");
    }

    let messages = smtp.messages();
    assert_eq!(messages.len(), 2, "both jobs may send");
    let tokens_sent: Vec<String> = messages.iter().map(|m| m.token()).collect();
    assert_ne!(tokens_sent[0], tokens_sent[1]);

    let after = reload(&ctx, user.id).await;
    assert_eq!(
        after.email_verification_generation, 2,
        "workers never change the generation"
    );
    assert_eq!(
        after.email_verification_token.is_some(),
        after.email_verification_sent_at.is_some()
    );
    let stored = after
        .email_verification_token
        .clone()
        .expect("a token is stored");
    let valid: Vec<&String> = tokens_sent
        .iter()
        .filter(|t| tokens::hash(t) == stored)
        .collect();
    assert_eq!(
        valid.len(),
        1,
        "the stored hash matches exactly one sent token"
    );
    let invalid: Vec<&String> = tokens_sent
        .iter()
        .filter(|t| tokens::hash(t) != stored)
        .collect();

    let guest = fetch_guest_csrf(&server).await;
    let bad = server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": invalid[0]}))
        .await;
    assert_eq!(bad.status_code(), 400);
    assert_eq!(json_body(&bad.text())["error"], "invalid_token");
    let good = server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": valid[0]}))
        .await;
    assert_eq!(good.status_code(), 200, "{}", good.text());
}

// ---- TC-AUTHMAIL-02 -----------------------------------------------------------------------------

/// "Resend" supersedes the first request: J2 sends T2, then the late J1 sends nothing.
#[tokio::test]
#[serial]
async fn tc_authmail_02_resend_supersedes_the_first_verification_job() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = app_server(&boot);
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());
    let worker = AuthEmailWorker::build(&mail_ctx);

    // Register without letting the inline worker run: use the service half only.
    let params = event_platform::models::users::RegisterParams {
        email: "authmail02@example.test".to_string(),
        password: TEST_PASSWORD.to_string(),
        name: "Auth Mail".to_string(),
        subscribe_event_announcements: false,
    };
    let j1 = identity::register_in_tx(&ctx, &params)
        .await
        .unwrap()
        .expect("new user");
    assert_eq!(j1.generation, 1);
    let user = by_email(&ctx, "authmail02@example.test").await;

    // "Resend" outside the cooldown: generation 2, token cleared.
    request_was_accepted_seconds_ago(&ctx, user.id, AuthEmailKind::Verification, 61).await;
    let j2 = resend_request(&ctx, "authmail02@example.test").await;
    assert_eq!(j2.generation, 2);

    worker.perform(j2).await.unwrap();
    worker.perform(j1).await.unwrap();

    let messages = smtp.messages();
    assert_eq!(messages.len(), 1, "J1 did not send");
    let t2 = messages[0].token();
    let after = reload(&ctx, user.id).await;
    assert_eq!(after.email_verification_generation, 2);
    assert_eq!(
        after.email_verification_token.as_deref(),
        Some(tokens::hash(&t2).as_str())
    );
    let guest = fetch_guest_csrf(&server).await;
    let verify = server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": t2}))
        .await;
    assert_eq!(verify.status_code(), 200, "{}", verify.text());
}

/// Variant: the user verified through the first mail's route before J2 ran; J2 sends nothing.
#[tokio::test]
#[serial]
async fn tc_authmail_02_variant_verified_before_the_second_job_runs() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let mail_ctx = with_smtp(&ctx, "127.0.0.1", smtp.port());
    let worker = AuthEmailWorker::build(&mail_ctx);

    let user = create_user(&ctx, "authmail02v@example.test", TEST_PASSWORD, false).await;
    open_request(&ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    let j1 = args(&user, AuthEmailKind::Verification, 1);
    worker.perform(j1.clone()).await.unwrap();
    assert_eq!(smtp.messages().len(), 1);
    let t1 = smtp.messages()[0].token();

    request_was_accepted_seconds_ago(&ctx, user.id, AuthEmailKind::Verification, 61).await;
    let j2 = resend_request(&ctx, "authmail02v@example.test").await;
    assert_eq!(j2.generation, 2);
    assert!(reload(&ctx, user.id)
        .await
        .email_verification_token
        .is_none());

    // The user verifies by other means before J2 runs (here: sets the flag directly).
    let mut am = reload(&ctx, user.id).await.into_active_model();
    am.email_verified_at = Set(Some(chrono::Utc::now().fixed_offset()));
    am.update(&ctx.db).await.unwrap();

    worker.perform(j2).await.unwrap();
    assert_eq!(smtp.messages().len(), 1, "J2 sent nothing");
    assert!(reload(&ctx, user.id)
        .await
        .email_verification_token
        .is_none());

    // The first token no longer verifies either (its hash was cleared by the resend).
    let server = app_server(&boot);
    let guest = fetch_guest_csrf(&server).await;
    let old = server
        .post("/api/v1/auth/verify-email")
        .with_guest_csrf(&guest)
        .json(&json!({"token": t1}))
        .await;
    assert_eq!(old.status_code(), 400);
}
