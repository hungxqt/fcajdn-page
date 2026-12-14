//! End-to-end HTTP request tests for Feature 5 (`API-78..83`, Plan 5 Tasks 2 & 3):
//! - `API-78` (`GET /api/v1/events/{event_id}/my-feedback`)
//! - `API-79` (`PUT /api/v1/events/{event_id}/my-feedback`)
//! - `API-80` (`PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback`)
//! - `API-81` (`GET /api/v1/me/speaker-submissions/{id}/feedback-summary`, `BL-06` + strict anonymization)
//! - `API-82` (`GET /api/v1/admin/events/{event_id}/feedback-summary`)
//! - `API-83` (`GET /api/v1/admin/events/{event_id}/feedback`)
//! - Non-leakage on public endpoints (`API-14..16`)

use std::sync::Arc;

use event_platform::{
    app::App, models::event_tickets::Model as TicketModel, settings::AppSettings,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, fetch_guest_csrf, insert_event, login, row,
    TestRequestSessionExt, TEST_PASSWORD,
};

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn sorted_keys(v: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn overwrite_feedback_settings(
    ctx: &AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::FeedbackSettings),
) {
    let mut next = (*AppSettings::get(ctx).expect("AppSettings")).clone();
    mutate(&mut next.feedback);
    ctx.shared_store.insert(Arc::new(next));
}

#[tokio::test]
#[serial]
async fn attendee_feedback_window_lifecycle_eligibility_and_validation() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "fb-admin@example.test").await;
        let admin_token = login(&request, "fb-admin@example.test", TEST_PASSWORD).await;
        let _att = create_user(&ctx, "fb-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, "fb-att@example.test", TEST_PASSWORD).await;
        let _pending_user = create_user(&ctx, "fb-pend@example.test", TEST_PASSWORD, true).await;
        let pending_token = login(&request, "fb-pend@example.test", TEST_PASSWORD).await;
        let _outsider = create_user(&ctx, "fb-out@example.test", TEST_PASSWORD, true).await;
        let outsider_token = login(&request, "fb-out@example.test", TEST_PASSWORD).await;
        let _spk1 = create_user(&ctx, "fb-spk1@example.test", TEST_PASSWORD, true).await;
        let spk1_token = login(&request, "fb-spk1@example.test", TEST_PASSWORD).await;
        let _spk_unapproved = create_user(&ctx, "fb-spku@example.test", TEST_PASSWORD, true).await;
        let spk_unapproved_token = login(&request, "fb-spku@example.test", TEST_PASSWORD).await;

        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let other_event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("capacity", "20"), ("speaker_applications_enabled", "true")],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        // Apply & approve `att`; leave `pending_user` pending.
        let reg_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/registrations"))
                .with_session(&att_token)
                .json(&json!({ "reason": "Attending meetup" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .with_session(&admin_token)
            .await;

        request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&pending_token)
            .json(&json!({ "reason": "Still pending" }))
            .await;

        // Approved talk `sub1` by `spk1`, pending talk `sub_pending` by `spk_unapproved`,
        // and approved talk `sub_other_ev` on `other_event_pid`.
        let sub1_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
                .with_session(&spk1_token)
                .json(&json!({
                    "topic_title": "Lock Ordering in Practice",
                    "topic_description": "Avoiding deadlocks in PostgreSQL.",
                    "speaker_bio": "Systems engineer"
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub1_id}/approve"
            ))
            .with_session(&admin_token)
            .await;

        let sub_pending_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
                .with_session(&spk_unapproved_token)
                .json(&json!({
                    "topic_title": "Pending Proposal",
                    "topic_description": "Not approved.",
                    "speaker_bio": "Dev"
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();

        let sub_other_ev_id = json_body(
            &request
                .post(&format!(
                    "/api/v1/events/{other_event_pid}/speaker-submissions"
                ))
                .with_session(&spk1_token)
                .json(&json!({
                    "topic_title": "Other Event Talk",
                    "topic_description": "Different event.",
                    "speaker_bio": "Systems engineer"
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_other_ev_id}/approve"
            ))
            .with_session(&admin_token)
            .await;

        let my_fb_url = format!("/api/v1/events/{event_pid}/my-feedback");
        let ses_fb_url = format!("/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback");

        // 0. Guest -> 401; draft/unknown event -> 404.
        let guest = fetch_guest_csrf(&request).await;
        assert_eq!(request.get(&my_fb_url).await.status_code(), 401);
        assert_eq!(
            request
                .put(&my_fb_url)
                .with_guest_csrf(&guest)
                .json(&json!({ "overall_rating": 5 }))
                .await
                .status_code(),
            401
        );
        for bad_ev in [&draft_pid, UNKNOWN, "not-a-uuid"] {
            assert_eq!(
                request
                    .get(&format!("/api/v1/events/{bad_ev}/my-feedback"))
                    .with_session(&att_token)
                    .await
                    .status_code(),
                404
            );
        }

        // 1. Before `event.ends_at`: API-78 reports `event_not_ended`; API-79/80 return 409.
        let pre_state = request.get(&my_fb_url).with_session(&att_token).await;
        assert_eq!(pre_state.status_code(), 200);
        assert_eq!(cache_control(&pre_state).as_deref(), Some("no-store"));
        let pre_body = json_body(&pre_state.text());
        assert_eq!(pre_body["can_submit"], false);
        assert_eq!(pre_body["unavailable_reason"], "event_not_ended");

        for pre_put in [
            request
                .put(&my_fb_url)
                .with_session(&att_token)
                .json(&json!({ "overall_rating": 5 }))
                .await,
            request
                .put(&ses_fb_url)
                .with_session(&att_token)
                .json(&json!({ "rating": 5 }))
                .await,
        ] {
            assert_eq!(pre_put.status_code(), 409);
            let b = json_body(&pre_put.text());
            assert_eq!(b["error"], "feedback_unavailable");
            assert_eq!(b["errors"]["reason"], "event_not_ended");
        }

        // 2. Immediately after `event.ends_at` WHILE `event.status` IS STILL `"published"`
        //    (before `complete_past_events` cron runs!): feedback is ALREADY OPEN!
        execute(
            &ctx,
            "UPDATE events \
                SET starts_at = now() - interval '3 hours', \
                    ends_at = now() - interval '5 minutes' \
              WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        // Validation checks (400) before DB writes.
        for bad_rating in [0, 6, -1] {
            let r = request
                .put(&my_fb_url)
                .with_session(&att_token)
                .json(&json!({ "overall_rating": bad_rating }))
                .await;
            assert_eq!(r.status_code(), 400);
            assert_eq!(
                json_body(&r.text())["errors"]["overall_rating"][0]["code"],
                "out_of_range"
            );
        }
        let over_ev = request
            .put(&my_fb_url)
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 5, "comment": "x".repeat(2001) }))
            .await;
        assert_eq!(over_ev.status_code(), 400);
        assert_eq!(
            json_body(&over_ev.text())["errors"]["comment"][0]["code"],
            "length"
        );
        let over_ses = request
            .put(&ses_fb_url)
            .with_session(&att_token)
            .json(&json!({ "rating": 5, "comment": "x".repeat(1001) }))
            .await;
        assert_eq!(over_ses.status_code(), 400);
        assert_eq!(
            json_body(&over_ses.text())["errors"]["comment"][0]["code"],
            "length"
        );
        let nul_resp = request
            .put(&my_fb_url)
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 4, "comment": "bad\u{0000}text" }))
            .await;
        assert_eq!(nul_resp.status_code(), 400);
        let extra_field = request
            .put(&my_fb_url)
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 4, "unexpected": true }))
            .await;
        assert_eq!(extra_field.status_code(), 400);

        // First PUT while `status == "published"` past `ends_at` -> 201 Created!
        let create_ev = request
            .put(&my_fb_url)
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 4, "comment": "  Great event!  " }))
            .await;
        assert_eq!(create_ev.status_code(), 201, "{}", create_ev.text());
        assert_eq!(cache_control(&create_ev).as_deref(), Some("no-store"));
        let created_ev_body = json_body(&create_ev.text());
        assert_eq!(created_ev_body["overall_rating"], 4);
        assert_eq!(created_ev_body["comment"], "Great event!");
        let ev_fb_id = created_ev_body["id"].as_str().unwrap().to_string();

        let create_ses = request
            .put(&ses_fb_url)
            .with_session(&att_token)
            .json(&json!({ "rating": 5, "comment": "Clear lock-ordering diagrams!" }))
            .await;
        assert_eq!(create_ses.status_code(), 201, "{}", create_ses.text());
        assert_eq!(cache_control(&create_ses).as_deref(), Some("no-store"));
        let created_ses_body = json_body(&create_ses.text());
        assert_eq!(created_ses_body["submission_id"], sub1_id);
        assert_eq!(created_ses_body["rating"], 5);
        let ses_fb_id = created_ses_body["id"].as_str().unwrap().to_string();

        // Transition event to `completed` and update both feedbacks -> 200 OK (preserving `id`,
        // whitespace-only comment normalized to `null`).
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let upd_ev = request
            .put(&my_fb_url)
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 5, "comment": "   " }))
            .await;
        assert_eq!(upd_ev.status_code(), 200, "{}", upd_ev.text());
        let upd_ev_body = json_body(&upd_ev.text());
        assert_eq!(upd_ev_body["id"], ev_fb_id);
        assert_eq!(upd_ev_body["overall_rating"], 5);
        assert!(upd_ev_body["comment"].is_null());

        let upd_ses = request
            .put(&ses_fb_url)
            .with_session(&att_token)
            .json(&json!({ "rating": 4, "comment": "Updated session comment." }))
            .await;
        assert_eq!(upd_ses.status_code(), 200);
        let upd_ses_body = json_body(&upd_ses.text());
        assert_eq!(upd_ses_body["id"], ses_fb_id);
        assert_eq!(upd_ses_body["rating"], 4);

        // API-78 returns `can_submit: true`, `event_feedback`, and `session_feedbacks` map.
        let open_state = request.get(&my_fb_url).with_session(&att_token).await;
        assert_eq!(open_state.status_code(), 200);
        let open_body = json_body(&open_state.text());
        assert_eq!(open_body["can_submit"], true);
        assert!(open_body["unavailable_reason"].is_null());
        assert_eq!(open_body["event_feedback"]["id"], ev_fb_id);
        assert_eq!(open_body["session_feedbacks"][&sub1_id]["id"], ses_fb_id);

        // 3. Ineligible callers, wrong/unapproved submission (`404`), and self-rating (`403 cannot_rate_own_session`).
        for tok in [&pending_token, &outsider_token, &spk1_token] {
            let r = request
                .put(&my_fb_url)
                .with_session(tok)
                .json(&json!({ "overall_rating": 5 }))
                .await;
            assert_eq!(r.status_code(), 403, "{}", r.text());
            assert_eq!(json_body(&r.text())["error"], "feedback_ineligible");
        }
        // Speaker rating their OWN approved talk -> `403 cannot_rate_own_session`!
        let self_rate = request
            .put(&ses_fb_url)
            .with_session(&spk1_token)
            .json(&json!({ "rating": 5 }))
            .await;
        assert_eq!(self_rate.status_code(), 403, "{}", self_rate.text());
        assert_eq!(
            json_body(&self_rate.text())["error"],
            "cannot_rate_own_session"
        );

        // Unapproved talk, wrong-event talk, and unknown UUID on API-80 -> `404`.
        for bad_sub in [sub_pending_id.as_str(), sub_other_ev_id.as_str(), UNKNOWN] {
            let r = request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{bad_sub}/my-feedback"
                ))
                .with_session(&att_token)
                .json(&json!({ "rating": 5 }))
                .await;
            assert_eq!(r.status_code(), 404, "bad_sub={bad_sub}: {}", r.text());
        }

        // 4. After `ends_at + window_days` (31 days ago): API-78 stays readable (`can_submit: false`,
        //    `unavailable_reason: "window_closed"`), while API-79/80 return `409 feedback_window_closed`.
        execute(
            &ctx,
            "UPDATE events \
                SET starts_at = now() - interval '32 days', \
                    ends_at = now() - interval '31 days' \
              WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let closed_state = request.get(&my_fb_url).with_session(&att_token).await;
        assert_eq!(closed_state.status_code(), 200);
        let closed_body = json_body(&closed_state.text());
        assert_eq!(closed_body["can_submit"], false);
        assert_eq!(closed_body["unavailable_reason"], "window_closed");
        assert_eq!(closed_body["event_feedback"]["id"], ev_fb_id);
        assert_eq!(closed_body["session_feedbacks"][&sub1_id]["id"], ses_fb_id);

        for closed_put in [
            request
                .put(&my_fb_url)
                .with_session(&att_token)
                .json(&json!({ "overall_rating": 3 }))
                .await,
            request
                .put(&ses_fb_url)
                .with_session(&att_token)
                .json(&json!({ "rating": 3 }))
                .await,
        ] {
            assert_eq!(closed_put.status_code(), 409);
            assert_eq!(
                json_body(&closed_put.text())["error"],
                "feedback_window_closed"
            );
        }

        // Cancelled event -> `409 feedback_unavailable { reason: "event_cancelled" }`.
        let canc_pid = insert_event(
            &ctx,
            admin.id,
            "cancelled",
            &[
                ("cancelled_at", "now() - interval '2 hours'"),
                ("cancellation_reason", "'Venue flood'"),
            ],
        )
        .await;
        let canc_put = request
            .put(&format!("/api/v1/events/{canc_pid}/my-feedback"))
            .with_session(&att_token)
            .json(&json!({ "overall_rating": 3 }))
            .await;
        assert_eq!(canc_put.status_code(), 409);
        assert_eq!(
            json_body(&canc_put.text())["errors"]["reason"],
            "event_cancelled"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_anonymization_bl06_admin_analytics_checkin_gate_and_public_non_leakage() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "fba-admin@example.test").await;
        let admin_token = login(&request, "fba-admin@example.test", TEST_PASSWORD).await;
        let mut att1 = create_user(&ctx, "fba-att1@example.test", TEST_PASSWORD, true).await;
        att1.name = "Attendee Reviewer One".to_string();
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec![att1.name.clone().into(), att1.id.into()],
        )
        .await;
        let att1_token = login(&request, "fba-att1@example.test", TEST_PASSWORD).await;
        let mut att2 = create_user(&ctx, "fba-att2@example.test", TEST_PASSWORD, true).await;
        att2.name = "Attendee Reviewer Two".to_string();
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec![att2.name.clone().into(), att2.id.into()],
        )
        .await;
        let att2_token = login(&request, "fba-att2@example.test", TEST_PASSWORD).await;
        let spk1 = create_user(&ctx, "fba-spk1@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec!["Primary Feedback Speaker".into(), spk1.id.into()],
        )
        .await;
        let spk1_token = login(&request, "fba-spk1@example.test", TEST_PASSWORD).await;
        let spk2 = create_user(&ctx, "fba-spk2@example.test", TEST_PASSWORD, true).await;
        let spk2_token = login(&request, "fba-spk2@example.test", TEST_PASSWORD).await;
        let staff = create_user(&ctx, "fba-staff@example.test", TEST_PASSWORD, true).await;
        let staff_token = login(&request, "fba-staff@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("capacity", "20"),
                ("speaker_applications_enabled", "true"),
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{event_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": staff.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );

        // Register & approve att1 and att2; check in ONLY att1 while check-in window is open!
        for tok in [&att1_token, &att2_token] {
            let rid = json_body(
                &request
                    .post(&format!("/api/v1/events/{event_pid}/registrations"))
                    .with_session(tok)
                    .json(&json!({ "reason": "Registering for analytics test" }))
                    .await
                    .text(),
            )["id"]
                .as_str()
                .unwrap()
                .to_string();
            request
                .post(&format!("/api/v1/admin/registrations/{rid}/approve"))
                .with_session(&admin_token)
                .await;
        }
        let att1_part = event_platform::models::_entities::event_participations::Entity::find()
            .filter(
                event_platform::models::_entities::event_participations::Column::EventId.eq(ev.id),
            )
            .filter(
                event_platform::models::_entities::event_participations::Column::UserId.eq(att1.id),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let att1_ticket = TicketModel::find_by_participation_id(&ctx.db, att1_part.id)
            .await
            .unwrap()
            .unwrap();
        let ci_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": att1_ticket.ticket_code }))
            .await;
        assert_eq!(ci_resp.status_code(), 201);

        // Two approved talks: `sub1` (rated by att1 & att2) and `sub2` (0 ratings).
        let sub1_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
                .with_session(&spk1_token)
                .json(&json!({
                    "topic_title": "Zero-Downtime Migrations",
                    "topic_description": "PostgreSQL 17 techniques.",
                    "speaker_bio": "DBA"
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub1_id}/approve"
            ))
            .with_session(&admin_token)
            .await;

        let sub2_id = json_body(
            &request
                .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
                .with_session(&spk2_token)
                .json(&json!({
                    "topic_title": "Async Rust Pitfalls",
                    "topic_description": "Cancel safety.",
                    "speaker_bio": "Backend lead"
                }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub2_id}/approve"
            ))
            .with_session(&admin_token)
            .await;

        let spk1_summary_url = format!("/api/v1/me/speaker-submissions/{sub1_id}/feedback-summary");

        // API-81 BEFORE `event.ends_at`: owner gets `available: false`; non-owner INCLUDING Admin (`BL-06`) gets `404`!
        assert_eq!(request.get(&spk1_summary_url).await.status_code(), 401);
        for non_owner_tok in [&admin_token, &att1_token, &spk2_token] {
            assert_eq!(
                request
                    .get(&spk1_summary_url)
                    .with_session(non_owner_tok)
                    .await
                    .status_code(),
                404,
                "BL-06: non-owner (including Admin) must receive 404 on API-81"
            );
        }
        let early_spk = request
            .get(&spk1_summary_url)
            .with_session(&spk1_token)
            .await;
        assert_eq!(early_spk.status_code(), 200);
        assert_eq!(cache_control(&early_spk).as_deref(), Some("no-store"));
        let early_body = json_body(&early_spk.text());
        assert_eq!(early_body["available"], false);
        assert_eq!(early_body["rating_count"], 0);
        assert!(early_body["average_rating"].is_null());
        assert_eq!(early_body["comments"], json!([]));

        // Move event into completed window.
        execute(
            &ctx,
            "UPDATE events \
                SET status = 'completed', \
                    completed_at = now(), \
                    starts_at = now() - interval '5 hours', \
                    ends_at = now() - interval '2 hours' \
              WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        // Test `require_check_in_when_tracked = true`:
        // `att2` (not checked in on tracked event) is blocked with `403 attendance_required_for_feedback`,
        // while `att1` (checked in) succeeds!
        overwrite_feedback_settings(&ctx, |fb| {
            fb.require_check_in_when_tracked = true;
        });
        let att2_gated_state = request
            .get(&format!("/api/v1/events/{event_pid}/my-feedback"))
            .with_session(&att2_token)
            .await;
        assert_eq!(
            json_body(&att2_gated_state.text())["unavailable_reason"],
            "attendance_required_for_feedback"
        );
        let att2_gated_put = request
            .put(&format!("/api/v1/events/{event_pid}/my-feedback"))
            .with_session(&att2_token)
            .json(&json!({ "overall_rating": 4 }))
            .await;
        assert_eq!(att2_gated_put.status_code(), 403);
        assert_eq!(
            json_body(&att2_gated_put.text())["error"],
            "attendance_required_for_feedback"
        );

        assert_eq!(
            request
                .put(&format!("/api/v1/events/{event_pid}/my-feedback"))
                .with_session(&att1_token)
                .json(&json!({ "overall_rating": 5, "comment": "Well organized!" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback"
                ))
                .with_session(&att1_token)
                .json(&json!({ "rating": 5, "comment": "Super clear zero-downtime patterns." }))
                .await
                .status_code(),
            201
        );

        // Restore default `require_check_in_when_tracked = false` so `att2` also submits feedback.
        overwrite_feedback_settings(&ctx, |fb| {
            fb.require_check_in_when_tracked = false;
        });
        assert_eq!(
            request
                .put(&format!("/api/v1/events/{event_pid}/my-feedback"))
                .with_session(&att2_token)
                .json(&json!({ "overall_rating": 4, "comment": "Loved the Q&A." }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .put(&format!(
                    "/api/v1/events/{event_pid}/program/{sub1_id}/my-feedback"
                ))
                .with_session(&att2_token)
                .json(&json!({ "rating": 4, "comment": "Would love a live EXPLAIN demo." }))
                .await
                .status_code(),
            201
        );

        // API-81 strict anonymization check (`min_responses_for_speaker_comments = 1`):
        let spk_resp = request
            .get(&spk1_summary_url)
            .with_session(&spk1_token)
            .await;
        assert_eq!(spk_resp.status_code(), 200);
        let spk_raw = spk_resp.text();
        let spk_body = json_body(&spk_raw);
        assert_eq!(spk_body["available"], true);
        assert_eq!(spk_body["rating_count"], 2);
        assert_eq!(spk_body["average_rating"], 4.5);
        assert_eq!(
            spk_body["distribution"],
            json!({ "1": 0, "2": 0, "3": 0, "4": 1, "5": 1 })
        );
        assert_eq!(spk_body["comments_visible"], true);
        let comments = spk_body["comments"].as_array().unwrap();
        assert_eq!(comments.len(), 2);
        for c in comments {
            assert_eq!(sorted_keys(c), ["comment", "rating"]);
        }
        // Raw JSON must contain ZERO attendee identifiers or timestamps!
        for secret in [
            &att1.pid.to_string(),
            &att2.pid.to_string(),
            att1.name.as_str(),
            att2.name.as_str(),
            att1.email.as_str(),
            att2.email.as_str(),
            "\"created_at\"",
            "\"updated_at\"",
            "\"participation_id\"",
            "\"user_id\"",
            "\"attendee\"",
        ] {
            assert!(
                !spk_raw.contains(secret),
                "API-81 leaked {secret} in raw JSON: {spk_raw}"
            );
        }

        // Raising `min_responses_for_speaker_comments` to 3 hides comments while keeping stats!
        overwrite_feedback_settings(&ctx, |fb| {
            fb.min_responses_for_speaker_comments = 3;
        });
        let hidden_resp = request
            .get(&spk1_summary_url)
            .with_session(&spk1_token)
            .await;
        let hidden_body = json_body(&hidden_resp.text());
        assert_eq!(hidden_body["rating_count"], 2);
        assert_eq!(hidden_body["average_rating"], 4.5);
        assert_eq!(hidden_body["comments_visible"], false);
        assert_eq!(hidden_body["comments"], json!([]));

        // API-82 & API-83 Admin summary and paginated list:
        let adm_sum_url = format!("/api/v1/admin/events/{event_pid}/feedback-summary");
        let adm_list_url = format!("/api/v1/admin/events/{event_pid}/feedback");
        assert_eq!(request.get(&adm_sum_url).await.status_code(), 401);
        assert_eq!(
            request
                .get(&adm_sum_url)
                .with_session(&att1_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(request.get(&adm_list_url).await.status_code(), 401);
        assert_eq!(
            request
                .get(&adm_list_url)
                .with_session(&att1_token)
                .await
                .status_code(),
            403
        );

        let sum_resp = request.get(&adm_sum_url).with_session(&admin_token).await;
        assert_eq!(sum_resp.status_code(), 200);
        assert_eq!(cache_control(&sum_resp).as_deref(), Some("no-store"));
        let sum_body = json_body(&sum_resp.text());
        assert_eq!(sum_body["registered_attendee_count"], 2);
        assert_eq!(sum_body["overall"]["rating_count"], 2);
        assert_eq!(sum_body["overall"]["average_rating"], 4.5);
        let sessions = sum_body["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 2);
        let s1 = sessions
            .iter()
            .find(|s| s["submission_id"] == sub1_id)
            .expect("sub1 stats");
        assert_eq!(s1["speaker_profile_id"], spk1.pid.to_string());
        assert_eq!(s1["rating_count"], 2);
        assert_eq!(s1["average_rating"], 4.5);
        let s2 = sessions
            .iter()
            .find(|s| s["submission_id"] == sub2_id)
            .expect("sub2 stats");
        assert_eq!(s2["speaker_profile_id"], spk2.pid.to_string());
        assert_eq!(s2["rating_count"], 0);
        assert!(s2["average_rating"].is_null());

        // API-83 `scope=event` & `scope=sessions` + filters + validation (`400`) + no email leak.
        let ev_list_resp = request.get(&adm_list_url).with_session(&admin_token).await;
        assert_eq!(ev_list_resp.status_code(), 200);
        assert_eq!(cache_control(&ev_list_resp).as_deref(), Some("no-store"));
        let ev_list_raw = ev_list_resp.text();
        assert!(!ev_list_raw.contains(att1.email.as_str()));
        let ev_list = json_body(&ev_list_raw);
        assert_eq!(ev_list["meta"]["total_items"], 2);
        assert_eq!(ev_list["data"][0]["scope"], "event");
        assert!(ev_list["data"][0]["submission"].is_null());

        let ses_5_resp = request
            .get(&adm_list_url)
            .add_query_param("scope", "sessions")
            .add_query_param("submission_id", &sub1_id)
            .add_query_param("rating", "5")
            .with_session(&admin_token)
            .await;
        assert_eq!(ses_5_resp.status_code(), 200);
        let ses_5 = json_body(&ses_5_resp.text());
        assert_eq!(ses_5["meta"]["total_items"], 1);
        assert_eq!(ses_5["data"][0]["scope"], "sessions");
        assert_eq!(ses_5["data"][0]["rating"], 5);
        assert_eq!(ses_5["data"][0]["submission"]["id"], sub1_id);
        assert_eq!(ses_5["data"][0]["attendee"]["id"], att1.pid.to_string());
        assert_eq!(
            ses_5["data"][0]["submission"]["speaker_profile_id"],
            spk1.pid.to_string()
        );

        let staff_sum = request.get(&adm_sum_url).with_session(&staff_token).await;
        assert_eq!(staff_sum.status_code(), 200);
        for session in json_body(&staff_sum.text())["sessions"].as_array().unwrap() {
            assert!(session.get("speaker_profile_id").is_none());
        }
        let staff_list = request
            .get(&adm_list_url)
            .add_query_param("scope", "sessions")
            .add_query_param("submission_id", &sub1_id)
            .with_session(&staff_token)
            .await;
        assert_eq!(staff_list.status_code(), 200);
        for item in json_body(&staff_list.text())["data"].as_array().unwrap() {
            assert!(item["submission"].get("speaker_profile_id").is_none());
        }

        for (k, v) in [
            ("scope", "bogus"),
            ("rating", "0"),
            ("rating", "6"),
            ("rating", "abc"),
            ("submission_id", "not-uuid"),
        ] {
            let mut req = request.get(&adm_list_url);
            if k != "scope" {
                req = req.add_query_param("scope", "sessions");
            }
            let bad = req.add_query_param(k, v).with_session(&admin_token).await;
            assert_eq!(bad.status_code(), 400, "{k}={v}: {}", bad.text());
        }

        // Public endpoints (`API-14..16`) expose ZERO feedback fields.
        for pub_resp in [
            request.get("/api/v1/events").await,
            request.get(&format!("/api/v1/events/{event_pid}")).await,
            request
                .get(&format!("/api/v1/events/{event_pid}/program"))
                .await,
        ] {
            let txt = pub_resp.text();
            for forbidden in [
                "\"overall_rating\"",
                "\"average_rating\"",
                "\"rating_count\"",
                "\"event_feedback\"",
                "\"session_feedbacks\"",
            ] {
                assert!(!txt.contains(forbidden), "leaked {forbidden} in {txt}");
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn co_speaker_with_checked_in_attendee_seat_cannot_rate_own_session() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cospk-fb-adm@example.test").await;
        let primary = create_user(&ctx, "cospk-fb-prim@example.test", TEST_PASSWORD, true).await;
        let cospk = create_user(&ctx, "cospk-fb-dual@example.test", TEST_PASSWORD, true).await;
        let cospk_tok = login(&request, &cospk.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("title", "'Co-Speaker Self-Rating Guard Event'"),
                ("starts_at", "now() - interval '4 hours'"),
                ("ends_at", "now() - interval '1 hour'"),
                ("published_at", "now() - interval '10 days'"),
                ("completed_at", "now() - interval '30 minutes'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        // Primary approved submission + accepted co-speaker row.
        execute(
            &ctx,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
             VALUES (gen_random_uuid(), $1, $2, 'speaker', 'approved', now() - interval '5 days')",
            vec![ev.id.into(), primary.id.into()],
        )
        .await;
        let spk_part_id: i64 = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT id FROM event_participations WHERE event_id = $1 AND user_id = $2 AND participation_type = 'speaker'",
                vec![ev.id.into(), primary.id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();

        let sub_pid = uuid::Uuid::new_v4();
        execute(
            &ctx,
            "INSERT INTO speaker_submissions (pid, participation_id, topic_title) VALUES ($1, $2, 'Co-Speaking Talk')",
            vec![sub_pid.into(), spk_part_id.into()],
        )
        .await;
        let sub_id: i64 = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT id FROM speaker_submissions WHERE pid = $1",
                vec![sub_pid.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();

        execute(
            &ctx,
            "INSERT INTO speaker_submission_co_speakers (pid, submission_id, event_id, user_id, invited_by, status, responded_at) \
             VALUES (gen_random_uuid(), $1, $2, $3, $4, 'accepted', now() - interval '3 days')",
            vec![sub_id.into(), ev.id.into(), cospk.id.into(), primary.id.into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
             VALUES (gen_random_uuid(), $1, $2, 'co_speaker', 'approved', now() - interval '3 days')",
            vec![ev.id.into(), cospk.id.into()],
        )
        .await;

        // Same user also holds a checked-in attendee registration so they CAN rate the event overall,
        // yet MUST be blocked from rating their own co-spoken session.
        execute(
            &ctx,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
             VALUES (gen_random_uuid(), $1, $2, 'attendee', 'registered', now() - interval '4 days')",
            vec![ev.id.into(), cospk.id.into()],
        )
        .await;
        let att_part_id: i64 = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT id FROM event_participations WHERE event_id = $1 AND user_id = $2 AND participation_type = 'attendee'",
                vec![ev.id.into(), cospk.id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        execute(
            &ctx,
            "INSERT INTO event_tickets (pid, participation_id, ticket_code, issued_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), $1, upper(substr(replace(gen_random_uuid()::text, '-', ''), 1, 20)), now(), now(), now())",
            vec![att_part_id.into()],
        )
        .await;
        let ticket_id: i64 = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT id FROM event_tickets WHERE participation_id = $1",
                vec![att_part_id.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        execute(
            &ctx,
            "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
             VALUES (gen_random_uuid(), $1, $2, $3, $4, 'qr')",
            vec![ticket_id.into(), ev.id.into(), cospk.id.into(), admin.id.into()],
        )
        .await;

        let ev_rate = request
            .put(&format!("/api/v1/events/{ev_pid}/my-feedback"))
            .with_session(&cospk_tok)
            .json(&json!({ "overall_rating": 5 }))
            .await;
        assert_eq!(ev_rate.status_code(), 201, "{}", ev_rate.text());

        let self_rate = request
            .put(&format!("/api/v1/events/{ev_pid}/program/{sub_pid}/my-feedback"))
            .with_session(&cospk_tok)
            .json(&json!({ "rating": 5 }))
            .await;
        assert_eq!(self_rate.status_code(), 403, "{}", self_rate.text());
        assert_eq!(
            json_body(&self_rate.text())["error"],
            "cannot_rate_own_session"
        );
    })
    .await;
}
