//! v1.7 Waiting List at the HTTP level: API-17 bypass guard, API-65 join, API-20 leave, API-66
//! admin list, API-67 promote, API-68 promote-next, API-69 reject, auto-promotion triggers and the
//! after-commit enqueue (design 8.21, 9.13, TC-WL-*). Every scenario checks the counter invariant.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use super::v17_kit::{
    admin, assert_invariant, email_count, event_row, exec, get, keys, outbox_count, patch, post,
    published, scalar, seed_cancelled_attempts, seed_registered, status_of, suspend, user, Reply,
    REASON,
};

async fn apply(request: &loco_rs::TestServer, token: &str, event: &str) -> Reply {
    post(
        request,
        Some(token),
        &format!("/api/v1/events/{event}/registrations"),
        Some(json!({ "reason": REASON })),
    )
    .await
}

async fn join(request: &loco_rs::TestServer, token: &str, event: &str) -> Reply {
    post(
        request,
        Some(token),
        &format!("/api/v1/events/{event}/waitlist"),
        Some(json!({ "reason": REASON })),
    )
    .await
}

async fn cancel(request: &loco_rs::TestServer, token: &str, reg: &str) -> Reply {
    post(
        request,
        Some(token),
        &format!("/api/v1/me/registrations/{reg}/cancel"),
        None,
    )
    .await
}

async fn mine(request: &loco_rs::TestServer, token: &str, reg: &str) -> Value {
    let r = get(
        request,
        Some(token),
        &format!("/api/v1/me/registrations/{reg}"),
        &[],
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body
}

fn id(r: &Reply) -> String {
    r.body["id"].as_str().unwrap().to_string()
}

/// TC-WL-01..08: full event → API-17 `event_full {waitlist_available}` → API-65 join (position,
/// duplicates) → a confirmed attendee cancels (T5) → head auto-promoted to `pending` (mail sent
/// right after commit) → admin approves → `registered`, `registered_count` +1 exactly once.
#[tokio::test]
#[serial]
async fn full_event_waitlist_promotion_and_approval_flow() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, a_token) = user(&request, &ctx, "a@example.com").await;
        let (_, _, b_token) = user(&request, &ctx, "b@example.com").await;
        let (_, _, c_token) = user(&request, &ctx, "c@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;

        // A takes the only seat through the approval flow.
        let a = apply(&request, &a_token, &event).await;
        assert_eq!(a.status, 201, "{}", a.body);
        let a_reg = id(&a);
        let ok = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{a_reg}/approve"),
            None,
        )
        .await;
        assert_eq!(ok.status, 200, "{}", ok.body);
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);

        // B: direct application is refused with the waitlist hint.
        let full = apply(&request, &b_token, &event).await;
        assert_eq!((full.status, full.code()), (409, "event_full"));
        assert_eq!(full.body["errors"]["capacity"], 1);
        assert_eq!(full.body["errors"]["waitlist_available"], true);

        // Event detail tells B to join the waiting list, without exposing totals.
        let ev = get(&request, Some(&b_token), &format!("/api/v1/events/{event}"), &[]).await;
        assert_eq!(ev.body["registration_window"]["waitlist_available"], true);
        assert_eq!(ev.body["viewer"]["can_join_waitlist"], true);
        assert!(ev.body.get("waitlisted_count").is_none());

        // B joins: 201, Location, position 1, no seat.
        let b = join(&request, &b_token, &event).await;
        assert_eq!(b.status, 201, "{}", b.body);
        let b_reg = id(&b);
        assert_eq!(
            b.location.as_deref(),
            Some(format!("/api/v1/me/registrations/{b_reg}").as_str())
        );
        assert_eq!(b.body["status"], "waitlisted");
        assert_eq!(b.body["effective_status"], "waitlisted");
        assert_eq!(b.body["waitlist_position"], 1);
        assert_eq!(b.body["application"]["source_type"], "direct");
        assert!(b.body["application"]["waitlisted_at"].is_string());
        assert!(b.body["application"]["promoted_at"].is_null());
        assert!(b.body["application"].get("promoted_by").is_none());
        assert!(b.body["application"]
            .get("promotion_override_reason")
            .is_none());
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);
        assert_eq!(outbox_count(&ctx, "waitlist.joined").await, 1);

        // Duplicates are refused with the existing id.
        let again = join(&request, &b_token, &event).await;
        assert_eq!((again.status, again.code()), (409, "already_waitlisted"));
        assert_eq!(again.body["errors"]["registration_id"], b_reg.as_str());
        let direct = apply(&request, &b_token, &event).await;
        assert_eq!((direct.status, direct.code()), (409, "already_waitlisted"));
        assert_eq!(outbox_count(&ctx, "waitlist.joined").await, 1);

        let c = join(&request, &c_token, &event).await;
        assert_eq!(c.status, 201, "{}", c.body);
        let c_reg = id(&c);
        assert_eq!(c.body["waitlist_position"], 2);

        // Viewer participation of a waitlisted user.
        let ev = get(&request, Some(&c_token), &format!("/api/v1/events/{event}"), &[]).await;
        assert_eq!(ev.body["viewer"]["participation"]["status"], "waitlisted");
        assert_eq!(ev.body["viewer"]["participation"]["waitlist_position"], 2);
        assert_eq!(ev.body["viewer"]["can_join_waitlist"], false);

        // A cancels (T5): count -1 and B is auto-promoted in the same transaction.
        let cancelled = cancel(&request, &a_token, &a_reg).await;
        assert_eq!(cancelled.status, 200, "{}", cancelled.body);
        let ev_row = event_row(&ctx, &event).await;
        assert_eq!(ev_row.registered_count, 0);
        let b_now = mine(&request, &b_token, &b_reg).await;
        assert_eq!(b_now["status"], "pending");
        assert!(b_now["waitlist_position"].is_null());
        assert!(b_now["application"]["promoted_at"].is_string());
        assert_eq!(status_of(&ctx, &c_reg).await, "waitlisted");
        assert_eq!(mine(&request, &c_token, &c_reg).await["waitlist_position"], 1);
        // Promotion mail was dispatched right after commit (ForegroundBlocking workers).
        assert_eq!(outbox_count(&ctx, "waitlist.promoted").await, 1);
        assert_eq!(email_count(&ctx, "waitlist_promoted").await, 1);
        assert_eq!(
            scalar(
                &ctx,
                "SELECT count(*)::bigint FROM outbox_events WHERE event_type = 'waitlist.promoted' AND status = 'pending'"
            )
            .await,
            0
        );

        // While C still waits, a newcomer cannot bypass the queue although a seat is free.
        let (_, _, d_token) = user(&request, &ctx, "d@example.com").await;
        let bypass = apply(&request, &d_token, &event).await;
        assert_eq!((bypass.status, bypass.code()), (409, "event_full"));
        assert_eq!(bypass.body["errors"]["waitlist_available"], true);

        // Approval is the only step that consumes the seat.
        let approved = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{b_reg}/approve"),
            None,
        )
        .await;
        assert_eq!(approved.status, 200, "{}", approved.body);
        assert_eq!(approved.body["status"], "registered");
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);
        let ev = get(&request, None, &format!("/api/v1/events/{event}"), &[]).await;
        assert_eq!(ev.body["seats_remaining"], 0);
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-02..05: API-65 refusals in the D3 order.
#[tokio::test]
#[serial]
async fn join_refusals() {
    request::<App, _, _>(|request, ctx| async move {
        let (uid, _, token) = user(&request, &ctx, "u@example.com").await;

        // Not full and nobody waiting → event_not_full.
        let open = published(&ctx, &[("capacity", "5")]).await;
        let r = join(&request, &token, &open).await;
        assert_eq!((r.status, r.code()), (409, "event_not_full"));

        // Unauthenticated → 401; short reason → 400.
        let full = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &full, 1).await;
        let r = post(
            &request,
            None,
            &format!("/api/v1/events/{full}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await;
        assert_eq!(r.status, 401);
        let r = post(
            &request,
            Some(&token),
            &format!("/api/v1/events/{full}/waitlist"),
            Some(json!({ "reason": "short" })),
        )
        .await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));

        // Draft → 404; cancelled → 409 event_not_open_for_registration.
        let owner = crate::support::create_admin(&ctx, "own@example.com").await;
        let draft = crate::support::insert_event(&ctx, owner.id, "draft", &[]).await;
        assert_eq!(join(&request, &token, &draft).await.status, 404);
        let cancelled =
            crate::support::insert_event(&ctx, owner.id, "cancelled", &[("capacity", "1")]).await;
        let r = join(&request, &token, &cancelled).await;
        assert_eq!(
            (r.status, r.code()),
            (409, "event_not_open_for_registration")
        );

        // Registration window closed → 409 (no grandfathering for direct joins).
        let closed = published(
            &ctx,
            &[
                ("capacity", "1"),
                ("registration_closes_at", "now() - interval '1 minute'"),
            ],
        )
        .await;
        seed_registered(&ctx, &closed, 1).await;
        let r = join(&request, &token, &closed).await;
        assert_eq!(
            (r.status, r.code()),
            (409, "event_not_open_for_registration")
        );
        assert_eq!(r.body["errors"]["reason"], "registration_closed");

        // Quota counts every historical attendee row.
        seed_cancelled_attempts(&ctx, &full, uid, 5).await;
        let r = join(&request, &token, &full).await;
        assert_eq!((r.status, r.code()), (409, "application_limit_reached"));

        // A pending speaker cannot join the waiting list of the same event.
        let (_, _, sp_token) = user(&request, &ctx, "sp@example.com").await;
        let sub = post(
            &request,
            Some(&sp_token),
            &format!("/api/v1/events/{full}/speaker-submissions"),
            Some(json!({ "topic_title": "Rust in production" })),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.body);
        let r = join(&request, &sp_token, &full).await;
        assert_eq!((r.status, r.code()), (409, "participation_conflict"));
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-07: leaving the waiting list (T9) cancels the row and promotes nobody; leaving a
/// `pending` application (T4) frees a review slot and promotes the head (TC-WL-19).
#[tokio::test]
#[serial]
async fn leave_waitlist_and_pending_withdrawal_trigger() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, p_token) = user(&request, &ctx, "p@example.com").await;
        let (_, _, w1_token) = user(&request, &ctx, "w1@example.com").await;
        let (_, _, w2_token) = user(&request, &ctx, "w2@example.com").await;
        let event = published(&ctx, &[("capacity", "2")]).await;
        seed_registered(&ctx, &event, 1).await;
        // P applies (seat free, no waitlist) → pending; then capacity fills to make a waitlist.
        let p = apply(&request, &p_token, &event).await;
        assert_eq!(p.status, 201, "{}", p.body);
        let p_reg = id(&p);
        seed_registered(&ctx, &event, 1).await;
        let w1 = join(&request, &w1_token, &event).await;
        let w2 = join(&request, &w2_token, &event).await;
        assert_eq!((w1.status, w2.status), (201, 201));
        let (w1_reg, w2_reg) = (id(&w1), id(&w2));

        // W2 leaves (T9): no seat or review slot opens, so nobody is promoted.
        let left = cancel(&request, &w2_token, &w2_reg).await;
        assert_eq!(left.status, 200, "{}", left.body);
        assert_eq!(left.body["status"], "cancelled");
        assert_eq!(status_of(&ctx, &w1_reg).await, "waitlisted");

        // Raise capacity to 3 through API-32: slots = 3 - 2 - 1 (P pending) = 0 → no promotion.
        let up = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "capacity": 3 }),
        )
        .await;
        assert_eq!(up.status, 200, "{}", up.body);
        assert_eq!(status_of(&ctx, &w1_reg).await, "waitlisted");

        // P withdraws (T4): slots = 3 - 2 - 0 = 1 → W1 promoted, counter untouched.
        let withdrawn = cancel(&request, &p_token, &p_reg).await;
        assert_eq!(withdrawn.status, 200, "{}", withdrawn.body);
        assert_eq!(status_of(&ctx, &w1_reg).await, "pending");
        assert_eq!(event_row(&ctx, &event).await.registered_count, 2);
        assert_eq!(email_count(&ctx, "waitlist_promoted").await, 1);
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM attendee_applications a JOIN event_participations p ON p.id = a.participation_id \
                     WHERE p.pid = '{w1_reg}' AND a.promoted_by IS NULL AND a.promoted_at IS NOT NULL"
                )
            )
            .await,
            1
        );
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-09 + review gaps: API-51 reject and API-32 capacity increase promote right after commit;
/// a suspended user's pending row does not occupy a review slot; nothing is promoted after
/// `starts_at`.
#[tokio::test]
#[serial]
async fn reject_and_capacity_triggers_slot_rules_and_time_guard() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (p_id, _, p_token) = user(&request, &ctx, "p@example.com").await;
        let (_, _, q_token) = user(&request, &ctx, "q@example.com").await;
        let (_, _, w1_token) = user(&request, &ctx, "w1@example.com").await;
        let (_, _, w2_token) = user(&request, &ctx, "w2@example.com").await;
        let event = published(&ctx, &[("capacity", "3")]).await;
        seed_registered(&ctx, &event, 1).await;
        let p = apply(&request, &p_token, &event).await;
        let q = apply(&request, &q_token, &event).await;
        let (p_reg, q_reg) = (id(&p), id(&q));
        seed_registered(&ctx, &event, 2).await; // full: 3/3, P and Q pending
        let w1 = id(&join(&request, &w1_token, &event).await);
        let w2 = id(&join(&request, &w2_token, &event).await);

        // Capacity 3 → 5: slots = 5 - 3 - 2 = 0 → nobody promoted.
        let up = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "capacity": 5 }),
        )
        .await;
        assert_eq!(up.status, 200, "{}", up.body);
        assert_eq!(status_of(&ctx, &w1).await, "waitlisted");

        // P's account is suspended: its pending row no longer counts → a capacity edit promotes W1.
        suspend(&ctx, p_id).await;
        let up = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "capacity": 5, "title": "Rust meetup (updated)" }),
        )
        .await;
        assert_eq!(up.status, 200, "{}", up.body);
        assert_eq!(status_of(&ctx, &w1).await, "pending");
        assert_eq!(status_of(&ctx, &w2).await, "waitlisted");
        assert_eq!(email_count(&ctx, "waitlist_promoted").await, 1);

        // Admin rejects Q (T3): slots = 5 - 3 - 1 (W1) = 1 → W2 promoted, mail dispatched.
        let rej = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{q_reg}/reject"),
            Some(json!({ "review_note": "Không phù hợp" })),
        )
        .await;
        assert_eq!(rej.status, 200, "{}", rej.body);
        assert_eq!(status_of(&ctx, &w2).await, "pending");
        assert_eq!(email_count(&ctx, "waitlist_promoted").await, 2);
        assert_eq!(event_row(&ctx, &event).await.registered_count, 3);
        let _ = p_reg;
        assert_invariant(&ctx).await;

        // Time guard: after starts_at a T3 reject promotes nothing.
        let (_, _, r_token) = user(&request, &ctx, "r@example.com").await;
        let (_, _, w3_token) = user(&request, &ctx, "w3@example.com").await;
        let late = published(&ctx, &[("capacity", "2")]).await;
        seed_registered(&ctx, &late, 1).await;
        let r_reg = id(&apply(&request, &r_token, &late).await);
        seed_registered(&ctx, &late, 1).await;
        let w3 = id(&join(&request, &w3_token, &late).await);
        let late_id = event_row(&ctx, &late).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET starts_at = now() - interval '1 minute' WHERE id = {late_id}"
            ),
        )
        .await;
        // Free the seat after start through SQL-free path: reject the pending row (allowed, Q57).
        let rej = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{r_reg}/reject"),
            Some(json!({ "review_note": "Đã bắt đầu" })),
        )
        .await;
        assert_eq!(rej.status, 200, "{}", rej.body);
        assert_eq!(status_of(&ctx, &w3).await, "waitlisted");
        let mine_w3 = get(
            &request,
            Some(&w3_token),
            &format!("/api/v1/me/registrations/{w3}"),
            &[],
        )
        .await;
        assert_eq!(mine_w3.body["effective_status"], "waitlist_expired");
        assert!(mine_w3.body["waitlist_position"].is_null());
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-10..12: API-66 list, filters, FIFO positions, privacy and authorization.
#[tokio::test]
#[serial]
async fn admin_waitlist_list_filters_and_privacy() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, plain_token) = user(&request, &ctx, "plain@example.com").await;
        let (_, _, w1_token) = user(&request, &ctx, "first@example.com").await;
        let (w2_id, _, w2_token) = user(&request, &ctx, "second@example.com").await;
        let (_, _, w3_token) = user(&request, &ctx, "third@example.com").await;
        let e1 = published(&ctx, &[("capacity", "1")]).await;
        let e2 = published(&ctx, &[("capacity", "1"), ("title", "'Other event'")]).await;
        seed_registered(&ctx, &e1, 1).await;
        seed_registered(&ctx, &e2, 1).await;
        let w1 = id(&join(&request, &w1_token, &e1).await);
        let w2 = id(&join(&request, &w2_token, &e1).await);
        let w3 = id(&join(&request, &w3_token, &e1).await);
        let other = id(&join(&request, &w1_token, &e2).await);
        suspend(&ctx, w2_id).await;

        let path = "/api/v1/admin/waitlist";
        assert_eq!(get(&request, None, path, &[]).await.status, 401);
        assert_eq!(
            get(&request, Some(&plain_token), path, &[]).await.status,
            403
        );

        let all = get(&request, Some(&admin_token), path, &[]).await;
        assert_eq!(all.status, 200, "{}", all.body);
        assert_eq!(keys(&all.body), ["data", "meta"]);
        assert_eq!(all.body["meta"]["total_items"], 4);

        let r = get(&request, Some(&admin_token), path, &[("event_id", &e1)]).await;
        let data = r.body["data"].as_array().unwrap();
        let ids: Vec<&str> = data.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, [w1.as_str(), w2.as_str(), w3.as_str()]);
        assert_eq!(
            keys(&data[0]),
            [
                "active_pending_count",
                "allocated_extra_count",
                "applicant_attendance",
                "can_promote_fifo",
                "can_promote_with_override",
                "effective_status",
                "event_capacity",
                "event_id",
                "event_registered_count",
                "event_starts_at",
                "event_status",
                "event_title",
                "event_total_registered_count",
                "fifo_position",
                "id",
                "is_eligible_for_auto_promote",
                "open_general_review_slots",
                "reason",
                "seats_remaining",
                "source_speaker_submission_id",
                "source_type",
                "stalled_pending_count",
                "status",
                "user",
                "waitlisted_at"
            ]
        );
        assert_eq!(
            keys(&data[0]["applicant_attendance"]),
            [
                "checked_in_count",
                "no_show_count",
                "tracked_completed_registered_count",
            ]
        );
        // Suspended W2 has no FIFO position; W3 moves up to 2.
        assert_eq!(data[0]["fifo_position"], 1);
        assert_eq!(data[0]["can_promote_fifo"], true);
        assert!(data[1]["fifo_position"].is_null());
        assert_eq!(data[1]["user"]["status"], "suspended");
        assert_eq!(data[1]["is_eligible_for_auto_promote"], false);
        assert_eq!(data[2]["fifo_position"], 2);
        assert_eq!(data[2]["can_promote_fifo"], false);
        assert_eq!(data[2]["can_promote_with_override"], true);

        let r = get(
            &request,
            Some(&admin_token),
            path,
            &[("event_id", &e1), ("sort", "-waitlisted_at")],
        )
        .await;
        assert_eq!(r.body["data"][0]["id"], w3.as_str());
        let r = get(
            &request,
            Some(&admin_token),
            path,
            &[("applicant_status", "suspended")],
        )
        .await;
        assert_eq!(r.body["meta"]["total_items"], 1);
        let r = get(&request, Some(&admin_token), path, &[("q", "Other")]).await;
        assert_eq!(r.body["data"][0]["id"], other.as_str());
        let r = get(&request, Some(&admin_token), path, &[("q", "%%")]).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["meta"]["total_items"], 0, "wildcards are literal");
        let r = get(&request, Some(&admin_token), path, &[("q", "%")]).await;
        assert_eq!(r.status, 400);
        assert_eq!(r.body["error"], "validation_failed");
        let r = get(
            &request,
            Some(&admin_token),
            path,
            &[("source_type", "speaker_fallback")],
        )
        .await;
        assert_eq!(r.body["meta"]["total_items"], 0);
        let r = get(
            &request,
            Some(&admin_token),
            path,
            &[("page_size", "1"), ("page", "2")],
        )
        .await;
        assert_eq!(r.body["data"].as_array().unwrap().len(), 1);
        let r = get(
            &request,
            Some(&admin_token),
            path,
            &[("source_type", "bogus")],
        )
        .await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));

        // API-36 / API-52 / API-18 accept `waitlisted`.
        let r = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{e1}/registrations"),
            &[("status", "waitlisted")],
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["summary"]["waitlisted"], 3);
        assert_eq!(r.body["data"].as_array().unwrap().len(), 3);
        let r = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/registrations",
            &[("status", "waitlisted"), ("event_id", &e1)],
        )
        .await;
        assert_eq!(r.body["data"].as_array().unwrap().len(), 3);
        assert_eq!(r.body["data"][0]["application"]["source_type"], "direct");
        let r = get(
            &request,
            Some(&w1_token),
            "/api/v1/me/registrations",
            &[("status", "waitlisted")],
        )
        .await;
        assert_eq!(r.body["data"].as_array().unwrap().len(), 2);

        // Public event view never carries reasons or waitlist totals.
        let public = get(&request, None, &format!("/api/v1/events/{e1}"), &[]).await;
        let text = public.body.to_string();
        assert!(!text.contains(REASON));
        assert!(public.body.get("waitlisted_count").is_none());
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-13..15: API-67 FIFO guard, override with audit, idempotency, self-promotion 403.
#[tokio::test]
#[serial]
async fn admin_promote_fifo_override_idempotency_and_self_guard() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_pid, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, waiting_admin_token) = admin(&request, &ctx, "wadmin@example.com").await;
        let (_, _, w1_token) = user(&request, &ctx, "w1@example.com").await;
        let (_, _, w2_token) = user(&request, &ctx, "w2@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &event, 1).await;
        let wa = id(&join(&request, &waiting_admin_token, &event).await);
        let w1 = id(&join(&request, &w1_token, &event).await);
        let w2 = id(&join(&request, &w2_token, &event).await);
        let promote = |reg: String, body: Option<Value>| {
            let request = &request;
            let token = admin_token.clone();
            async move {
                post(
                    request,
                    Some(&token),
                    &format!("/api/v1/admin/waitlist/{reg}/promote"),
                    body,
                )
                .await
            }
        };

        // Not the head → waitlist_fifo_violation naming the head.
        let r = promote(w2.clone(), None).await;
        assert_eq!((r.status, r.code()), (409, "waitlist_fifo_violation"));
        assert_eq!(r.body["errors"]["head_registration_id"], wa.as_str());

        // Override without a reason → 400; with a reason → 200 and audit fields.
        let r = promote(w2.clone(), Some(json!({ "override_fifo": true }))).await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));
        let r = promote(
            w2.clone(),
            Some(json!({ "override_fifo": true, "override_reason": "Ưu tiên khách mời" })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["status"], "pending");
        assert_eq!(
            r.body["application"]["promoted_by"]["id"],
            admin_pid.as_str()
        );
        assert_eq!(
            r.body["application"]["promotion_override_reason"],
            "Ưu tiên khách mời"
        );
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);
        assert_eq!(outbox_count(&ctx, "waitlist.promoted").await, 1);

        // Repeat → 200, no second outbox row, audit unchanged.
        let r = promote(w2.clone(), Some(json!({}))).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(
            r.body["application"]["promotion_override_reason"],
            "Ưu tiên khách mời"
        );
        assert_eq!(outbox_count(&ctx, "waitlist.promoted").await, 1);

        // Owner view never shows the admin-only audit fields.
        let owner = get(
            &request,
            Some(&w2_token),
            &format!("/api/v1/me/registrations/{w2}"),
            &[],
        )
        .await;
        assert!(owner.body["application"].get("promoted_by").is_none());
        assert!(!owner.body.to_string().contains("Ưu tiên khách mời"));

        // The waiting admin cannot promote their own row (403 before any status check).
        let r = post(
            &request,
            Some(&waiting_admin_token),
            &format!("/api/v1/admin/waitlist/{wa}/promote"),
            None,
        )
        .await;
        assert_eq!((r.status, r.code()), (403, "forbidden"));

        // A pending row that never waited → registration_not_waitlisted.
        let (_, _, x_token) = user(&request, &ctx, "x@example.com").await;
        let open = published(&ctx, &[("capacity", "5")]).await;
        let x = id(&apply(&request, &x_token, &open).await);
        let r = promote(x, None).await;
        assert_eq!((r.status, r.code()), (409, "registration_not_waitlisted"));
        let _ = w1;
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-16..17: API-68 bounds, FIFO batch, remaining count, self 403, suspended admin.
#[tokio::test]
#[serial]
async fn admin_promote_next_batches_in_fifo_order() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, other_admin_token) = admin(&request, &ctx, "rev2@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &event, 1).await;
        let mut regs = Vec::new();
        for i in 0..3 {
            let (_, _, t) = user(&request, &ctx, &format!("w{i}@example.com")).await;
            regs.push(id(&join(&request, &t, &event).await));
        }
        let path = format!("/api/v1/admin/events/{event}/waitlist/promote-next");

        for bad in [json!({ "count": 0 }), json!({ "count": 51 })] {
            let r = post(&request, Some(&admin_token), &path, Some(bad)).await;
            assert_eq!((r.status, r.code()), (400, "validation_failed"));
        }
        // v1.10: promoting beyond open_general_review_slots (0) requires explicit confirmation.
        let need_confirm = post(&request, Some(&admin_token), &path, Some(json!({}))).await;
        assert_eq!(
            (need_confirm.status, need_confirm.code()),
            (409, "over_capacity_confirmation_required")
        );
        let r = post(
            &request,
            Some(&admin_token),
            &path,
            Some(json!({ "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["requested_count"], 1);
        assert_eq!(r.body["promoted_count"], 1);
        assert_eq!(r.body["promoted"][0]["registration_id"], regs[0].as_str());
        assert_eq!(r.body["remaining_eligible_waitlist_count"], 2);

        let r = post(
            &request,
            Some(&admin_token),
            &path,
            Some(json!({ "count": 5, "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["promoted_count"], 2);
        assert_eq!(r.body["remaining_eligible_waitlist_count"], 0);
        assert_eq!(event_row(&ctx, &event).await.registered_count, 1);
        let r = post(&request, Some(&admin_token), &path, None).await;
        assert_eq!(
            (r.status, r.body["promoted_count"].clone()),
            (200, json!(0))
        );

        // The calling admin at the head of the FIFO → whole batch refused.
        let e2 = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &e2, 1).await;
        assert_eq!(join(&request, &admin_token, &e2).await.status, 201);
        let p2 = format!("/api/v1/admin/events/{e2}/waitlist/promote-next");
        let r = post(
            &request,
            Some(&admin_token),
            &p2,
            Some(json!({ "count": 2, "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!((r.status, r.code()), (403, "forbidden"));
        let r = post(
            &request,
            Some(&other_admin_token),
            &p2,
            Some(json!({ "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);

        // An admin suspended in the DB with a still-valid token is refused, nothing promoted.
        let e3 = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &e3, 1).await;
        let (_, _, t) = user(&request, &ctx, "late@example.com").await;
        let late = id(&join(&request, &t, &e3).await);
        suspend(&ctx, admin_id).await;
        let r = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{e3}/waitlist/promote-next"),
            None,
        )
        .await;
        assert!(
            matches!(r.status, 401 | 403),
            "suspended admin must be refused: {} {}",
            r.status,
            r.body
        );
        assert_eq!(status_of(&ctx, &late).await, "waitlisted");
        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-WL-18: API-69 reject from the waiting list.
#[tokio::test]
#[serial]
async fn admin_reject_waitlisted_entry() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rev@example.com").await;
        let (_, _, w_token) = user(&request, &ctx, "w@example.com").await;
        let (_, _, v_token) = user(&request, &ctx, "v@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &event, 1).await;
        let w = id(&join(&request, &w_token, &event).await);
        let v = id(&join(&request, &v_token, &event).await);
        let path = |reg: &str| format!("/api/v1/admin/waitlist/{reg}/reject");

        // Missing field → invalid_request (like API-51); blank note → validation_failed.
        let r = post(&request, Some(&admin_token), &path(&w), Some(json!({}))).await;
        assert_eq!((r.status, r.code()), (400, "invalid_request"));
        let r = post(
            &request,
            Some(&admin_token),
            &path(&w),
            Some(json!({ "review_note": "   " })),
        )
        .await;
        assert_eq!((r.status, r.code()), (400, "validation_failed"));
        let r = post(
            &request,
            Some(&admin_token),
            &path(&w),
            Some(json!({ "review_note": "Không mở thêm ghế" })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["status"], "rejected");
        assert_eq!(r.body["application"]["review_note"], "Không mở thêm ghế");
        let r = post(
            &request,
            Some(&admin_token),
            &path(&w),
            Some(json!({ "review_note": "Lần hai" })),
        )
        .await;
        assert_eq!(r.status, 200);
        assert_eq!(r.body["application"]["review_note"], "Không mở thêm ghế");
        assert_eq!(
            scalar(
                &ctx,
                "SELECT count(*)::bigint FROM outbox_events WHERE event_type = 'attendee_application.reviewed'"
            )
            .await,
            1
        );
        // Rejecting a waitlisted row frees no seat: V stays waitlisted.
        assert_eq!(status_of(&ctx, &v).await, "waitlisted");

        // Allowed after starts_at; refused on a cancelled event.
        let id_row = event_row(&ctx, &event).await.id;
        exec(
            &ctx,
            &format!("UPDATE events SET starts_at = now() - interval '1 minute' WHERE id = {id_row}"),
        )
        .await;
        let r = post(
            &request,
            Some(&admin_token),
            &path(&v),
            Some(json!({ "review_note": "Đã bắt đầu" })),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);

        let (_, _, u_token) = user(&request, &ctx, "u@example.com").await;
        let e2 = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &e2, 1).await;
        let u = id(&join(&request, &u_token, &e2).await);
        let e2_id = event_row(&ctx, &e2).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'x' WHERE id = {e2_id}"
            ),
        )
        .await;
        let r = post(
            &request,
            Some(&admin_token),
            &path(&u),
            Some(json!({ "review_note": "Sự kiện hủy" })),
        )
        .await;
        assert_eq!((r.status, r.code()), (409, "event_not_open_for_registration"));

        // A registered row → registration_not_waitlisted.
        let reg_pid = crate::support::row(&ctx, &e2).await.id;
        let registered = super::v17_kit::text(
            &ctx,
            &format!(
                "SELECT pid::text FROM event_participations WHERE event_id = {reg_pid} AND status = 'registered' LIMIT 1"
            ),
        )
        .await
        .unwrap();
        let r = post(
            &request,
            Some(&admin_token),
            &path(&registered),
            Some(json!({ "review_note": "x" })),
        )
        .await;
        assert_eq!(r.status, 409, "{}", r.body);
        assert_invariant(&ctx).await;
    })
    .await;
}
