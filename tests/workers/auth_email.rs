//! `AuthEmailWorker::perform` in `ForegroundBlocking` mode (design 10.4.6, 10.8).
//!
//! Mails go either to the stub mailer of the test config or, where SMTP behaviour matters, to the
//! scripted fake SMTP server (V10: the mailer is swapped with `AppContext::into_builder`).

use std::time::{Duration, Instant};

use chrono::Utc;
use event_platform::{
    app::App,
    models::_entities::users,
    services::tokens,
    workers::auth_email::{AuthEmailArgs, AuthEmailKind, AuthEmailWorker},
};
use loco_rs::{
    bgworker::BackgroundWorker,
    config::{MailerTls, SmtpMailer},
    mailer::EmailSender,
    prelude::AppContext,
    testing::prelude::*,
};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, IntoActiveModel};
use serde_json::json;
use serial_test::serial;

use crate::support::{
    by_email, create_manual_verified_user, create_user,
    fake_smtp::{FakeSmtp, ReceivedMessage, Reply},
    fetch_guest_csrf, reload, TestRequestSessionExt, TEST_PASSWORD,
};

/// Replace the context's mailer with an SMTP sender pointing at `host:port`.
pub fn with_smtp(ctx: &AppContext, host: &str, port: u16) -> AppContext {
    let sender = EmailSender::smtp(&SmtpMailer {
        enable: true,
        host: host.to_string(),
        port,
        secure: false,
        tls: Some(MailerTls::None),
        auth: None,
        hello_name: None,
    })
    .expect("smtp sender");
    ctx.clone().into_builder().mailer(sender).build()
}

/// Put the user in the state "a request of `kind` with `generation` was accepted
/// `minutes_ago` minutes ago".
pub async fn open_request(
    ctx: &AppContext,
    user: &users::Model,
    kind: AuthEmailKind,
    generation: i32,
    minutes_ago: i64,
) -> users::Model {
    let requested = (Utc::now() - chrono::Duration::minutes(minutes_ago)).fixed_offset();
    let current = reload(ctx, user.id).await;
    let current_id = current.id;
    let current_tv = current.token_version;
    let pending_is_none = current.pending_email.is_none();
    let mut am = current.into_active_model();
    match kind {
        AuthEmailKind::Verification => {
            am.email_verification_generation = Set(generation);
            am.email_verification_purpose = Set(Some("account_verification".to_string()));
            am.email_ownership_request_tv = Set(None);
            am.email_verification_requested_at = Set(Some(requested));
        }
        AuthEmailKind::EmailOwnership => {
            am.email_verification_generation = Set(generation);
            am.email_verification_purpose = Set(Some("email_ownership".to_string()));
            am.email_ownership_request_tv = Set(Some(current_tv));
            am.email_verification_requested_at = Set(Some(requested));
        }
        AuthEmailKind::PasswordReset => {
            am.password_reset_generation = Set(generation);
            am.reset_requested_at = Set(Some(requested));
        }
        AuthEmailKind::EmailChangeConfirm | AuthEmailKind::EmailChangeNotice => {
            am.email_change_generation = Set(generation);
            if pending_is_none {
                am.pending_email = Set(Some(format!("pending-{current_id}@example.test")));
            }
            am.email_change_request_tv = Set(Some(current_tv));
            am.email_change_requested_at = Set(Some(requested));
        }
    }
    am.update(&ctx.db).await.expect("open request")
}

pub fn args(user: &users::Model, kind: AuthEmailKind, generation: i32) -> AuthEmailArgs {
    AuthEmailArgs {
        user_id: user.id,
        kind,
        generation,
    }
}

fn stored_hash(user: &users::Model, kind: AuthEmailKind) -> Option<String> {
    match kind {
        AuthEmailKind::Verification | AuthEmailKind::EmailOwnership => {
            user.email_verification_token.clone()
        }
        AuthEmailKind::PasswordReset => user.reset_token.clone(),
        AuthEmailKind::EmailChangeConfirm => user.email_change_token_hash.clone(),
        AuthEmailKind::EmailChangeNotice => None,
    }
}

fn stub_deliveries(ctx: &AppContext) -> Vec<String> {
    ctx.mailer.as_ref().expect("mailer").deliveries().messages
}

#[tokio::test]
#[serial]
async fn current_verification_request_sends_one_mail_whose_token_hashes_to_the_stored_hash() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "v1@example.test", TEST_PASSWORD, false).await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect("perform");

    let messages = smtp.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].rcpt, vec!["v1@example.test".to_string()]);
    let after = reload(&ctx, user.id).await;
    let token = messages[0].token();
    assert_eq!(
        after.email_verification_token.as_deref(),
        Some(tokens::hash(&token).as_str())
    );
    assert!(after.email_verification_sent_at.is_some());
    assert_eq!(after.email_verification_generation, 1);
    assert!(after.reset_token.is_none());
    // The link points at the frontend and not at the API.
    assert!(messages[0]
        .decoded_text()
        .contains("http://localhost:3000/verify-email?token="));
}

#[tokio::test]
#[serial]
async fn current_reset_request_sends_one_mail_whose_token_hashes_to_the_stored_hash() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "r1@example.test", TEST_PASSWORD, true).await;
    open_request(&boot.app_context, &user, AuthEmailKind::PasswordReset, 4, 1).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::PasswordReset, 4))
        .await
        .expect("perform");

    let messages = smtp.messages();
    assert_eq!(messages.len(), 1);
    let after = reload(&ctx, user.id).await;
    assert_eq!(
        after.reset_token.as_deref(),
        Some(tokens::hash(&messages[0].token()).as_str())
    );
    assert!(after.reset_sent_at.is_some());
    assert_eq!(after.password_reset_generation, 4);
    assert!(after.email_verification_token.is_none());
    assert!(messages[0]
        .decoded_text()
        .contains("http://localhost:3000/reset-password?token="));
}

/// Assert a job ended without a mail and without touching either token column.
async fn assert_no_send(ctx: &AppContext, user: &users::Model, kind: AuthEmailKind, gen: i32) {
    AuthEmailWorker::build(ctx)
        .perform(args(user, kind, gen))
        .await
        .expect("stale job ends Ok");
    assert!(stub_deliveries(ctx).is_empty(), "no mail expected");
    let after = reload(ctx, user.id).await;
    assert_eq!(stored_hash(&after, kind), stored_hash(user, kind));
}

#[tokio::test]
#[serial]
async fn verified_user_gets_no_verification_mail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "ver@example.test", TEST_PASSWORD, true).await;
    open_request(ctx, &user, AuthEmailKind::Verification, 1, 0).await;
    assert_no_send(ctx, &user, AuthEmailKind::Verification, 1).await;
}

#[tokio::test]
#[serial]
async fn suspended_user_gets_no_mail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "sus@example.test", TEST_PASSWORD, true).await;
    open_request(ctx, &user, AuthEmailKind::PasswordReset, 1, 0).await;
    let mut am = reload(ctx, user.id).await.into_active_model();
    am.status = Set("suspended".to_string());
    am.status_reason = Set(Some("test".to_string()));
    am.status_changed_at = Set(Some(Utc::now().fixed_offset()));
    am.update(&ctx.db).await.expect("suspend");
    assert_no_send(ctx, &user, AuthEmailKind::PasswordReset, 1).await;
}

#[tokio::test]
#[serial]
async fn request_older_than_auth_request_max_age_gets_no_mail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "old@example.test", TEST_PASSWORD, false).await;
    // auth_request_max_age_minutes is 60 in the test config.
    open_request(ctx, &user, AuthEmailKind::Verification, 1, 61).await;
    assert_no_send(ctx, &user, AuthEmailKind::Verification, 1).await;
}

#[tokio::test]
#[serial]
async fn job_with_a_superseded_generation_gets_no_mail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "gen@example.test", TEST_PASSWORD, true).await;
    open_request(ctx, &user, AuthEmailKind::PasswordReset, 2, 0).await;
    assert_no_send(ctx, &user, AuthEmailKind::PasswordReset, 1).await;
    // A job from the future is just as stale.
    assert_no_send(ctx, &user, AuthEmailKind::PasswordReset, 3).await;
}

#[tokio::test]
#[serial]
async fn job_for_a_missing_user_ends_ok() {
    let boot = boot_test::<App>().await.unwrap();
    AuthEmailWorker::build(&boot.app_context)
        .perform(AuthEmailArgs {
            user_id: 987_654,
            kind: AuthEmailKind::Verification,
            generation: 1,
        })
        .await
        .expect("missing user is not an error");
    assert!(stub_deliveries(&boot.app_context).is_empty());
}

#[tokio::test]
#[serial]
async fn smtp_451_makes_perform_return_err_so_loco_retries() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "t451@example.test", TEST_PASSWORD, false).await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Transient451]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    let err = AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect_err("transient failure must surface");
    assert_eq!(err.to_string(), "auth_email_retry:smtp_transient");
    assert_eq!(smtp.messages().len(), 1);
}

#[tokio::test]
#[serial]
async fn smtp_550_ends_ok_without_retry() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "p550@example.test", TEST_PASSWORD, false).await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Permanent550]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect("permanent failure is not retried");
    assert_eq!(smtp.messages().len(), 1);
    // The token was issued before the send; nothing else changed.
    let after = reload(&ctx, user.id).await;
    assert!(after.email_verification_token.is_some());
    assert_eq!(after.email_verification_generation, 1);
}

#[tokio::test]
#[serial]
async fn smtp_that_never_answers_times_out_after_send_timeout() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "hang@example.test", TEST_PASSWORD, false).await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::AcceptThenHang]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    // notifications.send_timeout_seconds is 2 in the test config.
    let started = Instant::now();
    let err = AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect_err("a hung send is a transient failure");
    let elapsed = started.elapsed();
    assert_eq!(err.to_string(), "auth_email_retry:timeout");
    assert!(
        elapsed >= Duration::from_secs(2),
        "returned after {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(8),
        "returned after {elapsed:?}"
    );
}

#[tokio::test]
#[serial]
async fn a_retry_issues_a_new_token_and_invalidates_the_previous_one() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(
        &boot.app_context,
        "retry@example.test",
        TEST_PASSWORD,
        false,
    )
    .await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Transient451, Reply::Accept250]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());
    let worker = AuthEmailWorker::build(&ctx);

    worker
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect_err("first run fails");
    worker
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect("second run sends");

    let messages = smtp.messages();
    assert_eq!(messages.len(), 2);
    let (first, second) = (messages[0].token(), messages[1].token());
    assert_ne!(first, second);
    let after = reload(&ctx, user.id).await;
    assert_eq!(
        after.email_verification_token.as_deref(),
        Some(tokens::hash(&second).as_str())
    );
    assert_ne!(
        after.email_verification_token.as_deref(),
        Some(tokens::hash(&first).as_str())
    );
    assert_eq!(after.email_verification_generation, 1);
}

#[tokio::test]
#[serial]
async fn register_through_the_api_sends_a_mail_and_its_token_verifies_the_email() {
    request::<App, _, _>(|request, ctx| async move {
        let guest = fetch_guest_csrf(&request).await;
        let response = request
            .post("/api/v1/auth/register")
            .with_guest_csrf(&guest)
            .json(&json!({
                "email": "flow@example.test",
                "password": TEST_PASSWORD,
                "name": "Flow User"
            }))
            .await;
        assert_eq!(response.status_code(), 202, "{}", response.text());

        let deliveries = stub_deliveries(&ctx);
        assert_eq!(deliveries.len(), 1, "register sends exactly one mail");
        let token = ReceivedMessage {
            rcpt: vec![],
            data: deliveries[0].clone(),
        }
        .token();

        let user = by_email(&ctx, "flow@example.test").await;
        assert_eq!(
            user.email_verification_token.as_deref(),
            Some(tokens::hash(&token).as_str())
        );
        assert!(user.email_verified_at.is_none());

        let verify = request
            .post("/api/v1/auth/verify-email")
            .with_guest_csrf(&guest)
            .json(&json!({ "token": token }))
            .await;
        assert_eq!(verify.status_code(), 200, "{}", verify.text());
        let user = reload(&ctx, user.id).await;
        assert!(user.email_verified_at.is_some());
        assert!(user.email_verification_token.is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// auth_email_sweep: recovery of requests whose job was lost before token issuance
// ---------------------------------------------------------------------------------------------

async fn open_request_secs_ago(ctx: &AppContext, user: &users::Model, secs: i64) {
    let requested = (Utc::now() - chrono::Duration::seconds(secs)).fixed_offset();
    let mut am = reload(ctx, user.id).await.into_active_model();
    am.email_verification_generation = Set(1);
    am.email_verification_purpose = Set(Some("account_verification".to_string()));
    am.email_ownership_request_tv = Set(None);
    am.email_verification_requested_at = Set(Some(requested));
    am.update(&ctx.db).await.expect("open request");
}

#[tokio::test]
#[serial]
async fn sweep_recovers_a_lost_verification_job_exactly_once() {
    use event_platform::services::auth_email::sweep_unsent;
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "lost@example.test", TEST_PASSWORD, false).await;
    open_request_secs_ago(ctx, &user, 180).await;

    let report = sweep_unsent(ctx).await.expect("sweep");
    assert_eq!(report.found, 1);
    assert_eq!(report.enqueue_failures, 0);
    assert_eq!(stub_deliveries(ctx).len(), 1, "one mail after the sweep");
    assert!(reload(ctx, user.id)
        .await
        .email_verification_sent_at
        .is_some());

    // Token issuance happened, so the request is no longer a candidate: no duplicate mail.
    let again = sweep_unsent(ctx).await.expect("second sweep");
    assert_eq!(again.found, 0);
    assert_eq!(stub_deliveries(ctx).len(), 1);
}

#[tokio::test]
#[serial]
async fn sweep_skips_young_old_verified_and_already_attempted_requests() {
    use event_platform::services::auth_email::sweep_unsent;
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let young = create_user(ctx, "young@example.test", TEST_PASSWORD, false).await;
    open_request_secs_ago(ctx, &young, 30).await; // inside the grace window
    let old = create_user(ctx, "oldsweep@example.test", TEST_PASSWORD, false).await;
    open_request_secs_ago(ctx, &old, 61 * 60).await; // beyond auth_request_max_age_minutes
    let verified = create_user(ctx, "verifiedsweep@example.test", TEST_PASSWORD, true).await;
    open_request_secs_ago(ctx, &verified, 180).await;
    let attempted = create_user(ctx, "attempted@example.test", TEST_PASSWORD, false).await;
    open_request_secs_ago(ctx, &attempted, 180).await;
    let mut am = reload(ctx, attempted.id).await.into_active_model();
    am.email_verification_sent_at = Set(Some(Utc::now().fixed_offset()));
    am.update(&ctx.db).await.expect("mark attempted");

    let report = sweep_unsent(ctx).await.expect("sweep");
    assert_eq!(report.found, 0);
    assert!(stub_deliveries(ctx).is_empty());
}

// ---------------------------------------------------------------------------------------------
// v1.5: AuthEmailKind::EmailOwnership, purpose checks, ownership gate on reset
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn email_ownership_job_mints_link_and_rejects_tv_mismatch_purpose_or_already_proven() {
    let boot = boot_test::<App>().await.unwrap();
    let user =
        create_manual_verified_user(&boot.app_context, "own-worker@example.test", TEST_PASSWORD)
            .await;
    open_request(
        &boot.app_context,
        &user,
        AuthEmailKind::EmailOwnership,
        1,
        0,
    )
    .await;

    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());

    AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::EmailOwnership, 1))
        .await
        .unwrap();

    let messages = smtp.messages();
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0]
            .decoded_text()
            .contains("http://localhost:3000/me/email-ownership?token="),
        "expected /me/email-ownership link:\n{}",
        messages[0].decoded_text()
    );

    let after = reload(&ctx, user.id).await;
    let hash = after
        .email_verification_token
        .clone()
        .expect("token digest stored");
    let path_tok = messages[0].token();
    assert_eq!(tokens::hash(&path_tok), hash);

    // TokenVersionMismatch: bumping token_version invalidates queued EmailOwnership job before mint.
    open_request(
        &boot.app_context,
        &after,
        AuthEmailKind::EmailOwnership,
        2,
        0,
    )
    .await;
    let bumped_tv = after.token_version + 1;
    let mut am = reload(&boot.app_context, user.id).await.into_active_model();
    am.token_version = Set(bumped_tv);
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.update(&boot.app_context.db).await.unwrap();

    let after_bump = reload(&boot.app_context, user.id).await;
    assert_no_send(
        &boot.app_context,
        &after_bump,
        AuthEmailKind::EmailOwnership,
        2,
    )
    .await;

    // AlreadyProven: once ownership is proven, worker refuses to mint.
    let mut am = reload(&boot.app_context, user.id).await.into_active_model();
    am.email_ownership_request_tv = Set(Some(bumped_tv));
    am.email_ownership_verified_at = Set(Some(Utc::now().fixed_offset()));
    am.update(&boot.app_context.db).await.unwrap();
    let after_proven = reload(&boot.app_context, user.id).await;
    assert_no_send(
        &boot.app_context,
        &after_proven,
        AuthEmailKind::EmailOwnership,
        2,
    )
    .await;
}

#[tokio::test]
#[serial]
async fn password_reset_job_is_stale_when_email_ownership_unproven() {
    let boot = boot_test::<App>().await.unwrap();
    let manual = create_manual_verified_user(
        &boot.app_context,
        "manual-no-reset-worker@example.test",
        TEST_PASSWORD,
    )
    .await;
    let opened = open_request(
        &boot.app_context,
        &manual,
        AuthEmailKind::PasswordReset,
        1,
        0,
    )
    .await;

    assert_no_send(&boot.app_context, &opened, AuthEmailKind::PasswordReset, 1).await;
    assert!(reload(&boot.app_context, manual.id)
        .await
        .reset_token
        .is_none());
}

#[tokio::test]
#[serial]
async fn verification_job_is_stale_on_purpose_mismatch() {
    let boot = boot_test::<App>().await.unwrap();
    let unverified = create_user(
        &boot.app_context,
        "purpose-mismatch@example.test",
        TEST_PASSWORD,
        false,
    )
    .await;
    // Generation 1 exists with requested_at recent, but purpose = NULL -> Verification job stale.
    let mut am = reload(&boot.app_context, unverified.id)
        .await
        .into_active_model();
    am.email_verification_generation = Set(1);
    am.email_verification_purpose = Set(None);
    am.email_verification_requested_at = Set(Some(Utc::now().fixed_offset()));
    let prepared = am.update(&boot.app_context.db).await.unwrap();

    assert_no_send(&boot.app_context, &prepared, AuthEmailKind::Verification, 1).await;
    assert!(reload(&boot.app_context, unverified.id)
        .await
        .email_verification_token
        .is_none());
}

#[tokio::test]
#[serial]
async fn sweep_recovers_lost_email_ownership_and_skips_stale_tv_or_unproven_reset() {
    use event_platform::services::auth_email::sweep_unsent;

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    // 1. Eligible lost ownership request -> recovered once.
    let eligible =
        create_manual_verified_user(ctx, "sweep-own-ok@example.test", TEST_PASSWORD).await;
    let requested = (Utc::now() - chrono::Duration::seconds(180)).fixed_offset();
    let mut am = reload(ctx, eligible.id).await.into_active_model();
    am.email_verification_generation = Set(2);
    am.email_verification_purpose = Set(Some("email_ownership".to_string()));
    am.email_ownership_request_tv = Set(Some(eligible.token_version));
    am.email_verification_requested_at = Set(Some(requested));
    am.update(&ctx.db).await.unwrap();

    // 2. Stale request_tv != token_version -> skipped by sweep.
    let stale_tv =
        create_manual_verified_user(ctx, "sweep-own-stale@example.test", TEST_PASSWORD).await;
    let mut am = reload(ctx, stale_tv.id).await.into_active_model();
    am.email_verification_generation = Set(2);
    am.email_verification_purpose = Set(Some("email_ownership".to_string()));
    am.email_ownership_request_tv = Set(Some(stale_tv.token_version));
    am.token_version = Set(stale_tv.token_version + 1);
    am.email_verification_requested_at = Set(Some(requested));
    am.update(&ctx.db).await.unwrap();

    // 3. Unproven manual user with pending reset_requested_at -> skipped by sweep.
    let unproven_reset =
        create_manual_verified_user(ctx, "sweep-reset-unproven@example.test", TEST_PASSWORD).await;
    let mut am = reload(ctx, unproven_reset.id).await.into_active_model();
    am.password_reset_generation = Set(2);
    am.reset_requested_at = Set(Some(requested));
    am.update(&ctx.db).await.unwrap();

    let report = sweep_unsent(ctx).await.expect("sweep");
    assert_eq!(report.found, 1);
    assert_eq!(stub_deliveries(ctx).len(), 1);
    assert!(reload(ctx, eligible.id)
        .await
        .email_verification_sent_at
        .is_some());
    assert!(reload(ctx, stale_tv.id)
        .await
        .email_verification_sent_at
        .is_none());
    assert!(reload(ctx, unproven_reset.id).await.reset_sent_at.is_none());
}

#[tokio::test]
#[serial]
async fn v16_password_reset_worker_and_sweep_follow_policy_and_keep_unverified_blocked() {
    use event_platform::{
        authz::{AccountStatus, Actor, Role},
        services::{
            auth_email::{issue_token, sweep_unsent, IssueOutcome, StaleReason},
            email_ownership_policies::{self, PolicyPatch},
        },
    };

    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin_user = crate::support::create_admin(ctx, "wrk-pol-admin@example.test").await;
    let admin = Actor {
        id: admin_user.id,
        pid: admin_user.pid,
        role: Role::Admin,
        status: AccountStatus::Active,
    };

    // Disable ONLY require_email_ownership_for_password_reset.
    email_ownership_policies::update_admin_settings(
        ctx,
        &admin,
        admin_user.token_version,
        PolicyPatch {
            require_email_ownership_for_password_reset: Some(false),
            require_email_ownership_for_event_emails: None,
        },
    )
    .await
    .unwrap();

    // 1. Account-unverified user MUST STILL fail with StaleReason::NotVerified even when policy is OFF!
    let unverified = create_user(ctx, "wrk-pol-unv@example.test", TEST_PASSWORD, false).await;
    let opened_unv = open_request(ctx, &unverified, AuthEmailKind::PasswordReset, 1, 0).await;
    match issue_token(ctx, &args(&opened_unv, AuthEmailKind::PasswordReset, 1))
        .await
        .unwrap()
    {
        IssueOutcome::Stale { reason, .. } => assert_eq!(reason, StaleReason::NotVerified),
        IssueOutcome::Issued(_) => {
            panic!("unverified user must stay stale even when ownership policy OFF")
        }
    }

    // 2. Manual & legacy users succeed in AuthEmailWorker::perform when policy is OFF.
    let manual = create_manual_verified_user(ctx, "wrk-pol-man@example.test", TEST_PASSWORD).await;
    let opened_man = open_request(ctx, &manual, AuthEmailKind::PasswordReset, 1, 0).await;
    let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
    let smtp_ctx = with_smtp(ctx, "127.0.0.1", smtp.port());
    AuthEmailWorker::build(&smtp_ctx)
        .perform(args(&opened_man, AuthEmailKind::PasswordReset, 1))
        .await
        .expect("manual reset performs when ownership OFF");
    assert_eq!(smtp.messages().len(), 1);
    assert!(reload(ctx, manual.id).await.reset_token.is_some());

    // 3. auth_email_sweep recovers lost reset request for legacy user ONLY while OFF (and never unverified).
    let legacy =
        crate::support::create_legacy_verified_user(ctx, "wrk-pol-leg@example.test", TEST_PASSWORD)
            .await;
    let requested = (Utc::now() - chrono::Duration::seconds(180)).fixed_offset();
    for u in [&unverified, &legacy] {
        let mut am = reload(ctx, u.id).await.into_active_model();
        am.password_reset_generation = Set(2);
        am.reset_requested_at = Set(Some(requested));
        am.reset_sent_at = Set(None);
        am.update(&ctx.db).await.unwrap();
    }

    let report_off = sweep_unsent(ctx).await.unwrap();
    assert_eq!(report_off.found, 1);
    assert!(reload(ctx, legacy.id).await.reset_sent_at.is_some());
    assert!(reload(ctx, unverified.id).await.reset_sent_at.is_none());

    // 4. Queued job accepted under OFF, then Admin flips policy ON before worker runs -> OwnershipUnproven stale!
    let manual2 =
        create_manual_verified_user(ctx, "wrk-pol-flip@example.test", TEST_PASSWORD).await;
    let opened_flip = open_request(ctx, &manual2, AuthEmailKind::PasswordReset, 1, 0).await;
    email_ownership_policies::update_admin_settings(
        ctx,
        &admin,
        admin_user.token_version,
        PolicyPatch {
            require_email_ownership_for_password_reset: Some(true),
            require_email_ownership_for_event_emails: None,
        },
    )
    .await
    .unwrap();
    match issue_token(ctx, &args(&opened_flip, AuthEmailKind::PasswordReset, 1))
        .await
        .unwrap()
    {
        IssueOutcome::Stale { reason, .. } => assert_eq!(reason, StaleReason::OwnershipUnproven),
        IssueOutcome::Issued(_) => {
            panic!("toggled ON before worker must treat unproven reset as stale")
        }
    }
    assert!(reload(ctx, manual2.id).await.reset_token.is_none());
}
