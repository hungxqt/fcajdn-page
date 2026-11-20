//! v1.7 waiting-list and speaker-fallback notifications (design 10.18, D13): the three outbox
//! insert functions, single-recipient dispatch, the `v1.6` ownership policy at dispatch and at
//! recheck, the recheck skip reasons, rendering (privacy, escaping, the "not a seat" sentence) and
//! delivery through `SendEmailNotificationWorker`.
//!
//! Conventions:
//!
//! * Rows are seeded with raw SQL: the WS3 service functions that create waitlisted rows and
//!   fallbacks are not what is under test here.
//! * Dispatch runs with `queue_down`, so no email worker runs as a side effect and the email row
//!   stays `pending`; the recheck is then called directly on that row (`prepare`).
//! * Every test has a total timeout (`within`).

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    models::_entities::{email_notifications, outbox_events, users},
    services::{
        email_notifications::{self as svc, Claimed, Prepared},
        email_ownership_policies::{self, PolicyPatch},
        outbox,
    },
    settings::AppSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, boot::BootResult, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;

use super::{
    auth_email::with_smtp,
    outbox::{int, outbox_row, perform, queue_down, sql, within},
};
use crate::support::{
    create_admin, create_manual_verified_user, create_user,
    fake_smtp::{FakeSmtp, Reply},
    insert_event, registration_insert_sql, row, TEST_PASSWORD,
};

/// (tag, event status, extra event columns, fallback outcome reason).
type EventCase<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);

/// Text that must never reach a rendered mail: it sits in every private column the seeds fill.
const MARKER: &str = "PRIVATE-MARKER-7f3a9c";
const ONLINE_URL: &str = "https://meet.example.test/PRIVATE-MARKER-7f3a9c";

const FALLBACK_SENTENCE: &str = "Đơn này được tạo tự động từ lựa chọn dự phòng trong đơn trình bày của bạn sau khi đơn trình bày không được chọn.";
const PROMOTED_SENTENCE: &str = "đang chờ Admin xét duyệt, chưa phải vé/suất chính thức";

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

struct World {
    ctx: AppContext,
    admin: users::Model,
    event_id: i64,
    _boot: BootResult,
}

/// A booted app, an admin and one published event whose private `online_url` carries `MARKER`.
async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "wl-admin@wl.test").await;
    let event_pid = insert_event(
        &ctx,
        admin.id,
        "published",
        &[
            ("title", "'Rust Waitlist Night'"),
            ("location_type", "'hybrid'"),
            ("online_url", &format!("'{ONLINE_URL}'")),
        ],
    )
    .await;
    let event_id = row(&ctx, &event_pid).await.id;
    World {
        ctx,
        admin,
        event_id,
        _boot: boot,
    }
}

async fn text(ctx: &AppContext, statement: &str) -> String {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .unwrap_or_else(|| panic!("{statement}: no row"))
        .try_get_by_index::<String>(0)
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
}

async fn ids(ctx: &AppContext, statement: &str) -> Vec<i64> {
    ctx.db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .iter()
        .map(|r| r.try_get_by_index::<i64>(0).unwrap())
        .collect()
}

/// What an `attendee_applications` seed row looks like.
#[derive(Clone, Copy)]
struct App_ {
    /// `event_participations.status`.
    status: &'static str,
    waitlisted: bool,
    promoted: bool,
    /// `Some(submission id)`: `source_type = 'speaker_fallback'`.
    fallback_submission: Option<i64>,
}

const WAITLISTED: App_ = App_ {
    status: "waitlisted",
    waitlisted: true,
    promoted: false,
    fallback_submission: None,
};
const PROMOTED: App_ = App_ {
    status: "pending",
    waitlisted: true,
    promoted: true,
    fallback_submission: None,
};
const PENDING_DIRECT: App_ = App_ {
    status: "pending",
    waitlisted: false,
    promoted: false,
    fallback_submission: None,
};

/// An attendee participation and its application; every private column carries `MARKER`.
/// Returns the application id.
async fn seed_application(w: &World, event_id: i64, user_id: i64, spec: App_) -> i64 {
    let status = format!("'{}'", spec.status);
    let participation_id = int(
        &w.ctx,
        &format!(
            "{} RETURNING id",
            registration_insert_sql(event_id, user_id, &[("status", status.as_str())])
        ),
    )
    .await;
    let waitlisted_at = if spec.waitlisted { "now()" } else { "NULL" };
    let promoted_at = if spec.promoted { "now()" } else { "NULL" };
    let promoted_by = if spec.promoted {
        w.admin.id.to_string()
    } else {
        "NULL".to_string()
    };
    let override_reason = if spec.promoted {
        format!("'OVERRIDE {MARKER}'")
    } else {
        "NULL".to_string()
    };
    let promotion_mode = if spec.promoted {
        "'admin_override'"
    } else {
        "NULL"
    };
    let (source_type, source_submission) = match spec.fallback_submission {
        Some(id) => ("'speaker_fallback'", id.to_string()),
        None => ("'direct'", "NULL".to_string()),
    };
    int(
        &w.ctx,
        &format!(
            "INSERT INTO attendee_applications \
             (pid, participation_id, reason, reviewed_by, reviewed_at, review_note, source_type, \
              source_speaker_submission_id, waitlisted_at, promoted_at, promoted_by, \
              promotion_override_reason, promotion_mode) \
             VALUES (gen_random_uuid(), {participation_id}, 'REASON {MARKER} reason', {admin}, \
                     now(), 'NOTE {MARKER}', {source_type}, {source_submission}, {waitlisted_at}, \
                     {promoted_at}, {promoted_by}, {override_reason}, {promotion_mode}) RETURNING id",
            admin = w.admin.id
        ),
    )
    .await
}

struct Fallback {
    submission_id: i64,
    submission_pid: String,
    fallback_id: i64,
}

/// A rejected speaker participation + submission and its fallback row. `outcome`: `Some(reason)`
/// seeds an `unavailable` fallback, `None` a `requested` one.
async fn seed_fallback(w: &World, event_id: i64, user_id: i64, outcome: Option<&str>) -> Fallback {
    let participation_id = int(
        &w.ctx,
        &format!(
            "{} RETURNING id",
            registration_insert_sql(
                event_id,
                user_id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", "'rejected'")
                ]
            )
        ),
    )
    .await;
    let submission_id = int(
        &w.ctx,
        &format!(
            "INSERT INTO speaker_submissions (pid, participation_id, topic_title) \
             VALUES (gen_random_uuid(), {participation_id}, 'Async Rust') RETURNING id"
        ),
    )
    .await;
    let submission_pid = text(
        &w.ctx,
        &format!("SELECT pid::text FROM speaker_submissions WHERE id = {submission_id}"),
    )
    .await;
    let (status, reason, resolved) = match outcome {
        Some(reason) => ("unavailable", format!("'{reason}'"), "now()"),
        None => ("requested", "NULL".to_string(), "NULL"),
    };
    let fallback_id = int(
        &w.ctx,
        &format!(
            "INSERT INTO speaker_submission_fallbacks \
             (pid, submission_id, attendee_reason, intent_status, outcome_reason, resolved_at) \
             VALUES (gen_random_uuid(), {submission_id}, 'FALLBACK {MARKER} reason', '{status}', \
                     {reason}, {resolved}) RETURNING id"
        ),
    )
    .await;
    Fallback {
        submission_id,
        submission_pid,
        fallback_id,
    }
}

async fn user(w: &World, tag: &str) -> users::Model {
    create_user(&w.ctx, &format!("{tag}@wl.test"), TEST_PASSWORD, true).await
}

/// Dispatch one outbox row without running the email worker; the ids of the email rows it made.
async fn dispatch(ctx: &AppContext, outbox_id: i64) -> Vec<i64> {
    perform(&queue_down(ctx), outbox_id).await;
    ids(
        ctx,
        &format!(
            "SELECT id FROM email_notifications WHERE outbox_event_id = {outbox_id} ORDER BY id"
        ),
    )
    .await
}

/// Put a processed outbox row back to `pending` (a retry after a lost result).
async fn requeue(ctx: &AppContext, outbox_id: i64) {
    sql(
        ctx,
        &format!(
            "UPDATE outbox_events SET status = 'pending', attempts = 0, processed_at = NULL, \
             available_at = now(), queued_at = NULL, lease_token = NULL, lease_expires_at = NULL \
             WHERE id = {outbox_id}"
        ),
    )
    .await;
}

async fn email_row(ctx: &AppContext, id: i64) -> email_notifications::Model {
    email_notifications::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("email row")
}

/// Recheck and render the row as the worker would, without claiming it (so a test can call it
/// again after changing the data).
async fn prepare(ctx: &AppContext, email_id: i64) -> Prepared {
    let row = email_row(ctx, email_id).await;
    let claimed = Claimed {
        id: row.id,
        pid: row.pid,
        user_id: row.user_id,
        event_id: row.event_id,
        attempts: 1,
        message_id: None,
        send_started_at: None,
    };
    let settings = AppSettings::get(ctx).unwrap();
    svc::recheck_and_render(&ctx.db, &settings, &claimed)
        .await
        .unwrap()
}

/// The rendered mail of `email_id`; panics unless the recheck passes.
async fn ready(ctx: &AppContext, email_id: i64) -> loco_rs::mailer::Email {
    match prepare(ctx, email_id).await {
        Prepared::Ready(mail) => {
            assert!(mail.extra_headers.is_empty());
            mail.email
        }
        other => panic!("expected a mail to send, got {other:?}"),
    }
}

fn assert_skip(prepared: &Prepared, reason: &str) {
    match prepared {
        Prepared::Skip(got) => assert_eq!(*got, reason),
        other => panic!("expected skip {reason}, got {other:?}"),
    }
}

async fn joined_outbox(ctx: &AppContext, application_id: i64, source: &str) -> i64 {
    outbox::insert_waitlist_joined(&ctx.db, application_id, source)
        .await
        .unwrap()
        .expect("outbox row")
}

async fn promoted_outbox(ctx: &AppContext, application_id: i64) -> i64 {
    outbox::insert_waitlist_promoted(&ctx.db, application_id, "auto_fifo")
        .await
        .unwrap()
        .expect("outbox row")
}

async fn unavailable_outbox(ctx: &AppContext, fallback_id: i64, reason: &str) -> i64 {
    outbox::insert_speaker_fallback_unavailable(&ctx.db, fallback_id, reason)
        .await
        .unwrap()
        .expect("outbox row")
}

fn admin_actor(admin: &users::Model) -> Actor {
    Actor {
        id: admin.id,
        pid: admin.pid,
        role: Role::Admin,
        status: AccountStatus::Active,
    }
}

async fn set_event_emails_policy(w: &World, required: bool) {
    let admin = users_reload(w).await;
    email_ownership_policies::update_admin_settings(
        &w.ctx,
        &admin_actor(&admin),
        admin.token_version,
        PolicyPatch {
            require_email_ownership_for_password_reset: None,
            require_email_ownership_for_event_emails: Some(required),
            require_mfa_for_admins: None,
        },
    )
    .await
    .unwrap();
}

async fn users_reload(w: &World) -> users::Model {
    crate::support::reload(&w.ctx, w.admin.id).await
}

// ---------------------------------------------------------------------------------------------
// outbox insert functions
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn insert_functions_write_the_design_payload_and_are_idempotent() {
    within(async {
        let w = world().await;
        let u = user(&w, "ins").await;
        let app_id = seed_application(&w, w.event_id, u.id, WAITLISTED).await;
        let fb = seed_fallback(&w, w.event_id, user(&w, "ins-sp").await.id, Some("event_started"))
            .await;

        let joined = joined_outbox(&w.ctx, app_id, "speaker_fallback").await;
        let promoted = promoted_outbox(&w.ctx, app_id).await;
        let unavailable = unavailable_outbox(&w.ctx, fb.fallback_id, "event_started").await;

        let cases = [
            (
                joined,
                "waitlist.joined",
                "attendee_application",
                app_id,
                format!("waitlist_joined:{app_id}"),
                serde_json::json!({"application_id": app_id, "source_type": "speaker_fallback"}),
            ),
            (
                promoted,
                "waitlist.promoted",
                "attendee_application",
                app_id,
                format!("waitlist_promoted:{app_id}"),
                serde_json::json!({"application_id": app_id, "promoted_mode": "auto_fifo"}),
            ),
            (
                unavailable,
                "speaker_fallback.unavailable",
                "speaker_submission_fallback",
                fb.fallback_id,
                format!("speaker_fallback_unavailable:{}", fb.fallback_id),
                serde_json::json!({"fallback_id": fb.fallback_id, "outcome_reason": "event_started"}),
            ),
        ];
        for (id, event_type, aggregate_type, aggregate_id, dedupe_key, payload) in cases {
            let row: outbox_events::Model = outbox_row(&w.ctx, id).await;
            assert_eq!(row.event_type, event_type);
            assert_eq!(row.aggregate_type, aggregate_type);
            assert_eq!(row.aggregate_id, aggregate_id);
            assert_eq!(row.dedupe_key, dedupe_key);
            assert_eq!(row.payload, payload, "{event_type}");
            assert_eq!(row.status, "pending");
        }

        // The same dedupe key inserts nothing (and does not fail the caller's transaction).
        assert_eq!(
            outbox::insert_waitlist_joined(&w.ctx.db, app_id, "direct")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            outbox::insert_waitlist_promoted(&w.ctx.db, app_id, "admin_override")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            outbox::insert_speaker_fallback_unavailable(&w.ctx.db, fb.fallback_id, "event_started")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            int(&w.ctx, "SELECT count(*) FROM outbox_events").await,
            3,
            "no duplicate rows"
        );
        // The first payload stays as written.
        assert_eq!(
            outbox_row(&w.ctx, promoted).await.payload["promoted_mode"],
            "auto_fifo"
        );
        assert!(outbox::is_known_event_type("waitlist.joined"));
        assert!(outbox::is_known_event_type("waitlist.promoted"));
        assert!(outbox::is_known_event_type("speaker_fallback.unavailable"));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// dispatch
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn dispatch_creates_exactly_one_email_per_outbox_row_and_redispatch_is_idempotent() {
    within(async {
        let w = world().await;
        let (u1, u2, u3) = (
            user(&w, "d-joined").await,
            user(&w, "d-promoted").await,
            user(&w, "d-unavail").await,
        );
        let a1 = seed_application(&w, w.event_id, u1.id, WAITLISTED).await;
        let a2 = seed_application(&w, w.event_id, u2.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, u3.id, Some("active_conflict")).await;

        let cases = [
            (
                joined_outbox(&w.ctx, a1, "direct").await,
                &u1,
                "waitlist_joined",
                format!("waitlist_joined:{a1}"),
            ),
            (
                promoted_outbox(&w.ctx, a2).await,
                &u2,
                "waitlist_promoted",
                format!("waitlist_promoted:{a2}"),
            ),
            (
                unavailable_outbox(&w.ctx, fb.fallback_id, "active_conflict").await,
                &u3,
                "speaker_fallback_unavailable",
                format!("speaker_fallback_unavailable:{}", fb.fallback_id),
            ),
        ];
        for (outbox_id, recipient, notification_type, dedupe_key) in &cases {
            let emails = dispatch(&w.ctx, *outbox_id).await;
            assert_eq!(emails.len(), 1, "{notification_type}");
            let email = email_row(&w.ctx, emails[0]).await;
            assert_eq!(email.notification_type, *notification_type);
            assert_eq!(email.dedupe_key, *dedupe_key);
            assert_eq!(email.user_id, recipient.id);
            assert_eq!(email.event_id, Some(w.event_id));
            assert_eq!(email.outbox_event_id, Some(*outbox_id));
            assert_eq!(email.recipient_email, recipient.email);
            assert_eq!(email.status, "pending");

            let row = outbox_row(&w.ctx, *outbox_id).await;
            assert_eq!(row.status, "processed");
            assert_eq!(row.recipients_created, 1);
            assert_eq!(
                row.fanout_cursor, 0,
                "no fan-out cursor for a single recipient"
            );
        }

        // A retry of the same outbox rows (the result write was lost) creates nothing new.
        for (outbox_id, _, notification_type, dedupe_key) in &cases {
            requeue(&w.ctx, *outbox_id).await;
            let emails = dispatch(&w.ctx, *outbox_id).await;
            assert_eq!(emails.len(), 1, "{notification_type}: still one email row");
            let row = outbox_row(&w.ctx, *outbox_id).await;
            assert_eq!(row.status, "processed");
            assert_eq!(row.recipients_created, 1, "the retry inserted no row");
            assert_eq!(
                int(
                    &w.ctx,
                    &format!(
                        "SELECT count(*) FROM email_notifications WHERE dedupe_key = '{dedupe_key}'"
                    )
                )
                .await,
                1
            );
        }
        assert_eq!(
            int(&w.ctx, "SELECT count(*) FROM email_notifications").await,
            3
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn ownership_policy_on_blocks_unproven_recipients_at_dispatch_and_at_recheck() {
    within(async {
        let w = world().await;
        let policy = email_ownership_policies::load_effective_policy(&w.ctx.db)
            .await
            .unwrap();
        assert!(
            policy.require_email_ownership_for_event_emails,
            "the default policy requires proven ownership"
        );

        let m1 = create_manual_verified_user(&w.ctx, "wl-man1@wl.test", TEST_PASSWORD).await;
        let m2 = create_manual_verified_user(&w.ctx, "wl-man2@wl.test", TEST_PASSWORD).await;
        let m3 = create_manual_verified_user(&w.ctx, "wl-man3@wl.test", TEST_PASSWORD).await;
        let a1 = seed_application(&w, w.event_id, m1.id, WAITLISTED).await;
        let a2 = seed_application(&w, w.event_id, m2.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, m3.id, Some("event_started")).await;
        let outboxes = [
            joined_outbox(&w.ctx, a1, "direct").await,
            promoted_outbox(&w.ctx, a2).await,
            unavailable_outbox(&w.ctx, fb.fallback_id, "event_started").await,
        ];

        // 1. Dispatch: the row is processed, but no email row exists for an unproven recipient.
        for id in outboxes {
            assert!(dispatch(&w.ctx, id).await.is_empty());
            let row = outbox_row(&w.ctx, id).await;
            assert_eq!(
                (row.status.as_str(), row.recipients_created),
                ("processed", 0)
            );
        }
        assert_eq!(
            int(&w.ctx, "SELECT count(*) FROM email_notifications").await,
            0
        );

        // 2. Policy OFF: the same rows, retried, now create their email.
        set_event_emails_policy(&w, false).await;
        let mut emails = Vec::new();
        for id in outboxes {
            requeue(&w.ctx, id).await;
            let made = dispatch(&w.ctx, id).await;
            assert_eq!(
                made.len(),
                1,
                "policy off lets the unproven recipient through"
            );
            emails.push(made[0]);
        }
        for id in &emails {
            assert!(matches!(prepare(&w.ctx, *id).await, Prepared::Ready(_)));
        }

        // 3. Policy back ON before the send: the recheck skips them.
        set_event_emails_policy(&w, true).await;
        for id in &emails {
            assert_skip(&prepare(&w.ctx, *id).await, "email_ownership_unproven");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// recheck
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn recheck_skips_when_the_application_or_fallback_state_changed() {
    within(async {
        let w = world().await;
        let (u1, u2, u3, u4, u5) = (
            user(&w, "r-joined").await,
            user(&w, "r-promoted-reg").await,
            user(&w, "r-promoted-null").await,
            user(&w, "r-unavail").await,
            user(&w, "r-event").await,
        );
        let joined = seed_application(&w, w.event_id, u1.id, WAITLISTED).await;
        let promoted_registered = seed_application(&w, w.event_id, u2.id, PROMOTED).await;
        let promoted_unmarked = seed_application(&w, w.event_id, u3.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, u4.id, Some("event_started")).await;
        let event_case = seed_application(&w, w.event_id, u5.id, WAITLISTED).await;

        let e_joined = dispatch(&w.ctx, joined_outbox(&w.ctx, joined, "direct").await).await[0];
        let e_reg = dispatch(&w.ctx, promoted_outbox(&w.ctx, promoted_registered).await).await[0];
        let e_unmarked = dispatch(&w.ctx, promoted_outbox(&w.ctx, promoted_unmarked).await).await[0];
        let e_fb = dispatch(
            &w.ctx,
            unavailable_outbox(&w.ctx, fb.fallback_id, "event_started").await,
        )
        .await[0];
        let e_event = dispatch(&w.ctx, joined_outbox(&w.ctx, event_case, "direct").await).await[0];

        // Each passes while its expected state holds.
        for id in [e_joined, e_reg, e_unmarked, e_fb, e_event] {
            assert!(matches!(prepare(&w.ctx, id).await, Prepared::Ready(_)), "{id}");
        }

        // waitlist_joined: no longer waitlisted (it was promoted to pending).
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_participations SET status = 'pending' WHERE id = \
                 (SELECT participation_id FROM attendee_applications WHERE id = {joined})"
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, e_joined).await, "application_status_changed");

        // waitlist_promoted: approved since (status changed) ...
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_participations SET status = 'registered', capacity_source = 'general' WHERE id = \
                 (SELECT participation_id FROM attendee_applications WHERE id = {promoted_registered})"
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, e_reg).await, "application_status_changed");
        // ... or pending without a promotion (promoted_at must be set).
        sql(
            &w.ctx,
            &format!(
                "UPDATE attendee_applications SET promoted_by = NULL, \
                 promotion_override_reason = NULL, promotion_mode = NULL, promoted_at = NULL WHERE id = {promoted_unmarked}"
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, e_unmarked).await, "application_status_changed");

        // speaker_fallback_unavailable: the fallback is no longer unavailable.
        sql(
            &w.ctx,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'requested', \
                 outcome_reason = NULL, resolved_at = NULL WHERE id = {}",
                fb.fallback_id
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, e_fb).await, "fallback_status_changed");

        // Attendee mails still need a published event.
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
                 cancellation_reason = 'cancelled' WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, e_event).await, "event_not_published");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unavailable_mail_is_not_skipped_for_a_started_cancelled_or_completed_event() {
    within(async {
        let w = world().await;
        let cases: [EventCase; 3] = [
            (
                "started",
                "published",
                &[
                    ("title", "'Started Event'"),
                    ("starts_at", "now() - interval '1 hour'"),
                    ("ends_at", "now() + interval '1 hour'"),
                ],
                "event_started",
            ),
            (
                "cancelled",
                "cancelled",
                &[("title", "'Cancelled Event'")],
                "event_cancelled",
            ),
            (
                "completed",
                "completed",
                &[("title", "'Completed Event'")],
                "event_completed",
            ),
        ];
        for (tag, status, extra, reason) in cases {
            let event_pid = insert_event(&w.ctx, w.admin.id, status, extra).await;
            let event_id = row(&w.ctx, &event_pid).await.id;
            let u = user(&w, &format!("u-{tag}")).await;
            let fb = seed_fallback(&w, event_id, u.id, Some(reason)).await;
            let emails = dispatch(
                &w.ctx,
                unavailable_outbox(&w.ctx, fb.fallback_id, reason).await,
            )
            .await;
            assert_eq!(
                emails.len(),
                1,
                "{tag}: dispatch has no event-status filter"
            );

            let mail = ready(&w.ctx, emails[0]).await;
            let title = format!("{} Event", tag[..1].to_uppercase() + &tag[1..]);
            assert!(mail.subject.contains(&title), "{tag}: {}", mail.subject);
            let label =
                event_platform::mailers::event_notifications::fallback_outcome_label(reason);
            assert!(mail.text.contains(label), "{tag}: {}", mail.text);
            assert!(mail.html.contains(label), "{tag}: {}", mail.html);
        }

        // The same cancelled event does skip a waitlist mail (it needs a published event).
        let event_pid = insert_event(&w.ctx, w.admin.id, "cancelled", &[]).await;
        let event_id = row(&w.ctx, &event_pid).await.id;
        let u = user(&w, "u-wl-cancelled").await;
        let app = seed_application(&w, event_id, u.id, WAITLISTED).await;
        let email = dispatch(&w.ctx, joined_outbox(&w.ctx, app, "direct").await).await[0];
        assert_skip(&prepare(&w.ctx, email).await, "event_not_published");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// rendering
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn rendered_mails_carry_the_required_sentences_links_and_no_private_text() {
    within(async {
        let w = world().await;
        let settings = AppSettings::get(&w.ctx).unwrap();
        let frontend = settings.frontend_url.trim_end_matches('/').to_string();
        let (u1, u2, u3, u4) = (
            user(&w, "p-joined").await,
            user(&w, "p-promoted").await,
            user(&w, "p-unavail").await,
            user(&w, "p-received").await,
        );
        let joined = seed_application(&w, w.event_id, u1.id, WAITLISTED).await;
        let promoted = seed_application(&w, w.event_id, u2.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, u3.id, Some("application_limit_reached")).await;
        // A fallback-origin application of a fourth user, for the `received` mail.
        let fb_received = seed_fallback(&w, w.event_id, u4.id, None).await;
        let received = seed_application(
            &w,
            w.event_id,
            u4.id,
            App_ {
                fallback_submission: Some(fb_received.submission_id),
                ..PENDING_DIRECT
            },
        )
        .await;

        let e_joined = dispatch(&w.ctx, joined_outbox(&w.ctx, joined, "direct").await).await[0];
        let e_promoted = dispatch(&w.ctx, promoted_outbox(&w.ctx, promoted).await).await[0];
        let e_unavail = dispatch(
            &w.ctx,
            unavailable_outbox(&w.ctx, fb.fallback_id, "application_limit_reached").await,
        )
        .await[0];
        let received_outbox = outbox::insert_attendee_application_received(&w.ctx.db, received)
            .await
            .unwrap()
            .unwrap();
        let e_received = dispatch(&w.ctx, received_outbox).await[0];

        let mails = [
            ("joined", ready(&w.ctx, e_joined).await),
            ("promoted", ready(&w.ctx, e_promoted).await),
            ("unavailable", ready(&w.ctx, e_unavail).await),
            ("received", ready(&w.ctx, e_received).await),
        ];
        for (name, mail) in &mails {
            for (part, body) in [
                ("subject", &mail.subject),
                ("text", &mail.text),
                ("html", &mail.html),
            ] {
                assert!(
                    !body.contains(MARKER),
                    "{name} {part} leaks private text: {body}"
                );
                assert!(!body.contains("meet.example.test"), "{name} {part}: {body}");
                assert!(!body.contains("online_url"), "{name} {part}: {body}");
                assert!(
                    !body.to_lowercase().contains("unsubscribe"),
                    "{name} {part}"
                );
            }
            assert!(mail.subject.contains("Rust Waitlist Night"), "{name}");
        }

        let by = |name: &str| &mails.iter().find(|(n, _)| *n == name).unwrap().1;
        let participations = format!("{frontend}/me/participations");
        let submission = format!("{frontend}/me/submissions/{}", fb.submission_pid);

        let joined_mail = by("joined");
        for body in [&joined_mail.text, &joined_mail.html] {
            assert!(body.contains("không đảm bảo"), "{body}");
            assert!(body.contains("chưa có suất nào được giữ"), "{body}");
            assert!(body.contains(&participations), "{body}");
            assert!(!body.contains("lựa chọn dự phòng"), "direct source: {body}");
        }

        let promoted_mail = by("promoted");
        for body in [&promoted_mail.text, &promoted_mail.html] {
            assert!(body.contains(PROMOTED_SENTENCE), "{body}");
            assert!(body.contains("không giữ chỗ"), "{body}");
            assert!(body.contains(&participations), "{body}");
        }

        let unavailable_mail = by("unavailable");
        for body in [&unavailable_mail.text, &unavailable_mail.html] {
            assert!(
                body.contains("bạn đã đạt giới hạn số đơn đăng ký tham dự"),
                "{body}"
            );
            assert!(body.contains(&submission), "{body}");
        }
        assert!(!unavailable_mail.text.contains(&participations));

        let received_mail = by("received");
        for body in [&received_mail.text, &received_mail.html] {
            assert!(body.contains(FALLBACK_SENTENCE), "{body}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_received_fallback_sentence_appears_only_for_a_speaker_fallback_source() {
    within(async {
        let w = world().await;
        let (direct_user, fb_user) = (user(&w, "s-direct").await, user(&w, "s-fb").await);
        let direct = seed_application(&w, w.event_id, direct_user.id, PENDING_DIRECT).await;
        let fb = seed_fallback(&w, w.event_id, fb_user.id, None).await;
        let from_fallback = seed_application(
            &w,
            w.event_id,
            fb_user.id,
            App_ {
                fallback_submission: Some(fb.submission_id),
                ..PENDING_DIRECT
            },
        )
        .await;
        // The same application that joined the waiting list first: its `waitlist_joined` mail
        // names the fallback origin too.
        let waitlisted_fb_user = user(&w, "s-fb-wl").await;
        let fb2 = seed_fallback(&w, w.event_id, waitlisted_fb_user.id, None).await;
        let waitlisted_from_fallback = seed_application(
            &w,
            w.event_id,
            waitlisted_fb_user.id,
            App_ {
                fallback_submission: Some(fb2.submission_id),
                ..WAITLISTED
            },
        )
        .await;

        let mut texts = Vec::new();
        for application_id in [direct, from_fallback] {
            let outbox_id = outbox::insert_attendee_application_received(&w.ctx.db, application_id)
                .await
                .unwrap()
                .unwrap();
            let email = dispatch(&w.ctx, outbox_id).await[0];
            texts.push(ready(&w.ctx, email).await);
        }
        assert!(!texts[0].text.contains(FALLBACK_SENTENCE));
        assert!(!texts[0].html.contains(FALLBACK_SENTENCE));
        assert!(texts[1].text.contains(FALLBACK_SENTENCE));
        assert!(texts[1].html.contains(FALLBACK_SENTENCE));

        let joined = dispatch(
            &w.ctx,
            joined_outbox(&w.ctx, waitlisted_from_fallback, "speaker_fallback").await,
        )
        .await[0];
        let mail = ready(&w.ctx, joined).await;
        assert!(mail.text.contains("lựa chọn dự phòng"), "{}", mail.text);
        assert!(mail.html.contains("lựa chọn dự phòng"), "{}", mail.html);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn html_escapes_the_recipient_name_and_event_title_in_every_new_mail() {
    within(async {
        let w = world().await;
        let (u1, u2, u3) = (
            user(&w, "x-joined").await,
            user(&w, "x-promoted").await,
            user(&w, "x-unavail").await,
        );
        let joined = seed_application(&w, w.event_id, u1.id, WAITLISTED).await;
        let promoted = seed_application(&w, w.event_id, u2.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, u3.id, Some("event_started")).await;
        let emails = [
            dispatch(&w.ctx, joined_outbox(&w.ctx, joined, "direct").await).await[0],
            dispatch(&w.ctx, promoted_outbox(&w.ctx, promoted).await).await[0],
            dispatch(
                &w.ctx,
                unavailable_outbox(&w.ctx, fb.fallback_id, "event_started").await,
            )
            .await[0],
        ];
        sql(
            &w.ctx,
            "UPDATE users SET name = '<b>Lan</b>' WHERE email LIKE 'x-%@wl.test'",
        )
        .await;
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET title = '<script>alert(1)</script>' WHERE id = {}",
                w.event_id
            ),
        )
        .await;

        for id in emails {
            let mail = ready(&w.ctx, id).await;
            assert!(!mail.html.contains("<script>"), "{}", mail.html);
            assert!(!mail.html.contains("<b>Lan"), "{}", mail.html);
            assert!(
                mail.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
                "{}",
                mail.html
            );
            assert!(
                mail.html.contains("&lt;b&gt;Lan&lt;/b&gt;"),
                "{}",
                mail.html
            );
            assert!(!mail.subject.contains(['\r', '\n']), "{}", mail.subject);
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// delivery
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn the_email_worker_delivers_each_new_mail_once() {
    within(async {
        let mut w = world().await;
        let smtp = FakeSmtp::start(
            "127.0.0.1:0",
            vec![Reply::Accept250, Reply::Accept250, Reply::Accept250],
        )
        .await;
        w.ctx = with_smtp(&w.ctx, "127.0.0.1", smtp.port());

        let (u1, u2, u3) = (
            user(&w, "m-joined").await,
            user(&w, "m-promoted").await,
            user(&w, "m-unavail").await,
        );
        let joined = seed_application(&w, w.event_id, u1.id, WAITLISTED).await;
        let promoted = seed_application(&w, w.event_id, u2.id, PROMOTED).await;
        let fb = seed_fallback(&w, w.event_id, u3.id, Some("event_started")).await;
        let outboxes = [
            joined_outbox(&w.ctx, joined, "direct").await,
            promoted_outbox(&w.ctx, promoted).await,
            unavailable_outbox(&w.ctx, fb.fallback_id, "event_started").await,
        ];
        let mut emails = Vec::new();
        for id in outboxes {
            emails.push(dispatch(&w.ctx, id).await[0]);
        }
        for id in &emails {
            // Running the worker twice sends once: the second run finds a terminal row.
            for _ in 0..2 {
                SendEmailNotificationWorker::build(&w.ctx)
                    .perform(SendEmailArgs {
                        email_notification_id: *id,
                    })
                    .await
                    .expect("worker returns Ok");
            }
            assert_eq!(email_row(&w.ctx, *id).await.status, "sent");
        }

        let messages = smtp.messages();
        assert_eq!(messages.len(), 3);
        for (message, recipient) in messages.iter().zip([&u1, &u2, &u3]) {
            assert!(
                message.rcpt.iter().any(|r| r.contains(&recipient.email)),
                "{:?}",
                message.rcpt
            );
            assert!(!message.decoded_text().contains(MARKER));
            assert!(!message.data.to_lowercase().contains("list-unsubscribe"));
        }
    })
    .await;
}
