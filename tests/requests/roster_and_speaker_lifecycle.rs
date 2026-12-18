//! Integration tests for Finding 10:
//! - `API-97`: `GET /api/v1/admin/events/{event_id}/roster.csv`
//! - `API-98`: `POST /api/v1/admin/speaker-submissions/{id}/revoke`
//! - `API-99`: `POST /api/v1/admin/speaker-submissions/{id}/request-changes`
//! - `API-100`: `POST /api/v1/me/speaker-submissions/{id}/resubmit`
//! - Revision-requested editing & withdrawal (`API-24`, `API-25`) and revoked terminal guards.

use axum::http::header;
use event_platform::{
    app::App,
    models::_entities::{email_notifications, speaker_submissions},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn api92_roster_csv_enforces_admin_filters_bom_crlf_and_formula_escaping() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "roster-admin@example.test").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk_ok = create_user(&ctx, "spk.ok@example.test", TEST_PASSWORD, true).await;
        let spk_ok_tok = login(&request, &spk_ok.email, TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec!["=HYPERLINK(\"http://evil\",\"Alice\")".into(), spk_ok.id.into()],
        )
        .await;

        let spk_pend = create_user(&ctx, "spk.pend@example.test", TEST_PASSWORD, true).await;
        let spk_pend_tok = login(&request, &spk_pend.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .with_session(&spk_pend_tok)
            .json(&json!({ "name": "Pending Speaker Bob" }))
            .await;

        let att_ok = create_user(&ctx, "att.ok@example.test", TEST_PASSWORD, true).await;
        let att_ok_tok = login(&request, &att_ok.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .with_session(&att_ok_tok)
            .json(&json!({ "name": "Confirmed Carol" }))
            .await;

        let att_wait = create_user(&ctx, "att.wait@example.test", TEST_PASSWORD, true).await;
        let att_wait_tok = login(&request, &att_wait.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .with_session(&att_wait_tok)
            .json(&json!({ "name": "Pending Dave" }))
            .await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Roster Export Conf'"),
                ("capacity", "1"),
                ("max_speakers", "5"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
            ],
        )
        .await;

        // Approved speaker with formula-triggering topic title (`+1+2, Track A`).
        let sub_ok = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_ok_tok)
            .json(&json!({ "topic_title": "+1+2, Track A" }))
            .await;
        assert_eq!(sub_ok.status_code(), 201, "{}", sub_ok.text());
        let sub_ok_id = json_body(&sub_ok.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_ok_id}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Pending speaker.
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
                .with_session(&spk_pend_tok)
                .json(&json!({ "topic_title": "Pending Topic" }))
                .await
                .status_code(),
            201
        );

        // Confirmed attendee fills capacity=1; Dave stays pending.
        let reg_carol = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&att_ok_tok)
            .json(&json!({ "reason": "Confirmed attendee registration" }))
            .await;
        assert_eq!(reg_carol.status_code(), 201, "{}", reg_carol.text());
        let reg_carol_id = json_body(&reg_carol.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_carol_id}/approve"))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        // A second pending attendee is seeded by SQL so the roster proves unconfirmed rows are
        // excluded by default and included with include=all.
        execute(
            &ctx,
            &crate::support::registration_insert_sql(
                row(&ctx, &ev_pid).await.id,
                att_wait.id,
                &[("status", "'pending'")],
            ),
            vec![],
        )
        .await;

        let event = row(&ctx, &ev_pid).await;
        execute(
            &ctx,
            "WITH attendee AS (
                 UPDATE event_participations SET reconfirmation_status = 'pending'
                  WHERE pid = $1 RETURNING id, event_id, user_id
             )
             INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by,
                                          checked_in_at, method)
             SELECT gen_random_uuid(), t.id, attendee.event_id, attendee.user_id, $2,
                    '2020-01-01T00:00:00Z', 'manual'
               FROM attendee JOIN event_tickets t ON t.participation_id = attendee.id",
            vec![Uuid::parse_str(&reg_carol_id).unwrap().into(), admin.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec!["+Carol, \"Attendee\"".into(), att_ok.id.into()],
        ).await;

        // Access control & validation checks.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
                .with_session(&att_ok_tok)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!(
                    "/api/v1/admin/events/{ev_pid}/roster.csv?include=bogus"
                ))
                .with_session(&admin_tok)
                .await
                .status_code(),
            400
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv?type=bogus"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            400
        );

        // Default confirmed export: BOM, headers, speakers first, formula-hardened cells, excludes pending rows.
        let confirmed = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(confirmed.status_code(), 200, "{}", confirmed.text());
        assert_eq!(
            confirmed.header(header::CONTENT_TYPE).to_str().unwrap(),
            "text/csv; charset=utf-8"
        );
        assert_eq!(
            confirmed
                .header(header::X_CONTENT_TYPE_OPTIONS)
                .to_str()
                .unwrap(),
            "nosniff"
        );
        assert_eq!(
            confirmed.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        assert_eq!(
            confirmed
                .header(header::CONTENT_DISPOSITION)
                .to_str()
                .unwrap(),
            format!(r#"attachment; filename="event-{ev_pid}-roster.csv""#)
        );

        let bytes = confirmed.as_bytes();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let text = confirmed.text();
        let body = text.trim_start_matches('\u{FEFF}');
        let lines: Vec<&str> = body.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(
            lines[0],
            "name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at"
        );
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[1].contains("spk.ok@example.test"), "{}", lines[1]);
        assert!(
            lines[1].contains("\"'=HYPERLINK(\"\"http://evil\"\",\"\"Alice\"\")\""),
            "{}",
            lines[1]
        );
        assert!(lines[1].contains("\"'+1+2, Track A\""), "{}", lines[1]);
        assert!(lines[2].contains("att.ok@example.test"), "{}", lines[2]);

        assert!(lines[2].contains("\"'+Carol, \"\"Attendee\"\"\""));
        assert!(lines[2].contains(",2020-01-01T00:00:00Z,"));
        let explicit = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/roster.csv?include=confirmed"))
            .with_session(&admin_tok)
            .await;
        assert_eq!(explicit.status_code(), 200);
        assert_eq!(explicit.as_bytes(), confirmed.as_bytes());

        let registrations = request
            .get(&format!(
                "/api/v1/admin/events/{}/registrations.csv?expected_count=1&reconfirmation_status=pending",
                event.pid
            ))
            .with_session(&admin_tok)
            .await;
        assert_eq!(registrations.status_code(), 200, "{}", registrations.text());
        assert_eq!(registrations.header(header::CONTENT_TYPE), "text/csv; charset=utf-8");
        assert_eq!(registrations.header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
        assert_eq!(registrations.header(header::CACHE_CONTROL), "no-store");
        assert_eq!(
            registrations.header(header::CONTENT_DISPOSITION).to_str().unwrap(),
            format!(r#"attachment; filename="event-{ev_pid}-registrations.csv""#)
        );
        assert!(registrations.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(registrations.text(), format!("\u{FEFF}{}\r\n{}\r\n", lines[0], lines[2]));

        // include=all includes pending speaker and pending attendee.
        let all = request
            .get(&format!(
                "/api/v1/admin/events/{ev_pid}/roster.csv?include=all"
            ))
            .with_session(&admin_tok)
            .await;
        assert_eq!(all.status_code(), 200);
        let all_text = all.text();
        assert!(all_text.contains("spk.pend@example.test"));
        assert!(all_text.contains("att.wait@example.test"));

        // type=speaker & type=attendee filtering.
        let spk_only = request
            .get(&format!(
                "/api/v1/admin/events/{ev_pid}/roster.csv?type=speaker"
            ))
            .with_session(&admin_tok)
            .await;
        let spk_only_text = spk_only.text();
        assert!(spk_only_text.contains("spk.ok@example.test"));
        assert!(!spk_only_text.contains("att.ok@example.test"));

        let att_only = request
            .get(&format!(
                "/api/v1/admin/events/{ev_pid}/roster.csv?type=attendee"
            ))
            .with_session(&admin_tok)
            .await;
        let att_only_text = att_only.text();
        assert!(att_only_text.contains("att.ok@example.test"));
        assert!(!att_only_text.contains("spk.ok@example.test"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api93_94_95_speaker_request_changes_resubmit_withdraw_and_revoke_lifecycle() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "spk-lc-admin@example.test").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk_a = create_user(&ctx, "spk.a@example.test", TEST_PASSWORD, true).await;
        let spk_a_tok = login(&request, &spk_a.email, TEST_PASSWORD).await;
        let spk_b = create_user(&ctx, "spk.b@example.test", TEST_PASSWORD, true).await;
        let spk_b_tok = login(&request, &spk_b.email, TEST_PASSWORD).await;
        let spk_c = create_user(&ctx, "spk.c@example.test", TEST_PASSWORD, true).await;
        let spk_c_tok = login(&request, &spk_c.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Speaker Lifecycle Conf'"),
                ("capacity", "20"),
                ("max_speakers", "3"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 3 hours'"),
                (
                    "speaker_application_closes_at",
                    "now() + interval '1 hour'",
                ),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        // Create submissions A, B, C (to be approved & revoked).
        let sub_a_res = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_a_tok)
            .json(&json!({ "topic_title": "Draft Async Talk" }))
            .await;
        assert_eq!(sub_a_res.status_code(), 201, "{}", sub_a_res.text());
        let sub_a_pid = json_body(&sub_a_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let sub_a_uuid = Uuid::parse_str(&sub_a_pid).unwrap();

        let sub_b_res = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_b_tok)
            .json(&json!({
                "topic_title": "Withdrawable Revision Talk"
            }))
            .await;
        assert_eq!(sub_b_res.status_code(), 201, "{}", sub_b_res.text());
        let sub_b_pid = json_body(&sub_b_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub_c_res = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_c_tok)
            .json(&json!({
                "topic_title": "Approved Then Revoked Talk",
                "speaker_share_slides": true
            }))
            .await;
        assert_eq!(sub_c_res.status_code(), 201, "{}", sub_c_res.text());
        let sub_c_pid = json_body(&sub_c_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Role & cross-owner guards.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_a_pid}/request-changes"
                ))
                .with_session(&spk_a_tok)
                .json(&json!({ "review_note": "Nope" }))
                .await
                .status_code(),
            403
        );
        // Pending speaker proposals CAN now be rejected or revoked directly (before approval);
        // verify non-reviewer still hits 403 on revoke too.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_a_pid}/revoke"
                ))
                .with_session(&spk_a_tok)
                .json(&json!({ "review_note": "Self-revoke blocked" }))
                .await
                .status_code(),
            403
        );

        // 1. API-99 Request changes on pending proposal -> revision_requested, revision_count=1, notification sent.
        let req_chg = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_a_pid}/request-changes"
            ))
            .with_session(&admin_tok)
            .json(&json!({ "review_note": "Add tokio benchmark numbers" }))
            .await;
        assert_eq!(req_chg.status_code(), 200, "{}", req_chg.text());
        assert_eq!(
            req_chg.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let chg_json = json_body(&req_chg.text());
        assert_eq!(chg_json["status"], "revision_requested");
        assert_eq!(chg_json["review_note"], "Add tokio benchmark numbers");

        let sub_a_db = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Pid.eq(sub_a_uuid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub_a_db.revision_count, 1);

        let rev_req_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_a.id))
            .filter(
                email_notifications::Column::NotificationType
                    .eq("speaker_submission_revision_requested"),
            )
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rev_req_emails.len(), 1);
        assert_eq!(rev_req_emails[0].status, "sent");

        // Owner sees can_edit & can_manage_files both true in revision_requested; another speaker cannot resubmit.
        let mine_a = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_a_pid}"))
            .with_session(&spk_a_tok)
            .await;
        assert_eq!(mine_a.status_code(), 200);
        let mine_a_json = json_body(&mine_a.text());
        assert_eq!(mine_a_json["can_edit"], true);
        assert_eq!(mine_a_json["can_manage_files"], true);

        assert_eq!(
            request
                .post(&format!("/api/v1/me/speaker-submissions/{sub_a_pid}/resubmit"))
                .with_session(&spk_b_tok)
                .await
                .status_code(),
            404
        );

        // Close speaker_application_closes_at into the past: revision edits + resubmit still succeed until starts_at!
        execute(
            &ctx,
            "UPDATE events SET speaker_application_closes_at = now() - interval '10 minutes' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        let edit_a = request
            .patch(&format!("/api/v1/me/speaker-submissions/{sub_a_pid}"))
            .with_session(&spk_a_tok)
            .json(&json!({ "topic_title": "Benchmarked Async Talk" }))
            .await;
        assert_eq!(edit_a.status_code(), 200, "{}", edit_a.text());

        let resub_a = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_a_pid}/resubmit"))
            .with_session(&spk_a_tok)
            .await;
        assert_eq!(resub_a.status_code(), 200, "{}", resub_a.text());
        assert_eq!(
            resub_a.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        assert_eq!(json_body(&resub_a.text())["status"], "pending");

        // Idempotent repeat of resubmit on pending revised proposal -> 200.
        let resub_idem = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_a_pid}/resubmit"))
            .with_session(&spk_a_tok)
            .await;
        assert_eq!(resub_idem.status_code(), 200);

        // Admin approves revised sub_a -> approved_speaker_count=1.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_a_pid}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        assert_eq!(row(&ctx, &ev_pid).await.approved_speaker_count, 1);

        // 2. Withdrawing a `revision_requested` proposal succeeds without creating fallback artifacts.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_b_pid}/request-changes"
                ))
                .with_session(&admin_tok)
                .json(&json!({ "review_note": "Clarify outline" }))
                .await
                .status_code(),
            200
        );
        let withdraw_b = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_b_pid}/withdraw"
            ))
            .with_session(&spk_b_tok)
            .await;
        assert_eq!(withdraw_b.status_code(), 200, "{}", withdraw_b.text());
        assert_eq!(json_body(&withdraw_b.text())["status"], "withdrawn");
        // 3. API-98 Revoke approved submission C: decrements speaker counter, sends email, removes from public program, blocks withdraw/resubmit.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_c_pid}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        assert_eq!(row(&ctx, &ev_pid).await.approved_speaker_count, 2);

        let prog_before = request.get(&format!("/api/v1/events/{ev_pid}/program")).await;
        assert_eq!(prog_before.status_code(), 200);
        assert!(prog_before.text().contains("Approved Then Revoked Talk"));

        let revoke_c = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_c_pid}/revoke"
            ))
            .with_session(&admin_tok)
            .json(&json!({ "review_note": "Speaker conflict discovered" }))
            .await;
        assert_eq!(revoke_c.status_code(), 200, "{}", revoke_c.text());
        assert_eq!(
            revoke_c.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let rev_c_json = json_body(&revoke_c.text());
        assert_eq!(rev_c_json["status"], "revoked");
        assert_eq!(rev_c_json["review_note"], "Speaker conflict discovered");
        assert_eq!(row(&ctx, &ev_pid).await.approved_speaker_count, 1);

        // Idempotent second revoke keeps counter at 1.
        let revoke_c_idem = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_c_pid}/revoke"
            ))
            .with_session(&admin_tok)
            .json(&json!({ "review_note": "Duplicate click" }))
            .await;
        assert_eq!(revoke_c_idem.status_code(), 200);
        assert_eq!(row(&ctx, &ev_pid).await.approved_speaker_count, 1);

        let rev_emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(spk_c.id))
            .filter(
                email_notifications::Column::NotificationType.eq("speaker_submission_revoked"),
            )
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rev_emails.len(), 1);
        assert_eq!(rev_emails[0].status, "sent");

        // Revoked speaker disappears from public program and cannot withdraw or resubmit.
        let prog_after = request.get(&format!("/api/v1/events/{ev_pid}/program")).await;
        assert_eq!(prog_after.status_code(), 200);
        assert!(!prog_after.text().contains("Approved Then Revoked Talk"));
        assert!(prog_after.text().contains("Benchmarked Async Talk"));

        let wd_revoked = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_c_pid}/withdraw"
            ))
            .with_session(&spk_c_tok)
            .await;
        assert_eq!(wd_revoked.status_code(), 409, "{}", wd_revoked.text());

        let resub_revoked = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_c_pid}/resubmit"
            ))
            .with_session(&spk_c_tok)
            .await;
        assert_eq!(resub_revoked.status_code(), 409, "{}", resub_revoked.text());
    })
    .await;
}
