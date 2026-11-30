//! `services::email_notifications` and `SendEmailNotificationWorker` (design 10.4.5, 10.6, 10.8,
//! 15.3, 15.4, 15.4.1): TC-WRK-01..04, TC-MAIL-01..07, TC-RETRY-02 (b), 03, 04,
//! TC-EMAIL-LEASE-01..04, the skip reasons, `Message-ID` stability, the unsubscribe link, the
//! rate-limiter deferral, the sweep task and the admin retry.
//!
//! Conventions:
//!
//! * Mails go to the scripted fake SMTP server (`tests/support/fake_smtp.rs`); the context's mailer
//!   is swapped with `AppContext::into_builder().mailer(..)` (V10, `with_smtp`).
//! * `ForegroundBlocking`: `perform_later*` runs the job inline. Tests that must "stop in the
//!   middle" call the service functions (`claim`, `recheck_and_render`, `revalidate`, `send`,
//!   `mark_sent`) directly, as design 15.4.1 prescribes.
//! * "Push time" means `UPDATE` of `available_at` / `lease_expires_at` into the past.
//! * Every test has a total timeout (`within`).

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::email_notifications::Model as Email,
    services::{
        begin_locking_tx,
        email_notifications::{self as svc, Prepared, SendResult},
        outbox, participation,
        rate_limiter::RateLimiter,
        unsubscribe_tokens,
    },
    settings::AppSettings,
    workers::{
        outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
        send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    },
};
use loco_rs::{
    app::AppContext, bgworker::BackgroundWorker, boot::run_task, task, testing::prelude::*,
};
use regex::Regex;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;
use uuid::Uuid;

use super::{
    auth_email::with_smtp,
    outbox::{bulk_users, int, published_event, queue_down, sql, tune, within},
};
use crate::support::{
    create_admin, create_user, email_notification_insert_sql,
    fake_smtp::{FakeSmtp, ReceivedMessage, Reply},
    insert_event, log_capture, preference_insert_sql, registration_insert_sql, row, TEST_PASSWORD,
};

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

struct Env {
    ctx: AppContext,
    smtp: FakeSmtp,
    event_id: i64,
    creator_id: i64,
    _boot: loco_rs::boot::BootResult,
}

/// A booted app whose mailer talks to a fake SMTP server with `script`, and one published event.
async fn env(script: Vec<Reply>) -> Env {
    let boot = boot_test::<App>().await.unwrap();
    let smtp = FakeSmtp::start("127.0.0.1:0", script).await;
    let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());
    let fixture = published_event(&ctx).await;
    let creator_id = int(
        &ctx,
        &format!(
            "SELECT created_by FROM events WHERE id = {}",
            fixture.event_id
        ),
    )
    .await;
    Env {
        ctx,
        smtp,
        event_id: fixture.event_id,
        creator_id,
        _boot: boot,
    }
}

struct Rcpt {
    user_id: i64,
    email: String,
    id: i64,
}

/// A verified, opted-in user with a `pending`, due notification row for the fixture event.
/// `overrides` are SQL literals for `email_notifications` columns.
async fn rcpt(env: &Env, tag: &str, overrides: &[(&str, &str)]) -> Rcpt {
    let email = format!("{tag}@rcpt.test");
    let user = create_user(&env.ctx, &email, TEST_PASSWORD, true).await;
    sql(&env.ctx, &preference_insert_sql(user.id, &[])).await;
    let event = env.event_id.to_string();
    let literal = format!("'{email}'");
    let mut all: Vec<(&str, &str)> = vec![
        ("event_id", event.as_str()),
        ("recipient_email", literal.as_str()),
    ];
    all.extend_from_slice(overrides);
    let id = int(
        &env.ctx,
        &format!(
            "{} RETURNING id",
            email_notification_insert_sql(user.id, &all)
        ),
    )
    .await;
    Rcpt {
        user_id: user.id,
        email,
        id,
    }
}

async fn email(ctx: &AppContext, id: i64) -> Email {
    Email::find_by_id(&ctx.db, id)
        .await
        .unwrap()
        .expect("email row")
}

async fn run_worker(ctx: &AppContext, id: i64) {
    SendEmailNotificationWorker::build(ctx)
        .perform(SendEmailArgs {
            email_notification_id: id,
        })
        .await
        .expect("perform returns Ok");
}

/// Seconds from now until `available_at` (negative when due).
async fn available_in(ctx: &AppContext, id: i64) -> i64 {
    int(
        ctx,
        &format!(
            "SELECT round(extract(epoch FROM (available_at - now())))::bigint \
             FROM email_notifications WHERE id = {id}"
        ),
    )
    .await
}

async fn make_due(ctx: &AppContext, id: i64) {
    sql(
        ctx,
        &format!("UPDATE email_notifications SET available_at = now() WHERE id = {id}"),
    )
    .await;
}

async fn expire_lease(ctx: &AppContext, id: i64) {
    sql(
        ctx,
        &format!(
            "UPDATE email_notifications SET lease_expires_at = now() - interval '1 second' \
             WHERE id = {id}"
        ),
    )
    .await;
}

fn settings_of(ctx: &AppContext) -> Arc<AppSettings> {
    AppSettings::get(ctx).unwrap()
}

/// The per-run `info` line of the worker for `id`.
fn run_line(logs: &str, id: i64) -> String {
    logs.lines()
        .find(|l| {
            l.contains("email notification run finished")
                && l.contains(&format!("email_notification_id={id}"))
        })
        .unwrap_or_else(|| panic!("no run line for {id} in:\n{logs}"))
        .to_string()
}

fn has_outcome(line: &str, outcome: &str) -> bool {
    Regex::new(&format!(r#"outcome="?{outcome}"?[ ,]"#))
        .unwrap()
        .is_match(line)
}

async fn sweep_task(ctx: &AppContext) {
    run_task::<App>(
        ctx,
        Some(&"email_notification_sweep".to_string()),
        &task::Vars::default(),
    )
    .await
    .expect("email_notification_sweep task");
}

fn message_id_of(m: &ReceivedMessage) -> String {
    m.header("Message-ID").expect("Message-ID header")
}

// ---------------------------------------------------------------------------------------------
// TC-WRK-01..04
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_wrk_01_a_sent_row_is_not_sent_again() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "w01", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let sent = email(&env.ctx, r.id).await;
        assert_eq!(sent.status, "sent");
        assert_eq!(sent.attempts, 1);
        assert_eq!(env.smtp.messages().len(), 1);

        // The same job again (a duplicate, or the reaper requeueing it).
        run_worker(&env.ctx, r.id).await;
        let again = email(&env.ctx, r.id).await;
        assert_eq!(again.status, "sent");
        assert_eq!(again.attempts, 1, "attempts unchanged");
        assert_eq!(again.sent_at, sent.sent_at);
        assert_eq!(env.smtp.messages().len(), 1, "no new delivery");
    })
    .await;
}

/// TC-WRK-02 and TC-RETRY-02 (b): two jobs for one row (publish-time job and sweep/reaper job).
#[tokio::test]
#[serial]
async fn tc_wrk_02_and_tc_retry_02_b_two_workers_one_row_one_delivery() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "w02", &[]).await;
        tokio::join!(run_worker(&env.ctx, r.id), run_worker(&env.ctx, r.id));
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "sent");
        assert_eq!(after.attempts, 1);
        assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
        assert_eq!(env.smtp.messages().len(), 1, "exactly one delivery");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_wrk_04_a_stuck_sending_row_is_swept_and_sent() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(
            &env,
            "w04",
            &[
                ("status", "'sending'"),
                ("attempts", "1"),
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now() - interval '1 minute'"),
            ],
        )
        .await;
        let before = email(&env.ctx, r.id).await;
        let old_token = before.lease_token.unwrap();
        assert!(before.send_started_at.is_none());
        let s = settings_of(&env.ctx).notifications.clone();

        // The sweep marks it (queued_at) ...
        let ids = svc::sweep(&env.ctx.db, &s).await.unwrap();
        assert_eq!(ids, vec![r.id]);
        assert!(email(&env.ctx, r.id).await.queued_at.is_some());

        // ... and the worker reclaims it with a new token.
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "sent");
        assert_eq!(after.attempts, 2);
        assert!(after.lease_token.is_none());
        assert_ne!(Some(old_token), after.lease_token);
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-MAIL-01..07
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_mail_01_provider_timeout_is_transient_with_unknown_outcome() {
    within(async {
        let env = env(vec![Reply::AcceptThenHang]).await;
        tune(&env.ctx, |s| s.send_timeout_seconds = 1);
        let r = rcpt(&env, "m01", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "pending");
        assert_eq!(after.last_error_code.as_deref(), Some("timeout"));
        assert_eq!(after.attempts, 1);
        assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
        assert!(after.queued_at.is_none());
        assert!(
            after.send_started_at.is_some(),
            "the provider may have accepted it"
        );
        let wait = available_in(&env.ctx, r.id).await;
        assert!((55..=61).contains(&wait), "available_at in {wait} s");
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mail_02_repeated_timeouts_end_in_failed_and_the_sweep_ignores_the_row() {
    within(async {
        let env = env(vec![Reply::AcceptThenHang]).await;
        let s = tune(&env.ctx, |s| s.send_timeout_seconds = 1);
        let r = rcpt(&env, "m02", &[("attempts", "4")]).await;
        assert_eq!(s.email_max_attempts, 5);
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert!(after.failed_at.is_some());
        assert_eq!(after.attempts, 5);
        assert_eq!(after.last_error_code.as_deref(), Some("timeout"));
        assert!(after.lease_token.is_none());
        assert!(svc::sweep(&env.ctx.db, &s).await.unwrap().is_empty());
        assert_eq!(email(&env.ctx, r.id).await.status, "failed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mail_03_permanent_error_fails_without_retry() {
    within(async {
        let env = env(vec![Reply::Permanent550]).await;
        let r = rcpt(&env, "m03", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert_eq!(after.last_error_code.as_deref(), Some("smtp_permanent"));
        assert!(after.failed_at.is_some());
        assert!(after.send_started_at.is_none(), "the outcome is known");
        assert_eq!(after.attempts, 1);
        // No retry: another run and the sweep do nothing.
        run_worker(&env.ctx, r.id).await;
        let s = settings_of(&env.ctx).notifications.clone();
        assert!(svc::sweep(&env.ctx.db, &s).await.unwrap().is_empty());
        assert_eq!(env.smtp.messages().len(), 1);
        assert_eq!(email(&env.ctx, r.id).await.attempts, 1);
    })
    .await;
}

/// TC-MAIL-04, and the `Message-ID` is the same on both attempts.
#[tokio::test]
#[serial]
async fn tc_mail_04_transient_then_success_keeps_the_message_id() {
    within(async {
        let env = env(vec![Reply::Transient451, Reply::Accept250]).await;
        let r = rcpt(&env, "m04", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let first = email(&env.ctx, r.id).await;
        assert_eq!(first.status, "pending");
        assert_eq!(first.last_error_code.as_deref(), Some("smtp_transient"));
        assert_eq!(first.attempts, 1);
        assert!(first.queued_at.is_none());
        assert!(first.send_started_at.is_none(), "the outcome was known");
        let wait = available_in(&env.ctx, r.id).await;
        assert!((55..=61).contains(&wait), "available_at in {wait} s");

        make_due(&env.ctx, r.id).await;
        run_worker(&env.ctx, r.id).await;
        let second = email(&env.ctx, r.id).await;
        assert_eq!(second.status, "sent");
        assert_eq!(second.attempts, 2);
        assert!(second.last_error_code.is_none() && second.last_error.is_none());

        let messages = env.smtp.messages();
        assert_eq!(messages.len(), 2);
        let domain = settings_of(&env.ctx).mail.domain.clone();
        let expected = format!("<en-{}@{domain}>", second.pid);
        assert_eq!(message_id_of(&messages[0]), expected);
        assert_eq!(message_id_of(&messages[1]), expected);
        assert_eq!(second.message_id.as_deref(), Some(expected.as_str()));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mail_05_opt_out_after_fan_out_skips_the_row() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "m05", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE notification_preferences SET email_enabled = false WHERE user_id = {}",
                r.user_id
            ),
        )
        .await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "skipped");
        assert_eq!(after.skipped_reason.as_deref(), Some("opted_out"));
        assert!(after.lease_token.is_none());
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mail_06_cancelled_event_skips_the_row() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "m06", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
                 cancellation_reason = 'cancelled' WHERE id = {}",
                env.event_id
            ),
        )
        .await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "skipped");
        assert_eq!(after.skipped_reason.as_deref(), Some("event_not_published"));
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mail_07_user_values_are_escaped_in_the_html_part() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let pid = insert_event(
            &env.ctx,
            env.creator_id,
            "published",
            &[("title", "'<script>alert(1)</script>'")],
        )
        .await;
        let event_id = row(&env.ctx, &pid).await.id;
        let r = rcpt(&env, "m07", &[("event_id", &event_id.to_string())]).await;
        run_worker(&env.ctx, r.id).await;
        assert_eq!(email(&env.ctx, r.id).await.status, "sent");
        let m = &env.smtp.messages()[0];
        let html = m.part("text/html");
        assert!(
            html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "{html}"
        );
        assert!(!html.contains("<script>"), "{html}");
        // Plain text is not HTML: the title is kept verbatim there.
        assert!(m.part("text/plain").contains("<script>alert(1)</script>"));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// skip reasons, current address, mail contents
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn skip_reasons_cover_event_account_and_preference() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;

        // user_inactive: suspended
        let a = rcpt(&env, "sk-a", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'x' WHERE id = {}",
                a.user_id
            ),
        )
        .await;
        // user_inactive: not verified
        let b = rcpt(&env, "sk-b", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET email_verified_at = NULL, account_verification_method = NULL, email_ownership_verified_at = NULL WHERE id = {}",
                b.user_id
            ),
        )
        .await;
        // event_not_published: no event at all
        let c = rcpt(&env, "sk-c", &[("event_id", "NULL")]).await;
        // precedence: event first, then account, then preference
        let d = rcpt(&env, "sk-d", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'x' WHERE id = {u}; \
                 UPDATE notification_preferences SET email_enabled = false WHERE user_id = {u}",
                u = d.user_id
            ),
        )
        .await;
        let completed = insert_event(&env.ctx, env.creator_id, "completed", &[]).await;
        let completed_id = row(&env.ctx, &completed).await.id;
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications SET event_id = {completed_id} WHERE id = {}",
                d.id
            ),
        )
        .await;
        // account before preference
        let e = rcpt(&env, "sk-e", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'x' WHERE id = {u}; \
                 UPDATE notification_preferences SET email_enabled = false WHERE user_id = {u}",
                u = e.user_id
            ),
        )
        .await;
        // opted_out: no preference row at all
        let f = rcpt(&env, "sk-f", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "DELETE FROM notification_preferences WHERE user_id = {}",
                f.user_id
            ),
        )
        .await;

        for (r, reason) in [
            (&a, "user_inactive"),
            (&b, "user_inactive"),
            (&c, "event_not_published"),
            (&d, "event_not_published"),
            (&e, "user_inactive"),
            (&f, "opted_out"),
        ] {
            run_worker(&env.ctx, r.id).await;
            let after = email(&env.ctx, r.id).await;
            assert_eq!(after.status, "skipped", "{}", r.email);
            assert_eq!(after.skipped_reason.as_deref(), Some(reason), "{}", r.email);
            assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
            assert_eq!(after.attempts, 1);
        }
        assert!(env.smtp.messages().is_empty(), "nothing was sent");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_users_current_address_is_used_not_the_stored_one() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "cur", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET email = 'moved@rcpt.test' WHERE id = {}",
                r.user_id
            ),
        )
        .await;
        run_worker(&env.ctx, r.id).await;
        let messages = env.smtp.messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].rcpt, vec!["moved@rcpt.test".to_string()]);
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "sent");
        assert_eq!(
            after.recipient_email, r.email,
            "the stored copy is untouched"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_mail_never_contains_the_online_url_and_the_unsubscribe_link_verifies() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let pid = insert_event(
            &env.ctx,
            env.creator_id,
            "published",
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.test/secret-room-42'"),
                ("timezone", "'Asia/Ho_Chi_Minh'"),
            ],
        )
        .await;
        let event = row(&env.ctx, &pid).await;
        let r = rcpt(&env, "unsub", &[("event_id", &event.id.to_string())]).await;
        run_worker(&env.ctx, r.id).await;
        assert_eq!(email(&env.ctx, r.id).await.status, "sent");

        let m = &env.smtp.messages()[0];
        let all = m.decoded_text();
        assert!(!all.contains("secret-room-42"), "{all}");
        assert!(!all.contains("meet.example.test"), "{all}");
        assert!(!all.contains("online_url"), "{all}");
        assert!(
            all.contains(&format!("http://localhost:3000/events/{pid}")),
            "{all}"
        );
        assert!(!m.data.contains("secret-room-42"));

        // The unsubscribe link verifies against the secret and names this user and type.
        let re = Regex::new(r"unsubscribe\?token=([A-Za-z0-9_.-]+)").unwrap();
        let token = re
            .captures(&m.part("text/plain"))
            .expect("unsubscribe link")[1]
            .to_string();
        let secret = settings_of(&env.ctx)
            .notifications
            .unsubscribe_token_secret
            .expose()
            .to_string();
        let (user_pid, kind) = unsubscribe_tokens::verify(&secret, &token).expect("token verifies");
        let user_row_pid: Uuid = {
            let row = env
                .ctx
                .db
                .query_one_raw(sea_orm::Statement::from_string(
                    sea_orm::DbBackend::Postgres,
                    format!("SELECT pid FROM users WHERE id = {}", r.user_id),
                ))
                .await
                .unwrap()
                .unwrap();
            row.try_get("", "pid").unwrap()
        };
        assert_eq!(user_pid, user_row_pid);
        assert_eq!(kind, "event_published");
        // The HTML part carries the same link, and a tampered token does not verify.
        assert!(m.part("text/html").contains(&token));
        let mut tampered = token.clone();
        tampered.push('x');
        assert!(unsubscribe_tokens::verify(&secret, &tampered).is_err());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn render_error_is_permanent() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE events SET timezone = 'Mars/Olympus' WHERE id = {}",
                env.event_id
            ),
        )
        .await;
        let r = rcpt(&env, "rend", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert_eq!(after.last_error_code.as_deref(), Some("render_error"));
        assert!(after.lease_token.is_none());
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

/// Prepare an admin recipient and a `pending` finalize-reminder row for an event whose
/// registration window has closed and that is not finalized yet.
async fn finalize_reminder_row(env: &Env, tag: &str, with_pending_attendee: bool) -> Rcpt {
    sql(
        &env.ctx,
        &format!(
            "UPDATE events SET registration_opens_at = now() - interval '3 days', \
             registration_closes_at = now() - interval '1 hour', finalized_at = NULL \
             WHERE id = {}",
            env.event_id
        ),
    )
    .await;
    let dedupe = format!("'admin.finalize_reminder:{}:{tag}'", env.event_id);
    let r = rcpt(
        env,
        tag,
        &[
            ("notification_type", "'admin_finalize_reminder'"),
            ("dedupe_key", dedupe.as_str()),
        ],
    )
    .await;
    sql(
        &env.ctx,
        &format!(
            "UPDATE users SET role = 'admin', email_ownership_verified_at = now() WHERE id = {}",
            r.user_id
        ),
    )
    .await;
    if with_pending_attendee {
        let applicant = create_user(
            &env.ctx,
            &format!("{tag}-applicant@rcpt.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        sql(
            &env.ctx,
            &registration_insert_sql(env.event_id, applicant.id, &[("status", "'pending'")]),
        )
        .await;
    }
    r
}

#[tokio::test]
#[serial]
async fn the_admin_finalize_reminder_is_sent_while_applications_are_pending() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = finalize_reminder_row(&env, "fin01", true).await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "sent", "{:?}", after.last_error);
        let messages = env.smtp.messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].rcpt, vec![r.email.clone()]);
        let body = messages[0].decoded_text();
        assert!(!body.contains("unsubscribe"), "{body}");
        assert!(!body.contains("online_url"), "{body}");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_admin_finalize_reminder_is_skipped_once_nothing_is_pending() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = finalize_reminder_row(&env, "fin02", false).await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "skipped");
        assert_eq!(
            after.skipped_reason.as_deref(),
            Some("finalize_backlog_cleared")
        );
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_retired_notification_type_row_is_a_permanent_render_error() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let dedupe = format!("'waitlist_joined:{}'", env.event_id);
        let r = rcpt(
            &env,
            "retired01",
            &[
                ("notification_type", "'waitlist_joined'"),
                ("dedupe_key", dedupe.as_str()),
            ],
        )
        .await;
        run_worker(&env.ctx, r.id).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert_eq!(after.last_error_code.as_deref(), Some("render_error"));
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

/// review-d MINOR-2: a mailer that cannot send maps to the permanent `render_error`, and the error
/// log names the row (`email_notification_id`) so an operator can find it. Injection: the context
/// copy has no mailer, so `deliver_now` fails with "no email sender configured".
#[tokio::test]
#[serial]
async fn a_mailer_failure_is_render_error_and_its_log_names_the_row() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "nomailer", &[]).await;
        let mut ctx = env.ctx.clone();
        ctx.mailer = None;

        log_capture::start();
        run_worker(&ctx, r.id).await;
        let logs = log_capture::stop();

        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert_eq!(after.last_error_code.as_deref(), Some("render_error"));
        let line = logs
            .lines()
            .find(|l| l.contains("notification mail could not be built or sent"))
            .unwrap_or_else(|| panic!("no render_error log line:\n{logs}"));
        assert!(
            line.contains("ERROR") && line.contains(&format!("email_notification_id={}", r.id)),
            "{line}"
        );
        assert!(!line.contains("@rcpt.test"), "{line}");
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// rate limiter, prepare timeout, logging
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn no_send_permit_defers_the_row_without_claiming_it() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        tune(&env.ctx, |s| {
            s.rate_limit_max_wait_seconds = 0;
            s.rate_limit_defer_seconds = 45;
        });
        let limiter = Arc::new(RateLimiter::new(1, 1));
        env.ctx.shared_store.insert(limiter.clone());
        assert!(
            limiter
                .acquire_within(&env.ctx.db, Duration::ZERO)
                .await
                .unwrap(),
            "take the only permit"
        );
        let r = rcpt(&env, "defer", &[]).await;

        log_capture::start();
        run_worker(&env.ctx, r.id).await;
        let logs = log_capture::stop();

        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "pending");
        assert_eq!(after.attempts, 0, "a deferral costs no attempt");
        assert!(after.lease_token.is_none() && after.queued_at.is_none());
        let wait = available_in(&env.ctx, r.id).await;
        assert!((43..=46).contains(&wait), "deferred by {wait} s");
        assert!(env.smtp.messages().is_empty());
        assert!(has_outcome(&run_line(&logs, r.id), "deferred"), "{logs}");

        // A due-again row is processed normally once a permit exists.
        event_platform::models::smtp_rate_limits::Model::reset_singleton(&env.ctx.db, 1.0)
            .await
            .unwrap();
        env.ctx
            .shared_store
            .insert(Arc::new(RateLimiter::new(1000, 1)));
        make_due(&env.ctx, r.id).await;
        run_worker(&env.ctx, r.id).await;
        let sent = email(&env.ctx, r.id).await;
        assert_eq!((sent.status.as_str(), sent.attempts), ("sent", 1));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn prepare_timeout_is_a_transient_failure_with_a_known_outcome() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        tune(&env.ctx, |s| s.email_prepare_timeout_seconds = 1);
        let r = rcpt(&env, "prep", &[]).await;

        // Block the recheck's SELECT (it reads `events`) for longer than the deadline.
        let blocker = env.ctx.db.begin().await.unwrap();
        blocker
            .execute_unprepared("LOCK TABLE events IN ACCESS EXCLUSIVE MODE")
            .await
            .unwrap();
        run_worker(&env.ctx, r.id).await;
        blocker.commit().await.unwrap();

        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "pending");
        assert_eq!(after.last_error_code.as_deref(), Some("prepare_timeout"));
        assert_eq!(after.attempts, 1);
        assert!(after.send_started_at.is_none(), "nothing was sent");
        assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
        assert!(env.smtp.messages().is_empty());
        let wait = available_in(&env.ctx, r.id).await;
        assert!((55..=61).contains(&wait), "available_at in {wait} s");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn each_run_logs_one_structured_info_line_without_addresses_or_tokens() {
    within(async {
        let env = env(vec![
            Reply::Accept250,
            Reply::Permanent550,
            Reply::Transient451,
        ])
        .await;
        let sent = rcpt(&env, "log-sent", &[]).await;
        let failed = rcpt(&env, "log-failed", &[]).await;
        let retry = rcpt(&env, "log-retry", &[]).await;
        let skipped = rcpt(&env, "log-skipped", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE notification_preferences SET email_enabled = false WHERE user_id = {}",
                skipped.user_id
            ),
        )
        .await;

        log_capture::start();
        run_worker(&env.ctx, sent.id).await;
        run_worker(&env.ctx, failed.id).await;
        run_worker(&env.ctx, retry.id).await;
        run_worker(&env.ctx, skipped.id).await;
        run_worker(&env.ctx, skipped.id).await; // noop
        let logs = log_capture::stop();

        let line = run_line(&logs, sent.id);
        assert!(has_outcome(&line, "sent"), "{line}");
        assert!(
            line.contains(&format!("event_id={}", env.event_id)),
            "{line}"
        );
        assert!(
            line.contains("attempt=1") && line.contains("duration_ms="),
            "{line}"
        );
        assert!(has_outcome(&run_line(&logs, failed.id), "failed"));
        assert!(run_line(&logs, failed.id).contains("smtp_permanent"));
        assert!(has_outcome(&run_line(&logs, retry.id), "retry"));
        assert!(run_line(&logs, retry.id).contains("smtp_transient"));
        let skip_lines: Vec<&str> = logs
            .lines()
            .filter(|l| {
                l.contains("email notification run finished")
                    && l.contains(&format!("email_notification_id={}", skipped.id))
            })
            .collect();
        assert_eq!(skip_lines.len(), 2);
        assert!(has_outcome(skip_lines[0], "skipped") && skip_lines[0].contains("opted_out"));
        assert!(has_outcome(skip_lines[1], "noop"));

        // The worker's own lines carry no address and no unsubscribe token.
        let ours: Vec<&str> = logs
            .lines()
            .filter(|l| l.contains("SendEmailNotificationWorker"))
            .collect();
        assert!(!ours.is_empty());
        for l in ours {
            assert!(
                !l.contains("@rcpt.test") && !l.contains("unsubscribe"),
                "{l}"
            );
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-RETRY-03, TC-RETRY-04
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_retry_03_five_attempts_with_doubling_backoff_then_failed() {
    within(async {
        let env = env(vec![Reply::Transient451]).await;
        let r = rcpt(&env, "r03", &[]).await;
        let mut waits = Vec::new();
        for attempt in 1..=5 {
            run_worker(&env.ctx, r.id).await;
            let after = email(&env.ctx, r.id).await;
            assert_eq!(after.attempts, attempt);
            if attempt < 5 {
                assert_eq!(after.status, "pending", "after attempt {attempt}");
                waits.push(available_in(&env.ctx, r.id).await);
                make_due(&env.ctx, r.id).await;
            } else {
                assert_eq!(after.status, "failed");
                assert!(after.failed_at.is_some());
            }
        }
        for (got, want) in waits.iter().zip([60, 120, 240, 480]) {
            assert!((got - want).abs() <= 2, "waits {waits:?}");
        }
        assert_eq!(env.smtp.messages().len(), 5);

        // A sixth run and the sweep do nothing.
        run_worker(&env.ctx, r.id).await;
        let s = settings_of(&env.ctx).notifications.clone();
        assert!(svc::sweep(&env.ctx.db, &s).await.unwrap().is_empty());
        let end = email(&env.ctx, r.id).await;
        assert_eq!((end.status.as_str(), end.attempts), ("failed", 5));
        assert_eq!(env.smtp.messages().len(), 5);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_retry_04_the_sweep_picks_up_a_failed_attempt_and_it_is_sent() {
    within(async {
        let env = env(vec![Reply::Transient451, Reply::Accept250]).await;
        let r = rcpt(&env, "r04", &[]).await;
        run_worker(&env.ctx, r.id).await;
        let first = email(&env.ctx, r.id).await;
        assert_eq!(first.status, "pending");
        assert!(
            first.queued_at.is_none(),
            "the worker does not re-enqueue by itself"
        );
        make_due(&env.ctx, r.id).await;

        // The sweep marks it; with an unreachable queue the enqueue fails and queued_at stays.
        let s = settings_of(&env.ctx).notifications.clone();
        let down = queue_down(&env.ctx);
        let report = svc::sweep_and_enqueue(&down, &s).await.unwrap();
        assert_eq!(report.marked, vec![r.id]);
        assert_eq!(report.enqueue_failures, 1);
        let marked = email(&env.ctx, r.id).await;
        assert!(marked.queued_at.is_some());
        assert_eq!(marked.status, "pending");
        // Marked rows are not selected again until requeue_after_seconds has passed.
        assert!(svc::sweep(&env.ctx.db, &s).await.unwrap().is_empty());

        // Once the mark is old enough, the task enqueues it and (ForegroundBlocking) runs it.
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications SET queued_at = now() - interval '10 minutes' \
                 WHERE id = {}",
                r.id
            ),
        )
        .await;
        sweep_task(&env.ctx).await;
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "sent");
        assert_eq!(after.attempts, 2);
        assert_eq!(env.smtp.messages().len(), 2);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-EMAIL-LEASE-01..04
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_email_lease_01_waiting_for_a_permit_never_burns_a_lease() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        tune(&env.ctx, |s| {
            s.max_sends_per_second = 1;
            s.rate_limit_max_wait_seconds = 1;
            s.email_claim_lease_seconds = 3;
        });
        env.ctx
            .shared_store
            .insert(Arc::new(RateLimiter::new(1, 1)));
        bulk_users(&env.ctx, "lz", 1, 20, "'ok'").await;
        sql(
            &env.ctx,
            &format!(
                "INSERT INTO email_notifications \
                   (pid, notification_type, user_id, event_id, recipient_email, dedupe_key) \
                 SELECT gen_random_uuid(), 'event_published', u.id, {e}, u.email, \
                        'event_published:{e}:' || u.id \
                   FROM users u WHERE u.email LIKE 'lz%@bulk.test'",
                e = env.event_id
            ),
        )
        .await;
        let ids: Vec<i64> = {
            let rows = env
                .ctx
                .db
                .query_all_raw(sea_orm::Statement::from_string(
                    sea_orm::DbBackend::Postgres,
                    "SELECT id FROM email_notifications ORDER BY id".to_string(),
                ))
                .await
                .unwrap();
            rows.iter().map(|r| r.try_get("", "id").unwrap()).collect()
        };
        assert_eq!(ids.len(), 20);

        log_capture::start();
        let next = Arc::new(AtomicUsize::new(0));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let (ctx, ids, next) = (env.ctx.clone(), ids.clone(), next.clone());
            tasks.push(tokio::spawn(async move {
                while tokio::time::Instant::now() < deadline {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= ids.len() {
                        break;
                    }
                    run_worker(&ctx, ids[i]).await;
                }
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        let logs = log_capture::stop();

        let mut sent = 0;
        for id in &ids {
            let r = email(&env.ctx, *id).await;
            match r.status.as_str() {
                "sent" => {
                    sent += 1;
                    assert_eq!(r.attempts, 1, "row {id}");
                }
                "pending" => {
                    assert_eq!(r.attempts, 0, "a deferral is not an attempt (row {id})");
                    assert!(
                        available_in(&env.ctx, *id).await > 0,
                        "row {id} is deferred"
                    );
                    assert!(r.lease_token.is_none() && r.queued_at.is_none());
                }
                other => panic!("row {id} is {other}"),
            }
        }
        assert!(sent >= 1, "someone got a permit");
        assert!(sent < 20, "the limiter deferred the rest");
        assert_eq!(
            int(
                &env.ctx,
                "SELECT count(*) FROM email_notifications WHERE status = 'sending'"
            )
            .await,
            0
        );
        assert_eq!(env.smtp.messages().len(), sent, "one message per sent row");
        assert!(
            !logs.contains("email_lease_lost"),
            "no lease was lost while waiting for a permit"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_email_lease_02_a_stale_worker_cannot_send_or_write() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l02", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let settings = settings_of(&env.ctx);
        let (ta, tb) = (Uuid::new_v4(), Uuid::new_v4());

        // A claims, then its lease runs out.
        let a = svc::claim(&env.ctx.db, &s, r.id, ta)
            .await
            .unwrap()
            .unwrap();
        expire_lease(&env.ctx, r.id).await;

        // B takes over, and sends and persists.
        let b = svc::claim(&env.ctx.db, &s, r.id, tb)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(b.attempts, 2);
        let Prepared::Ready(mail) = svc::recheck_and_render(&env.ctx.db, &settings, &b)
            .await
            .unwrap()
        else {
            panic!("ready")
        };
        assert!(svc::revalidate(&env.ctx.db, &s, r.id, tb, "<b@test>")
            .await
            .unwrap());
        assert_eq!(svc::send(&env.ctx, &s, r.id, &mail).await, SendResult::Sent);
        assert_eq!(svc::mark_sent(&env.ctx.db, r.id, tb).await.unwrap(), 1);

        // A wakes up: revalidate finds no row (so it must not send), and every write is fenced.
        assert!(!svc::revalidate(&env.ctx.db, &s, r.id, ta, "<a@test>")
            .await
            .unwrap());
        assert_eq!(svc::mark_sent(&env.ctx.db, r.id, ta).await.unwrap(), 0);
        assert_eq!(
            svc::skip(&env.ctx.db, r.id, ta, "opted_out").await.unwrap(),
            0
        );
        assert_eq!(
            svc::fail_transient(&env.ctx.db, &s, r.id, ta, "x", "x", false)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            svc::fail_permanent(&env.ctx.db, r.id, ta, "x", "x")
                .await
                .unwrap(),
            0
        );
        let _ = a;

        let after = email(&env.ctx, r.id).await;
        assert_eq!((after.status.as_str(), after.attempts), ("sent", 2));
        assert!(after.lease_token.is_none());
        assert_eq!(
            after.message_id.as_deref(),
            Some("<b@test>"),
            "A's revalidate wrote nothing"
        );
        assert_eq!(env.smtp.messages().len(), 1, "A did not send");
    })
    .await;
}

/// TC-EMAIL-LEASE-02 through the real worker: it loses its lease while preparing and must not
/// send; it logs `email_lease_lost_before_send`.
#[tokio::test]
#[serial]
async fn tc_email_lease_02_the_worker_stops_before_smtp_when_its_lease_is_gone() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l02w", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let tb = Uuid::new_v4();

        // Hold the recheck (it reads `events`) so the test can steal the row meanwhile.
        let blocker = env.ctx.db.begin().await.unwrap();
        blocker
            .execute_unprepared("LOCK TABLE events IN ACCESS EXCLUSIVE MODE")
            .await
            .unwrap();
        log_capture::start();
        let worker = {
            let ctx = env.ctx.clone();
            let id = r.id;
            tokio::spawn(async move { run_worker(&ctx, id).await })
        };
        // Wait until the worker claimed (status sending) and is stuck in the recheck.
        for _ in 0..100 {
            if email(&env.ctx, r.id).await.status == "sending" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(email(&env.ctx, r.id).await.status, "sending");
        expire_lease(&env.ctx, r.id).await;
        let b = svc::claim(&env.ctx.db, &s, r.id, tb)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(b.attempts, 2);
        blocker.commit().await.unwrap();
        worker.await.unwrap();
        let logs = log_capture::stop();

        assert!(logs.contains("email_lease_lost_before_send"), "{logs}");
        assert!(
            env.smtp.messages().is_empty(),
            "the stale worker did not send"
        );
        let mid = email(&env.ctx, r.id).await;
        assert_eq!(mid.status, "sending");
        assert_eq!(mid.lease_token, Some(tb), "B still owns the row");

        // B finishes normally.
        let settings = settings_of(&env.ctx);
        let Prepared::Ready(mail) = svc::recheck_and_render(&env.ctx.db, &settings, &b)
            .await
            .unwrap()
        else {
            panic!("ready")
        };
        assert!(svc::revalidate(&env.ctx.db, &s, r.id, tb, "<b@test>")
            .await
            .unwrap());
        assert_eq!(svc::send(&env.ctx, &s, r.id, &mail).await, SendResult::Sent);
        assert_eq!(svc::mark_sent(&env.ctx.db, r.id, tb).await.unwrap(), 1);
        let done = email(&env.ctx, r.id).await;
        assert_eq!((done.status.as_str(), done.attempts), ("sent", 2));
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_email_lease_03_exactly_one_claimer_wins_every_round() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l03", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();

        for round in 0..100 {
            sql(
                &env.ctx,
                &format!(
                    "UPDATE email_notifications SET status = 'pending', attempts = 0, \
                     lease_token = NULL, lease_expires_at = NULL, available_at = now() \
                     WHERE id = {}",
                    r.id
                ),
            )
            .await;
            let barrier = Arc::new(tokio::sync::Barrier::new(10));
            let mut tasks = Vec::new();
            for _ in 0..10 {
                let (db, s, barrier) = (env.ctx.db.clone(), s.clone(), barrier.clone());
                let id = r.id;
                tasks.push(tokio::spawn(async move {
                    let token = Uuid::new_v4();
                    barrier.wait().await;
                    svc::claim(&db, &s, id, token).await.unwrap().map(|_| token)
                }));
            }
            let mut winners = Vec::new();
            for t in tasks {
                if let Some(token) = t.await.unwrap() {
                    winners.push(token);
                }
            }
            assert_eq!(winners.len(), 1, "round {round}");
            let after = email(&env.ctx, r.id).await;
            assert_eq!(after.attempts, 1, "round {round}");
            assert_eq!(after.lease_token, Some(winners[0]), "round {round}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_email_lease_03_variant_a_revalidated_lease_cannot_be_claimed() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l03v", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let (ta, tb) = (Uuid::new_v4(), Uuid::new_v4());
        svc::claim(&env.ctx.db, &s, r.id, ta)
            .await
            .unwrap()
            .unwrap();
        assert!(svc::revalidate(&env.ctx.db, &s, r.id, ta, "<a@test>")
            .await
            .unwrap());
        // The window now covers send + persist margin.
        let window = int(
            &env.ctx,
            &format!(
                "SELECT round(extract(epoch FROM (lease_expires_at - now())))::bigint \
                 FROM email_notifications WHERE id = {}",
                r.id
            ),
        )
        .await;
        let expected =
            i64::try_from(s.send_timeout_seconds + s.email_persist_margin_seconds).unwrap();
        assert!(
            (expected - 2..=expected).contains(&window),
            "window {window} vs {expected}"
        );
        assert!(svc::claim(&env.ctx.db, &s, r.id, tb)
            .await
            .unwrap()
            .is_none());
        assert_eq!(email(&env.ctx, r.id).await.lease_token, Some(ta));
        // The sweep ignores it too (the lease is valid).
        assert!(svc::sweep(&env.ctx.db, &s).await.unwrap().is_empty());
        assert_eq!(svc::mark_sent(&env.ctx.db, r.id, ta).await.unwrap(), 1);
        assert!(email(&env.ctx, r.id).await.lease_token.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_email_lease_04_a_send_without_a_result_is_recovered_and_resent() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l04", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let settings = settings_of(&env.ctx);
        let domain = settings.mail.domain.clone();

        // A: claim, revalidate, send (SMTP accepts); the result is never written (crash).
        let ta = Uuid::new_v4();
        let a = svc::claim(&env.ctx.db, &s, r.id, ta)
            .await
            .unwrap()
            .unwrap();
        let Prepared::Ready(mail) = svc::recheck_and_render(&env.ctx.db, &settings, &a)
            .await
            .unwrap()
        else {
            panic!("ready")
        };
        let mid = format!("<en-{}@{domain}>", a.pid);
        assert!(svc::revalidate(&env.ctx.db, &s, r.id, ta, &mid)
            .await
            .unwrap());
        assert_eq!(svc::send(&env.ctx, &s, r.id, &mail).await, SendResult::Sent);
        drop(mail);
        let stuck = email(&env.ctx, r.id).await;
        assert_eq!(stuck.status, "sending");
        assert!(stuck.send_started_at.is_some());
        expire_lease(&env.ctx, r.id).await;

        // Sweep (runs the job inline in ForegroundBlocking): B claims, resends, persists.
        log_capture::start();
        let report = svc::sweep_and_enqueue(&env.ctx, &s).await.unwrap();
        let logs = log_capture::stop();
        assert_eq!(report.marked, vec![r.id]);
        assert!(logs.contains("email_outcome_unknown_resend"), "{logs}");
        let after = email(&env.ctx, r.id).await;
        assert_eq!((after.status.as_str(), after.attempts), ("sent", 2));
        assert!(after.send_started_at.is_some());
        let messages = env.smtp.messages();
        assert_eq!(messages.len(), 2, "the duplicate is the documented risk");
        assert_eq!(message_id_of(&messages[0]), mid);
        assert_eq!(
            message_id_of(&messages[1]),
            mid,
            "same Message-ID on the duplicate"
        );
        assert_eq!(after.message_id.as_deref(), Some(mid.as_str()));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_email_lease_04_variant_out_of_attempts_is_closed_as_outcome_unknown() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "l04v", &[]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let settings = settings_of(&env.ctx);
        let ta = Uuid::new_v4();
        let a = svc::claim(&env.ctx.db, &s, r.id, ta)
            .await
            .unwrap()
            .unwrap();
        let Prepared::Ready(mail) = svc::recheck_and_render(&env.ctx.db, &settings, &a)
            .await
            .unwrap()
        else {
            panic!("ready")
        };
        assert!(svc::revalidate(&env.ctx.db, &s, r.id, ta, "<a@test>")
            .await
            .unwrap());
        assert_eq!(svc::send(&env.ctx, &s, r.id, &mail).await, SendResult::Sent);
        // A crashed on its last attempt.
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications SET attempts = {} WHERE id = {}",
                s.email_max_attempts, r.id
            ),
        )
        .await;
        expire_lease(&env.ctx, r.id).await;

        let marked = svc::sweep(&env.ctx.db, &s).await.unwrap();
        assert!(marked.is_empty(), "nothing left to enqueue");
        let after = email(&env.ctx, r.id).await;
        assert_eq!(after.status, "failed");
        assert_eq!(after.last_error_code.as_deref(), Some("outcome_unknown"));
        assert!(after.failed_at.is_some());
        assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
        assert_eq!(
            int(
                &env.ctx,
                "SELECT count(*) FROM email_notifications WHERE status = 'sending'"
            )
            .await,
            0
        );
        assert_eq!(env.smtp.messages().len(), 1);

        // Without a started send the closing code is lease_expired.
        let r2 = rcpt(
            &env,
            "l04w",
            &[
                ("status", "'sending'"),
                ("attempts", "5"),
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now() - interval '1 minute'"),
            ],
        )
        .await;
        svc::sweep(&env.ctx.db, &s).await.unwrap();
        let closed = email(&env.ctx, r2.id).await;
        assert_eq!(closed.status, "failed");
        assert_eq!(closed.last_error_code.as_deref(), Some("lease_expired"));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// admin retry (N10 #45)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn admin_retry_resets_a_failed_row_and_enqueues_it() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(
            &env,
            "adm",
            &[
                ("status", "'failed'"),
                ("attempts", "5"),
                ("failed_at", "now()"),
                ("last_error_code", "'smtp_permanent'"),
                ("last_error", "'rejected'"),
            ],
        )
        .await;
        let pid = email(&env.ctx, r.id).await.pid;

        // Queue down: the UPDATE committed, the enqueue failure is only logged.
        let down = queue_down(&env.ctx);
        let row = svc::admin_retry(&down, pid).await.unwrap();
        assert_eq!((row.status.as_str(), row.attempts), ("pending", 0));
        assert!(row.queued_at.is_some() && row.failed_at.is_none());
        assert!(row.last_error_code.is_none() && row.last_error.is_none());
        assert!(env.smtp.messages().is_empty());

        // Only a failed row can be retried.
        match svc::admin_retry(&env.ctx, pid).await {
            Err(AppError::InvalidStateTransition { from, to }) => {
                assert_eq!((from.as_str(), to.as_str()), ("pending", "pending"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            svc::admin_retry(&env.ctx, Uuid::new_v4()).await,
            Err(AppError::NotFound)
        ));

        // With a queue the retried row is sent.
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications SET status = 'failed', failed_at = now(), attempts = 5 \
                 WHERE id = {}",
                r.id
            ),
        )
        .await;
        // The returned row is the reset row (`pending`); the inline job has sent it by now.
        let reset = svc::admin_retry(&env.ctx, pid).await.unwrap();
        assert_eq!((reset.status.as_str(), reset.attempts), ("pending", 0));
        let sent = email(&env.ctx, r.id).await;
        assert_eq!((sent.status.as_str(), sent.attempts), ("sent", 1));
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// tasks
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn the_sweep_task_enqueues_due_rows() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let due = rcpt(&env, "sw-due", &[]).await;
        let later = rcpt(
            &env,
            "sw-later",
            &[("available_at", "now() + interval '10 minutes'")],
        )
        .await;
        sweep_task(&env.ctx).await;
        assert_eq!(email(&env.ctx, due.id).await.status, "sent");
        let l = email(&env.ctx, later.id).await;
        assert_eq!((l.status.as_str(), l.attempts), ("pending", 0));
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

async fn age(ctx: &AppContext, table: &str, column: &str, id: i64, days: i64) {
    sql(
        ctx,
        &format!("UPDATE {table} SET {column} = now() - interval '{days} days' WHERE id = {id}"),
    )
    .await;
}

#[tokio::test]
#[serial]
async fn purge_history_deletes_only_rows_past_retention() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        assert_eq!((s.outbox_retention_days, s.email_retention_days), (30, 180));

        // Outbox: processed 31 d (purged), processed 29 d, failed 40 d, pending 40 d (kept).
        let mut outbox = Vec::new();
        for (status, extra, days) in [
            ("processed", "processed_at", 31),
            ("processed", "processed_at", 29),
            ("failed", "failed_at", 40),
            ("pending", "created_at", 40),
        ] {
            let st = format!("'{status}'");
            let mut overrides: Vec<(&str, &str)> = vec![("status", st.as_str())];
            if status == "processed" {
                overrides.push(("processed_at", "now()"));
            }
            if status == "failed" {
                overrides.push(("failed_at", "now()"));
            }
            let id = int(
                &env.ctx,
                &format!(
                    "{} RETURNING id",
                    crate::support::outbox_insert_sql(env.event_id, &overrides)
                ),
            )
            .await;
            age(&env.ctx, "outbox_events", extra, id, days).await;
            outbox.push(id);
        }
        // Emails: created 181 d (purged, any status), 179 d (kept), one referencing a purged outbox row.
        let old_sent = rcpt(
            &env,
            "pg-old",
            &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")],
        )
        .await;
        let new_row = rcpt(&env, "pg-new", &[]).await;
        let linked = rcpt(
            &env,
            "pg-linked",
            &[("outbox_event_id", &outbox[0].to_string())],
        )
        .await;
        age(
            &env.ctx,
            "email_notifications",
            "created_at",
            old_sent.id,
            181,
        )
        .await;
        age(
            &env.ctx,
            "email_notifications",
            "created_at",
            new_row.id,
            179,
        )
        .await;
        age(&env.ctx, "email_notifications", "created_at", linked.id, 10).await;

        run_task::<App>(
            &env.ctx,
            Some(&"purge_history".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("purge_history task");

        let exists = |table: &'static str, id: i64| {
            let ctx = env.ctx.clone();
            async move {
                int(
                    &ctx,
                    &format!("SELECT count(*) FROM {table} WHERE id = {id}"),
                )
                .await
                    == 1
            }
        };
        assert!(
            !exists("outbox_events", outbox[0]).await,
            "processed 31 d is purged"
        );
        assert!(
            exists("outbox_events", outbox[1]).await,
            "processed 29 d stays"
        );
        assert!(exists("outbox_events", outbox[2]).await, "failed rows stay");
        assert!(
            exists("outbox_events", outbox[3]).await,
            "pending rows stay"
        );
        assert!(!exists("email_notifications", old_sent.id).await);
        assert!(exists("email_notifications", new_row.id).await);
        // The email that referenced the purged outbox row lives on, with a NULL reference.
        let kept = email(&env.ctx, linked.id).await;
        assert_eq!(kept.outbox_event_id, None);
    })
    .await;
}

/// Review-c MINOR-1: only terminal rows are purged; due or in-flight rows are never deleted.
#[tokio::test]
#[serial]
async fn purge_history_never_deletes_pending_or_sending_rows() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        let specs: [(&str, &[(&str, &str)]); 5] = [
            ("pg-pending", &[]),
            (
                "pg-sending",
                &[
                    ("status", "'sending'"),
                    ("lease_token", "gen_random_uuid()"),
                    ("lease_expires_at", "now() + interval '1 minute'"),
                ],
            ),
            ("pg-sent", &[("status", "'sent'"), ("sent_at", "now()")]),
            (
                "pg-failed",
                &[("status", "'failed'"), ("failed_at", "now()")],
            ),
            (
                "pg-skipped",
                &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")],
            ),
        ];
        let mut ids = Vec::new();
        for (tag, overrides) in specs {
            let r = rcpt(&env, tag, overrides).await;
            age(&env.ctx, "email_notifications", "created_at", r.id, 400).await;
            ids.push(r.id);
        }
        let report = event_platform::tasks::purge_history::purge(&env.ctx.db, &s, 1000)
            .await
            .unwrap();
        assert_eq!(report.email_notifications, 3);
        let left = |id: i64| {
            let ctx = env.ctx.clone();
            async move {
                int(
                    &ctx,
                    &format!("SELECT count(*) FROM email_notifications WHERE id = {id}"),
                )
                .await
            }
        };
        assert_eq!(left(ids[0]).await, 1, "pending stays");
        assert_eq!(left(ids[1]).await, 1, "sending stays");
        for id in &ids[2..] {
            assert_eq!(left(*id).await, 0, "terminal rows past retention go");
        }
    })
    .await;
}

/// Review-c MINOR-2: a stored `Message-ID` is reused, so a changed `mail.domain` cannot alter it.
#[tokio::test]
#[serial]
async fn the_stored_message_id_survives_a_domain_change() {
    within(async {
        let env = env(vec![Reply::Transient451, Reply::Accept250]).await;
        let r = rcpt(&env, "mid-stable", &[]).await;
        let domain = settings_of(&env.ctx).mail.domain.clone();
        run_worker(&env.ctx, r.id).await;
        let first = email(&env.ctx, r.id).await;
        let expected = format!("<en-{}@{domain}>", first.pid);
        // Revalidate (b) stored the id before the first (transient) failure.
        assert_eq!(first.message_id.as_deref(), Some(expected.as_str()));

        let mut changed = (*settings_of(&env.ctx)).clone();
        changed.mail.domain = "changed.example".to_string();
        env.ctx.shared_store.insert(Arc::new(changed));
        make_due(&env.ctx, r.id).await;
        run_worker(&env.ctx, r.id).await;
        let second = email(&env.ctx, r.id).await;
        assert_eq!(second.status, "sent");
        assert_eq!(second.message_id.as_deref(), Some(expected.as_str()));
        let messages = env.smtp.messages();
        assert_eq!(messages.len(), 2);
        assert_eq!(message_id_of(&messages[0]), expected);
        assert_eq!(message_id_of(&messages[1]), expected);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn purge_history_works_in_batches() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let s = settings_of(&env.ctx).notifications.clone();
        bulk_users(&env.ctx, "pb", 1, 7, "'ok'").await;
        sql(
            &env.ctx,
            &format!(
                "INSERT INTO email_notifications \
                   (pid, notification_type, user_id, event_id, recipient_email, dedupe_key, \
                    status, sent_at, created_at) \
                 SELECT gen_random_uuid(), 'event_published', u.id, {e}, u.email, \
                        'event_published:{e}:' || u.id, 'sent', now(), \
                        CASE WHEN u.email IN ('pb6@bulk.test', 'pb7@bulk.test') \
                             THEN now() - interval '10 days' ELSE now() - interval '200 days' END \
                   FROM users u WHERE u.email LIKE 'pb%@bulk.test'",
                e = env.event_id
            ),
        )
        .await;
        let report = event_platform::tasks::purge_history::purge(&env.ctx.db, &s, 2)
            .await
            .unwrap();
        assert_eq!(report.email_notifications, 5, "batches of 2: 2 + 2 + 1");
        assert_eq!(report.outbox_events, 0);
        assert_eq!(
            int(&env.ctx, "SELECT count(*) FROM email_notifications").await,
            2
        );
        // Idempotent.
        let again = event_platform::tasks::purge_history::purge(&env.ctx.db, &s, 2)
            .await
            .unwrap();
        assert_eq!(
            again,
            event_platform::tasks::purge_history::PurgeReport::default()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_worker_job_and_the_sweep_share_the_unique_key() {
    // Payload and key are covered by unit tests; here the enqueue path of a real row is checked
    // through `svc::enqueue` in ForegroundBlocking: the job runs inline and sends once.
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let r = rcpt(&env, "enq", &[]).await;
        svc::enqueue(&env.ctx, r.id).await.unwrap();
        assert_eq!(email(&env.ctx, r.id).await.status, "sent");
        assert_eq!(svc::unique_key(r.id), format!("email:{}", r.id));
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

fn actor_from(user: &event_platform::models::_entities::users::Model, role: Role) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role,
        status: AccountStatus::Active,
    }
}

async fn run_outbox(ctx: &AppContext, outbox_id: i64) {
    OutboxDispatchWorker::build(ctx)
        .perform(OutboxDispatchArgs {
            outbox_event_id: outbox_id,
        })
        .await
        .expect("outbox perform returns Ok");
}

#[tokio::test]
#[serial]
async fn tc_noti_10_apply_approve_reject_send_transactional_emails_ignoring_preferences() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE events SET location_type = 'online', online_url = 'https://meet.example.com/secret-room-10', capacity = 50 WHERE id = {}",
                env.event_id
            ),
        )
        .await;
        let event_row = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid FROM events WHERE id = $1::bigint",
                vec![env.event_id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let event_pid: Uuid = event_row.try_get("", "pid").unwrap();
        let event_pid_str = event_pid.to_string();

        let admin_user = create_admin(&env.ctx, "noti10-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);

        // u1 explicitly opted OUT of event_published; u2 has NO notification_preferences row at all.
        let u1 = create_user(&env.ctx, "noti10-u1@test.local", TEST_PASSWORD, true).await;
        sql(
            &env.ctx,
            &preference_insert_sql(u1.id, &[("email_enabled", "false")]),
        )
        .await;
        let a1 = actor_from(&u1, Role::User);

        let u2 = create_user(&env.ctx, "noti10-u2@test.local", TEST_PASSWORD, true).await;
        let a2 = actor_from(&u2, Role::User);

        // 1. u1 applies -> immediate ForegroundBlocking dispatch + SMTP send.
        let (p1, app1, _) = participation::apply(
            &env.ctx,
            &a1,
            &event_pid_str,
            "PRIVATE_REASON_U1_NOT_IN_EMAIL",
        )
        .await
        .unwrap();
        assert_eq!(
            int(
                &env.ctx,
                "SELECT count(*) FROM outbox_events WHERE event_type = 'event.published'"
            )
            .await,
            0
        );
        assert_eq!(
            int(
                &env.ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications WHERE event_id = {} AND status = 'sent'",
                    env.event_id
                )
            )
            .await,
            1
        );
        assert_eq!(env.smtp.messages().len(), 1);
        let msg_recv = &env.smtp.messages()[0];
        assert_eq!(msg_recv.rcpt, vec![u1.email.clone()]);
        let decoded_recv = msg_recv.decoded_text();
        assert!(
            decoded_recv.contains(&format!("/me/events/{}", event_pid)),
            "{decoded_recv}"
        );
        assert!(!decoded_recv.contains("/me/participations"), "{decoded_recv}");
        assert!(!decoded_recv.contains("unsubscribe"), "{decoded_recv}");
        assert!(
            !decoded_recv.contains("PRIVATE_REASON_U1_NOT_IN_EMAIL"),
            "{decoded_recv}"
        );
        assert!(!decoded_recv.contains("secret-room-10"), "{decoded_recv}");

        // 2. Admin approves u1.
        let out_approve = participation::approve(
            &env.ctx,
            &admin,
            &p1.pid.to_string(),
            Some("PRIVATE_APPROVE_NOTE_U1".to_string()),
        )
        .await
        .unwrap();
        assert!(out_approve.transitioned);
        assert_eq!(env.smtp.messages().len(), 2);
        let msg_appr = &env.smtp.messages()[1];
        assert_eq!(msg_appr.rcpt, vec![u1.email.clone()]);
        let decoded_appr = msg_appr.decoded_text();
        assert!(
            decoded_appr.contains(&format!("/me/events/{}#ticket", event_pid)),
            "{decoded_appr}"
        );
        assert!(!decoded_appr.contains("/me/participations"), "{decoded_appr}");
        assert!(!decoded_appr.contains("PRIVATE_APPROVE_NOTE_U1"));
        assert!(!decoded_appr.contains("PRIVATE_REASON_U1_NOT_IN_EMAIL"));
        assert!(!decoded_appr.contains("secret-room-10"));
        assert!(!decoded_appr.contains("unsubscribe"));

        let appr_dedupe_count = int(
            &env.ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE dedupe_key = 'attendee_application_reviewed:{}:approved' AND status = 'sent'",
                app1.id
            ),
        )
        .await;
        assert_eq!(appr_dedupe_count, 1);

        // 3. u2 (no preference row) applies and admin rejects.
        let (p2, app2, _) = participation::apply(
            &env.ctx,
            &a2,
            &event_pid_str,
            "PRIVATE_REASON_U2_NOT_IN_EMAIL",
        )
        .await
        .unwrap();
        assert_eq!(env.smtp.messages().len(), 3);
        let out_reject = participation::reject(
            &env.ctx,
            &admin,
            &p2.pid.to_string(),
            "PRIVATE_REJECT_NOTE_U2",
        )
        .await
        .unwrap();
        assert!(out_reject.transitioned);
        // Rejections notify the applicant immediately with the review note while keeping applicant reason & secret fields out.
        assert_eq!(env.smtp.messages().len(), 4);
        let msg_rej = &env.smtp.messages()[3];
        assert_eq!(msg_rej.rcpt, vec![u2.email.clone()]);
        let decoded_rej = msg_rej.decoded_text();
        assert!(decoded_rej.contains("PRIVATE_REJECT_NOTE_U2"), "{decoded_rej}");
        assert!(!decoded_rej.contains("PRIVATE_REASON_U2_NOT_IN_EMAIL"), "{decoded_rej}");
        assert!(!decoded_rej.contains("secret-room-10"), "{decoded_rej}");
        let rej_dedupe_count = int(
            &env.ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE dedupe_key = 'attendee_application_reviewed:{}:rejected' AND status = 'sent'",
                app2.id
            ),
        )
        .await;
        assert_eq!(rej_dedupe_count, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_noti_11_idempotent_re_review_and_double_sweep_create_zero_duplicates() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let notif_settings = AppSettings::get(&env.ctx).unwrap().notifications.clone();
        let event_pid_row = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid FROM events WHERE id = $1::bigint",
                vec![env.event_id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let event_pid_str = event_pid_row
            .try_get::<Uuid>("", "pid")
            .unwrap()
            .to_string();

        let admin_user = create_admin(&env.ctx, "noti11-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);
        let u1 = create_user(&env.ctx, "noti11-u1@test.local", TEST_PASSWORD, true).await;
        let u2 = create_user(&env.ctx, "noti11-u2@test.local", TEST_PASSWORD, true).await;
        let a1 = actor_from(&u1, Role::User);
        let a2 = actor_from(&u2, Role::User);

        let (p1, _, _) = participation::apply(&env.ctx, &a1, &event_pid_str, "reason one")
            .await
            .unwrap();
        let first_appr = participation::approve(&env.ctx, &admin, &p1.pid.to_string(), None)
            .await
            .unwrap();
        assert!(first_appr.transitioned);

        let (p2, _, _) = participation::apply(&env.ctx, &a2, &event_pid_str, "reason two")
            .await
            .unwrap();
        let first_rej = participation::reject(&env.ctx, &admin, &p2.pid.to_string(), "full")
            .await
            .unwrap();
        assert!(first_rej.transitioned);

        // 2 received + 1 approved + 1 immediate rejected.
        assert_eq!(int(&env.ctx, "SELECT count(*) FROM outbox_events").await, 4);
        assert_eq!(
            int(&env.ctx, "SELECT count(*) FROM email_notifications").await,
            4
        );
        assert_eq!(env.smtp.messages().len(), 4);

        // Repeat approve and repeat reject -> idempotent no-op, 0 new outbox/email/SMTP rows.
        let repeat_appr = participation::approve(&env.ctx, &admin, &p1.pid.to_string(), None)
            .await
            .unwrap();
        assert!(!repeat_appr.transitioned);
        let repeat_rej =
            participation::reject(&env.ctx, &admin, &p2.pid.to_string(), "changed note")
                .await
                .unwrap();
        assert!(!repeat_rej.transitioned);

        // Run both sweeps twice.
        for _ in 0..2 {
            let ob_rep = outbox::sweep_and_enqueue(&env.ctx, &notif_settings)
                .await
                .unwrap();
            assert!(ob_rep.marked.is_empty());
            let em_rep = svc::sweep_and_enqueue(&env.ctx, &notif_settings)
                .await
                .unwrap();
            assert!(em_rep.marked.is_empty());
        }

        assert_eq!(int(&env.ctx, "SELECT count(*) FROM outbox_events").await, 4);
        assert_eq!(
            int(&env.ctx, "SELECT count(*) FROM email_notifications").await,
            4
        );
        assert_eq!(env.smtp.messages().len(), 4);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_noti_12_stale_state_skips_with_status_precedence_and_post_purge_dedupe_resolution() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let reg_settings = AppSettings::get(&env.ctx).unwrap().registration.clone();
        let event_pid_row = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid FROM events WHERE id = $1::bigint",
                vec![env.event_id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let event_pid_str = event_pid_row.try_get::<Uuid>("", "pid").unwrap().to_string();

        let admin_user = create_admin(&env.ctx, "noti12-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);
        let u1 = create_user(&env.ctx, "noti12-u1@test.local", TEST_PASSWORD, true).await;
        let u2 = create_user(&env.ctx, "noti12-u2@test.local", TEST_PASSWORD, true).await;
        let u3 = create_user(&env.ctx, "noti12-u3@test.local", TEST_PASSWORD, true).await;
        let u4 = create_user(&env.ctx, "noti12-u4@test.local", TEST_PASSWORD, true).await;
        let a1 = actor_from(&u1, Role::User);
        let a2 = actor_from(&u2, Role::User);
        let a3 = actor_from(&u3, Role::User);
        let a4 = actor_from(&u4, Role::User);

        // Case A: u1 applies -> OutboxDispatchWorker inserts email (queue_down) -> u1 withdraws -> SendEmailNotificationWorker skips with application_status_changed.
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (p1, app1, _, ob1) = participation::apply_in_tx_with_outbox(
            &tx,
            &a1,
            &reg_settings,
            &event_pid_str,
            "reason u1 long enough",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        run_outbox(&queue_down(&env.ctx), ob1.unwrap()).await;
        let em1_id = int(
            &env.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'attendee_application_received:{}'",
                app1.id
            ),
        )
        .await;

        participation::cancel(&env.ctx, &a1, &p1.pid.to_string())
            .await
            .unwrap();
        run_worker(&env.ctx, em1_id).await;
        let em1 = email(&env.ctx, em1_id).await;
        assert_eq!(em1.status, "skipped");
        assert_eq!(
            em1.skipped_reason.as_deref(),
            Some("application_status_changed")
        );
        assert_eq!(env.smtp.messages().len(), 0);

        // Case B: u2 applies + approved -> OutboxDispatchWorker inserts reviewed email (queue_down) ->
        // u2 cancels registered seat + outbox row purged (outbox_event_id = NULL) ->
        // SendEmailNotificationWorker still resolves (app_id, Approved) from dedupe_key and marks skipped!
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (p2, _, _, ob2_r) = participation::apply_in_tx_with_outbox(
            &tx,
            &a2,
            &reg_settings,
            &event_pid_str,
            "reason u2 long enough",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (_, ob2_a) = participation::approve_in_tx_with_outbox(
            &tx,
            &admin,
            &reg_settings,
            &p2.pid.to_string(),
            None,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob2_r = ob2_r.unwrap();
        let ob2_a = ob2_a.unwrap();
        run_outbox(&queue_down(&env.ctx), ob2_r).await;
        run_outbox(&queue_down(&env.ctx), ob2_a).await;

        let em2_id = int(
            &env.ctx,
            &format!("SELECT id FROM email_notifications WHERE outbox_event_id = {ob2_a}"),
        )
        .await;
        participation::cancel(&env.ctx, &a2, &p2.pid.to_string())
            .await
            .unwrap();
        sql(&env.ctx, &format!("DELETE FROM outbox_events WHERE id = {ob2_a}")).await;
        assert_eq!(email(&env.ctx, em2_id).await.outbox_event_id, None);

        run_worker(&env.ctx, em2_id).await;
        let em2 = email(&env.ctx, em2_id).await;
        assert_eq!(em2.status, "skipped");
        assert_eq!(
            em2.skipped_reason.as_deref(),
            Some("application_status_changed")
        );
        assert_eq!(env.smtp.messages().len(), 0);

        // Case C: valid approved email with outbox_event_id = NULL after purge still renders & sends!
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (p3, _, _, _) = participation::apply_in_tx_with_outbox(
            &tx,
            &a3,
            &reg_settings,
            &event_pid_str,
            "reason u3 long enough",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (_, ob3_a) = participation::approve_in_tx_with_outbox(
            &tx,
            &admin,
            &reg_settings,
            &p3.pid.to_string(),
            None,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob3_a = ob3_a.unwrap();
        run_outbox(&queue_down(&env.ctx), ob3_a).await;
        let em3_id = int(
            &env.ctx,
            &format!("SELECT id FROM email_notifications WHERE outbox_event_id = {ob3_a}"),
        )
        .await;
        sql(&env.ctx, &format!("DELETE FROM outbox_events WHERE id = {ob3_a}")).await;
        run_worker(&env.ctx, em3_id).await;
        assert_eq!(email(&env.ctx, em3_id).await.status, "sent");
        assert_eq!(env.smtp.messages().len(), 1);

        // Case D: skip precedence: user_inactive takes precedence over application_status_changed,
        // and event_not_published takes precedence over user_inactive + application_status_changed.
        let tx = begin_locking_tx(&env.ctx.db).await.unwrap();
        let (p4, app4, _, ob4) = participation::apply_in_tx_with_outbox(
            &tx,
            &a4,
            &reg_settings,
            &event_pid_str,
            "reason u4 long enough",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        run_outbox(&queue_down(&env.ctx), ob4.unwrap()).await;
        let em4_id = int(
            &env.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'attendee_application_received:{}'",
                app4.id
            ),
        )
        .await;
        // Both withdraw AND suspend user -> user_inactive wins over application_status_changed.
        participation::cancel(&env.ctx, &a4, &p4.pid.to_string())
            .await
            .unwrap();
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'suspended in test' WHERE id = {}",
                u4.id
            ),
        )
        .await;
        run_worker(&env.ctx, em4_id).await;
        assert_eq!(
            email(&env.ctx, em4_id).await.skipped_reason.as_deref(),
            Some("user_inactive")
        );

        // Reset email row to pending and cancel the event -> event_not_published wins over both.
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications SET status = 'pending', skipped_reason = NULL WHERE id = {em4_id}"
            ),
        )
        .await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'cancelled' WHERE id = {}",
                env.event_id
            ),
        )
        .await;
        run_worker(&env.ctx, em4_id).await;
        assert_eq!(
            email(&env.ctx, em4_id).await.skipped_reason.as_deref(),
            Some("event_not_published")
        );
        assert_eq!(env.smtp.messages().len(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_noti_13_privacy_html_escaping_crlf_and_tx_rollback_atomicity() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let admin_user = create_admin(&env.ctx, "noti13-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);

        sql(
            &env.ctx,
            &format!(
                "UPDATE events
                    SET title = E'<b>Rust</b>\\r\\nBcc: evil@attacker.test',
                        location_type = 'hybrid',
                        online_url = 'https://secret.invalid/meet-13'
                  WHERE id = {}",
                env.event_id
            ),
        )
        .await;
        let event_pid_row = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid FROM events WHERE id = $1::bigint",
                vec![env.event_id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let event_pid_str = event_pid_row.try_get::<Uuid>("", "pid").unwrap().to_string();

        let u1 = create_user(&env.ctx, "noti13-u1@test.local", TEST_PASSWORD, true).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET name = $q$<script>alert(1)</script>$q$ WHERE id = {}",
                u1.id
            ),
        )
        .await;
        let a1 = actor_from(&u1, Role::User);

        log_capture::start();
        let (p1, app1, _) = participation::apply(
            &env.ctx,
            &a1,
            &event_pid_str,
            "CONFIDENTIAL_APPLICANT_REASON_13",
        )
        .await
        .unwrap();
        participation::approve(
            &env.ctx,
            &admin,
            &p1.pid.to_string(),
            Some("CONFIDENTIAL_REVIEW_NOTE_13".to_string()),
        )
        .await
        .unwrap();
        let logs = log_capture::stop();

        // Outbox payloads carry strictly application_id (and decision for reviewed), never PII/reason/note/url.
        let payload_keys_row = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT payload::text AS p_recv,
                        (SELECT payload::text FROM outbox_events WHERE event_type = 'attendee_application.reviewed' AND aggregate_id = $1::bigint) AS p_rev
                   FROM outbox_events
                  WHERE event_type = 'attendee_application.received' AND aggregate_id = $1::bigint",
                vec![app1.id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let p_recv: String = payload_keys_row.try_get("", "p_recv").unwrap();
        let p_rev: String = payload_keys_row.try_get("", "p_rev").unwrap();
        let v_recv: serde_json::Value = serde_json::from_str(&p_recv).unwrap();
        let v_rev: serde_json::Value = serde_json::from_str(&p_rev).unwrap();
        assert_eq!(v_recv, serde_json::json!({ "application_id": app1.id }));
        assert_eq!(
            v_rev,
            serde_json::json!({ "application_id": app1.id, "decision": "approved" })
        );

        assert!(!logs.contains("CONFIDENTIAL_APPLICANT_REASON_13"));
        assert!(!logs.contains("CONFIDENTIAL_REVIEW_NOTE_13"));
        assert!(!logs.contains("https://secret.invalid/meet-13"));

        let msgs = env.smtp.messages();
        assert_eq!(msgs.len(), 2);
        for msg in &msgs {
            assert!(!msg.data.contains("CONFIDENTIAL_APPLICANT_REASON_13"));
            assert!(!msg.data.contains("CONFIDENTIAL_REVIEW_NOTE_13"));
            assert!(!msg.data.contains("https://secret.invalid/meet-13"));
            let decoded = msg.decoded_text();
            assert!(
                !decoded.contains("CONFIDENTIAL_APPLICANT_REASON_13")
                    && !decoded.contains("CONFIDENTIAL_REVIEW_NOTE_13")
                    && !decoded.contains("https://secret.invalid/meet-13")
            );
            let (_, html_part) = decoded
                .split_once("<!DOCTYPE html>")
                .expect("decoded email should contain html part");
            assert!(
                html_part.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{html_part}"
            );
            assert!(
                !html_part.contains("<script>alert(1)</script>"),
                "{html_part}"
            );
            assert!(html_part.contains("&lt;b&gt;Rust&lt;/b&gt;"), "{html_part}");
            assert!(!html_part.contains("<b>Rust</b>"), "{html_part}");
            let headers_block = msg.data.split("\r\n\r\n").next().unwrap_or(&msg.data);
            assert!(
                !headers_block.to_ascii_lowercase().contains("\nbcc:"),
                "{headers_block}"
            );
            assert!(headers_block.contains("Subject:"), "{headers_block}");
        }

        // Transaction rollback atomicity: failure at outbox insert rolls back participation/application/counter too.
        let u2 = create_user(&env.ctx, "noti13-u2@test.local", TEST_PASSWORD, true).await;
        let a2 = actor_from(&u2, Role::User);
        let (p2, _, _) = participation::apply(&env.ctx, &a2, &event_pid_str, "reason u2 long enough")
            .await
            .unwrap();
        let before_count = int(
            &env.ctx,
            &format!("SELECT registered_count::bigint FROM events WHERE id = {}", env.event_id),
        )
        .await;
        let before_outbox = int(&env.ctx, "SELECT count(*) FROM outbox_events").await;
        let before_emails = int(&env.ctx, "SELECT count(*) FROM email_notifications").await;
        let before_smtp = env.smtp.messages().len();

        sql(
            &env.ctx,
            "CREATE OR REPLACE FUNCTION test_fail_outbox_insert() RETURNS trigger AS $$
             BEGIN
                 RAISE EXCEPTION 'simulated outbox failure';
             END;
             $$ LANGUAGE plpgsql;
             DROP TRIGGER IF EXISTS tg_test_fail_outbox_insert ON outbox_events;
             CREATE TRIGGER tg_test_fail_outbox_insert
             BEFORE INSERT ON outbox_events
             FOR EACH ROW EXECUTE FUNCTION test_fail_outbox_insert();",
        )
        .await;

        let res = participation::approve(
            &env.ctx,
            &admin,
            &p2.pid.to_string(),
            Some("should rollback".to_string()),
        )
        .await;

        sql(
            &env.ctx,
            "DROP TRIGGER IF EXISTS tg_test_fail_outbox_insert ON outbox_events;
             DROP FUNCTION IF EXISTS test_fail_outbox_insert();",
        )
        .await;

        assert!(res.is_err(), "approve must fail when outbox insert fails");
        let tx_check = env
            .ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT p.status, a.reviewed_at IS NOT NULL AS has_reviewed
                   FROM event_participations p
                   JOIN attendee_applications a ON a.participation_id = p.id
                  WHERE p.id = $1::bigint",
                vec![p2.id.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(tx_check.try_get::<String>("", "status").unwrap(), "pending");
        assert!(!tx_check.try_get::<bool>("", "has_reviewed").unwrap());
        assert_eq!(
            int(
                &env.ctx,
                &format!("SELECT registered_count::bigint FROM events WHERE id = {}", env.event_id)
            )
            .await,
            before_count
        );
        assert_eq!(int(&env.ctx, "SELECT count(*) FROM outbox_events").await, before_outbox);
        assert_eq!(
            int(&env.ctx, "SELECT count(*) FROM email_notifications").await,
            before_emails
        );
        assert_eq!(env.smtp.messages().len(), before_smtp);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn q63_recheck_skips_manual_and_legacy_users_with_email_ownership_unproven_without_replay() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;

        // Pending notification queued before cutover or race for a manually verified user.
        let manual_row = rcpt(&env, "q63-man", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users \
                 SET account_verification_method = 'admin_manual', email_ownership_verified_at = NULL \
                 WHERE id = {}",
                manual_row.user_id
            ),
        )
        .await;

        // Pending notification for a legacy verified user (`method = NULL`, `ownership = NULL`).
        let legacy_row = rcpt(&env, "q63-leg", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users \
                 SET account_verification_method = NULL, email_ownership_verified_at = NULL \
                 WHERE id = {}",
                legacy_row.user_id
            ),
        )
        .await;

        for target in [&manual_row, &legacy_row] {
            run_worker(&env.ctx, target.id).await;
            let after = email(&env.ctx, target.id).await;
            assert_eq!(after.status, "skipped", "{}", target.email);
            assert_eq!(
                after.skipped_reason.as_deref(),
                Some("email_ownership_unproven"),
                "{}",
                target.email
            );
            assert!(after.lease_token.is_none() && after.lease_expires_at.is_none());
        }
        assert!(env.smtp.messages().is_empty());

        // Proving ownership later does NOT auto-replay previously skipped notifications.
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET email_ownership_verified_at = now() WHERE id IN ({}, {})",
                manual_row.user_id, legacy_row.user_id
            ),
        )
        .await;
        for target in [&manual_row, &legacy_row] {
            run_worker(&env.ctx, target.id).await;
            let after = email(&env.ctx, target.id).await;
            assert_eq!(after.status, "skipped");
            assert_eq!(
                after.skipped_reason.as_deref(),
                Some("email_ownership_unproven")
            );
        }
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn v16_recheck_sends_when_policy_off_enforces_on_toggle_no_replay_and_fails_closed() {
    use event_platform::services::email_ownership_policies::{self, PolicyPatch};

    within(async {
        let env = env(vec![Reply::Accept250, Reply::Accept250, Reply::Accept250]).await;
        let admin_user = create_admin(&env.ctx, "v16-email-adm@test.local").await;
        let admin = Actor {
            id: admin_user.id,
            pid: admin_user.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };

        // 1. Disable ONLY require_email_ownership_for_event_emails.
        email_ownership_policies::update_admin_settings(
            &env.ctx,
            &admin,
            admin_user.token_version,
            PolicyPatch {
                require_email_ownership_for_password_reset: None,
                require_email_ownership_for_event_emails: Some(false),
                require_mfa_for_admins: None,
            },
        )
        .await
        .unwrap();

        let manual_ok = rcpt(&env, "v16-man-ok", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET account_verification_method = 'admin_manual', email_ownership_verified_at = NULL WHERE id = {}",
                manual_ok.user_id
            ),
        )
        .await;

        let legacy_ok = rcpt(&env, "v16-leg-ok", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET account_verification_method = NULL, email_ownership_verified_at = NULL WHERE id = {}",
                legacy_ok.user_id
            ),
        )
        .await;

        // Account-unverified users STILL skipped as user_inactive even when policy OFF!
        let unverified = rcpt(&env, "v16-unv", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET email_verified_at = NULL, account_verification_method = NULL, email_ownership_verified_at = NULL WHERE id = {}",
                unverified.user_id
            ),
        )
        .await;

        let opted_out = rcpt(&env, "v16-opt", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET account_verification_method = 'admin_manual', email_ownership_verified_at = NULL WHERE id = {}; \
                 UPDATE notification_preferences SET email_enabled = false WHERE user_id = {}",
                opted_out.user_id, opted_out.user_id
            ),
        )
        .await;

        run_worker(&env.ctx, manual_ok.id).await;
        run_worker(&env.ctx, legacy_ok.id).await;
        run_worker(&env.ctx, unverified.id).await;
        run_worker(&env.ctx, opted_out.id).await;

        assert_eq!(email(&env.ctx, manual_ok.id).await.status, "sent");
        assert_eq!(email(&env.ctx, legacy_ok.id).await.status, "sent");
        let unv_after = email(&env.ctx, unverified.id).await;
        assert_eq!(unv_after.status, "skipped");
        assert_eq!(unv_after.skipped_reason.as_deref(), Some("user_inactive"));
        let opt_after = email(&env.ctx, opted_out.id).await;
        assert_eq!(opt_after.status, "skipped");
        assert_eq!(opt_after.skipped_reason.as_deref(), Some("opted_out"));
        assert_eq!(env.smtp.messages().len(), 2);

        // 2. Queued notification under OFF, then Admin flips policy ON before send -> skipped as email_ownership_unproven!
        let queued_before_toggle = rcpt(&env, "v16-flip-on", &[]).await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE users SET account_verification_method = 'admin_manual', email_ownership_verified_at = NULL WHERE id = {}",
                queued_before_toggle.user_id
            ),
        )
        .await;

        email_ownership_policies::update_admin_settings(
            &env.ctx,
            &admin,
            admin_user.token_version,
            PolicyPatch {
                require_email_ownership_for_password_reset: None,
                require_email_ownership_for_event_emails: Some(true),
                require_mfa_for_admins: None,
            },
        )
        .await
        .unwrap();

        run_worker(&env.ctx, queued_before_toggle.id).await;
        let flipped_after = email(&env.ctx, queued_before_toggle.id).await;
        assert_eq!(flipped_after.status, "skipped");
        assert_eq!(
            flipped_after.skipped_reason.as_deref(),
            Some("email_ownership_unproven")
        );
        assert_eq!(env.smtp.messages().len(), 2);

        // 3. Flipping back OFF never auto-replays rows already marked skipped.
        email_ownership_policies::update_admin_settings(
            &env.ctx,
            &admin,
            admin_user.token_version,
            PolicyPatch {
                require_email_ownership_for_password_reset: None,
                require_email_ownership_for_event_emails: Some(false),
                require_mfa_for_admins: None,
            },
        )
        .await
        .unwrap();
        run_worker(&env.ctx, queued_before_toggle.id).await;
        assert_eq!(email(&env.ctx, queued_before_toggle.id).await.status, "skipped");
        assert_eq!(env.smtp.messages().len(), 2);

        // 4. Fail-closed DB error in recheck_and_render propagates Err(DbErr).
        let pending_row = rcpt(&env, "v16-fail-recheck", &[]).await;
        let settings = AppSettings::get(&env.ctx).unwrap();
        let claimed = svc::claim(&env.ctx.db, &settings.notifications, pending_row.id, Uuid::new_v4())
            .await
            .unwrap()
            .expect("claimed row");
        let tx = env.ctx.db.begin().await.unwrap();
        tx.execute_unprepared("DROP TABLE email_ownership_policies")
            .await
            .unwrap();
        let err = svc::recheck_and_render(&tx, &settings, &claimed).await;
        assert!(
            err.is_err(),
            "recheck_and_render must fail closed when policy table errors"
        );
        tx.rollback().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[serial]
async fn event_published_emits_rfc_8058_headers_and_transactional_omits_them() {
    within(async {
        let env = env(vec![Reply::Transient451, Reply::Accept250]).await;
        let marketing = rcpt(&env, "rfc8058-mkt", &[]).await;

        // 1. Marketing event_published mail retries once (451 -> 250), keeping identical Message-ID
        // and RFC 8058 List-Unsubscribe + List-Unsubscribe-Post headers on the wire.
        run_worker(&env.ctx, marketing.id).await;
        make_due(&env.ctx, marketing.id).await;
        run_worker(&env.ctx, marketing.id).await;

        let sent_row = email(&env.ctx, marketing.id).await;
        assert_eq!(sent_row.status, "sent");

        let msgs = env.smtp.messages();
        assert_eq!(msgs.len(), 2);
        let first_mid = message_id_of(&msgs[0]);
        assert_eq!(message_id_of(&msgs[1]), first_mid);

        let list_unsub = msgs[1]
            .header("List-Unsubscribe")
            .expect("List-Unsubscribe header");
        let list_unsub_post = msgs[1]
            .header("List-Unsubscribe-Post")
            .expect("List-Unsubscribe-Post header");
        assert_eq!(list_unsub_post, "List-Unsubscribe=One-Click");
        let uri = list_unsub
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .expect("angle-bracketed List-Unsubscribe URI");
        assert!(
            uri.contains("/api/v1/notification-preferences/unsubscribe-one-click?token="),
            "{uri}"
        );
        let header_token = uri.split("token=").nth(1).expect("token");
        let body_re = Regex::new(r"token=([A-Za-z0-9_-]+\.[A-Za-z0-9_-]+)").expect("regex");
        let decoded_body = msgs[1].decoded_text();
        let body_token = &body_re
            .captures(&decoded_body)
            .expect("unsubscribe token in body")[1];
        assert_eq!(header_token, body_token);

        // Hit the real API-117 endpoint using the extracted path+query.
        let path_and_query = format!(
            "/api/v1/notification-preferences/unsubscribe-one-click?token={header_token}"
        );
        let server = crate::support::app_server(&env._boot);
        let resp = server
            .post(&path_and_query)
            .content_type("application/x-www-form-urlencoded")
            .bytes(axum::body::Bytes::from_static(
                b"List-Unsubscribe=One-Click",
            ))
            .await;
        assert_eq!(resp.status_code(), 200, "{}", resp.text());
        assert_eq!(
            int(
                &env.ctx,
                &format!(
                    "SELECT count(*) FROM notification_preferences \
                     WHERE user_id = {} AND notification_type = 'event_published' AND email_enabled = false",
                    marketing.user_id
                ),
            )
            .await,
            1
        );

        // 2. Transactional email never carries List-Unsubscribe headers.
        let tx_user = create_user(&env.ctx, "rfc8058-tx@rcpt.test", TEST_PASSWORD, true).await;
        let ev_pid = uuid::Uuid::new_v4();
        let tx_outbound = event_platform::mailers::event_notifications::OutboundEmail::plain(
            event_platform::mailers::event_notifications::EventNotificationMailer::build_event_cancelled(
                &settings_of(&env.ctx),
                &event_platform::mailers::event_notifications::EventCancelledMail {
                    to: &tx_user.email,
                    recipient_name: "Tx User",
                    email_pid: Uuid::new_v4(),
                    event_title: "Rust Cancelled",
                    starts_at: chrono::Utc::now().fixed_offset(),
                    timezone: "Asia/Ho_Chi_Minh",
                    event_pid: ev_pid,
                },
            )
            .unwrap(),
        );
        event_platform::mailers::event_notifications::EventNotificationMailer::deliver_outbound(
            &env.ctx,
            &tx_outbound,
        )
        .await
        .unwrap();
        let msgs_after_tx = env.smtp.messages();
        assert_eq!(msgs_after_tx.len(), 3);
        assert!(msgs_after_tx[2].header("List-Unsubscribe").is_none());
        assert!(msgs_after_tx[2].header("List-Unsubscribe-Post").is_none());

        // 3. StubTransport fallback still records deliveries for stub-based tests.
        let stub_ctx = env._boot.app_context.clone();
        let before_stub = stub_ctx.mailer.as_ref().unwrap().deliveries().count;
        let mkt_outbound = event_platform::mailers::event_notifications::EventNotificationMailer::build_event_published_outbound(
            &settings_of(&stub_ctx),
            &event_platform::mailers::event_notifications::EventPublishedMail {
                to: &tx_user.email,
                recipient_name: "Tx User",
                notification_type: "event_published",
                user_pid: tx_user.pid,
                email_pid: Uuid::new_v4(),
                event_pid: ev_pid,
                event_title: "Rust Stub Check",
                starts_at: chrono::Utc::now().fixed_offset(),
                timezone: "Asia/Ho_Chi_Minh",
                location_type: "online",
                venue_name: None,
                venue_address: None,
            },
        )
        .unwrap();
        event_platform::mailers::event_notifications::EventNotificationMailer::deliver_outbound(
            &stub_ctx,
            &mkt_outbound,
        )
        .await
        .unwrap();
        assert_eq!(
            stub_ctx.mailer.as_ref().unwrap().deliveries().count,
            before_stub + 1
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn send_email_worker_rate_limit_db_error_propagates_without_claiming() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let row_target = rcpt(&env, "rl-dberr", &[]).await;

        sql(
            &env.ctx,
            "ALTER TABLE smtp_rate_limits RENAME TO smtp_rate_limits_hidden",
        )
        .await;
        let perform_result = SendEmailNotificationWorker::build(&env.ctx)
            .perform(SendEmailArgs {
                email_notification_id: row_target.id,
            })
            .await;
        sql(
            &env.ctx,
            "ALTER TABLE smtp_rate_limits_hidden RENAME TO smtp_rate_limits",
        )
        .await;

        let err = perform_result.expect_err("rate limit DB failure must return Err for Loco retry");
        assert!(
            err.to_string().starts_with("email_rate_limit_failed:"),
            "unexpected error: {err}"
        );
        let after = email(&env.ctx, row_target.id).await;
        assert_eq!(after.status, "pending");
        assert_eq!(after.attempts, 0);
        assert!(after.lease_token.is_none());
        assert!(env.smtp.messages().is_empty());
    })
    .await;
}

/// Plan section 2.10: a queued job whose notification row no longer exists (a wiped event
/// domain, a purged row) ends `Ok` without touching SMTP or any table.
#[tokio::test]
#[serial]
async fn email_job_for_a_missing_notification_row_is_a_no_op() {
    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let before = int(&env.ctx, "SELECT count(*) FROM email_notifications").await;
        run_worker(&env.ctx, 987_654_321).await;
        run_worker(&env.ctx, 987_654_321).await;
        assert_eq!(
            int(&env.ctx, "SELECT count(*) FROM email_notifications").await,
            before
        );
        assert!(env.smtp.messages().is_empty());
        assert_eq!(env.smtp.connection_count(), 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn qr_ticket_delivered_across_individual_batch_manual_speaker_transfer_formats_and_logs() {
    use event_platform::models::event_tickets::{format_qr_payload, Model as TicketModel};
    use event_platform::services::{
        participation::BatchDecision,
        speaker_submissions::{self, NewProposalInput},
        ticket_qr,
    };

    within(async {
        let env = env(vec![Reply::Accept250]).await;
        let admin_user = create_admin(&env.ctx, "qr-all-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);

        let u_ind = create_user(&env.ctx, "qr-ind@test.local", TEST_PASSWORD, true).await;
        let u_b1 = create_user(&env.ctx, "qr-b1@test.local", TEST_PASSWORD, true).await;
        let u_b2 = create_user(&env.ctx, "qr-b2@test.local", TEST_PASSWORD, true).await;
        let u_man = create_user(&env.ctx, "qr-man@test.local", TEST_PASSWORD, true).await;
        let u_spk = create_user(&env.ctx, "qr-spk@test.local", TEST_PASSWORD, true).await;

        let ev_pid_str = insert_event(
            &env.ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'QR Multi-Flow Conf'"),
                ("location_type", "'hybrid'"),
                (
                    "online_url",
                    "'https://meet.example.com/secret-hybrid-room'",
                ),
                ("starts_at", "now() + interval '2 days'"),
                ("ends_at", "now() + interval '2 days 4 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_pid = Uuid::parse_str(&ev_pid_str).unwrap();

        let (p_ind, _, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_ind, Role::User),
            &ev_pid_str,
            "Individual attendee registration reason",
        )
        .await
        .unwrap();
        let (p_b1, _, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_b1, Role::User),
            &ev_pid_str,
            "Batch applicant one attendance reason",
        )
        .await
        .unwrap();
        let (p_b2, _, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_b2, Role::User),
            &ev_pid_str,
            "Batch applicant two attendance reason",
        )
        .await
        .unwrap();
        let (p_spk_att, _, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_spk, Role::User),
            &ev_pid_str,
            "Attendee application before speaker transfer",
        )
        .await
        .unwrap();

        log_capture::start();

        // 1. Individual approve (hybrid event).
        participation::approve(&env.ctx, &admin, &p_ind.pid.to_string(), None)
            .await
            .unwrap();
        let t_ind = TicketModel::find_by_participation_id(&env.ctx.db, p_ind.id)
            .await
            .unwrap()
            .expect("individual ticket");

        // 2. Batch approve across 2 recipients.
        let batch_out = participation::batch_review(
            &env.ctx,
            &admin,
            ev_pid,
            BatchDecision::Approve,
            &[p_b1.pid, p_b2.pid],
            None,
            true,
        )
        .await
        .unwrap();
        assert_eq!(batch_out.approved_count, 2);
        let t_b1 = TicketModel::find_by_participation_id(&env.ctx.db, p_b1.id)
            .await
            .unwrap()
            .expect("batch 1 ticket");
        let t_b2 = TicketModel::find_by_participation_id(&env.ctx.db, p_b2.id)
            .await
            .unwrap()
            .expect("batch 2 ticket");
        assert_ne!(t_b1.ticket_code, t_b2.ticket_code);

        // 3. Manual admin add (online event to also test online format parity).
        let ev_online_pid = insert_event(
            &env.ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'QR Online Summit'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                (
                    "online_url",
                    "'https://meet.example.com/secret-online-room'",
                ),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let p_man_pid = participation::manual_add(
            &env.ctx,
            &admin,
            &ev_online_pid,
            &u_man.pid.to_string(),
            None,
            true,
        )
        .await
        .unwrap();
        let p_man_id = int(
            &env.ctx,
            &format!(
                "SELECT id FROM event_participations WHERE pid = '{}'::uuid",
                p_man_pid
            ),
        )
        .await;
        let t_man = TicketModel::find_by_participation_id(&env.ctx.db, p_man_id)
            .await
            .unwrap()
            .expect("manual add ticket");

        // 4. Approve u_spk as attendee first, then submit proposal + approve speaker (cancels attendee seat).
        participation::approve(&env.ctx, &admin, &p_spk_att.pid.to_string(), None)
            .await
            .unwrap();
        let t_spk_old_att = TicketModel::find_by_participation_id(&env.ctx.db, p_spk_att.id)
            .await
            .unwrap()
            .expect("prior attendee ticket");

        let (sub, p_spk, _, _) = speaker_submissions::submit_proposal(
            &env.ctx,
            &actor_from(&u_spk, Role::User),
            &ev_pid_str,
            NewProposalInput {
                topic_title: "QR Delivery Under Load".to_string(),
                topic_description: Some("Deep dive".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let (_, _, _, _, cancelled_att) = speaker_submissions::admin_approve_with_confirmation(
            &env.ctx,
            &admin,
            &sub.pid.to_string(),
            None,
            true,
        )
        .await
        .unwrap();
        assert!(cancelled_att.is_some());
        let t_spk = TicketModel::find_by_participation_id(&env.ctx.db, p_spk.id)
            .await
            .unwrap()
            .expect("speaker ticket");
        assert_ne!(t_spk.ticket_code, t_spk_old_att.ticket_code);

        let logs = log_capture::stop();

        // Inspect captured SMTP messages: every approved path delivered its exact recipient QR PNG.
        let msgs = env.smtp.messages();
        let assert_recipient_qr = |rcpt_email: &str, subj_hint: &str, expected_code: &str| {
            let msg = msgs
                .iter()
                .rev()
                .find(|m| {
                    m.rcpt.iter().any(|r| r == rcpt_email)
                        && m.header("Subject").is_some_and(|s| s.contains(subj_hint))
                })
                .unwrap_or_else(|| panic!("missing mail for {rcpt_email} ({subj_hint})"));
            let extracted = crate::support::extract_inline_qr_mime(msg.data.as_bytes());
            assert_eq!(extracted.qr_payload, format_qr_payload(expected_code));
            let grouped = ticket_qr::format_ticket_id_display(expected_code).unwrap();
            assert!(extracted.text.contains(&grouped));
            assert!(extracted.html.contains(&grouped));
            assert!(!extracted.html.contains("secret-online-room"));
            assert!(!extracted.text.contains("secret-online-room"));
            extracted
        };

        assert_recipient_qr(&u_ind.email, "Your registration result", &t_ind.ticket_code);
        assert_recipient_qr(&u_b1.email, "Your registration result", &t_b1.ticket_code);
        assert_recipient_qr(&u_b2.email, "Your registration result", &t_b2.ticket_code);
        assert_recipient_qr(&u_man.email, "Your registration result", &t_man.ticket_code);
        let spk_mail = assert_recipient_qr(
            &u_spk.email,
            "Your talk proposal result",
            &t_spk.ticket_code,
        );
        assert!(spk_mail
            .text
            .contains("canceled because you're now a speaker"));
        assert!(!spk_mail.text.contains(&t_spk_old_att.ticket_code));

        // Zero raw ticket codes or QR payloads leaked in logs.
        let worker_logs: String = logs
            .lines()
            .filter(|l| l.contains("event_platform"))
            .collect::<Vec<_>>()
            .join("\n");
        for code in [
            &t_ind.ticket_code,
            &t_b1.ticket_code,
            &t_b2.ticket_code,
            &t_man.ticket_code,
            &t_spk.ticket_code,
        ] {
            let grouped = ticket_qr::format_ticket_id_display(code).unwrap();
            assert!(!worker_logs.contains(code), "raw ticket leaked in logs");
            assert!(
                !worker_logs.contains(&grouped),
                "grouped ticket leaked in logs"
            );
            assert!(
                !worker_logs.contains(&format_qr_payload(code)),
                "QR payload leaked in logs"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn qr_approval_smtp_retry_reuses_same_ticket_and_guards_missing_revoked_ended_and_rejected() {
    use event_platform::models::event_tickets::{format_qr_payload, Model as TicketModel};

    within(async {
        let env = env(vec![
            Reply::Accept250,     // application_received mail for r1
            Reply::Transient451,  // first attempt for r1 approved
            Reply::Accept250,     // retry attempt for r1 approved
            Reply::Accept250,     // application_received for rej
            Reply::Accept250,     // rejected mail for rej
            Reply::Accept250,     // extra safety
        ])
        .await;
        let admin_user = create_admin(&env.ctx, "qr-guard-admin@test.local").await;
        let admin = actor_from(&admin_user, Role::Admin);
        let u1 = create_user(&env.ctx, "qr-retry@test.local", TEST_PASSWORD, true).await;
        let u_rej = create_user(&env.ctx, "qr-rej@test.local", TEST_PASSWORD, true).await;
        let u_miss = create_user(&env.ctx, "qr-miss@test.local", TEST_PASSWORD, true).await;
        let u_rev = create_user(&env.ctx, "qr-rev@test.local", TEST_PASSWORD, true).await;
        let u_end = create_user(&env.ctx, "qr-end@test.local", TEST_PASSWORD, true).await;

        let ev_pid = insert_event(
            &env.ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'QR Guards Conf'"),
                ("starts_at", "now() + interval '2 days'"),
                ("ends_at", "now() + interval '2 days 4 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;

        // 1. Transient SMTP retry preserves exact single ticket & delivers valid QR on attempt 2.
        let (p1, app1, _) = participation::apply(
            &env.ctx,
            &actor_from(&u1, Role::User),
            &ev_pid,
            "Transient retry test registration",
        )
        .await
        .unwrap();
        let before_msgs = env.smtp.messages().len();
        participation::approve(&env.ctx, &admin, &p1.pid.to_string(), None)
            .await
            .unwrap();
        let ticket_1 = TicketModel::find_by_participation_id(&env.ctx.db, p1.id)
            .await
            .unwrap()
            .expect("ticket 1");
        let n1_id = int(
            &env.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'attendee_application_reviewed:{}:approved'",
                app1.id
            ),
        )
        .await;
        assert_eq!(email(&env.ctx, n1_id).await.status, "pending");
        make_due(&env.ctx, n1_id).await;
        run_worker(&env.ctx, n1_id).await;
        assert_eq!(email(&env.ctx, n1_id).await.status, "sent");
        assert_eq!(
            int(
                &env.ctx,
                &format!("SELECT count(*) FROM event_tickets WHERE participation_id = {}", p1.id)
            )
            .await,
            1,
            "SMTP retry never mints a second ticket"
        );
        let retry_msgs = &env.smtp.messages()[before_msgs..];
        assert_eq!(retry_msgs.len(), 2);
        let ex0 = crate::support::extract_inline_qr_mime(retry_msgs[0].data.as_bytes());
        let ex1 = crate::support::extract_inline_qr_mime(retry_msgs[1].data.as_bytes());
        assert_eq!(ex0.qr_payload, format_qr_payload(&ticket_1.ticket_code));
        assert_eq!(ex0.png_bytes, ex1.png_bytes);

        // 2. Rejected application never receives QR, CID, or Ticket ID.
        let (p_rej, _, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_rej, Role::User),
            &ev_pid,
            "Rejected application test reason",
        )
        .await
        .unwrap();
        let before_rej = env.smtp.messages().len();
        participation::reject(&env.ctx, &admin, &p_rej.pid.to_string(), "nope")
            .await
            .unwrap();
        let rej_msgs = &env.smtp.messages()[before_rej..];
        assert_eq!(rej_msgs.len(), 1);
        let rej_parsed = mailparse::parse_mail(rej_msgs[0].data.as_bytes()).unwrap();
        assert_eq!(rej_parsed.ctype.mimetype, "multipart/alternative");
        assert!(
            rej_parsed.subparts.iter().all(|p| p.ctype.mimetype != "multipart/related"),
            "rejected emails must not contain multipart/related inline QR images"
        );
        assert!(!rej_msgs[0].data.contains("Ticket ID"));
        assert!(!rej_msgs[0].data.contains("cid:"));

        // Helper: enqueue approved notification in DB WITHOUT running SMTP yet (by approving, then resetting/inspecting or calling recheck via raw row).
        // 3. Synthetic missing event_tickets row triggers invariant violation without sending email or creating ticket.
        let (p_miss, app_miss, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_miss, Role::User),
            &ev_pid,
            "Missing ticket invariant check",
        )
        .await
        .unwrap();
        sql(
            &env.ctx,
            &format!("UPDATE event_participations SET status = 'registered' WHERE id = {}", p_miss.id),
        )
        .await;
        sql(
            &env.ctx,
            &format!(
                "UPDATE attendee_applications SET reviewed_by = {}, reviewed_at = now() WHERE id = {}",
                admin_user.id, app_miss.id
            ),
        )
        .await;
        let miss_notif_id = int(
            &env.ctx,
            &format!(
                "{} RETURNING id",
                email_notification_insert_sql(
                    u_miss.id,
                    &[
                        ("notification_type", "'attendee_application_reviewed'"),
                        (
                            "event_id",
                            &int(&env.ctx, &format!("SELECT id FROM events WHERE pid = '{}'::uuid", ev_pid))
                                .await
                                .to_string()
                        ),
                        (
                            "dedupe_key",
                            &format!("'attendee_application_reviewed:{}:approved'", app_miss.id)
                        ),
                    ]
                )
            ),
        )
        .await;
        let smtp_before_miss = env.smtp.messages().len();
        run_worker(&env.ctx, miss_notif_id).await;
        let miss_after = email(&env.ctx, miss_notif_id).await;
        assert_eq!(miss_after.status, "failed");
        assert_eq!(
            miss_after.last_error_code.as_deref(),
            Some("missing_event_ticket")
        );
        assert_eq!(env.smtp.messages().len(), smtp_before_miss, "must never send un-ticketed email");
        assert!(
            TicketModel::find_by_participation_id(&env.ctx.db, p_miss.id)
                .await
                .unwrap()
                .is_none(),
            "worker must never mint tickets"
        );

        // 4. Revoked via real service after approval, before worker delivers -> skipped cleanly with zero QR sent.
        let (p_rev, app_rev, _) = participation::apply(
            &env.ctx,
            &actor_from(&u_rev, Role::User),
            &ev_pid,
            "Revoked participation test check",
        )
        .await
        .unwrap();
        participation::approve(&env.ctx, &admin, &p_rev.pid.to_string(), None)
            .await
            .unwrap();
        let rev_notif_id = int(
            &env.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'attendee_application_reviewed:{}:approved'",
                app_rev.id
            ),
        )
        .await;
        participation::revoke(
            &env.ctx,
            &admin,
            &p_rev.pid.to_string(),
            "Revoked before queued approval send",
        )
        .await
        .unwrap();
        // Reset approval row to pending so we can observe the worker recheck skipping it.
        sql(
            &env.ctx,
            &format!(
                "UPDATE email_notifications \
                 SET status = 'pending', sent_at = NULL, skipped_reason = NULL, attempts = 0 \
                 WHERE id = {rev_notif_id}"
            ),
        )
        .await;
        let smtp_before_rev = env.smtp.messages().len();
        run_worker(&env.ctx, rev_notif_id).await;
        assert_eq!(email(&env.ctx, rev_notif_id).await.status, "skipped");
        assert_eq!(env.smtp.messages().len(), smtp_before_rev);

        // 5. Event ended before SMTP -> skipped with `event_ended`.
        let ev_ended_pid = insert_event(
            &env.ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'Ended Event'"),
                ("starts_at", "now() - interval '4 hours'"),
                ("ends_at", "now() - interval '10 minutes'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ended_ev_id =
            int(&env.ctx, &format!("SELECT id FROM events WHERE pid = '{}'::uuid", ev_ended_pid)).await;
        let p_end_id = int(
            &env.ctx,
            &format!(
                "{} RETURNING id",
                registration_insert_sql(
                    ended_ev_id,
                    u_end.id,
                    &[("status", "'registered'")]
                )
            ),
        )
        .await;
        let app_end_id = int(
            &env.ctx,
            &format!(
                "INSERT INTO attendee_applications (pid, participation_id, reason, reviewed_by, reviewed_at) \
                 VALUES (gen_random_uuid(), {p_end_id}, 'Event ended check reason', {}, now()) RETURNING id",
                admin_user.id
            ),
        )
        .await;
        let end_notif_id = int(
            &env.ctx,
            &format!(
                "{} RETURNING id",
                email_notification_insert_sql(
                    u_end.id,
                    &[
                        ("notification_type", "'attendee_application_reviewed'"),
                        ("event_id", &ended_ev_id.to_string()),
                        (
                            "dedupe_key",
                            &format!("'attendee_application_reviewed:{}:approved'", app_end_id)
                        ),
                    ]
                )
            ),
        )
        .await;
        let smtp_before_end = env.smtp.messages().len();
        run_worker(&env.ctx, end_notif_id).await;
        let end_after = email(&env.ctx, end_notif_id).await;
        assert_eq!(end_after.status, "skipped");
        assert_eq!(end_after.skipped_reason.as_deref(), Some("event_ended"));
        assert_eq!(env.smtp.messages().len(), smtp_before_end);
    })
    .await;
}
