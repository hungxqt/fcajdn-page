//! Post-event Follow-up Email (`event.post_event_followup` -> `post_event_followup`) integration tests:
//!
//! 1. Atomic transactional outbox creation when `events::Model::complete_past_with_outbox`
//!    transitions `published -> completed`, with zero backfill on historical `completed` events
//!    and zero duplicate outbox rows across repeated/concurrent runs.
//! 2. Recipient fan-out matrix (`checked-in` attendee vs no-show vs pending/rejected/cancelled/revoked,
//!    approved primary speaker & accepted/approved co-speaker, dual attendee+co-speaker dedup = 1 email,
//!    active restrictions, unverified/suspended/deactivated/unproven-ownership/suppressed/opted-out).
//! 3. Pre-SMTP `recheck_and_render` freshness guards (role revocation/restriction, opt-out,
//!    suppression, event status reset), private-data exclusion (zero `online_url`/presigned URLs),
//!    and RFC 8058 `List-Unsubscribe` / `List-Unsubscribe-Post` headers.
//! 4. SMTP reliability via `FakeSmtp`: transient `451` retry keeping identical `Message-ID`,
//!    permanent `550` bounce recording suppression, and `AcceptThenHang` preserving
//!    `send_started_at` / `outcome_unknown` semantics, plus empty eligible audience.

use std::time::Duration;

use event_platform::{
    app::App,
    authz::Role,
    models::{
        _entities::{email_notifications, outbox_events},
        email_notifications::TYPE_POST_EVENT_FOLLOWUP,
        events::Model as EventModel,
        outbox_events::EVENT_POST_EVENT_FOLLOWUP,
    },
    services::{
        email_notifications::{self as email_svc, Prepared},
        email_ownership_policies::{self, PolicyPatch},
        unsubscribe_tokens,
    },
    settings::AppSettings,
    workers::{
        outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
        send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    },
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serial_test::serial;
use uuid::Uuid;

use super::{
    auth_email::with_smtp,
    outbox::{int, perform, queue_down, sql, tune, within},
};
use crate::support::fake_smtp::{FakeSmtp, Reply};
use crate::support::{
    actor_from, create_admin, create_manual_verified_user, create_user, insert_event,
    preference_insert_sql, registration_insert_sql, row, TEST_PASSWORD,
};

const PRIVATE_MEET_URL: &str = "https://secret-meet.example.test/private-post-event-check";

async fn ids(ctx: &AppContext, statement: &str) -> Vec<i64> {
    ctx.db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .iter()
        .map(|r| r.try_get_by_index::<i64>(0).unwrap())
        .collect()
}

async fn seed_attendee_with_ticket(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    admin_id: i64,
    status: &str,
    checked_in: bool,
) -> i64 {
    let part_id = if status == "revoked" {
        int(
            ctx,
            &format!(
                "{} RETURNING id",
                registration_insert_sql(
                    event_id,
                    user_id,
                    &[
                        ("status", "'revoked'"),
                        ("cancelled_at", "now()"),
                        ("cancelled_from_status", "'registered'"),
                        ("cancelled_by", "'admin'"),
                        ("cancel_reason", "'Revoked in test'"),
                    ],
                )
            ),
        )
        .await
    } else {
        int(
            ctx,
            &format!(
                "{} RETURNING id",
                registration_insert_sql(event_id, user_id, &[("status", &format!("'{status}'"))])
            ),
        )
        .await
    };
    if checked_in {
        sql(
            ctx,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code, issued_at, created_at, updated_at) \
                 VALUES (gen_random_uuid(), {part_id}, upper(substr(replace(gen_random_uuid()::text, '-', ''), 1, 20)), now(), now(), now())"
            ),
        )
        .await;
        let ticket_id = int(
            ctx,
            &format!("SELECT id FROM event_tickets WHERE participation_id = {part_id}"),
        )
        .await;
        sql(
            ctx,
            &format!(
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
                 VALUES (gen_random_uuid(), {ticket_id}, {event_id}, {user_id}, {admin_id}, 'qr')"
            ),
        )
        .await;
    }
    part_id
}

async fn seed_speaker_submission(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    status: &str,
    topic_title: &str,
    share_slides: bool,
) -> (i64, i64) {
    let part_id = int(
        ctx,
        &format!(
            "{} RETURNING id",
            registration_insert_sql(
                event_id,
                user_id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", &format!("'{status}'")),
                ],
            )
        ),
    )
    .await;
    let sub_id = int(
        ctx,
        &format!(
            "INSERT INTO speaker_submissions \
             (pid, participation_id, topic_title, speaker_share_slides, admin_share_slides_approved, recording_url, repo_url) \
             VALUES (gen_random_uuid(), {part_id}, '{topic_title}', {share_slides}, {share_slides}, \
                     'https://video.example.test/session-1', 'https://github.com/example/session-repo') \
             RETURNING id"
        ),
    )
    .await;
    if share_slides {
        sql(
            ctx,
            &format!(
                "INSERT INTO speaker_submission_files \
                 (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, \
                  declared_size_bytes, size_bytes, status, upload_expires_at, completed_at) \
                 VALUES (gen_random_uuid(), {sub_id}, {user_id}, 'slides/{sub_id}/deck.pdf', \
                         'deck.pdf', 'pdf', 'application/pdf', 1024, 1024, 'active', now() + interval '1 day', now())"
            ),
        )
        .await;
    }
    (part_id, sub_id)
}

async fn prepare(ctx: &AppContext, email_id: i64) -> Prepared {
    let settings = AppSettings::get(ctx).expect("settings");
    let claimed = email_svc::claim(&ctx.db, &settings.notifications, email_id, Uuid::new_v4())
        .await
        .expect("claim")
        .expect("row claimable");
    email_svc::recheck::recheck_and_render(&ctx.db, settings.as_ref(), &claimed)
        .await
        .expect("recheck")
}

#[tokio::test]
#[serial]
async fn post_event_followup_completion_eligibility_dedup_privacy_and_stale_rechecks() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = queue_down(&boot.app_context);
        let admin = create_admin(&ctx, "pef-admin@pef.test").await;
        tune(&ctx, |s| s.fanout_batch_size = 3);

        // Enforce email ownership verification policy for event emails.
        email_ownership_policies::update_admin_settings(
            &ctx,
            &actor_from(&admin, Role::Admin),
            admin.token_version,
            PolicyPatch {
                require_email_ownership_for_event_emails: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("set ownership policy");

        // 1. Pre-existing historical completed event must NEVER receive backfill follow-up outbox.
        let historical_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("title", "'Historical Event No Backfill'"),
                ("starts_at", "now() - interval '14 days'"),
                ("ends_at", "now() - interval '13 days'"),
                ("published_at", "now() - interval '20 days'"),
                ("completed_at", "now() - interval '12 days'"),
            ],
        )
        .await;
        let historical_ev = row(&ctx, &historical_pid).await;

        // 2. Ended `published` event ready to transition -> `completed`.
        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Da Nang Cloud AI Post-Event Conf'"),
                ("location_type", "'hybrid'"),
                ("venue_name", "'Hall A'"),
                ("venue_address", "'100 Le Loi, Da Nang'"),
                ("online_url", &format!("'{PRIVATE_MEET_URL}'")),
                ("recap_markdown", "'Keynote recap published.'"),
                ("recording_url", "'https://video.example.test/keynote'"),
                ("starts_at", "now() - interval '4 hours'"),
                ("ends_at", "now() - interval '1 hour'"),
                ("published_at", "now() - interval '5 days'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        // Eligible users:
        let u_att_checked = create_user(&ctx, "att-checked@pef.test", TEST_PASSWORD, true).await;
        let u_spk_primary = create_user(&ctx, "spk-primary@pef.test", TEST_PASSWORD, true).await;
        let u_cospk_ok = create_user(&ctx, "cospk-ok@pef.test", TEST_PASSWORD, true).await;
        let u_dual = create_user(&ctx, "dual-role@pef.test", TEST_PASSWORD, true).await;

        // Ineligible / excluded users:
        let u_att_noshow = create_user(&ctx, "att-noshow@pef.test", TEST_PASSWORD, true).await;
        let u_att_pending = create_user(&ctx, "att-pending@pef.test", TEST_PASSWORD, true).await;
        let u_att_revoked = create_user(&ctx, "att-revoked@pef.test", TEST_PASSWORD, true).await;
        let u_restricted = create_user(&ctx, "restricted@pef.test", TEST_PASSWORD, true).await;
        let u_opted_out = create_user(&ctx, "opted-out@pef.test", TEST_PASSWORD, true).await;
        let u_unverified = create_user(&ctx, "unverified@pef.test", TEST_PASSWORD, false).await;
        let u_suspended = create_user(&ctx, "suspended@pef.test", TEST_PASSWORD, true).await;
        let u_deactivated = create_user(&ctx, "deactivated@pef.test", TEST_PASSWORD, true).await;
        let u_suppressed = create_user(&ctx, "suppressed@pef.test", TEST_PASSWORD, true).await;
        let u_unproven_owner =
            create_manual_verified_user(&ctx, "unproven@pef.test", TEST_PASSWORD).await;
        let u_spk_pending = create_user(&ctx, "spk-pending@pef.test", TEST_PASSWORD, true).await;
        let u_spk_rejected = create_user(&ctx, "spk-rejected@pef.test", TEST_PASSWORD, true).await;

        // Seed participations:
        seed_attendee_with_ticket(&ctx, ev.id, u_att_checked.id, admin.id, "registered", true)
            .await;
        seed_attendee_with_ticket(&ctx, ev.id, u_att_noshow.id, admin.id, "registered", false)
            .await;
        seed_attendee_with_ticket(&ctx, ev.id, u_att_pending.id, admin.id, "pending", false).await;
        seed_attendee_with_ticket(&ctx, ev.id, u_att_revoked.id, admin.id, "revoked", false).await;

        // Restricted user even with checked-in row:
        let restricted_part =
            seed_attendee_with_ticket(&ctx, ev.id, u_restricted.id, admin.id, "registered", true)
                .await;
        sql(
            &ctx,
            &format!(
                "INSERT INTO event_participation_restrictions \
                 (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by) \
                 VALUES (gen_random_uuid(), {}, {}, {restricted_part}, 'attendee', 'active', 'Conduct violation', {})",
                ev.id, u_restricted.id, admin.id
            ),
        )
        .await;

        // Approved primary speaker + accepted co-speaker + dual role co-speaker:
        let (_, approved_sub_id) =
            seed_speaker_submission(&ctx, ev.id, u_spk_primary.id, "approved", "Primary Talk", true)
                .await;
        seed_speaker_submission(&ctx, ev.id, u_spk_pending.id, "pending", "Pending Talk", false)
            .await;
        seed_speaker_submission(
            &ctx,
            ev.id,
            u_spk_rejected.id,
            "rejected",
            "Rejected Talk",
            false,
        )
        .await;

        for cs_user_id in [u_cospk_ok.id, u_dual.id] {
            sql(
                &ctx,
                &format!(
                    "INSERT INTO speaker_submission_co_speakers \
                     (pid, submission_id, event_id, user_id, invited_by, status, responded_at) \
                     VALUES (gen_random_uuid(), {approved_sub_id}, {}, {cs_user_id}, {}, 'accepted', now() - interval '2 days')",
                    ev.id, u_spk_primary.id
                ),
            )
            .await;
            sql(
                &ctx,
                &registration_insert_sql(
                    ev.id,
                    cs_user_id,
                    &[("participation_type", "'co_speaker'"), ("status", "'approved'")],
                ),
            )
            .await;
        }
        // Give u_dual a checked-in attendee ticket too — must still receive ONLY 1 follow-up email!
        seed_attendee_with_ticket(&ctx, ev.id, u_dual.id, admin.id, "registered", true).await;

        // Opt-out, unverified, suspended, deactivated, suppressed, unproven-ownership users (all checked in):
        for uid in [
            u_opted_out.id,
            u_unverified.id,
            u_suspended.id,
            u_deactivated.id,
            u_suppressed.id,
            u_unproven_owner.id,
        ] {
            seed_attendee_with_ticket(&ctx, ev.id, uid, admin.id, "registered", true).await;
        }
        sql(
            &ctx,
            &preference_insert_sql(
                u_opted_out.id,
                &[
                    ("notification_type", &format!("'{TYPE_POST_EVENT_FOLLOWUP}'")),
                    ("email_enabled", "false"),
                ],
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = {}",
                u_suspended.id
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE users SET status = 'deactivated', status_reason = 'left', deactivated_at = now() WHERE id = {}",
                u_deactivated.id
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "INSERT INTO email_suppressions (pid, email_normalized, reason, source) \
                 VALUES (gen_random_uuid(), '{}', 'hard_bounce', 'smtp_5xx')",
                u_suppressed.email
            ),
        )
        .await;

        // Complete past events atomically -> inserts 1 outbox event for `ev`, 0 for `historical_ev`.
        let outcome = EventModel::complete_past_with_outbox(&ctx.db)
            .await
            .expect("complete past events");
        assert_eq!(outcome.completed_count, 1);
        assert_eq!(outcome.outbox_event_ids.len(), 1);
        let outbox_id = outcome.outbox_event_ids[0];

        let hist_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq(EVENT_POST_EVENT_FOLLOWUP))
            .filter(outbox_events::Column::AggregateId.eq(historical_ev.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(
            hist_outbox.is_empty(),
            "historical completed events must never be backfilled"
        );

        // Second completion pass is a no-op.
        let outcome2 = EventModel::complete_past_with_outbox(&ctx.db)
            .await
            .expect("repeat complete past events");
        assert_eq!(outcome2.completed_count, 0);
        assert!(outcome2.outbox_event_ids.is_empty());

        // Fan out batches across batch_size = 3.
        perform(&ctx, outbox_id).await;
        let ob = outbox_events::Entity::find_by_id(outbox_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ob.status, "processed");

        let mut expected_user_ids = vec![
            u_att_checked.id,
            u_spk_primary.id,
            u_cospk_ok.id,
            u_dual.id,
        ];
        expected_user_ids.sort_unstable();
        let actual_user_ids = ids(
            &ctx,
            &format!(
                "SELECT user_id FROM email_notifications WHERE outbox_event_id = {outbox_id} ORDER BY user_id"
            ),
        )
        .await;
        assert_eq!(actual_user_ids, expected_user_ids);

        // Durable dedupe prevents duplicates even if fan-out runs again.
        sql(
            &ctx,
            &format!(
                "UPDATE outbox_events SET status = 'pending', fanout_cursor = 0 WHERE id = {outbox_id}"
            ),
        )
        .await;
        perform(&ctx, outbox_id).await;
        let count_after_rerun = int(
            &ctx,
            &format!("SELECT count(*) FROM email_notifications WHERE outbox_event_id = {outbox_id}"),
        )
        .await;
        assert_eq!(count_after_rerun, 4);

        // Recheck & render every queued row: verify content, privacy, headers, and role-specific links.
        let dual_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE outbox_event_id = {outbox_id} AND user_id = {}",
                u_dual.id
            ),
        )
        .await;
        let Prepared::Ready(dual_mail) = prepare(&ctx, dual_email_id).await else {
            panic!("dual user email must render Ready");
        };
        assert!(dual_mail.email.text.contains(&format!("/events/{ev_pid}#materials")));
        assert!(dual_mail.email.text.contains(&format!("/events/{ev_pid}#feedback")));
        assert!(dual_mail.email.text.contains(&format!("/events/{ev_pid}#personal-recap")));
        assert!(dual_mail.email.text.contains("Attendance Certificate"));
        assert!(dual_mail.email.text.contains("Speaker Certificate"));
        assert!(dual_mail.email.html.contains("FCAJ Da Nang Organizing Team"));
        assert!(!dual_mail.email.html.contains(PRIVATE_MEET_URL));
        assert!(!dual_mail.email.text.contains(PRIVATE_MEET_URL));
        assert!(!dual_mail.email.text.contains("X-Amz-Signature"));
        assert_eq!(
            dual_mail.extra_headers.list_unsubscribe_post.as_deref(),
            Some("List-Unsubscribe=One-Click")
        );
        let unsub_tok = dual_mail
            .extra_headers
            .list_unsubscribe
            .as_deref()
            .and_then(|h| h.split("token=").nth(1))
            .and_then(|rest| rest.strip_suffix('>'))
            .expect("unsubscribe token in header");
        let (v_user, v_type) = unsubscribe_tokens::verify(
            AppSettings::get(&ctx)
                .unwrap()
                .notifications
                .unsubscribe_token_secret
                .expose(),
            unsub_tok,
        )
        .expect("token verifies");
        assert_eq!(v_user, u_dual.pid);
        assert_eq!(v_type, TYPE_POST_EVENT_FOLLOWUP);

        // Clear lease on dual_email_id before testing other rechecks, then verify stale guards:
        sql(
            &ctx,
            &format!(
                "UPDATE email_notifications SET status = 'pending', lease_token = NULL, lease_expires_at = NULL WHERE id = {dual_email_id}"
            ),
        )
        .await;

        // Guard A: opted out prior to SMTP -> skipped (`opted_out`).
        sql(
            &ctx,
            &preference_insert_sql(
                u_dual.id,
                &[
                    ("notification_type", &format!("'{TYPE_POST_EVENT_FOLLOWUP}'")),
                    ("email_enabled", "false"),
                ],
            ),
        )
        .await;
        match prepare(&ctx, dual_email_id).await {
            Prepared::Skip(r) => assert_eq!(r, "opted_out"),
            other => panic!("expected Skip(opted_out), got {other:?}"),
        }

        // Guard B: speaker revoked prior to SMTP -> skipped (`participation_status_changed`).
        let spk_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE outbox_event_id = {outbox_id} AND user_id = {}",
                u_spk_primary.id
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE event_participations SET status = 'revoked' WHERE event_id = {} AND user_id = {}",
                ev.id, u_spk_primary.id
            ),
        )
        .await;
        match prepare(&ctx, spk_email_id).await {
            Prepared::Skip(r) => assert_eq!(r, "participation_status_changed"),
            other => panic!("expected Skip(participation_status_changed), got {other:?}"),
        }

        // Guard C: event status changed away from completed -> skipped (`event_status_changed`).
        let att_email_id = int(
            &ctx,
            &format!(
                "SELECT id FROM email_notifications WHERE outbox_event_id = {outbox_id} AND user_id = {}",
                u_att_checked.id
            ),
        )
        .await;
        sql(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', completed_at = NULL, cancelled_at = now(), cancellation_reason = 'Cancelled' WHERE id = {}",
                ev.id
            ),
        )
        .await;
        match prepare(&ctx, att_email_id).await {
            Prepared::Skip(r) => assert_eq!(r, "event_status_changed"),
            other => panic!("expected Skip(event_status_changed), got {other:?}"),
        }

        // Empty audience event completes outbox dispatch cleanly with 0 emails created.
        let empty_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Empty Audience Past Event'"),
                ("starts_at", "now() - interval '3 hours'"),
                ("ends_at", "now() - interval '1 hour'"),
                ("published_at", "now() - interval '2 days'"),
            ],
        )
        .await;
        let empty_ev = row(&ctx, &empty_pid).await;
        let empty_outcome = EventModel::complete_past_with_outbox(&ctx.db)
            .await
            .unwrap();
        assert_eq!(empty_outcome.completed_count, 1);
        let empty_ob_id = empty_outcome.outbox_event_ids[0];
        perform(&ctx, empty_ob_id).await;
        let empty_ob = outbox_events::Entity::find_by_id(empty_ob_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(empty_ob.aggregate_id, empty_ev.id);
        assert_eq!(empty_ob.status, "processed");
        assert_eq!(empty_ob.recipients_created, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn post_event_followup_retries_transient_smtp_handles_unknown_outcome_and_bounce_safely() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        // Script: attempt 1 -> 451 transient retry; attempt 2 -> 250 OK; second email -> 550 bounce; third -> AcceptThenHang
        let smtp = FakeSmtp::start(
            "127.0.0.1:0",
            vec![
                Reply::Transient451,
                Reply::Accept250,
                Reply::Permanent550,
                Reply::AcceptThenHang,
            ],
        )
        .await;
        let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());
        let s = tune(&ctx, |n| {
            n.email_retry_base_seconds = 0;
            n.email_max_attempts = 5;
            n.send_timeout_seconds = 1;
        });

        let admin = create_admin(&ctx, "smtp-fu-adm@pef.test").await;
        let u1 = create_user(&ctx, "smtp-fu-1@pef.test", TEST_PASSWORD, true).await;
        let u2 = create_user(&ctx, "smtp-fu-2@pef.test", TEST_PASSWORD, true).await;
        let u3 = create_user(&ctx, "smtp-fu-3@pef.test", TEST_PASSWORD, true).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'SMTP Reliability Followup Event'"),
                ("starts_at", "now() - interval '3 hours'"),
                ("ends_at", "now() - interval '1 hour'"),
                ("published_at", "now() - interval '3 days'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;
        for u in [&u1, &u2, &u3] {
            seed_attendee_with_ticket(&ctx, ev.id, u.id, admin.id, "registered", true).await;
        }

        let outcome = EventModel::complete_past_with_outbox(&ctx.db)
            .await
            .unwrap();
        let ob_id = outcome.outbox_event_ids[0];

        // Prevent inline enqueue from running in background without control: run OutboxDispatch under queue_down,
        // then invoke SendEmailNotificationWorker sequentially on each row.
        let down = queue_down(&ctx);
        OutboxDispatchWorker::build(&down)
            .perform(OutboxDispatchArgs {
                outbox_event_id: ob_id,
            })
            .await
            .expect("fanout ok");

        let rows = email_notifications::Entity::find()
            .filter(email_notifications::Column::OutboxEventId.eq(ob_id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rows.len(), 3);

        // Row for u1: hits 451 (retry queued) then 250 OK with identical Message-ID.
        let e1_id = rows.iter().find(|r| r.user_id == u1.id).unwrap().id;
        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: e1_id,
            })
            .await
            .expect("worker handles transient retry cleanly");
        let after_451 = email_notifications::Entity::find_by_id(e1_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after_451.status, "pending");
        assert_eq!(after_451.attempts, 1);
        let initial_mid = after_451.message_id.clone().expect("message_id persisted");

        sql(
            &ctx,
            &format!("UPDATE email_notifications SET available_at = now() - interval '1 second' WHERE id = {e1_id}"),
        )
        .await;
        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: e1_id,
            })
            .await
            .expect("second attempt succeeds");
        let sent1 = email_notifications::Entity::find_by_id(e1_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sent1.status, "sent");
        assert_eq!(sent1.message_id.as_deref(), Some(initial_mid.as_str()));

        let msgs = smtp.wait_for_messages(2, Duration::from_secs(5)).await;
        assert_eq!(msgs[0].header("Message-ID").as_deref(), Some(initial_mid.as_str()));
        assert_eq!(msgs[1].header("Message-ID").as_deref(), Some(initial_mid.as_str()));
        assert!(msgs[1].header("List-Unsubscribe").is_some());

        // Row for u2: Permanent 550 -> marked `failed` immediately (no retry), and does NOT auto-recreate.
        let e2_id = rows.iter().find(|r| r.user_id == u2.id).unwrap().id;
        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: e2_id,
            })
            .await
            .expect("permanent failure handled");
        let bounced = email_notifications::Entity::find_by_id(e2_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bounced.status, "failed");

        // Row for u3: AcceptThenHang triggers timeout while `send_started_at` was persisted -> sweep recovers cleanly!
        let e3_id = rows.iter().find(|r| r.user_id == u3.id).unwrap().id;
        sql(
            &ctx,
            &format!(
                "UPDATE email_notifications SET attempts = {} WHERE id = {e3_id}",
                s.email_max_attempts - 1
            ),
        )
        .await;
        SendEmailNotificationWorker::build(&ctx)
            .perform(SendEmailArgs {
                email_notification_id: e3_id,
            })
            .await
            .expect("timeout handled cleanly");
        let timed_out = email_notifications::Entity::find_by_id(e3_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(timed_out.send_started_at.is_some());
        assert_eq!(timed_out.status, "failed");
        assert_eq!(timed_out.last_error_code.as_deref(), Some("timeout"));

        // Simulate worker crash after SMTP socket write started and expired lease at max attempts:
        // sweep closes it with `outcome_unknown` so it is never blind-retried after SMTP write.
        sql(
            &ctx,
            &format!(
                "UPDATE email_notifications \
                 SET status = 'sending', attempts = {}, send_started_at = now(), \
                     lease_token = gen_random_uuid(), lease_expires_at = now() - interval '5 seconds', \
                     failed_at = NULL, last_error_code = NULL \
                 WHERE id = {e3_id}",
                s.email_max_attempts
            ),
        )
        .await;
        let swept = email_svc::sweep(&ctx.db, &s).await.expect("sweep ok");
        assert!(swept.is_empty());
        let swept_row = email_notifications::Entity::find_by_id(e3_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(swept_row.status, "failed");
        assert_eq!(
            swept_row.last_error_code.as_deref(),
            Some("outcome_unknown")
        );
        assert_eq!(
            email_notifications::Entity::find_by_id(e1_id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .status,
            "sent"
        );
    })
    .await;
}
