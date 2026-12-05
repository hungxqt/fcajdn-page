//! Integration tests for Phase 2 Feature P2-F04 (Speaker Feedback Digest Export):
//! - BL-06 access matrix (`primary` 200, `accepted co-speaker` 200, `pending/declined/revoked` 404,
//!   non-member `Admin` 404, unrelated user 404, unauthenticated 401)
//! - `viewer.co_speaker_participation.submission_id` populated on `GET /api/v1/events/{id}`
//! - `409 feedback_digest_unavailable` on unapproved submission, unended event, and cancelled event
//! - `min_responses_for_speaker_comments` k-anonymity boundary (`N - 1` vs `N`) & deterministic ordering
//! - Strict session-vs-event metric separation and Q&A count accuracy (excluding hidden questions)
//! - Zero attendee PII / timestamps and zero event-comment cross-leakage across JSON / Markdown / PDF
//! - Markdown injection escaping (`![`, `](`, `<script>`) and sanitized `Content-Disposition` filename
//! - Vietnamese diacritics in `.md` and `.pdf` (`%PDF-1.4`, `/Subtype /Type0`, `< 250 KB`)
//! - `429 rate_limited` enforcement under `RateLimitScope::FeedbackDigestExport`

use std::sync::Arc;

use event_platform::{
    app::App,
    settings::{AppSettings, BucketRule},
};
use loco_rs::{app::AppContext, testing::prelude::*};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header_str(resp: &axum_test::TestResponse, name: &str) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn overwrite_settings(ctx: &AppContext, mutate: impl FnOnce(&mut AppSettings)) {
    let mut next = (*AppSettings::get(ctx).expect("AppSettings")).clone();
    mutate(&mut next);
    ctx.shared_store.insert(Arc::new(next));
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn speaker_digest_bl06_k_anonymity_metrics_export_and_rate_limit() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "digest-admin@example.test").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;

        let _primary = create_user(&ctx, "digest-primary@example.test", TEST_PASSWORD, true).await;
        let primary_tok = login(&request, "digest-primary@example.test", TEST_PASSWORD).await;

        let _co_acc = create_user(&ctx, "digest-co-acc@example.test", TEST_PASSWORD, true).await;
        let co_acc_tok = login(&request, "digest-co-acc@example.test", TEST_PASSWORD).await;

        let _co_pend = create_user(&ctx, "digest-co-pend@example.test", TEST_PASSWORD, true).await;
        let co_pend_tok = login(&request, "digest-co-pend@example.test", TEST_PASSWORD).await;

        let _co_decl = create_user(&ctx, "digest-co-decl@example.test", TEST_PASSWORD, true).await;
        let co_decl_tok = login(&request, "digest-co-decl@example.test", TEST_PASSWORD).await;

        let _co_rev = create_user(&ctx, "digest-co-rev@example.test", TEST_PASSWORD, true).await;
        let co_rev_tok = login(&request, "digest-co-rev@example.test", TEST_PASSWORD).await;

        let _spk2 = create_user(&ctx, "digest-spk2@example.test", TEST_PASSWORD, true).await;
        let spk2_tok = login(&request, "digest-spk2@example.test", TEST_PASSWORD).await;

        let att1 = create_user(&ctx, "digest-att1@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Reviewer Alpha One' WHERE id = $1",
            vec![att1.id.into()],
        )
        .await;
        let att1 = reload(&ctx, att1.id).await;
        let att1_tok = login(&request, &att1.email, TEST_PASSWORD).await;
        let att2 = create_user(&ctx, "digest-att2@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Reviewer Bravo Two' WHERE id = $1",
            vec![att2.id.into()],
        )
        .await;
        let att2 = reload(&ctx, att2.id).await;
        let att2_tok = login(&request, &att2.email, TEST_PASSWORD).await;
        let att3 = create_user(&ctx, "digest-att3@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Reviewer Charlie Three' WHERE id = $1",
            vec![att3.id.into()],
        )
        .await;
        let att3 = reload(&ctx, att3.id).await;
        let att3_tok = login(&request, &att3.email, TEST_PASSWORD).await;
        let att4 = create_user(&ctx, "digest-att4@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Reviewer Delta Four' WHERE id = $1",
            vec![att4.id.into()],
        )
        .await;
        let att4 = reload(&ctx, att4.id).await;
        let att4_tok = login(&request, &att4.email, TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hội thảo AWS Đà Nẵng 2026'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'FPT Complex Đà Nẵng'"),
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "60"),
                ("speaker_applications_enabled", "true"),
                ("qa_enabled", "true"),
                ("qa_require_check_in", "false"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        // Primary speaker submits Talk 1 (Vietnamese topic); spk2 submits Talk 2 and a third unapproved submission.
        let sub1_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&primary_tok)
            .json(&json!({
                "topic_title": "Kiến trúc Serverless tại Đà Nẵng",
                "topic_description": "Thực chiến AWS Lambda và API Gateway.",
                "speaker_bio": "Cloud Architect"
            }))
            .await;
        assert_eq!(sub1_resp.status_code(), 201, "{}", sub1_resp.text());
        let sub1_id = json_body(&sub1_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub2_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&spk2_tok)
            .json(&json!({
                "topic_title": "Container Security Deep Dive",
                "topic_description": "Second talk on the program."
            }))
            .await;
        assert_eq!(sub2_resp.status_code(), 201, "{}", sub2_resp.text());
        let sub2_id = json_body(&sub2_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Pending (never approved) submission on a separate speaker to verify 409 submission_not_approved.
        let unappr_user = create_user(&ctx, "digest-unappr@example.test", TEST_PASSWORD, true).await;
        let unappr_tok = login(&request, &unappr_user.email, TEST_PASSWORD).await;
        let unappr_sub_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
                .with_session(&unappr_tok)
                .json(&json!({ "topic_title": "Pending Talk Title" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Unapproved Talk 1 still returns 409 submission_not_approved on export.
        let unappr_md = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{unappr_sub_id}/feedback-digest.md"
            ))
            .with_session(&unappr_tok)
            .await;
        assert_eq!(unappr_md.status_code(), 409, "{}", unappr_md.text());
        assert_eq!(
            json_body(&unappr_md.text())["error"],
            "feedback_digest_unavailable"
        );
        assert_eq!(
            json_body(&unappr_md.text())["errors"]["reason"],
            "submission_not_approved"
        );

        // Invite 4 co-speakers onto sub1: accepted, pending, declined, accepted->revoked.
        let mut inv_ids = Vec::new();
        for email in [
            "digest-co-acc@example.test",
            "digest-co-pend@example.test",
            "digest-co-decl@example.test",
            "digest-co-rev@example.test",
        ] {
            let r = request
                .post(&format!(
                    "/api/v1/me/speaker-submissions/{sub1_id}/co-speakers"
                ))
                .with_session(&primary_tok)
                .json(&json!({ "email": email }))
                .await;
            assert_eq!(r.status_code(), 201, "{}", r.text());
            inv_ids.push(json_body(&r.text())["id"].as_str().unwrap().to_string());
        }
        let inv_acc = &inv_ids[0];
        let _inv_pend = &inv_ids[1];
        let inv_decl = &inv_ids[2];
        let inv_rev = &inv_ids[3];

        assert_eq!(
            request
                .post(&format!("/api/v1/me/co-speaker-invitations/{inv_acc}/accept"))
                .with_session(&co_acc_tok)
                .json(&json!({ "speaker_bio": "Co-Speaker Accepted" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/me/co-speaker-invitations/{inv_rev}/accept"))
                .with_session(&co_rev_tok)
                .json(&json!({ "speaker_bio": "Co-Speaker Later Revoked" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/me/co-speaker-invitations/{inv_decl}/decline"))
                .with_session(&co_decl_tok)
                .await
                .status_code(),
            200
        );

        // Approve sub1 & sub2.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sub1_id}/approve"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sub2_id}/approve"))
                .with_session(&admin_tok)
                .await
                .status_code(),
            200
        );

        // Revoke co_rev cleanly after approval.
        assert_eq!(
            request
                .delete(&format!(
                    "/api/v1/me/speaker-submissions/{sub1_id}/co-speakers/{inv_rev}"
                ))
                .with_session(&primary_tok)
                .await
                .status_code(),
            204
        );

        // Verify viewer.co_speaker_participation.submission_id points to sub1 for co_acc.
        let ev_detail_co = request
            .get(&format!("/api/v1/events/{event_pid}"))
            .with_session(&co_acc_tok)
            .await;
        assert_eq!(ev_detail_co.status_code(), 200);
        let co_part = &json_body(&ev_detail_co.text())["viewer"]["co_speaker_participation"];
        assert_eq!(co_part["status"], "approved");
        assert_eq!(co_part["submission_id"], sub1_id);

        let sum_url = format!("/api/v1/me/speaker-submissions/{sub1_id}/feedback-summary");
        let md_url = format!("/api/v1/me/speaker-submissions/{sub1_id}/feedback-digest.md");
        let pdf_url = format!("/api/v1/me/speaker-submissions/{sub1_id}/feedback-digest.pdf");

        // Before event ends: summary returns 200 (available=false), exports return 409 event_not_ended!
        let pre_sum = request.get(&sum_url).with_session(&co_acc_tok).await;
        assert_eq!(pre_sum.status_code(), 200, "{}", pre_sum.text());
        assert_eq!(json_body(&pre_sum.text())["available"], false);
        assert_eq!(json_body(&pre_sum.text())["viewer_role"], "co_speaker");

        let pre_md = request.get(&md_url).with_session(&primary_tok).await;
        assert_eq!(pre_md.status_code(), 409, "{}", pre_md.text());
        assert_eq!(
            json_body(&pre_md.text())["errors"]["reason"],
            "event_not_ended"
        );
        let pre_pdf = request.get(&pdf_url).with_session(&co_acc_tok).await;
        assert_eq!(pre_pdf.status_code(), 409, "{}", pre_pdf.text());
        assert_eq!(
            json_body(&pre_pdf.text())["error"],
            "feedback_digest_unavailable"
        );

        // Register & approve 4 attendees; ask Q&A before moving event to completed.
        let mut reg_pids = Vec::new();
        for tok in [&att1_tok, &att2_tok, &att3_tok, &att4_tok] {
            let reg = request
                .post(&format!("/api/v1/events/{event_pid}/registrations"))
                .with_session(tok)
                .json(&json!({ "reason": "Joining event" }))
                .await;
            assert_eq!(reg.status_code(), 201, "{}", reg.text());
            let rpid = json_body(&reg.text())["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{rpid}/approve"))
                    .with_session(&admin_tok)
                    .await
                    .status_code(),
                200
            );
            reg_pids.push(rpid);
        }

        // Seed 3 Q&A on Talk 1 (1 answered, 1 open, 1 hidden) + 1 event-wide open Q&A + 1 Talk 2 open Q&A.
        let q1_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/questions"))
                .with_session(&att1_tok)
                .json(&json!({
                    "body": "How should we size Lambda memory for cold start?",
                    "is_anonymous": false,
                    "submission_id": sub1_id
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{event_pid}/questions/{q1_id}"))
                .with_session(&admin_tok)
                .json(&json!({ "status": "answered" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{event_pid}/questions"))
                .with_session(&att2_tok)
                .json(&json!({
                    "body": "Does API Gateway REST support custom authorizers here?",
                    "is_anonymous": false,
                    "submission_id": sub1_id
                }))
                .await
                .status_code(),
            201
        );
        let q_hidden_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/questions"))
                .with_session(&att3_tok)
                .json(&json!({
                    "body": "Moderated hidden question",
                    "is_anonymous": false,
                    "submission_id": sub1_id
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/events/{event_pid}/questions/{q_hidden_id}"
                ))
                .with_session(&admin_tok)
                .json(&json!({ "status": "hidden" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{event_pid}/questions"))
                .with_session(&att4_tok)
                .json(&json!({
                    "body": "Will event slides be posted afterwards?",
                    "is_anonymous": false
                }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{event_pid}/questions"))
                .with_session(&att4_tok)
                .json(&json!({
                    "body": "Question only for second talk",
                    "is_anonymous": false,
                    "submission_id": sub2_id
                }))
                .await
                .status_code(),
            201
        );

        // Move event into completed state!
        execute(
            &ctx,
            "UPDATE events
                SET status = 'completed',
                    completed_at = now(),
                    starts_at = now() - interval '6 hours',
                    ends_at = now() - interval '2 hours'
              WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        // Verify check-in = None case before checking anyone in!
        let no_checkin_sum = request.get(&sum_url).with_session(&primary_tok).await;
        assert_eq!(no_checkin_sum.status_code(), 200);
        let no_checkin_json = json_body(&no_checkin_sum.text());
        assert_eq!(no_checkin_json["event_metrics"]["confirmed_attendee_count"], 4);
        assert!(no_checkin_json["event_metrics"]["checked_in_attendee_count"].is_null());
        assert!(no_checkin_json["session_metrics"]["response_rate_of_event_check_ins_pct"].is_null());

        // Check in att1, att2, att3 (3 of 4 attendees) via historical event_check_ins rows once event completed.
        for (tok, rpid) in [(&att1_tok, &reg_pids[0]), (&att2_tok, &reg_pids[1]), (&att3_tok, &reg_pids[2])] {
            let tkt_resp = request
                .get(&format!("/api/v1/me/participations/{rpid}/ticket"))
                .with_session(tok)
                .await;
            assert_eq!(tkt_resp.status_code(), 200, "{}", tkt_resp.text());
            let _ticket_id = json_body(&tkt_resp.text())["ticket_id"]
                .as_str()
                .unwrap()
                .to_string();
            let part_pid = uuid::Uuid::parse_str(rpid).unwrap();
            execute(
                &ctx,
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, method, checked_in_by)
                 SELECT gen_random_uuid(), t.id, p.event_id, p.user_id, 'manual', $2::bigint
                   FROM event_participations p
                   JOIN event_tickets t ON t.participation_id = p.id
                  WHERE p.pid = $1::uuid",
                vec![part_pid.into(), admin.id.into()],
            )
            .await;
        }

        // BL-06 access matrix across summary, md, pdf!
        assert_eq!(request.get(&md_url).await.status_code(), 401);
        assert_eq!(request.get(&pdf_url).await.status_code(), 401);
        for unauthorized in [&admin_tok, &co_pend_tok, &co_decl_tok, &co_rev_tok, &spk2_tok, &att1_tok] {
            assert_eq!(
                request.get(&sum_url).with_session(unauthorized).await.status_code(),
                404
            );
            assert_eq!(
                request.get(&md_url).with_session(unauthorized).await.status_code(),
                404
            );
            assert_eq!(
                request.get(&pdf_url).with_session(unauthorized).await.status_code(),
                404
            );
        }

        // Submit event-level feedback and Talk 2 feedback (must NEVER leak into Talk 1 digest!).
        assert_eq!(
            request
                .put(&format!("/api/v1/events/{event_pid}/my-feedback"))
                .with_session(&att4_tok)
                .json(&json!({
                    "overall_rating": 3,
                    "comment": "EVENT-SECRET-OVERALL-COMMENT-XYZ"
                }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub2_id}/my-feedback"
                ))
                .with_session(&att4_tok)
                .json(&json!({
                    "rating": 1,
                    "comment": "TALK-TWO-ONLY"
                }))
                .await
                .status_code(),
            201
        );

        // Enforce threshold = 3 via runtime settings.
        overwrite_settings(&ctx, |s| {
            s.feedback.min_responses_for_speaker_comments = 3;
        });

        // Submit 2 ratings on Talk 1 (N - 1 = 2 < 3 -> comments MUST remain hidden!).
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback"
                ))
                .with_session(&att1_tok)
                .json(&json!({
                    "rating": 5,
                    "comment": "Awesome! ![tracker](https://evil.test/px.png) [click](javascript:alert(1)) <script>alert(1)</script>"
                }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback"
                ))
                .with_session(&att2_tok)
                .json(&json!({
                    "rating": 4,
                    "comment": "Tuyệt vời tại Đà Nẵng!"
                }))
                .await
                .status_code(),
            201
        );

        let below_sum = request.get(&sum_url).with_session(&co_acc_tok).await;
        assert_eq!(below_sum.status_code(), 200);
        let below_json = json_body(&below_sum.text());
        assert_eq!(below_json["rating_count"], 2);
        assert_eq!(below_json["average_rating"], 4.5);
        assert_eq!(below_json["comments_visible"], false);
        assert_eq!(
            below_json["comments_suppressed_reason"],
            "below_anonymity_threshold"
        );
        assert_eq!(below_json["comments"], json!([]));

        let below_md = request.get(&md_url).with_session(&primary_tok).await;
        assert_eq!(below_md.status_code(), 200);
        let below_md_text = below_md.text();
        assert!(below_md_text.contains("below the k-anonymity threshold of 3"));
        assert!(!below_md_text.contains("Tuyệt vời tại Đà Nẵng!"));

        // Submit 3rd rating on Talk 1 (reaches k-anonymity threshold = 3!).
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback"
                ))
                .with_session(&att3_tok)
                .json(&json!({
                    "rating": 5,
                    "comment": "Very practical Serverless demo"
                }))
                .await
                .status_code(),
            201
        );

        let full_sum = request.get(&sum_url).with_session(&co_acc_tok).await;
        assert_eq!(full_sum.status_code(), 200, "{}", full_sum.text());
        let full_raw = full_sum.text();
        let full_json = json_body(&full_raw);

        assert_eq!(full_json["available"], true);
        assert_eq!(full_json["viewer_role"], "co_speaker");
        assert_eq!(full_json["min_responses_threshold"], 3);
        assert_eq!(full_json["comments_visible"], true);
        assert!(full_json["comments_suppressed_reason"].is_null());

        // Strict metric separation: Talk 1 vs Event!
        assert_eq!(full_json["session_metrics"]["rating_count"], 3);
        assert_eq!(full_json["session_metrics"]["average_rating"], 4.67);
        assert_eq!(full_json["session_metrics"]["qa_questions_count"], 2); // 1 answered + 1 open; hidden excluded!
        assert_eq!(full_json["session_metrics"]["qa_answered_count"], 1);
        assert_eq!(
            full_json["session_metrics"]["response_rate_of_event_check_ins_pct"],
            100.0
        );

        assert_eq!(full_json["event_metrics"]["confirmed_attendee_count"], 4);
        assert_eq!(full_json["event_metrics"]["checked_in_attendee_count"], 3);
        assert_eq!(full_json["event_metrics"]["overall_rating_count"], 1);
        assert_eq!(full_json["event_metrics"]["overall_average_rating"], 3.0);
        assert_eq!(full_json["event_metrics"]["total_qa_questions_count"], 4); // 2 Talk1 + 1 Event + 1 Talk2

        // Deterministic (rating DESC, sha256) ordering: two 5-star comments precede the 4-star one.
        let comments = full_json["comments"].as_array().unwrap();
        assert_eq!(comments.len(), 3);
        assert_eq!(comments[0]["rating"], 5);
        assert_eq!(comments[1]["rating"], 5);
        assert_eq!(comments[2]["rating"], 4);

        // Export Markdown & check escaping, headers, Vietnamese content, zero PII/event-comment leakage.
        let full_md = request.get(&md_url).with_session(&co_acc_tok).await;
        assert_eq!(full_md.status_code(), 200);
        assert_eq!(
            header_str(&full_md, "content-type").as_deref(),
            Some("text/markdown; charset=utf-8")
        );
        assert_eq!(
            header_str(&full_md, "cache-control").as_deref(),
            Some("private, no-store")
        );
        assert_eq!(
            header_str(&full_md, "x-content-type-options").as_deref(),
            Some("nosniff")
        );
        let md_disp = header_str(&full_md, "content-disposition").unwrap();
        assert!(md_disp.starts_with("attachment; filename=\"feedback-digest-"));
        assert!(md_disp.ends_with(".md\""));
        let md_text = full_md.text();
        assert!(md_text.contains("Kiến trúc Serverless tại Đà Nẵng"));
        assert!(md_text.contains("Tuyệt vời tại Đà Nẵng"));
        assert!(!md_text.contains("!["));
        assert!(!md_text.contains("]("));
        assert!(!md_text.contains("<script"));

        // Export PDF & verify %PDF-1.4, Type0/CIDFontType2, < 250 KB, security headers.
        let full_pdf = request.get(&pdf_url).with_session(&primary_tok).await;
        assert_eq!(full_pdf.status_code(), 200);
        assert_eq!(
            header_str(&full_pdf, "content-type").as_deref(),
            Some("application/pdf")
        );
        assert_eq!(
            header_str(&full_pdf, "cache-control").as_deref(),
            Some("private, no-store")
        );
        assert_eq!(
            header_str(&full_pdf, "x-content-type-options").as_deref(),
            Some("nosniff")
        );
        let pdf_disp = header_str(&full_pdf, "content-disposition").unwrap();
        assert!(pdf_disp.starts_with("attachment; filename=\"feedback-digest-"));
        assert!(pdf_disp.ends_with(".pdf\""));
        let pdf_bytes = full_pdf.as_bytes();
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
        assert!(pdf_bytes.len() < 250 * 1024);
        let pdf_lossy = String::from_utf8_lossy(pdf_bytes);
        assert!(pdf_lossy.contains("/Subtype /Type0"));
        assert!(pdf_lossy.contains("/CIDFontType2"));
        assert!(pdf_lossy.contains("/ToUnicode"));

        // Ensure zero reviewer PII or unrelated event/talk comments leak in JSON, Markdown, or PDF.
        for forbidden in [
            att1.email.as_str(),
            att2.email.as_str(),
            att3.email.as_str(),
            att4.email.as_str(),
            att1.name.as_str(),
            att2.name.as_str(),
            att3.name.as_str(),
            &att1.pid.to_string(),
            &att2.pid.to_string(),
            "EVENT-SECRET-OVERALL-COMMENT-XYZ",
            "TALK-TWO-ONLY",
        ] {
            assert!(!full_raw.contains(forbidden), "JSON leaked {forbidden}");
            assert!(!md_text.contains(forbidden), "MD leaked {forbidden}");
            assert!(!pdf_lossy.contains(forbidden), "PDF leaked {forbidden}");
        }

        // Cancelled event returns 409 feedback_digest_unavailable on exports.
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Test cancellation' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let canc_md = request.get(&md_url).with_session(&primary_tok).await;
        assert_eq!(canc_md.status_code(), 409);
        assert_eq!(
            json_body(&canc_md.text())["errors"]["reason"],
            "event_cancelled"
        );
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', cancelled_at = NULL, cancellation_reason = NULL WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        // 429 RateLimitScope::FeedbackDigestExport enforcement.
        overwrite_settings(&ctx, |s| {
            s.http_rate_limit.enabled = true;
            s.http_rate_limit.feedback_digest_export = BucketRule::new(2, 2);
        });
        assert_eq!(
            request.get(&md_url).with_session(&primary_tok).await.status_code(),
            200
        );
        assert_eq!(
            request.get(&pdf_url).with_session(&primary_tok).await.status_code(),
            200
        );
        let limited = request.get(&md_url).with_session(&primary_tok).await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert_eq!(json_body(&limited.text())["error"], "rate_limited");
        assert!(header_str(&limited, "retry-after").is_some());
    })
    .await;
}
