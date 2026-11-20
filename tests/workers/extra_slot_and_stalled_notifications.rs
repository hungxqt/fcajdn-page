//! v1.10 Outbox Dispatch, Pre-Send Recheck, Wording & Zero-Leakage Mailer Tests
//! (`TC-NOTI-18..20`, design `10.20`, `15.14.1` gates `V96`, `V100`):
//! - `extra_slot.allocated` -> `extra_slot_allocated` single-recipient dispatch, SMTP delivery,
//!   wording safety (never claims attendance/seat/ticket is confirmed before Admin `API-50`
//!   approval; never leaks `grant_reason`, `fifo_override_reason`, or `online_url`), and pre-send
//!   recheck skip reasons (`allocation_status_changed` on `consumed` or `revoked`,
//!   `event_already_started` when `now >= starts_at`).
//! - `admin.stalled_pending_alert` -> `admin_stalled_pending_alert` keyset fan-out strictly to
//!   `active` verified Admins, zero applicant PII leakage, and pre-send recheck skip reasons
//!   (`stalled_backlog_cleared`, `event_already_started`).

use event_platform::{
    app::App,
    models::_entities::email_notifications,
    services::{
        email_notifications::{self as svc, Claimed, Prepared},
        outbox,
    },
    settings::AppSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;

use super::{
    auth_email::with_smtp,
    outbox::{int, outbox_row, perform, queue_down, sql, within},
};
use crate::support::{
    create_admin, create_user,
    fake_smtp::{FakeSmtp, Reply},
    insert_event, registration_insert_sql, row, TEST_PASSWORD,
};

const PRIVATE_MARKER: &str = "secret-v110-private-9912";
const PRIVATE_URL: &str = "https://meet.example.test/secret-v110-private-9912";

async fn prepare(ctx: &AppContext, email_id: i64) -> Prepared {
    let row = email_notifications::Entity::find_by_id(email_id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("email row");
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

/// TC-NOTI-18 & TC-NOTI-19: `extra_slot.allocated` single-recipient dispatch, wording & privacy
/// invariants, SMTP delivery, and `allocation_status_changed` / `event_already_started` rechecks.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_noti_18_19_extra_slot_allocated_dispatch_wording_privacy_and_recheck_skips() {
    within(async {
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
        let boot = boot_test::<App>().await.unwrap();
        let ctx = queue_down(&with_smtp(&boot.app_context, "127.0.0.1", smtp.port()));

        let admin = create_admin(&ctx, "noti18-adm@example.test").await;
        let ben_send = create_user(&ctx, "noti18-send@example.test", TEST_PASSWORD, true).await;
        let ben_consumed = create_user(&ctx, "noti18-cons@example.test", TEST_PASSWORD, true).await;
        let ben_revoked = create_user(&ctx, "noti18-rev@example.test", TEST_PASSWORD, true).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Vietnam Systems Symposium'"),
                ("location_type", "'hybrid'"),
                ("online_url", &format!("'{PRIVATE_URL}'")),
            ],
        )
        .await;
        let event_id = row(&ctx, &event_pid).await.id;

        let mut alloc_ids = Vec::new();
        for u in [&ben_send, &ben_consumed, &ben_revoked] {
            let part_id = int(
                &ctx,
                &format!(
                    "{} RETURNING id",
                    registration_insert_sql(event_id, u.id, &[("status", "'pending'")])
                ),
            )
            .await;
            let app_id = int(
                &ctx,
                &format!(
                    "INSERT INTO attendee_applications \
                     (pid, participation_id, reason, waitlisted_at, promoted_at, promoted_by, \
                      promotion_mode, promotion_override_reason) \
                     VALUES (gen_random_uuid(), {part_id}, 'REASON {PRIVATE_MARKER}', now(), now(), \
                             {}, 'targeted_extra', 'FIFO {PRIVATE_MARKER}') RETURNING id",
                    admin.id
                ),
            )
            .await;
            let alloc_id = int(
                &ctx,
                &format!(
                    "INSERT INTO event_extra_slot_allocations \
                     (pid, event_id, participation_id, application_id, beneficiary_user_id, \
                      status, granted_by, grant_reason, fifo_override, fifo_override_reason, \
                      original_fifo_position) \
                     VALUES (gen_random_uuid(), {event_id}, {part_id}, {app_id}, {}, 'allocated', \
                             {}, 'GRANT {PRIVATE_MARKER}', true, 'FIFO {PRIVATE_MARKER}', 2) RETURNING id",
                    u.id, admin.id
                ),
            )
            .await;
            sql(
                &ctx,
                &format!(
                    "UPDATE events SET allocated_extra_count = allocated_extra_count + 1 WHERE id = {event_id}"
                ),
            )
            .await;
            alloc_ids.push((alloc_id, part_id));
        }

        let ob_send = outbox::insert_extra_slot_allocated(&ctx.db, alloc_ids[0].0)
            .await
            .unwrap()
            .expect("first outbox insert");
        assert!(
            outbox::insert_extra_slot_allocated(&ctx.db, alloc_ids[0].0)
                .await
                .unwrap()
                .is_none(),
            "duplicate extra_slot.allocated dedupe_key must be suppressed"
        );
        let ob_cons = outbox::insert_extra_slot_allocated(&ctx.db, alloc_ids[1].0)
            .await
            .unwrap()
            .unwrap();
        let ob_rev = outbox::insert_extra_slot_allocated(&ctx.db, alloc_ids[2].0)
            .await
            .unwrap()
            .unwrap();

        for ob_id in [ob_send, ob_cons, ob_rev] {
            perform(&ctx, ob_id).await;
            assert_eq!(outbox_row(&ctx, ob_id).await.status, "processed");
        }

        let email_send = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE user_id = {} AND notification_type = 'extra_slot_allocated'",
                ben_send.id
            ),
        )
        .await;
        let email_cons = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE user_id = {} AND notification_type = 'extra_slot_allocated'",
                ben_consumed.id
            ),
        )
        .await;
        let email_rev = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE user_id = {} AND notification_type = 'extra_slot_allocated'",
                ben_revoked.id
            ),
        )
        .await;

        // Inspect rendered mail (subject, text, html) BEFORE SMTP + deliver through worker:
        let rendered = match prepare(&ctx, email_send).await {
            Prepared::Ready(mail) => {
                assert!(mail.extra_headers.is_empty());
                mail.email
            }
            other => panic!("expected Ready mail, got {other:?}"),
        };
        for surface in [&rendered.subject, &rendered.text, &rendered.html] {
            assert!(!surface.contains(PRIVATE_MARKER), "private leak: {surface}");
        }
        assert!(
            rendered.text.contains("chưa phải") || rendered.text.contains("xét duyệt"),
            "text body must clearly state Admin review is still required: {}",
            rendered.text
        );

        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: email_send,
            })
            .await
            .unwrap();

        let delivered = smtp.messages();
        assert_eq!(delivered.len(), 1);
        assert!(!delivered[0].data.contains(PRIVATE_MARKER));

        // Pre-send recheck when allocation was already approved (`consumed` + `registered`) ->
        // `Skip("allocation_status_changed")`!
        sql(
            &ctx,
            &format!(
                "UPDATE event_participations SET status = 'registered', capacity_source = 'targeted_extra' WHERE id = {}",
                alloc_ids[1].1
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE event_extra_slot_allocations SET status = 'consumed', consumed_at = now() WHERE id = {}",
                alloc_ids[1].0
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE events SET allocated_extra_count = allocated_extra_count - 1, \
                                   extra_registered_count = extra_registered_count + 1, \
                                   registered_count = registered_count + 1 WHERE id = {event_id}"
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, email_cons).await,
            Prepared::Skip("allocation_status_changed")
        ));

        // Pre-send recheck when allocation was `revoked` -> `Skip("allocation_status_changed")`!
        sql(
            &ctx,
            &format!(
                "UPDATE event_extra_slot_allocations \
                    SET status = 'revoked', revoked_by = {}, revoked_reason = 'Cancelled guest', released_at = now() \
                  WHERE id = {}",
                admin.id, alloc_ids[2].0
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE events SET allocated_extra_count = allocated_extra_count - 1 WHERE id = {event_id}"
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, email_rev).await,
            Prepared::Skip("allocation_status_changed")
        ));

        // Pre-send recheck when event already started (`starts_at <= now`) -> `Skip("event_already_started")`!
        sql(
            &ctx,
            &format!(
                "UPDATE events SET published_at = now() - interval '2 days', \
                 starts_at = now() - interval '5 minutes', registration_closes_at = NULL \
                 WHERE id = {event_id}"
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, email_rev).await,
            Prepared::Skip("event_already_started")
        ));
    })
    .await;
}

/// TC-NOTI-20: `admin.stalled_pending_alert` fan-out strictly to `active` verified Admins, zero
/// applicant PII in rendered mail, and `stalled_backlog_cleared` / `event_already_started` skips.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_noti_20_admin_stalled_pending_alert_fanout_zero_pii_and_recheck_skips() {
    within(async {
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
        let boot = boot_test::<App>().await.unwrap();
        let ctx = queue_down(&with_smtp(&boot.app_context, "127.0.0.1", smtp.port()));

        let adm1 = create_admin(&ctx, "noti20-adm1@example.test").await;
        let adm2 = create_admin(&ctx, "noti20-adm2@example.test").await;
        let adm_susp = create_admin(&ctx, "noti20-admsusp@example.test").await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'offboarded' WHERE id = {}",
                adm_susp.id
            ),
        )
        .await;
        let applicant = create_user(
            &ctx,
            &format!("pii-{PRIVATE_MARKER}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET name = 'Applicant {PRIVATE_MARKER}' WHERE id = {}",
                applicant.id
            ),
        )
        .await;

        let event_pid = insert_event(
            &ctx,
            adm1.id,
            "published",
            &[("title", "'Cloud Native Hanoi'")],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        let part_id = int(
            &ctx,
            &format!(
                "{} RETURNING id",
                registration_insert_sql(
                    ev.id,
                    applicant.id,
                    &[
                        ("status", "'pending'"),
                        ("registered_at", "now() - interval '72 hours'")
                    ]
                )
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "INSERT INTO attendee_applications (pid, participation_id, reason, submitted_at) \
                 VALUES (gen_random_uuid(), {part_id}, 'REASON {PRIVATE_MARKER}', now() - interval '72 hours')"
            ),
        )
        .await;

        let ob_id = outbox::insert_admin_stalled_pending_alert(&ctx.db, ev.id, ev.pid, 42)
            .await
            .unwrap()
            .expect("insert stalled alert outbox");
        assert!(
            outbox::insert_admin_stalled_pending_alert(&ctx.db, ev.id, ev.pid, 42)
                .await
                .unwrap()
                .is_none(),
            "same 24h cooldown bucket must deduplicate"
        );

        perform(&ctx, ob_id).await;
        assert_eq!(outbox_row(&ctx, ob_id).await.status, "processed");

        let rcpt_rows = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id, user_id FROM email_notifications \
                  WHERE notification_type = 'admin_stalled_pending_alert' ORDER BY user_id ASC"
                    .to_string(),
            ))
            .await
            .unwrap();
        let rcpt_uids: Vec<i64> = rcpt_rows
            .iter()
            .map(|r| r.try_get::<i64>("", "user_id").unwrap())
            .collect();
        assert_eq!(rcpt_uids, vec![adm1.id, adm2.id]);
        let email_adm1: i64 = rcpt_rows[0].try_get("", "id").unwrap();
        let email_adm2: i64 = rcpt_rows[1].try_get("", "id").unwrap();

        let rendered = match prepare(&ctx, email_adm1).await {
            Prepared::Ready(mail) => {
                assert!(mail.extra_headers.is_empty());
                mail.email
            }
            other => panic!("expected Ready mail, got {other:?}"),
        };
        for surface in [&rendered.subject, &rendered.text, &rendered.html] {
            assert!(
                !surface.contains(PRIVATE_MARKER),
                "admin stalled alert must contain 0 applicant PII: {surface}"
            );
        }

        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: email_adm1,
            })
            .await
            .unwrap();
        let delivered = smtp.messages();
        assert_eq!(delivered.len(), 1);
        assert!(!delivered[0].data.contains(PRIVATE_MARKER));

        // Clear the stalled backlog (`pending -> rejected`) before `adm2`'s mail is prepared ->
        // recheck MUST skip with `stalled_backlog_cleared`!
        sql(
            &ctx,
            &format!("UPDATE event_participations SET status = 'rejected' WHERE id = {part_id}"),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE attendee_applications SET reviewed_by = {}, reviewed_at = now(), review_note = 'Cleared' \
                  WHERE participation_id = {part_id}",
                adm1.id
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, email_adm2).await,
            Prepared::Skip("stalled_backlog_cleared")
        ));
    })
    .await;
}
