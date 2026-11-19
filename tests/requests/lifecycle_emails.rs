//! Feature 1 HTTP request integration tests:
//! - `API-21` (`POST /api/v1/events/{event_id}/speaker-submissions`) -> `speaker_submission.received`
//! - `API-40` (`POST /api/v1/admin/speaker-submissions/{id}/approve`) -> `speaker_submission.reviewed (approved)`
//! - `API-41` (`POST /api/v1/admin/speaker-submissions/{id}/reject`) -> `speaker_submission.reviewed (rejected)`
//!   ONLY when no `requested` fallback is active (Cases A, B, C emit ONLY the fallback outbox row)
//! - `API-34` (`POST /api/v1/events/{id}/cancel`) -> `event.cancelled`
//! - `API-32` (`PATCH /api/v1/events/{id}`) -> material time/venue diff bumps `schedule_revision` +
//!   emits `event.schedule_changed:<id>:<rev>`; draft and non-material edits keep `schedule_revision = 0`.

use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::{email_notifications, outbox_events},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, insert_event, login, registration_insert_sql, row, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn api21_api40_and_api41_emit_speaker_lifecycle_emails_preserving_adr021_fallback_single_email(
) {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f1-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk_approve = create_user(&ctx, "f1-spk-app@example.test", TEST_PASSWORD, true).await;
        let spk_app_token = login(&request, &spk_approve.email, TEST_PASSWORD).await;
        let spk_reject_plain =
            create_user(&ctx, "f1-spk-rej@example.test", TEST_PASSWORD, true).await;
        let spk_rej_token = login(&request, &spk_reject_plain.email, TEST_PASSWORD).await;
        let spk_fb_a = create_user(&ctx, "f1-spk-fba@example.test", TEST_PASSWORD, true).await;
        let spk_fba_token = login(&request, &spk_fb_a.email, TEST_PASSWORD).await;
        let spk_fb_b = create_user(&ctx, "f1-spk-fbb@example.test", TEST_PASSWORD, true).await;
        let spk_fbb_token = login(&request, &spk_fb_b.email, TEST_PASSWORD).await;
        let spk_fb_c = create_user(&ctx, "f1-spk-fbc@example.test", TEST_PASSWORD, true).await;
        let spk_fbc_token = login(&request, &spk_fb_c.email, TEST_PASSWORD).await;
        let spk_fb_cancelled =
            create_user(&ctx, "f1-spk-fbcan@example.test", TEST_PASSWORD, true).await;
        let spk_fbcan_token = login(&request, &spk_fb_cancelled.email, TEST_PASSWORD).await;

        let ev_open = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("capacity", "10"),
                ("max_speakers", "5"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
            ],
        )
        .await;

        // 1. API-21 emits `speaker_submission.received` and delivers `speaker_submission_received`.
        let r_app = request
            .post(&format!("/api/v1/events/{ev_open}/speaker-submissions"))
            .authorization_bearer(&spk_app_token)
            .json(&json!({ "topic_title": "Async Lifetimes" }))
            .await;
        assert_eq!(r_app.status_code(), 201, "{}", r_app.text());
        let sub_app_pid = json_body(&r_app.text())["id"].as_str().unwrap().to_string();

        let rec_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_approve.id))
            .filter(email_notifications::Column::NotificationType.eq("speaker_submission_received"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rec_emails.len(), 1);
        assert_eq!(rec_emails[0].status, "sent");

        // 2. API-40 emits `speaker_submission.reviewed (approved)` once; idempotent repeat emits nothing new.
        for _ in 0..2 {
            let r = request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_app_pid}/approve"
                ))
                .authorization_bearer(&admin_token)
                .json(&json!({ "review_note": "Great abstract!" }))
                .await;
            assert_eq!(r.status_code(), 200, "{}", r.text());
        }
        let app_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_approve.id))
            .filter(email_notifications::Column::NotificationType.eq("speaker_submission_reviewed"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(app_emails.len(), 1);
        assert!(app_emails[0].dedupe_key.ends_with(":approved"));
        assert_eq!(app_emails[0].status, "sent");

        // 3. API-41 WITHOUT fallback emits `speaker_submission.reviewed (rejected)`.
        let r_rej = request
            .post(&format!("/api/v1/events/{ev_open}/speaker-submissions"))
            .authorization_bearer(&spk_rej_token)
            .json(&json!({ "topic_title": "No Fallback Proposal" }))
            .await;
        assert_eq!(r_rej.status_code(), 201);
        let sub_rej_pid = json_body(&r_rej.text())["id"].as_str().unwrap().to_string();

        for _ in 0..2 {
            let r = request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_rej_pid}/reject"
                ))
                .authorization_bearer(&admin_token)
                .json(&json!({ "review_note": "Out of scope for this meetup" }))
                .await;
            assert_eq!(r.status_code(), 200, "{}", r.text());
        }
        let rej_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_reject_plain.id))
            .filter(email_notifications::Column::NotificationType.eq("speaker_submission_reviewed"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rej_emails.len(), 1);
        assert!(rej_emails[0].dedupe_key.ends_with(":rejected"));

        // 4. API-41 WITH `cancelled` fallback ALSO emits `speaker_submission.reviewed (rejected)`.
        let r_fbcan = request
            .post(&format!("/api/v1/events/{ev_open}/speaker-submissions"))
            .authorization_bearer(&spk_fbcan_token)
            .json(&json!({
                "topic_title": "Cancelled Fallback Proposal",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Would still love to attend and network."
            }))
            .await;
        assert_eq!(r_fbcan.status_code(), 201);
        let sub_fbcan_pid = json_body(&r_fbcan.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let cancel_fb = request
            .patch(&format!("/api/v1/me/speaker-submissions/{sub_fbcan_pid}"))
            .authorization_bearer(&spk_fbcan_token)
            .json(&json!({ "attendee_fallback_requested": false }))
            .await;
        assert_eq!(cancel_fb.status_code(), 200, "{}", cancel_fb.text());

        let r = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_fbcan_pid}/reject"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Duplicate topic" }))
            .await;
        assert_eq!(r.status_code(), 200);
        let fbcan_rev = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_fb_cancelled.id))
            .filter(email_notifications::Column::NotificationType.eq("speaker_submission_reviewed"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(fbcan_rev.len(), 1);

        // 5. ADR-021 single-email contract: `requested` fallback Cases A, B, and C emit ONLY the fallback email!
        // Case A: open seats -> `attendee_application_received`
        let r_fba = request
            .post(&format!("/api/v1/events/{ev_open}/speaker-submissions"))
            .authorization_bearer(&spk_fba_token)
            .json(&json!({
                "topic_title": "Fallback Case A",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Excited to attend as participant if not speaking."
            }))
            .await;
        assert_eq!(r_fba.status_code(), 201);
        let sub_fba_pid = json_body(&r_fba.text())["id"].as_str().unwrap().to_string();
        let rej_fba = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_fba_pid}/reject"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Track full" }))
            .await;
        assert_eq!(rej_fba.status_code(), 200);

        // Case B: full event (`registered_count == capacity == 1`) -> `waitlist_joined`
        let ev_full = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("capacity", "1"),
                ("registered_count", "1"),
                ("starts_at", "now() + interval '6 days'"),
                ("ends_at", "now() + interval '6 days 2 hours'"),
            ],
        )
        .await;
        let r_fbb = request
            .post(&format!("/api/v1/events/{ev_full}/speaker-submissions"))
            .authorization_bearer(&spk_fbb_token)
            .json(&json!({
                "topic_title": "Fallback Case B",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Put me on the waitlist if speaker slots are full!"
            }))
            .await;
        assert_eq!(r_fbb.status_code(), 201);
        let sub_fbb_pid = json_body(&r_fbb.text())["id"].as_str().unwrap().to_string();
        let rej_fbb = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_fbb_pid}/reject"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Full lineup" }))
            .await;
        assert_eq!(rej_fbb.status_code(), 200);

        // Case C: registration closed before reject -> `speaker_fallback_unavailable`
        let ev_closing = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("capacity", "10"),
                ("starts_at", "now() + interval '7 days'"),
                ("ends_at", "now() + interval '7 days 2 hours'"),
            ],
        )
        .await;
        let r_fbc = request
            .post(&format!("/api/v1/events/{ev_closing}/speaker-submissions"))
            .authorization_bearer(&spk_fbc_token)
            .json(&json!({
                "topic_title": "Fallback Case C",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Hope to attend if registration is still open."
            }))
            .await;
        assert_eq!(r_fbc.status_code(), 201);
        let sub_fbc_pid = json_body(&r_fbc.text())["id"].as_str().unwrap().to_string();
        crate::support::execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '5 minutes' WHERE id = $1",
            vec![row(&ctx, &ev_closing).await.id.into()],
        )
        .await;
        let rej_fbc = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_fbc_pid}/reject"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Schedule closed" }))
            .await;
        assert_eq!(rej_fbc.status_code(), 200);

        for (uid, expected_fallback_type) in [
            (spk_fb_a.id, "attendee_application_received"),
            (spk_fb_b.id, "waitlist_joined"),
            (spk_fb_c.id, "speaker_fallback_unavailable"),
        ] {
            let reviewed = email_notifications::Entity::find()
                .filter(email_notifications::Column::UserId.eq(uid))
                .filter(
                    email_notifications::Column::NotificationType.eq("speaker_submission_reviewed"),
                )
                .all(&ctx.db)
                .await
                .unwrap();
            assert!(
                reviewed.is_empty(),
                "uid {uid} ({expected_fallback_type}) must NOT receive speaker_submission_reviewed"
            );
            let fb_mail = email_notifications::Entity::find()
                .filter(email_notifications::Column::UserId.eq(uid))
                .filter(email_notifications::Column::NotificationType.eq(expected_fallback_type))
                .all(&ctx.db)
                .await
                .unwrap();
            assert_eq!(
                fb_mail.len(),
                1,
                "uid {uid} receives {expected_fallback_type}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api32_material_diff_bumps_schedule_revision_and_api34_cancel_notifies_participants() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f1-ev-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let u_reg = create_user(&ctx, "f1-ev-reg@example.test", TEST_PASSWORD, true).await;
        let u_spk = create_user(&ctx, "f1-ev-spk@example.test", TEST_PASSWORD, true).await;
        let u_pend = create_user(&ctx, "f1-ev-pend@example.test", TEST_PASSWORD, true).await;
        let u_canc = create_user(&ctx, "f1-ev-canc@example.test", TEST_PASSWORD, true).await;

        // 1. Draft edits keep `schedule_revision = 0` and emit zero `event.schedule_changed` rows.
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let draft_id = row(&ctx, &draft_pid).await.id;
        let s_new = (Utc::now() + Duration::days(10)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let e_new = (Utc::now() + Duration::days(10) + Duration::hours(2))
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let r_draft = request
            .patch(&format!("/api/v1/admin/events/{draft_pid}"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "starts_at": s_new,
                "ends_at": e_new,
                "location": { "type": "in_person", "venue_name": "Draft Hall" }
            }))
            .await;
        assert_eq!(r_draft.status_code(), 200, "{}", r_draft.text());
        assert_eq!(row(&ctx, &draft_pid).await.schedule_revision, 0);
        assert!(outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateId.eq(draft_id))
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());

        // 2. Published event: non-material edits keep `schedule_revision = 0`.
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("location_type", "'hybrid'"),
                ("venue_name", "'Main Stage'"),
                ("venue_address", "'100 Nguyen Hue'"),
                ("online_url", "'https://meet.example.test/room-1'"),
                (
                    "starts_at",
                    "date_trunc('second', now() + interval '8 days')",
                ),
                (
                    "ends_at",
                    "date_trunc('second', now() + interval '8 days 3 hours')",
                ),
            ],
        )
        .await;
        let pub_ev = row(&ctx, &pub_pid).await;

        for (uid, ptype, st) in [
            (u_reg.id, "'attendee'", "'registered'"),
            (u_spk.id, "'speaker'", "'approved'"),
            (u_pend.id, "'attendee'", "'pending'"),
            (u_canc.id, "'attendee'", "'cancelled'"),
        ] {
            let cancelled_at = if st == "'cancelled'" { "now()" } else { "NULL" };
            crate::support::execute(
                &ctx,
                &registration_insert_sql(
                    pub_ev.id,
                    uid,
                    &[
                        ("participation_type", ptype),
                        ("status", st),
                        ("cancelled_at", cancelled_at),
                    ],
                ),
                vec![],
            )
            .await;
        }

        // Non-material PATCH: title, description, capacity, max_speakers, online_url, and identical starts_at/venue.
        let r_nonmat = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "title": "Renamed Meetup Title",
                "description": "Updated description only",
                "capacity": 120,
                "max_speakers": 8,
                "starts_at": pub_ev.starts_at.to_utc().to_rfc3339_opts(SecondsFormat::Secs, true),
                "location": {
                    "type": "hybrid",
                    "venue_name": "Main Stage",
                    "venue_address": "100 Nguyen Hue",
                    "online_url": "https://meet.example.test/new-link-only"
                }
            }))
            .await;
        assert_eq!(r_nonmat.status_code(), 200, "{}", r_nonmat.text());
        assert_eq!(row(&ctx, &pub_pid).await.schedule_revision, 0);
        assert!(outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateId.eq(pub_ev.id))
            .all(&ctx.db)
            .await
            .unwrap()
            .is_empty());

        // 3. Material PATCH #1 (venue change) -> `schedule_revision = 1` + `event.schedule_changed:<id>:1`
        let r_mat1 = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "location": {
                    "type": "hybrid",
                    "venue_name": "Tower B Floor 12",
                    "venue_address": "200 Le Duan",
                    "online_url": "https://meet.example.test/new-link-only"
                }
            }))
            .await;
        assert_eq!(r_mat1.status_code(), 200, "{}", r_mat1.text());
        assert_eq!(row(&ctx, &pub_pid).await.schedule_revision, 1);

        // Material PATCH #2 (time shift) -> `schedule_revision = 2` + `event.schedule_changed:<id>:2`
        let shifted_start = (pub_ev.starts_at.to_utc() + Duration::hours(1))
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let shifted_end = (pub_ev.ends_at.to_utc() + Duration::hours(1))
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let r_mat2 = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "starts_at": shifted_start,
                "ends_at": shifted_end
            }))
            .await;
        assert_eq!(r_mat2.status_code(), 200, "{}", r_mat2.text());
        assert_eq!(row(&ctx, &pub_pid).await.schedule_revision, 2);

        let sc_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateId.eq(pub_ev.id))
            .filter(outbox_events::Column::EventType.eq("event.schedule_changed"))
            .order_by_asc(outbox_events::Column::Id)
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(sc_outbox.len(), 2);
        assert_eq!(
            sc_outbox[0].dedupe_key,
            format!("event.schedule_changed:{}:1", pub_ev.id)
        );
        assert_eq!(
            sc_outbox[1].dedupe_key,
            format!("event.schedule_changed:{}:2", pub_ev.id)
        );

        // Only `registered` + `approved` (2 users * 2 revisions = 4 rows) received `event_schedule_changed`.
        let sc_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(pub_ev.id))
            .filter(email_notifications::Column::NotificationType.eq("event_schedule_changed"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(sc_emails.len(), 4);

        // 4. API-34 (`cancel`) emits `event.cancelled` once and notifies `registered`, `approved`, AND `pending` (3 users).
        for _ in 0..2 {
            let r_cancel = request
                .post(&format!("/api/v1/admin/events/{pub_pid}/cancel"))
                .authorization_bearer(&admin_token)
                .json(&json!({ "reason": "Typhoon warning" }))
                .await;
            assert_eq!(r_cancel.status_code(), 200, "{}", r_cancel.text());
        }
        let cancel_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateId.eq(pub_ev.id))
            .filter(outbox_events::Column::EventType.eq("event.cancelled"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(cancel_outbox.len(), 1);

        let cancel_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(pub_ev.id))
            .filter(email_notifications::Column::NotificationType.eq("event_cancelled"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(
            cancel_emails.len(),
            3,
            "registered + approved + pending receive event_cancelled; cancelled does not"
        );
    })
    .await;
}
