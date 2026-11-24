//! Worker, outbox keyset fan-out, pre-SMTP recheck, and mailer delivery tests for
//! Finding 15 (`event.announcement` -> `event_announcement`).

use event_platform::{
    app::App,
    models::{
        _entities::email_notifications,
        event_announcements::{AnnouncementAudience, Model as Announcement},
    },
    services::{
        begin_locking_tx,
        email_notifications::{
            self as svc, Claimed, Prepared, SKIP_EVENT_NOT_PUBLISHED,
            SKIP_PARTICIPATION_STATUS_CHANGED,
        },
        outbox::{
            self,
            announcement_fanout::{fan_out_announcement_batch_in_tx, AnnouncementBatchStep},
        },
    },
    settings::AppSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*};
use sea_orm::EntityTrait;
use serial_test::serial;

use super::{
    auth_email::with_smtp,
    outbox::{int, outbox_row, perform, queue_down, sql, tune, within},
};
use crate::support::{
    create_admin, create_manual_verified_user, create_user,
    fake_smtp::{FakeSmtp, Reply},
    insert_event, row, TEST_PASSWORD,
};

const PRIVATE_ONLINE_URL: &str = "https://meet.example.test/secret-f15-announcement-room";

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

async fn insert_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) {
    sql(
        ctx,
        &format!(
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
             VALUES (gen_random_uuid(), {event_id}, {user_id}, '{participation_type}', '{status}')"
        ),
    )
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn announcement_fanout_audiences_recheck_xss_and_smtp_delivery() {
    within(async {
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250, Reply::Accept250]).await;
        let boot = boot_test::<App>().await.unwrap();
        let ctx = queue_down(&with_smtp(&boot.app_context, "127.0.0.1", smtp.port()));
        let s = tune(&ctx, |n| {
            n.fanout_batch_size = 2;
        });

        let admin = create_admin(&ctx, "ann-wrk-adm@example.test").await;
        let att_ok = create_user(&ctx, "ann-wrk-att1@example.test", TEST_PASSWORD, true).await;
        let att_cancel = create_user(&ctx, "ann-wrk-att2@example.test", TEST_PASSWORD, true).await;
        let att_manual = create_manual_verified_user(&ctx, "ann-wrk-man@example.test", TEST_PASSWORD).await;
        let spk_ok = create_user(&ctx, "ann-wrk-spk1@example.test", TEST_PASSWORD, true).await;
        let spk_revoked = create_user(&ctx, "ann-wrk-spk2@example.test", TEST_PASSWORD, true).await;
        let pending = create_user(&ctx, "ann-wrk-pend@example.test", TEST_PASSWORD, true).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Rust Conf 2026'"),
                ("location_type", "'hybrid'"),
                ("online_url", &format!("'{PRIVATE_ONLINE_URL}'")),
            ],
        )
        .await;
        let event_id = row(&ctx, &event_pid).await.id;

        insert_participation(&ctx, event_id, att_ok.id, "attendee", "registered").await;
        insert_participation(&ctx, event_id, att_cancel.id, "attendee", "registered").await;
        insert_participation(&ctx, event_id, att_manual.id, "attendee", "registered").await;
        insert_participation(&ctx, event_id, spk_ok.id, "speaker", "approved").await;
        insert_participation(&ctx, event_id, spk_revoked.id, "speaker", "approved").await;
        insert_participation(&ctx, event_id, pending.id, "attendee", "pending").await;

        // 1. Confirmed attendees announcement + multi-batch keyset cursor pagination (batch_size = 2)
        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (ann_att, ob_att) = Announcement::insert_with_outbox_in_tx(
            &tx,
            event_id,
            admin.id,
            AnnouncementAudience::ConfirmedAttendees,
            "Thông báo phòng hội thảo <script>alert(1)</script>",
            "Cổng check-in mở lúc **08:00** <img src=x onerror=alert(1)>.",
            true,
        )
        .await
        .unwrap();
        let ob_att_id = ob_att.expect("outbox row");
        tx.commit().await.unwrap();

        // Step manually batch by batch to verify cursor advancement across >1 batch.
        let token = uuid::Uuid::new_v4();
        let claimed = outbox::claim(&ctx.db, &s, ob_att_id, token)
            .await
            .unwrap()
            .expect("claim outbox");
        assert_eq!(claimed.event_type, "event.announcement");

        let mut total_inserted = 0usize;
        let mut batches = 0usize;
        loop {
            match fan_out_announcement_batch_in_tx(&ctx.db, &s, ob_att_id, token)
                .await
                .unwrap()
            {
                AnnouncementBatchStep::LeaseLost => panic!("unexpected lease lost"),
                AnnouncementBatchStep::Batch {
                    inserted_ids,
                    has_more,
                } => {
                    batches += 1;
                    total_inserted += inserted_ids.len();
                    if !has_more {
                        break;
                    }
                }
            }
        }
        assert!(batches >= 2, "expected multiple batches, got {batches}");
        assert_eq!(
            total_inserted, 2,
            "v1.6 ownership policy is enabled by default so att_manual is excluded"
        );
        assert_eq!(outbox::complete(&ctx.db, ob_att_id, token).await.unwrap(), 1);
        let completed_ob = outbox_row(&ctx, ob_att_id).await;
        assert_eq!(completed_ob.status, "processed");
        assert_eq!(completed_ob.recipients_created, 2);

        // Stale lease token returns LeaseLost without inserting duplicate rows
        assert!(matches!(
            fan_out_announcement_batch_in_tx(&ctx.db, &s, ob_att_id, uuid::Uuid::new_v4())
                .await
                .unwrap(),
            AnnouncementBatchStep::LeaseLost
        ));

        // Verify toggling ownership policy off includes att_manual on a subsequent announcement
        sql(
            &ctx,
            "INSERT INTO email_ownership_policies (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails)
             VALUES (1, true, false)
             ON CONFLICT (id) DO UPDATE SET require_email_ownership_for_event_emails = false",
        )
        .await;
        let tx_off = begin_locking_tx(&ctx.db).await.unwrap();
        let (_ann_off, ob_off) = Announcement::insert_with_outbox_in_tx(
            &tx_off,
            event_id,
            admin.id,
            AnnouncementAudience::ConfirmedAttendees,
            "Kiểm tra chính sách v1.6 tắt",
            "Thông báo xác nhận người dùng admin_manual được chọn khi tắt v1.6.",
            true,
        )
        .await
        .unwrap();
        let ob_off_id = ob_off.unwrap();
        tx_off.commit().await.unwrap();
        perform(&ctx, ob_off_id).await;
        let att_manual_count = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE user_id = {} AND notification_type = 'event_announcement'",
                att_manual.id
            ),
        )
        .await;
        assert_eq!(att_manual_count, 1);

        // Cancel att_cancel AFTER fan-out but BEFORE SMTP -> pre-send recheck skips!
        sql(
            &ctx,
            &format!(
                "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE event_id = {event_id} AND user_id = {}",
                att_cancel.id
            ),
        )
        .await;

        let att_ok_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'event_announcement:{}:{}'",
                ann_att.id, att_ok.id
            ),
        )
        .await;
        let att_cancel_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'event_announcement:{}:{}'",
                ann_att.id, att_cancel.id
            ),
        )
        .await;

        assert!(matches!(
            prepare(&ctx, att_cancel_email_id).await,
            Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED)
        ));

        let rendered = match prepare(&ctx, att_ok_email_id).await {
            Prepared::Ready(m) => *m,
            other => panic!("expected Ready, got {other:?}"),
        };
        assert!(rendered.extra_headers.is_empty());
        assert!(!rendered.email.html.contains("<script>"));
        assert!(rendered.email.html.contains("&lt;script&gt;"));
        assert!(!rendered.email.html.contains("<img"));
        assert!(!rendered.email.html.contains(PRIVATE_ONLINE_URL));
        assert!(!rendered.email.text.contains(PRIVATE_ONLINE_URL));
        assert!(rendered.email.text.contains("?tab=announcements"));

        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: att_ok_email_id,
            })
            .await
            .unwrap();
        assert_eq!(smtp.messages().len(), 1);

        // 2. Approved speakers announcement under completed event + v1.6 ownership policy enabled!
        sql(
            &ctx,
            "UPDATE email_ownership_policies SET require_email_ownership_for_event_emails = true",
        )
        .await;
        sql(
            &ctx,
            &format!("UPDATE events SET status = 'completed', completed_at = now() WHERE id = {event_id}"),
        )
        .await;

        let tx2 = begin_locking_tx(&ctx.db).await.unwrap();
        let (ann_spk, ob_spk) = Announcement::insert_with_outbox_in_tx(
            &tx2,
            event_id,
            admin.id,
            AnnouncementAudience::ApprovedSpeakers,
            "Cảm ơn diễn giả",
            "Slide đã được tổng hợp đầy đủ sau sự kiện.",
            true,
        )
        .await
        .unwrap();
        let ob_spk_id = ob_spk.unwrap();
        tx2.commit().await.unwrap();

        perform(&ctx, ob_spk_id).await;
        assert_eq!(outbox_row(&ctx, ob_spk_id).await.status, "processed");

        let spk_email_count = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE dedupe_key LIKE 'event_announcement:{}:%'",
                ann_spk.id
            ),
        )
        .await;
        assert_eq!(spk_email_count, 2, "only spk_ok and spk_revoked");

        let spk_ok_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'event_announcement:{}:{}'",
                ann_spk.id, spk_ok.id
            ),
        )
        .await;
        let spk_rev_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE dedupe_key = 'event_announcement:{}:{}'",
                ann_spk.id, spk_revoked.id
            ),
        )
        .await;

        // Revoke speaker before send -> skipped!
        sql(
            &ctx,
            &format!(
                "UPDATE event_participations SET status = 'revoked' WHERE event_id = {event_id} AND user_id = {}",
                spk_revoked.id
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, spk_rev_email_id).await,
            Prepared::Skip(SKIP_PARTICIPATION_STATUS_CHANGED)
        ));

        // Deliver spk_ok under completed event -> succeeds!
        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: spk_ok_email_id,
            })
            .await
            .unwrap();
        assert_eq!(smtp.messages().len(), 2);

        // If event becomes cancelled before send -> skipped!
        sql(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'cancel' WHERE id = {event_id}"
            ),
        )
        .await;
        assert!(matches!(
            prepare(&ctx, spk_ok_email_id).await,
            Prepared::Skip(SKIP_EVENT_NOT_PUBLISHED)
        ));

        // Verify pending user got zero emails for any announcement.
        let pending_count = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE user_id = {} AND notification_type = 'event_announcement'",
                pending.id
            ),
        )
        .await;
        assert_eq!(pending_count, 0);
        let _ = ann_att.id;
    })
    .await;
}
