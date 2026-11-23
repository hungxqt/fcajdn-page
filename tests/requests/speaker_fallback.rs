//! v1.7 Attendee Fallback at the HTTP level: opt-in on API-21/24, approve → superseded, withdraw →
//! cancelled, reject → Case A (`pending`), Case B (`waitlisted`), Case C (`unavailable`) with the
//! D4 check order, grandfathering after `registration_closes_at`, at-most-once activation and
//! privacy (design 8.8, 8.9, 9.13.2, TC-FBK-*).

use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;

use super::v17_kit::{
    admin, assert_invariant, event_row, exec, get, outbox_count, patch, post, published, scalar,
    seed_cancelled_attempts, seed_registered, suspend, user, Reply, REASON,
};

const FALLBACK_REASON: &str = "Nếu không được trình bày, tôi vẫn muốn tham dự để thảo luận.";

async fn submit(request: &TestServer, token: &str, event: &str, extra: Value) -> Reply {
    let mut body = json!({ "topic_title": "Rust in production" });
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    post(
        request,
        Some(token),
        &format!("/api/v1/events/{event}/speaker-submissions"),
        Some(body),
    )
    .await
}

async fn submit_with_fallback(request: &TestServer, token: &str, event: &str) -> String {
    let r = submit(
        request,
        token,
        event,
        json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": FALLBACK_REASON }),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.body);
    r.body["id"].as_str().unwrap().to_string()
}

async fn reject(request: &TestServer, admin_token: &str, sub: &str) -> Reply {
    post(
        request,
        Some(admin_token),
        &format!("/api/v1/admin/speaker-submissions/{sub}/reject"),
        Some(json!({ "review_note": "Chủ đề chưa phù hợp" })),
    )
    .await
}

async fn mine(request: &TestServer, token: &str, sub: &str) -> Value {
    let r = get(
        request,
        Some(token),
        &format!("/api/v1/me/speaker-submissions/{sub}"),
        &[],
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

async fn attendee_rows(ctx: &loco_rs::app::AppContext, user_id: i64) -> i64 {
    scalar(
        ctx,
        &format!(
            "SELECT count(*)::bigint FROM event_participations WHERE user_id = {user_id} AND participation_type = 'attendee' AND status <> 'cancelled'"
        ),
    )
    .await
}

/// TC-FBK-01..03: opt-in is unchecked by default, creates no attendee row, and is validated.
#[tokio::test]
#[serial]
async fn opt_in_defaults_validation_window_and_quota() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, _, token) = user(&request, &ctx, "sp@example.com").await;
        let event = published(&ctx, &[("capacity", "2")]).await;

        // Default: no fallback.
        let (_, _, other_token) = user(&request, &ctx, "other@example.com").await;
        let r = submit(&request, &other_token, &event, json!({})).await;
        assert_eq!(r.status, 201, "{}", r.body);
        assert_eq!(
            r.body["attendee_fallback"],
            json!({
                "requested": false, "reason": null, "answers": [], "intent_status": null,
                "effective_status": null, "outcome_reason": null, "requested_at": null,
                "resolved_at": null, "activated_registration_id": null,
                "activated_participation_status": null
            })
        );

        // Validation.
        for (body, field) in [
            (json!({ "attendee_fallback_requested": true }), "attendee_fallback_reason"),
            (
                json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": "ngắn" }),
                "attendee_fallback_reason",
            ),
            (
                json!({ "attendee_fallback_requested": false, "attendee_fallback_reason": FALLBACK_REASON }),
                "attendee_fallback_reason",
            ),
        ] {
            let r = submit(&request, &token, &event, body).await;
            assert_eq!((r.status, r.code()), (400, "validation_failed"), "{}", r.body);
            assert!(r.body["errors"].get(field).is_some(), "{}", r.body);
        }

        // Opt-in: intent stored, no attendee row, no capacity used, even on a full event.
        seed_registered(&ctx, &event, 2).await;
        let sub = submit_with_fallback(&request, &token, &event).await;
        let view = mine(&request, &token, &sub).await;
        assert_eq!(view["attendee_fallback"]["requested"], true);
        assert_eq!(view["attendee_fallback"]["intent_status"], "requested");
        assert_eq!(view["attendee_fallback"]["reason"], FALLBACK_REASON);
        assert!(view["attendee_fallback"]["requested_at"].is_string());
        assert_eq!(attendee_rows(&ctx, uid).await, 0);
        assert_eq!(event_row(&ctx, &event).await.registered_count, 2);

        // Registration window closed (speaker window still open) → only the fallback is refused.
        let closed = published(
            &ctx,
            &[("registration_closes_at", "now() - interval '1 minute'")],
        )
        .await;
        let (_, _, late_token) = user(&request, &ctx, "late@example.com").await;
        let r = submit(
            &request,
            &late_token,
            &closed,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": FALLBACK_REASON }),
        )
        .await;
        assert_eq!((r.status, r.code()), (409, "registration_window_closed_for_fallback"));
        assert_eq!(r.body["errors"]["reason"], "registration_closed");
        assert_eq!(submit(&request, &late_token, &closed, json!({})).await.status, 201);

        // Quota reached → application_limit_reached.
        let quota = published(&ctx, &[]).await;
        let (qid, _, q_token) = user(&request, &ctx, "quota@example.com").await;
        seed_cancelled_attempts(&ctx, &quota, qid, 5).await;
        let r = submit(
            &request,
            &q_token,
            &quota,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": FALLBACK_REASON }),
        )
        .await;
        assert_eq!((r.status, r.code()), (409, "application_limit_reached"));
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FBK-04..06: API-24 uncheck / re-check / edit reason after the window closed / blank keeps.
#[tokio::test]
#[serial]
async fn edit_toggles_and_grandfathered_reason_edit() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, token) = user(&request, &ctx, "sp@example.com").await;
        let event = published(&ctx, &[]).await;
        let sub = submit_with_fallback(&request, &token, &event).await;
        let path = format!("/api/v1/me/speaker-submissions/{sub}");

        // Reason without the flag → 400.
        let r = patch(&request, &token, &path, json!({ "attendee_fallback_reason": FALLBACK_REASON })).await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));

        // Uncheck → cancelled/user_unchecked.
        let r = patch(&request, &token, &path, json!({ "attendee_fallback_requested": false })).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["attendee_fallback"]["requested"], false);
        assert_eq!(r.body["attendee_fallback"]["intent_status"], "cancelled");
        assert_eq!(r.body["attendee_fallback"]["outcome_reason"], "user_unchecked");

        // Re-check requires a reason.
        let r = patch(&request, &token, &path, json!({ "attendee_fallback_requested": true })).await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));
        let r = patch(
            &request,
            &token,
            &path,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": FALLBACK_REASON }),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["attendee_fallback"]["intent_status"], "requested");
        let requested_at = r.body["attendee_fallback"]["requested_at"].clone();

        // The registration window closes: editing the reason of a requested intent still works
        // and keeps requested_at; a blank reason keeps the stored one.
        let eid = event_row(&ctx, &event).await.id;
        exec(
            &ctx,
            &format!("UPDATE events SET registration_closes_at = now() - interval '1 minute' WHERE id = {eid}"),
        )
        .await;
        let new_reason = "Tôi vẫn muốn tham dự để nghe các phiên chia sẻ khác.";
        let r = patch(
            &request,
            &token,
            &path,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": new_reason }),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["attendee_fallback"]["reason"], new_reason);
        assert_eq!(r.body["attendee_fallback"]["requested_at"], requested_at);
        let r = patch(
            &request,
            &token,
            &path,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": "  " }),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["attendee_fallback"]["reason"], new_reason);

        // Unchecked after the window closed cannot be re-enabled.
        let r = patch(&request, &token, &path, json!({ "attendee_fallback_requested": false })).await;
        assert_eq!(r.status, 200);
        let r = patch(
            &request,
            &token,
            &path,
            json!({ "attendee_fallback_requested": true, "attendee_fallback_reason": FALLBACK_REASON }),
        )
        .await;
        assert_eq!((r.status, r.code()), (409, "registration_window_closed_for_fallback"));
    })
    .await;
}

/// TC-FBK-07..08: approval supersedes the intent; withdrawal cancels it; neither creates an
/// attendee row. The fallback reason never reaches the public program.
#[tokio::test]
#[serial]
async fn approve_supersedes_and_withdraw_cancels() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (a_id, _, a_token) = user(&request, &ctx, "a@example.com").await;
        let (b_id, _, b_token) = user(&request, &ctx, "b@example.com").await;
        let event = published(&ctx, &[]).await;
        let sa = submit_with_fallback(&request, &a_token, &event).await;
        let sb = submit_with_fallback(&request, &b_token, &event).await;

        let r = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/speaker-submissions/{sa}/approve"),
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(
            r.body["attendee_fallback"]["intent_status"],
            "superseded_approved"
        );
        assert_eq!(
            r.body["attendee_fallback"]["outcome_reason"],
            "speaker_approved"
        );
        assert_eq!(attendee_rows(&ctx, a_id).await, 0);
        let program = get(
            &request,
            None,
            &format!("/api/v1/events/{event}/program"),
            &[],
        )
        .await;
        assert!(!program.body.to_string().contains(FALLBACK_REASON));

        let r = post(
            &request,
            Some(&b_token),
            &format!("/api/v1/me/speaker-submissions/{sb}/withdraw"),
            None,
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        let view = mine(&request, &b_token, &sb).await;
        assert_eq!(view["attendee_fallback"]["intent_status"], "cancelled");
        assert_eq!(
            view["attendee_fallback"]["outcome_reason"],
            "speaker_withdrawn"
        );
        assert_eq!(attendee_rows(&ctx, b_id).await, 0);
        assert_eq!(outbox_count(&ctx, "attendee_application.received").await, 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FBK-09..10: Case A (seat available, no waitlist) → `pending` fallback application;
/// repeated rejection never activates twice.
#[tokio::test]
#[serial]
async fn reject_case_a_creates_pending_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (uid, _, token) = user(&request, &ctx, "sp@example.com").await;
        let event = published(&ctx, &[("capacity", "3")]).await;
        let sub = submit_with_fallback(&request, &token, &event).await;

        let r = reject(&request, &admin_token, &sub).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["status"], "rejected");
        let fb = &r.body["attendee_fallback"];
        assert_eq!(fb["intent_status"], "activated");
        assert_eq!(fb["outcome_reason"], "created_pending");
        assert_eq!(fb["activated_participation_status"], "pending");
        let reg = fb["activated_registration_id"]
            .as_str()
            .unwrap()
            .to_string();

        let mine_reg = get(
            &request,
            Some(&token),
            &format!("/api/v1/me/registrations/{reg}"),
            &[],
        )
        .await;
        assert_eq!(mine_reg.body["status"], "pending");
        assert_eq!(
            mine_reg.body["application"]["source_type"],
            "speaker_fallback"
        );
        assert_eq!(
            mine_reg.body["application"]["source_speaker_submission_id"],
            sub.as_str()
        );
        assert_eq!(mine_reg.body["application"]["reason"], FALLBACK_REASON);
        assert_eq!(event_row(&ctx, &event).await.registered_count, 0);
        assert_eq!(outbox_count(&ctx, "attendee_application.received").await, 1);

        let again = reject(&request, &admin_token, &sub).await;
        assert_eq!(again.status, 200, "{}", again.body);
        assert_eq!(attendee_rows(&ctx, uid).await, 1);
        assert_eq!(outbox_count(&ctx, "attendee_application.received").await, 1);

        // The owner's submission view shows the outcome.
        let view = mine(&request, &token, &sub).await;
        assert_eq!(
            view["attendee_fallback"]["activated_registration_id"],
            reg.as_str()
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FBK-11..12: Case B (event full) → waiting list at the activation time, even after
/// `registration_closes_at` (grandfathered), then the end-to-end path to `registered`.
#[tokio::test]
#[serial]
async fn reject_case_b_grandfathered_waitlist_then_promotion_and_approval() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, token) = user(&request, &ctx, "sp@example.com").await;
        let (_, _, early_token) = user(&request, &ctx, "early@example.com").await;
        let (_, _, a_token) = user(&request, &ctx, "seat@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let sub = submit_with_fallback(&request, &token, &event).await;

        // A takes the seat; EARLY joins the waiting list before the rejection.
        let a = post(
            &request,
            Some(&a_token),
            &format!("/api/v1/events/{event}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await;
        let a_reg = a.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            post(&request, Some(&admin_token), &format!("/api/v1/admin/registrations/{a_reg}/approve"), None)
                .await
                .status,
            200
        );
        let early = post(
            &request,
            Some(&early_token),
            &format!("/api/v1/events/{event}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await;
        assert_eq!(early.status, 201, "{}", early.body);
        let early_reg = early.body["id"].as_str().unwrap().to_string();

        // Registration closes before the admin decides: the fallback is still honoured.
        let eid = event_row(&ctx, &event).await.id;
        exec(
            &ctx,
            &format!("UPDATE events SET registration_closes_at = now() - interval '1 minute' WHERE id = {eid}"),
        )
        .await;
        let r = reject(&request, &admin_token, &sub).await;
        assert_eq!(r.status, 200, "{}", r.body);
        let fb = &r.body["attendee_fallback"];
        assert_eq!(fb["outcome_reason"], "created_waitlisted");
        assert_eq!(fb["activated_participation_status"], "waitlisted");
        let reg = fb["activated_registration_id"].as_str().unwrap().to_string();
        assert_eq!(outbox_count(&ctx, "waitlist.joined").await, 2);

        // FIFO uses the activation time: EARLY stays ahead.
        let me = get(&request, Some(&token), &format!("/api/v1/me/registrations/{reg}"), &[]).await;
        assert_eq!(me.body["waitlist_position"], 2);
        assert_eq!(me.body["application"]["source_type"], "speaker_fallback");

        // A cancels → EARLY promoted (head); the fallback entry is next.
        assert_eq!(
            post(&request, Some(&a_token), &format!("/api/v1/me/registrations/{a_reg}/cancel"), None)
                .await
                .status,
            200
        );
        let early_now = get(&request, Some(&early_token), &format!("/api/v1/me/registrations/{early_reg}"), &[]).await;
        assert_eq!(early_now.body["status"], "pending");
        let me = get(&request, Some(&token), &format!("/api/v1/me/registrations/{reg}"), &[]).await;
        assert_eq!(me.body["status"], "waitlisted");
        assert_eq!(me.body["waitlist_position"], 1);

        // Admin rejects EARLY's promoted application (T3) → fallback entry promoted → approved.
        let rej = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{early_reg}/reject"),
            Some(json!({ "review_note": "Trùng lịch" })),
        )
        .await;
        assert_eq!(rej.status, 200, "{}", rej.body);
        let me = get(&request, Some(&token), &format!("/api/v1/me/registrations/{reg}"), &[]).await;
        assert_eq!(me.body["status"], "pending");
        assert_eq!(event_row(&ctx, &event).await.registered_count, 0);
        let ok = post(&request, Some(&admin_token), &format!("/api/v1/admin/registrations/{reg}/approve"), None).await;
        assert_eq!(ok.status, 200, "{}", ok.body);
        assert_eq!(ok.body["status"], "registered");
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);
        let view = mine(&request, &token, &sub).await;
        assert_eq!(view["attendee_fallback"]["activated_participation_status"], "registered");
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FBK-13..14: Case C — the rejection always commits; the outcome follows the D4 order when
/// several conditions hold at once.
#[tokio::test]
#[serial]
async fn reject_case_c_outcomes_follow_d4_order() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;

        // started + suspended → event_started.
        let (s_id, _, s_token) = user(&request, &ctx, "started@example.com").await;
        let e1 = published(&ctx, &[]).await;
        let sub1 = submit_with_fallback(&request, &s_token, &e1).await;
        let e1_id = event_row(&ctx, &e1).await.id;
        exec(
            &ctx,
            &format!("UPDATE events SET starts_at = now() - interval '1 minute' WHERE id = {e1_id}"),
        )
        .await;
        suspend(&ctx, s_id).await;
        let r = reject(&request, &admin_token, &sub1).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["status"], "rejected");
        assert_eq!(r.body["attendee_fallback"]["intent_status"], "unavailable");
        assert_eq!(r.body["attendee_fallback"]["outcome_reason"], "event_started");

        // suspended + quota → applicant_not_active.
        let (q_id, _, q_token) = user(&request, &ctx, "quota@example.com").await;
        let e2 = published(&ctx, &[]).await;
        let sub2 = submit_with_fallback(&request, &q_token, &e2).await;
        seed_cancelled_attempts(&ctx, &e2, q_id, 5).await;
        suspend(&ctx, q_id).await;
        let r = reject(&request, &admin_token, &sub2).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["attendee_fallback"]["outcome_reason"], "applicant_not_active");

        // quota only → application_limit_reached.
        let (l_id, _, l_token) = user(&request, &ctx, "limit@example.com").await;
        let e3 = published(&ctx, &[]).await;
        let sub3 = submit_with_fallback(&request, &l_token, &e3).await;
        seed_cancelled_attempts(&ctx, &e3, l_id, 5).await;
        let r = reject(&request, &admin_token, &sub3).await;
        assert_eq!(r.body["attendee_fallback"]["outcome_reason"], "application_limit_reached");
        let view = mine(&request, &l_token, &sub3).await;
        assert_eq!(view["attendee_fallback"]["effective_status"], "unavailable");

        assert_eq!(outbox_count(&ctx, "speaker_fallback.unavailable").await, 3);
        assert_eq!(attendee_rows(&ctx, s_id).await + attendee_rows(&ctx, l_id).await, 0);

        // A still-requested intent on a cancelled event reads as unavailable/event_cancelled.
        let (_, _, c_token) = user(&request, &ctx, "cancel@example.com").await;
        let e4 = published(&ctx, &[]).await;
        let sub4 = submit_with_fallback(&request, &c_token, &e4).await;
        let e4_id = event_row(&ctx, &e4).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'x' WHERE id = {e4_id}"
            ),
        )
        .await;
        let view = mine(&request, &c_token, &sub4).await;
        assert_eq!(view["attendee_fallback"]["intent_status"], "requested");
        assert_eq!(view["attendee_fallback"]["effective_status"], "unavailable");
        assert_eq!(view["attendee_fallback"]["outcome_reason"], "event_cancelled");

        // Admin views carry the private reason; the admin queue list does not.
        let detail = get(&request, Some(&admin_token), &format!("/api/v1/admin/speaker-submissions/{sub4}"), &[]).await;
        assert_eq!(detail.body["attendee_fallback"]["reason"], FALLBACK_REASON);
        let list = get(&request, Some(&admin_token), "/api/v1/admin/speaker-submissions", &[]).await;
        assert!(!list.body.to_string().contains(FALLBACK_REASON));
        assert_invariant(&ctx).await;
    })
    .await;
}
