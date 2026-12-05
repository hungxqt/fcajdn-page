//! Feature 3 worker & service integration tests:
//! `event.reminder_24h` outbox fan-out (`attendee/registered` + `speaker/approved` only, `v1.6`
//! ownership), pre-SMTP `recheck_and_render` skip matrix (`event_not_published`,
//! `event_already_started`, `participation_status_changed`), transactional opt-out bypass, and
//! `online_url` privacy.

use event_platform::{
    app::App,
    models::_entities::{email_notifications, users},
    services::{
        email_notifications::{self as svc, Claimed, Prepared},
        outbox,
    },
    settings::AppSettings,
};
use loco_rs::{app::AppContext, boot::BootResult, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;
use uuid::Uuid;

use super::outbox::{int, perform, queue_down, sql, tune, within};
use crate::support::{
    create_admin, create_manual_verified_user, create_user, insert_event, preference_insert_sql,
    registration_insert_sql, row, TEST_PASSWORD,
};

const ONLINE_URL: &str = "https://meet.example.test/PRIVATE-REMINDER-4d8c2f";

struct World {
    ctx: AppContext,
    event_id: i64,
    event_pid: String,
    _boot: BootResult,
}

async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "rem-admin@rem.test").await;
    let event_pid = insert_event(
        &ctx,
        admin.id,
        "published",
        &[
            ("title", "'Rust 24h Reminder Meetup'"),
            ("location_type", "'hybrid'"),
            ("venue_name", "'Floor 5 Auditorium'"),
            ("online_url", &format!("'{ONLINE_URL}'")),
            ("starts_at", "now() + interval '18 hours'"),
            ("ends_at", "now() + interval '20 hours'"),
        ],
    )
    .await;
    let event_id = row(&ctx, &event_pid).await.id;
    World {
        ctx,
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

fn assert_skip(prepared: &Prepared, reason: &str) {
    match prepared {
        Prepared::Skip(got) => assert_eq!(*got, reason),
        other => panic!("expected skip {reason}, got {other:?}"),
    }
}

#[tokio::test]
#[serial]
async fn event_reminder_24h_fans_out_to_confirmed_participants_and_enforces_stale_guards() {
    within(async {
        let w = world().await;
        tune(&w.ctx, |n| n.fanout_batch_size = 1);

        let u_reg: users::Model = create_user(&w.ctx, "rem-reg@rem.test", TEST_PASSWORD, true).await;
        let u_spk: users::Model = create_user(&w.ctx, "rem-spk@rem.test", TEST_PASSWORD, true).await;
        let u_pend: users::Model = create_user(&w.ctx, "rem-pend@rem.test", TEST_PASSWORD, true).await;
        let u_rej: users::Model = create_user(&w.ctx, "rem-rej@rem.test", TEST_PASSWORD, true).await;
        let u_canc: users::Model = create_user(&w.ctx, "rem-canc@rem.test", TEST_PASSWORD, true).await;
        let u_with: users::Model = create_user(&w.ctx, "rem-with@rem.test", TEST_PASSWORD, true).await;
        let u_manual: users::Model =
            create_manual_verified_user(&w.ctx, "rem-man@rem.test", TEST_PASSWORD).await;

        // Opt u_reg out of `event_published` marketing preference — transactional reminder MUST still deliver!
        sql(
            &w.ctx,
            &preference_insert_sql(u_reg.id, &[("email_enabled", "false")]),
        )
        .await;

        let p_reg = seed_participation(&w, u_reg.id, "attendee", "registered").await;
        seed_participation(&w, u_spk.id, "speaker", "approved").await;
        seed_participation(&w, u_pend.id, "attendee", "pending").await;
        seed_participation(&w, u_rej.id, "attendee", "rejected").await;
        seed_participation(&w, u_canc.id, "attendee", "cancelled").await;
        seed_participation(&w, u_with.id, "speaker", "withdrawn").await;
        seed_participation(&w, u_manual.id, "attendee", "registered").await;

        let ev_uuid = Uuid::parse_str(&w.event_pid).unwrap();
        let ob_id = outbox::insert_event_reminder_24h(&w.ctx.db, w.event_id, ev_uuid)
            .await
            .unwrap()
            .expect("reminder outbox");
        assert!(
            outbox::insert_event_reminder_24h(&w.ctx.db, w.event_id, ev_uuid)
                .await
                .unwrap()
                .is_none(),
            "reminder outbox dedupe key prevents duplicates"
        );

        perform(&queue_down(&w.ctx), ob_id).await;
        let email_ids = ids(
            &w.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE outbox_event_id = {ob_id} ORDER BY user_id"
            ),
        )
        .await;
        let recipient_uids = ids(
            &w.ctx,
            &format!(
                "SELECT user_id FROM email_notifications WHERE outbox_event_id = {ob_id} ORDER BY user_id"
            ),
        )
        .await;
        assert_eq!(recipient_uids, vec![u_reg.id, u_spk.id]);

        // Delivers cleanly with event URL, zero List-Unsubscribe, and zero online_url leak.
        let mail = match prepare(&w.ctx, email_ids[0]).await {
            Prepared::Ready(m) => {
                assert!(m.extra_headers.is_empty());
                m.email
            }
            other => panic!("expected Ready, got {other:?}"),
        };
        assert!(mail.subject.starts_with("[FCAJ] Reminder: "), "{}", mail.subject);
        assert!(mail.text.contains("/me/events/"), "{}", mail.text);
        assert!(mail.text.contains("#ticket"), "{}", mail.text);
        assert!(mail.text.contains("(GMT"), "{}", mail.text);
        assert!(mail.text.contains(&format!("/events/{}", w.event_pid)));
        assert!(!mail.text.contains(ONLINE_URL), "{}", mail.text);
        assert!(!mail.html.contains(ONLINE_URL), "{}", mail.html);
        assert!(!mail.text.contains("unsubscribe"));
        assert!(!mail.html.contains("unsubscribe"));

        // Skip 1: attendee cancels after fan-out -> `participation_status_changed`.
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE id = {p_reg}"
            ),
        )
        .await;
        assert_skip(
            &prepare(&w.ctx, email_ids[0]).await,
            "participation_status_changed",
        );

        // Skip 2: event already started -> `event_already_started` (on u_spk's email).
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET starts_at = now() - interval '1 minute' WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, email_ids[1]).await, "event_already_started");

        // Skip 3: event cancelled -> `event_not_published`.
        sql(
            &w.ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'rain' WHERE id = {}",
                w.event_id
            ),
        )
        .await;
        assert_skip(&prepare(&w.ctx, email_ids[1]).await, "event_not_published");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn event_reminder_24h_renders_lab_checklist_readiness_only_when_items_exist() {
    let w = world().await;
    within(&w.ctx, async {
        let att = create_user(&w.ctx, "rem-lab@example.test", TEST_PASSWORD, true).await;
        seed_participation(&w, att.id, "attendee", "registered").await;

        // Seed 3 required active lab items and check off 1 for this attendee.
        sql(
            &w.ctx,
            &format!(
                "INSERT INTO event_lab_checklist_items \
                 (id, pid, event_id, title, category, is_required, display_order, status) VALUES \
                 (7001, gen_random_uuid(), {eid}, 'Install AWS CLI', 'cli_tools', true, 0, 'active'), \
                 (7002, gen_random_uuid(), {eid}, 'Configure SSO', 'aws_account', true, 1, 'active'), \
                 (7003, gen_random_uuid(), {eid}, 'Install Docker', 'cli_tools', true, 2, 'active'); \
                 INSERT INTO event_lab_checklist_progress (item_id, user_id, event_id) VALUES \
                 (7001, {uid}, {eid})",
                eid = w.event_id,
                uid = att.id
            ),
        )
        .await;

        let ev_uuid = Uuid::parse_str(&w.event_pid).unwrap();
        let ob_id = outbox::insert_event_reminder_24h(&w.ctx.db, w.event_id, ev_uuid)
            .await
            .unwrap()
            .unwrap();
        perform(&queue_down(&w.ctx), ob_id).await;

        let email_id = int(
            &w.ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE event_id = {} AND user_id = {} LIMIT 1",
                w.event_id, att.id
            ),
        )
        .await;
        let mail_with_lab = match prepare(&w.ctx, email_id).await {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready, got {other:?}"),
        };
        let expected_link = format!("/me/events/{}#lab-checklist", w.event_pid);
        assert!(mail_with_lab.html.contains("1 of 3"), "{}", mail_with_lab.html);
        assert!(mail_with_lab.text.contains("1 of 3"), "{}", mail_with_lab.text);
        assert!(mail_with_lab.html.contains(&expected_link));
        assert!(mail_with_lab.text.contains(&expected_link));
        assert!(!mail_with_lab.html.contains(ONLINE_URL));
        assert!(!mail_with_lab.text.contains(ONLINE_URL));

        // Archive all items -> re-rendering event_reminder_24h omits the lab block cleanly.
        sql(
            &w.ctx,
            &format!(
                "UPDATE event_lab_checklist_items SET status = 'archived' WHERE event_id = {}",
                w.event_id
            ),
        )
        .await;
        let mail_without_lab = match prepare(&w.ctx, email_id).await {
            Prepared::Ready(m) => m.email,
            other => panic!("expected Ready, got {other:?}"),
        };
        assert!(!mail_without_lab.html.contains("#lab-checklist"));
        assert!(!mail_without_lab.text.contains("#lab-checklist"));
    })
    .await;
}
