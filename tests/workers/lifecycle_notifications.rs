//! Feature 1 worker & service integration tests:
//! `speaker_submission.received`, `speaker_submission.reviewed`, `event.cancelled`, and
//! `event.schedule_changed` outbox insertion, single-recipient & multi-batch participant fan-out,
//! pre-SMTP `recheck_and_render` skip matrices, privacy/redaction, and `v1.6` email ownership policy.

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    models::{
        _entities::{email_notifications, users},
        email_notifications::SpeakerReviewDecision,
    },
    services::{
        email_notifications::{self as svc, Claimed, Prepared},
        email_ownership_policies::{self, PolicyPatch},
        outbox,
    },
    settings::AppSettings,
};
use loco_rs::{app::AppContext, boot::BootResult, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;
use uuid::Uuid;

use super::outbox::{int, outbox_row, perform, queue_down, sql, tune, within};
use crate::support::{
    create_admin, create_manual_verified_user, create_user, insert_event, preference_insert_sql,
    registration_insert_sql, row, TEST_PASSWORD,
};

const MARKER: &str = "PRIVATE-LIFECYCLE-9b4e1a";
const ONLINE_URL: &str = "https://meet.example.test/PRIVATE-LIFECYCLE-9b4e1a";

struct World {
    ctx: AppContext,
    admin: users::Model,
    event_id: i64,
    event_pid: String,
    _boot: BootResult,
}

async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "lc-admin@lc.test").await;
    let event_pid = insert_event(
        &ctx,
        admin.id,
        "published",
        &[
            ("title", "'Rust Lifecycle Conf'"),
            ("location_type", "'hybrid'"),
            ("venue_name", "'Hall 1'"),
            ("venue_address", "'123 Le Loi'"),
            ("online_url", &format!("'{ONLINE_URL}'")),
            ("starts_at", "now() + interval '3 days'"),
            ("ends_at", "now() + interval '3 days 4 hours'"),
        ],
    )
    .await;
    let event_id = row(&ctx, &event_pid).await.id;
    World {
        ctx,
        admin,
        event_id,
        event_pid,
        _boot: boot,
    }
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

async fn seed_submission(w: &World, user_id: i64, status: &str, title: &str) -> (i64, i64) {
    let status_lit = format!("'{status}'");
    let cancelled_at = if status == "withdrawn" {
        "now()"
    } else {
        "NULL"
    };
    let part_id = int(
        &w.ctx,
        &format!(
            "{} RETURNING id",
            registration_insert_sql(
                w.event_id,
                user_id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", status_lit.as_str()),
                    ("cancelled_at", cancelled_at),
                ]
            )
        ),
    )
    .await;
    let reviewed_by = if matches!(status, "approved" | "rejected") {
        w.admin.id.to_string()
    } else {
        "NULL".to_string()
    };
    let reviewed_at = if matches!(status, "approved" | "rejected") {
        "now()"
    } else {
        "NULL"
    };
    let review_note = if status == "rejected" {
        "'REJECT-NOTE shared with the applicant'".to_string()
    } else if status == "approved" {
        format!("'APPROVE-NOTE {MARKER}'")
    } else {
        "NULL".to_string()
    };
    let sub_id = int(
        &w.ctx,
        &format!(
            "INSERT INTO speaker_submissions \
             (pid, participation_id, topic_title, notes_to_admin, reviewed_by, reviewed_at, review_note) \
             VALUES (gen_random_uuid(), {part_id}, '{title}', 'SPEAKER-NOTE {MARKER}', \
                     {reviewed_by}, {reviewed_at}, {review_note}) RETURNING id"
        ),
    )
    .await;
    if status == "approved" {
        sql(
            &w.ctx,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code, issued_at, created_at, updated_at) \
                 VALUES (gen_random_uuid(), {part_id}, upper(substr(replace(gen_random_uuid()::text, '-', ''), 1, 20)), now(), now(), now()) \
                 ON CONFLICT DO NOTHING"
            ),
        )
        .await;
    }
    (part_id, sub_id)
}

async fn seed_participation(w: &World, user_id: i64, ptype: &str, status: &str) -> i64 {
    let ptype_lit = format!("'{ptype}'");
    let status_lit = format!("'{status}'");
    let cancelled_at = if matches!(status, "cancelled" | "withdrawn") {
        "now()"
    } else {
        "NULL"
    };
    int(
        &w.ctx,
        &format!(
            "{} RETURNING id",
            registration_insert_sql(
                w.event_id,
                user_id,
                &[
                    ("participation_type", ptype_lit.as_str()),
                    ("status", status_lit.as_str()),
                    ("cancelled_at", cancelled_at),
                ]
            )
        ),
    )
    .await
}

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

async fn ready(ctx: &AppContext, email_id: i64) -> loco_rs::mailer::Email {
    match prepare(ctx, email_id).await {
        Prepared::Ready(mail) => {
            assert!(mail.extra_headers.is_empty());
            mail.email
        }
        other => panic!("expected Prepared::Ready, got {other:?}"),
    }
}

fn assert_skip(prepared: &Prepared, reason: &str) {
    match prepared {
        Prepared::Skip(got) => assert_eq!(*got, reason),
        other => panic!("expected skip {reason}, got {other:?}"),
    }
}

async fn set_event_emails_policy(w: &World, required: bool) {
    let admin = crate::support::reload(&w.ctx, w.admin.id).await;
    let actor = Actor {
        id: admin.id,
        pid: admin.pid,
        role: Role::Admin,
        status: AccountStatus::Active,
    };
    email_ownership_policies::update_admin_settings(
        &w.ctx,
        &actor,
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

#[tokio::test]
#[serial]
async fn speaker_submission_received_and_reviewed_idempotent_dispatch_recheck_and_redaction() {
    within(async {
        let w = world().await;
        let spk_pending = create_user(&w.ctx, "spk-pend@lc.test", TEST_PASSWORD, true).await;
        let spk_approved = create_user(&w.ctx, "spk-app@lc.test", TEST_PASSWORD, true).await;
        let spk_rejected = create_user(&w.ctx, "spk-rej@lc.test", TEST_PASSWORD, true).await;

        // Opt-out of marketing `event_published` to prove transactional bypass!
        for uid in [spk_pending.id, spk_approved.id, spk_rejected.id] {
            sql(
                &w.ctx,
                &preference_insert_sql(uid, &[("email_enabled", "false")]),
            )
            .await;
        }

        let (p_pend, sub_pend) = seed_submission(&w, spk_pending.id, "pending", "Zero-Copy Async").await;
        let (p_app, sub_app) = seed_submission(&w, spk_approved.id, "approved", "Pin & Unpin").await;
        let (_p_rej, sub_rej) = seed_submission(&w, spk_rejected.id, "rejected", "Unsafe FFI").await;

        let ob_rec = outbox::insert_speaker_submission_received(&w.ctx.db, sub_pend)
            .await
            .unwrap()
            .expect("received outbox");
        assert!(
            outbox::insert_speaker_submission_received(&w.ctx.db, sub_pend)
                .await
                .unwrap()
                .is_none(),
            "dedupe key prevents duplicate outbox row"
        );

        let ob_app = outbox::insert_speaker_submission_reviewed(
            &w.ctx.db,
            sub_app,
            SpeakerReviewDecision::Approved,
        )
        .await
        .unwrap()
        .expect("approved outbox");
        let ob_rej = outbox::insert_speaker_submission_reviewed(
            &w.ctx.db,
            sub_rej,
            SpeakerReviewDecision::Rejected,
        )
        .await
        .unwrap()
        .expect("rejected outbox");

        // Dispatch and retry idempotency: at most 1 email row per outbox row.
        for ob_id in [ob_rec, ob_app, ob_rej] {
            let first = dispatch(&w.ctx, ob_id).await;
            assert_eq!(first.len(), 1);
            requeue(&w.ctx, ob_id).await;
            let second = dispatch(&w.ctx, ob_id).await;
            assert_eq!(second, first, "re-dispatching must not duplicate email row");
        }

        let em_rec = dispatch(&w.ctx, ob_rec).await[0];
        let em_app = dispatch(&w.ctx, ob_app).await[0];
        let em_rej = dispatch(&w.ctx, ob_rej).await[0];

        // Render checks: no private MARKER (`online_url`, `notes_to_admin`, `review_note`) and no List-Unsubscribe.
        for (em_id, expected_snippet) in [
            (em_rec, "Zero-Copy Async"),
            (em_app, "has been approved"),
            (em_rej, "couldn't include your talk"),
        ] {
            let mail = ready(&w.ctx, em_id).await;
            assert!(mail.text.contains(expected_snippet), "{}", mail.text);
            if em_id == em_rej {
                assert!(mail.text.contains("REJECT-NOTE shared with the applicant"));
            }
            assert!(!mail.text.contains(MARKER), "leaked marker in text: {}", mail.text);
            assert!(!mail.html.contains(MARKER), "leaked marker in html: {}", mail.html);
            assert!(!mail.text.contains("unsubscribe"));
            assert!(!mail.html.contains("unsubscribe"));
        }

        // Stale-state skip matrix:
        // 1) `speaker_submission_received` skips with `submission_status_changed` once reviewed or withdrawn.
        for stale in ["approved", "rejected", "withdrawn"] {
            let cancelled_at = if stale == "withdrawn" { "now()" } else { "NULL" };
            sql(
                &w.ctx,
                &format!(
                    "UPDATE event_participations SET status = '{stale}', cancelled_at = {cancelled_at} WHERE id = {p_pend}"
                ),
            )
            .await;
            assert_skip(&prepare(&w.ctx, em_rec).await, "submission_status_changed");
        }

        // 2) `speaker_submission_reviewed (approved)` skips if speaker withdrew before SMTP.
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_participations SET status = 'withdrawn', cancelled_at = now() WHERE id = {p_app}"
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, em_app).await, "submission_status_changed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn event_cancelled_fans_out_across_batches_to_four_statuses_and_delivers_on_cancelled_event()
{
    within(async {
        let w = world().await;
        tune(&w.ctx, |n| n.fanout_batch_size = 2);

        let u_reg = create_user(&w.ctx, "c-reg@lc.test", TEST_PASSWORD, true).await;
        let u_app = create_user(&w.ctx, "c-app@lc.test", TEST_PASSWORD, true).await;
        let u_pend = create_user(&w.ctx, "c-pend@lc.test", TEST_PASSWORD, true).await;
        let u_canc = create_user(&w.ctx, "c-canc@lc.test", TEST_PASSWORD, true).await;
        let u_with = create_user(&w.ctx, "c-with@lc.test", TEST_PASSWORD, true).await;
        let u_rej = create_user(&w.ctx, "c-rej@lc.test", TEST_PASSWORD, true).await;

        seed_participation(&w, u_reg.id, "attendee", "registered").await;
        seed_participation(&w, u_app.id, "speaker", "approved").await;
        seed_participation(&w, u_pend.id, "attendee", "pending").await;
        seed_participation(&w, u_canc.id, "attendee", "cancelled").await;
        seed_participation(&w, u_with.id, "speaker", "withdrawn").await;
        seed_participation(&w, u_rej.id, "attendee", "rejected").await;
        // Rejected applications are already immediately visible and notified, so event cancellation
        // notifies registered attendees, approved speakers, and pending applicants.
        sql(
            &w.ctx,
            &format!(
                "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, rejection_notified_at) \n                 SELECT gen_random_uuid(), id, 'attendee', 'rejected applicant', now(), now() \n                   FROM event_participations WHERE user_id = {} AND event_id = {}",
                u_rej.id, w.event_id
            ),
        )
        .await;

        // Cancel the event with a private cancellation_reason carrying MARKER.
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
                 cancellation_reason = 'SECRET-CANCEL {MARKER}' WHERE id = {}",
                w.event_id
            ),
        )
        .await;

        let ev_uuid = Uuid::parse_str(&w.event_pid).unwrap();
        let ob_id = outbox::insert_event_cancelled(&w.ctx.db, w.event_id, ev_uuid)
            .await
            .unwrap()
            .expect("event.cancelled outbox");

        let created = dispatch(&w.ctx, ob_id).await;
        assert_eq!(
            created.len(),
            3,
            "exactly registered, approved and pending"
        );
        let ob = outbox_row(&w.ctx, ob_id).await;
        assert_eq!(ob.status, "processed");
        assert_eq!(ob.recipients_created, 3);

        let recipient_uids = ids(
            &w.ctx,
            &format!(
                "SELECT user_id FROM email_notifications WHERE outbox_event_id = {ob_id} ORDER BY user_id"
            ),
        )
        .await;
        assert_eq!(recipient_uids, vec![u_reg.id, u_app.id, u_pend.id]);

        // Recheck succeeds while events.status == 'cancelled' and never leaks cancellation_reason or online_url.
        let mail = ready(&w.ctx, created[0]).await;
        assert!(
            mail.subject.starts_with("[FCAJ] Canceled: "),
            "{}",
            mail.subject
        );
        assert!(!mail.text.contains(MARKER), "{}", mail.text);
        assert!(!mail.html.contains(MARKER), "{}", mail.html);

        // If event is not 'cancelled', recheck skips with `event_status_changed`.
        sql(
            &w.ctx,
            &format!("UPDATE events SET status = 'published', cancelled_at = NULL WHERE id = {}", w.event_id),
        )
        .await;
        assert_skip(&prepare(&w.ctx, created[0]).await, "event_status_changed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn event_schedule_changed_fans_out_to_confirmed_only_and_skips_superseded_or_started() {
    within(async {
        let w = world().await;
        tune(&w.ctx, |n| n.fanout_batch_size = 1);

        let u_reg = create_user(&w.ctx, "sc-reg@lc.test", TEST_PASSWORD, true).await;
        let u_app = create_user(&w.ctx, "sc-app@lc.test", TEST_PASSWORD, true).await;
        let u_pend = create_user(&w.ctx, "sc-pend@lc.test", TEST_PASSWORD, true).await;
        let u_canc = create_user(&w.ctx, "sc-canc@lc.test", TEST_PASSWORD, true).await;

        seed_participation(&w, u_reg.id, "attendee", "registered").await;
        seed_participation(&w, u_app.id, "speaker", "approved").await;
        seed_participation(&w, u_pend.id, "attendee", "pending").await;
        seed_participation(&w, u_canc.id, "attendee", "cancelled").await;

        let ev_uuid = Uuid::parse_str(&w.event_pid).unwrap();

        // Revision 1 outbox + fan-out
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET schedule_revision = 1 WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        let ob_r1 = outbox::insert_event_schedule_changed(&w.ctx.db, w.event_id, ev_uuid, 1)
            .await
            .unwrap()
            .expect("rev 1 outbox");
        let r1_emails = dispatch(&w.ctx, ob_r1).await;
        assert_eq!(
            r1_emails.len(),
            2,
            "only registered + approved receive schedule_changed"
        );

        // Advance events.schedule_revision to 2 before revision 1 sends!
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET schedule_revision = 2 WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        let ob_r2 = outbox::insert_event_schedule_changed(&w.ctx.db, w.event_id, ev_uuid, 2)
            .await
            .unwrap()
            .expect("rev 2 outbox");
        let r2_emails = dispatch(&w.ctx, ob_r2).await;
        assert_eq!(r2_emails.len(), 2);

        // Revision 1 skips with `superseded_schedule_revision`; Revision 2 renders cleanly!
        assert_skip(
            &prepare(&w.ctx, r1_emails[0]).await,
            "superseded_schedule_revision",
        );
        let mail = ready(&w.ctx, r2_emails[0]).await;
        assert!(
            mail.subject
                .starts_with("[FCAJ] Updated: date or location changed for "),
            "{}",
            mail.subject
        );
        assert!(!mail.text.contains(MARKER), "{}", mail.text);
        assert!(!mail.html.contains(MARKER), "{}", mail.html);

        // Once starts_at <= now(), skips with `event_already_started`.
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET starts_at = now() - interval '5 minutes' WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        assert_skip(
            &prepare(&w.ctx, r2_emails[0]).await,
            "event_already_started",
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn v16_email_ownership_policy_enforced_at_dispatch_and_recheck_for_lifecycle_emails() {
    within(async {
        let w = world().await;
        let manual = create_manual_verified_user(&w.ctx, "manual-spk@lc.test", TEST_PASSWORD).await;
        let (_part_id, sub_id) =
            seed_submission(&w, manual.id, "pending", "Manual Verified Talk").await;

        // 1. Default (`require_email_ownership_for_event_emails = true`): dispatch skips without creating an email row.
        let ob1 = outbox::insert_speaker_submission_received(&w.ctx.db, sub_id)
            .await
            .unwrap()
            .expect("ob1");
        let created = dispatch(&w.ctx, ob1).await;
        assert!(
            created.is_empty(),
            "unproven manual user skipped at dispatch"
        );
        let ob1_after = outbox_row(&w.ctx, ob1).await;
        assert_eq!(ob1_after.status, "processed");
        assert_eq!(ob1_after.recipients_created, 0);

        // 2. Relax policy (`false`), dispatch `reviewed`, then re-enable (`true`) before SMTP -> skips at recheck!
        set_event_emails_policy(&w, false).await;
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_participations SET status = 'approved' WHERE user_id = {}",
                manual.id
            ),
        )
        .await;
        sql(
            &w.ctx,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code, issued_at, created_at, updated_at) \
                 SELECT gen_random_uuid(), id, upper(substr(replace(gen_random_uuid()::text, '-', ''), 1, 20)), now(), now(), now() \
                 FROM event_participations \
                 WHERE user_id = {} AND participation_type = 'speaker' AND status = 'approved' \
                 ON CONFLICT DO NOTHING",
                manual.id
            ),
        )
        .await;
        let ob2 = outbox::insert_speaker_submission_reviewed(
            &w.ctx.db,
            sub_id,
            SpeakerReviewDecision::Approved,
        )
        .await
        .unwrap()
        .expect("ob2");
        let emails = dispatch(&w.ctx, ob2).await;
        assert_eq!(emails.len(), 1, "policy=false allows dispatch");
        let _ = ready(&w.ctx, emails[0]).await;

        set_event_emails_policy(&w, true).await;
        assert_skip(
            &prepare(&w.ctx, emails[0]).await,
            "email_ownership_unproven",
        );
    })
    .await;
}
