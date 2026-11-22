//! Request integration tests for `API-116` transactional batch curated attendee review
//! and `Q57`/`Q60` stale `pending` filtering + counters.

use axum::http::header;
use event_platform::{app::App, models::attendee_applications::Model as AttendeeAppModel};
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;
use uuid::Uuid;

use super::v17_kit::{
    admin, assert_invariant, email_count, event_row, exec, outbox_count, post, published, scalar,
    status_of, suspend, user, REASON,
};
use crate::support::{app_server, create_user, log_capture, login, TEST_PASSWORD};

async fn apply_reg(request: &TestServer, token: &str, event_pid: &str) -> String {
    let reply = post(
        request,
        Some(token),
        &format!("/api/v1/events/{event_pid}/registrations"),
        Some(json!({ "reason": REASON })),
    )
    .await;
    assert_eq!(reply.status, 201, "apply failed: {}", reply.body);
    reply.body["id"].as_str().unwrap().to_string()
}

async fn apply_waitlist(request: &TestServer, token: &str, event_pid: &str) -> String {
    let reply = post(
        request,
        Some(token),
        &format!("/api/v1/events/{event_pid}/waitlist"),
        Some(json!({ "reason": REASON })),
    )
    .await;
    assert_eq!(reply.status, 201, "waitlist join failed: {}", reply.body);
    reply.body["id"].as_str().unwrap().to_string()
}

async fn assert_all_clean(ctx: &loco_rs::app::AppContext) {
    assert_invariant(ctx).await;
    let app_rep = AttendeeAppModel::reconcile_invariants(&ctx.db)
        .await
        .unwrap();
    assert!(app_rep.is_clean(), "19.3.6 invariant breach: {app_rep:?}");
}

#[tokio::test]
#[serial]
async fn batch_approve_happy_path_tickets_extra_slots_and_no_pii_logs() {
    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (_, _, admin_tok) = admin(&server, ctx, "batch-admin-1@example.test").await;
    let event_pid = published(ctx, &[("capacity", "2")]).await;

    let (u1_id, _, u1_tok) = user(&server, ctx, "batch-u1-secret@example.test").await;
    let (_, _, u2_tok) = user(&server, ctx, "batch-u2-secret@example.test").await;
    let (_, _, u3_tok) = user(&server, ctx, "batch-u3-secret@example.test").await;
    let _ = u1_id;

    let p1 = apply_reg(&server, &u1_tok, &event_pid).await;
    let p2 = apply_reg(&server, &u2_tok, &event_pid).await;

    // Put u3 into waitlist first, then grant targeted extra slot (`capacity=2` is filled by p1+p2!).
    // First approve p1 & wait — actually grant extra slot to a waitlisted u3 directly!
    // To join waitlist when general seats == 0, or grant extra slot to p3 created on waitlist:
    // Notice waitlist requires event full or waitlisted row; insert waitlisted row or fill temporarily?
    // Even simpler: apply u3 while capacity=2 is open, or grant extra slot after filling? Wait:
    // `grant_extra_slots` requires either waitlisted (if event full) OR pending/waitlisted with general cap full.
    // Let's temporarily fill 2 seats or grant extra slot after p1+p2 fill general seats!
    // Actually let's set u3 waitlisted by seeding a registered user, NO — we can join p1, p2, then approve p1 & p2 later;
    // Wait: let's test general batch [p1, p2] first, THEN grant extra slot to waitlisted u3 and batch-approve [p3] while general is full!
    let _ = &u3_tok;

    let note = "Super-secret review note PII check XYZ-987";
    log_capture::start();
    let res = server
        .post(&format!(
            "/api/v1/admin/events/{event_pid}/registrations/batch-review"
        ))
        .authorization_bearer(&admin_tok)
        .json(&json!({
            "decision": "approve",
            "registration_ids": [p2, p1],
            "review_note": note,
        }))
        .await;
    let captured_logs = log_capture::stop();

    assert_eq!(res.status_code(), 200, "{}", res.text());
    assert_eq!(
        res.maybe_header(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .as_deref(),
        Some("no-store")
    );
    let body: Value = serde_json::from_str(&res.text()).unwrap();
    assert_eq!(body["event_id"], event_pid);
    assert_eq!(body["decision"], "approve");
    assert_eq!(body["processed_count"], 2);
    assert_eq!(body["approved_count"], 2);
    assert_eq!(body["rejected_count"], 0);
    assert_eq!(body["already_target_count"], 0);
    assert_eq!(body["waitlist_promoted_count"], 0);

    // Order matches request `registration_ids`: [p2, p1]
    assert_eq!(body["items"][0]["id"], p2);
    assert_eq!(body["items"][0]["status"], "registered");
    assert_eq!(body["items"][0]["effective_status"], "registered");
    assert_eq!(body["items"][0]["outcome"], "approved");
    assert_eq!(body["items"][0]["ticket_issued"], true);
    assert_eq!(body["items"][1]["id"], p1);
    assert_eq!(body["items"][1]["status"], "registered");
    assert_eq!(body["items"][1]["outcome"], "approved");
    assert_eq!(body["items"][1]["ticket_issued"], true);

    let ev = event_row(ctx, &event_pid).await;
    assert_eq!(ev.general_registered_count, 2);
    assert_eq!(ev.extra_registered_count, 0);
    assert_eq!(ev.registered_count, 2);

    assert_eq!(outbox_count(ctx, "attendee_application.reviewed").await, 2);
    assert_eq!(
        scalar(
            ctx,
            &format!(
                "SELECT count(*)::bigint FROM event_tickets t \
                 JOIN event_participations ep ON ep.id = t.participation_id \
                 WHERE ep.event_id = {}",
                ev.id
            )
        )
        .await,
        2
    );

    // Zero PII / review_note in logs
    assert!(!captured_logs.contains("batch-u1-secret@example.test"));
    assert!(!captured_logs.contains("batch-u2-secret@example.test"));
    assert!(!captured_logs.contains("Test User"));
    assert!(!captured_logs.contains("XYZ-987"));
    assert!(captured_logs.contains("batch_review completed"));

    // Now event is full (`2/2`); u3 joins waitlist -> admin grants targeted extra slot -> batch approve [p3] succeeds!
    let w3 = apply_waitlist(&server, &u3_tok, &event_pid).await;
    let grant = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/extra-slots"),
        Some(json!({
            "registration_ids": [w3],
            "grant_reason": "VIP guest allocation"
        })),
    )
    .await;
    assert_eq!(grant.status, 201, "grant extra slot failed: {}", grant.body);

    let extra_res = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "approve",
            "registration_ids": [w3],
        })),
    )
    .await;
    assert_eq!(extra_res.status, 200, "extra approve: {}", extra_res.body);
    assert_eq!(extra_res.body["approved_count"], 1);
    assert_eq!(extra_res.body["items"][0]["ticket_issued"], true);

    let ev_after = event_row(ctx, &event_pid).await;
    assert_eq!(ev_after.general_registered_count, 2);
    assert_eq!(ev_after.extra_registered_count, 1);
    assert_eq!(ev_after.allocated_extra_count, 0);
    assert_eq!(ev_after.registered_count, 3);
    assert_all_clean(ctx).await;
}

#[tokio::test]
#[serial]
async fn batch_reject_promotes_waitlist_once_handles_extra_slots_and_post_start_cleanup() {
    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (_, _, admin_tok) = admin(&server, ctx, "batch-rej-admin@example.test").await;
    let event_pid = published(ctx, &[("capacity", "1")]).await;

    let (_, _, r1_tok) = user(&server, ctx, "rej-r1@example.test").await;
    let (_, _, w1_tok) = user(&server, ctx, "rej-w1@example.test").await;
    let (_, _, w2_tok) = user(&server, ctx, "rej-w2@example.test").await;
    let (_, _, w3_tok) = user(&server, ctx, "rej-w3@example.test").await;
    let (_, _, w4_tok) = user(&server, ctx, "rej-w4@example.test").await;
    let (_, _, w5_tok) = user(&server, ctx, "rej-w5@example.test").await;

    // Fill the single general seat so waitlist opens (`1/1`).
    let r1 = apply_reg(&server, &r1_tok, &event_pid).await;
    let approve_r1 = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [r1] })),
    )
    .await;
    assert_eq!(approve_r1.status, 200, "{}", approve_r1.body);

    let w1 = apply_waitlist(&server, &w1_tok, &event_pid).await;
    let w2 = apply_waitlist(&server, &w2_tok, &event_pid).await;
    let w3 = apply_waitlist(&server, &w3_tok, &event_pid).await;
    let w4 = apply_waitlist(&server, &w4_tok, &event_pid).await;
    let w5 = apply_waitlist(&server, &w5_tok, &event_pid).await;

    // Enforce deterministic FIFO waitlisted_at ordering w1 < w2 < w3 < w4 < w5.
    for (idx, pid) in [&w1, &w2, &w3, &w4, &w5].iter().enumerate() {
        let mins_ago = 60 - (idx * 10);
        exec(
            ctx,
            &format!(
                "UPDATE event_participations SET registered_at = now() - interval '{mins_ago} minutes' WHERE pid = '{pid}'"
            ),
        )
        .await;
        exec(
            ctx,
            &format!(
                "UPDATE attendee_applications SET waitlisted_at = now() - interval '{mins_ago} minutes' \
                 WHERE participation_id = (SELECT id FROM event_participations WHERE pid = '{pid}')"
            ),
        )
        .await;
    }

    // Increase capacity 1 -> 3 via API-84 => auto-promotes w1, w2 to `pending`, leaving w3..w5 `waitlisted`.
    let cap_bump = super::v17_kit::patch(
        &server,
        &admin_tok,
        &format!("/api/v1/admin/events/{event_pid}/capacity"),
        json!({ "capacity": 3, "reason": "Add seats for staging test" }),
    )
    .await;
    assert_eq!(cap_bump.status, 200, "{}", cap_bump.body);
    assert_eq!(status_of(ctx, &w1).await, "pending");
    assert_eq!(status_of(ctx, &w2).await, "pending");
    assert_eq!(status_of(ctx, &w3).await, "waitlisted");

    let promoted_outbox_before = outbox_count(ctx, "waitlist.promoted").await;
    let promoted_emails_before = email_count(ctx, "waitlist_promoted").await;

    // Batch reject [w1, w2] -> frees 2 general staging slots -> single pass promotes w3 & w4; w5 stays waitlisted!
    let rej = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [w1, w2],
            "review_note": "Session track full"
        })),
    )
    .await;
    assert_eq!(rej.status, 200, "{}", rej.body);
    assert_eq!(rej.body["decision"], "reject");
    assert_eq!(rej.body["processed_count"], 2);
    assert_eq!(rej.body["rejected_count"], 2);
    assert_eq!(rej.body["waitlist_promoted_count"], 2);
    assert_eq!(rej.body["items"][0]["outcome"], "rejected");
    assert_eq!(rej.body["items"][0]["ticket_issued"], false);

    assert_eq!(status_of(ctx, &w1).await, "rejected");
    assert_eq!(status_of(ctx, &w2).await, "rejected");
    assert_eq!(status_of(ctx, &w3).await, "pending");
    assert_eq!(status_of(ctx, &w4).await, "pending");
    assert_eq!(status_of(ctx, &w5).await, "waitlisted");
    assert_eq!(
        outbox_count(ctx, "waitlist.promoted").await,
        promoted_outbox_before + 2
    );
    assert_eq!(
        scalar(
            ctx,
            "SELECT count(*)::bigint FROM outbox_events WHERE event_type = 'waitlist.promoted' AND status = 'pending'"
        )
        .await,
        0
    );
    assert_eq!(
        email_count(ctx, "waitlist_promoted").await,
        promoted_emails_before + 2
    );
    assert_all_clean(ctx).await;

    // Release targeted extra slot on batch reject without triggering spurious waitlist promotion:
    // Re-promote w5 via extra slot grant -> pending (`allocated`), then batch reject `[w5]`!
    let grant = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/extra-slots"),
        Some(json!({
            "registration_ids": [w5],
            "grant_reason": "Extra seat test"
        })),
    )
    .await;
    assert_eq!(grant.status, 201, "{}", grant.body);
    let rej_extra = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [w5],
            "review_note": "Cancelling extra allocation"
        })),
    )
    .await;
    assert_eq!(rej_extra.status, 200, "{}", rej_extra.body);
    assert_eq!(rej_extra.body["rejected_count"], 1);
    assert_eq!(rej_extra.body["waitlist_promoted_count"], 0);
    assert_eq!(event_row(ctx, &event_pid).await.allocated_extra_count, 0);
    assert_eq!(
        scalar(
            ctx,
            &format!(
                "SELECT count(*)::bigint FROM event_extra_slot_allocations esa \
                 JOIN event_participations ep ON ep.id = esa.participation_id \
                 WHERE ep.pid = '{w5}' AND esa.status = 'released_rejected'"
            )
        )
        .await,
        1
    );

    // Post-starts_at cleanup (Q57): move event start 1 hour in the past -> approve returns 409 started,
    // reject [w3, w4] SUCCEEDS cleanly with waitlist_promoted_count = 0.
    exec(
        ctx,
        &format!(
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '1 hour' \
             WHERE pid = '{event_pid}'"
        ),
    )
    .await;
    let post_start_approve = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "approve",
            "registration_ids": [w3]
        })),
    )
    .await;
    assert_eq!(post_start_approve.status, 409);
    assert_eq!(post_start_approve.code(), "event_not_open_for_registration");
    assert_eq!(post_start_approve.body["errors"]["reason"], "started");

    let post_start_reject = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [w3, w4],
            "review_note": "Event already started; clearing stale backlog"
        })),
    )
    .await;
    assert_eq!(post_start_reject.status, 200, "{}", post_start_reject.body);
    assert_eq!(post_start_reject.body["rejected_count"], 2);
    assert_eq!(post_start_reject.body["waitlist_promoted_count"], 0);
    assert_eq!(
        post_start_reject.body["items"][0]["effective_status"],
        "rejected"
    );
    assert_all_clean(ctx).await;
}

#[tokio::test]
#[serial]
async fn batch_review_idempotency_mixed_pending_target_and_atomic_conflict_rollback() {
    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (_, _, admin_tok) = admin(&server, ctx, "batch-idem-admin@example.test").await;
    let event_pid = published(ctx, &[("capacity", "2")]).await;

    let (_, _, u1_tok) = user(&server, ctx, "idem-u1@example.test").await;
    let (_, _, u2_tok) = user(&server, ctx, "idem-u2@example.test").await;
    let (_, _, u3_tok) = user(&server, ctx, "idem-u3@example.test").await;

    let p1 = apply_reg(&server, &u1_tok, &event_pid).await;
    let p2 = apply_reg(&server, &u2_tok, &event_pid).await;
    let p3 = apply_reg(&server, &u3_tok, &event_pid).await;

    // Approve [p1] first -> capacity=2 has 1 remaining general seat.
    let first = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1] })),
    )
    .await;
    assert_eq!(first.status, 200);
    let outbox_after_first = outbox_count(ctx, "attendee_application.reviewed").await;

    // Simulate a legacy/pre-ticket `registered` row on `p1`, then run mixed batch `[p1, p2]`:
    // `p1` gets an issued ticket idempotently while keeping `outcome = "already_registered"`!
    exec(
        ctx,
        &format!(
            "DELETE FROM event_tickets WHERE participation_id = \
             (SELECT id FROM event_participations WHERE pid = '{p1}')"
        ),
    )
    .await;

    // Mixed [p1 (already registered), p2 (pending)] -> approves p2 ONLY, leaves total seats 2/2!
    let mixed_approve = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p2] })),
    )
    .await;
    assert_eq!(mixed_approve.status, 200, "{}", mixed_approve.body);
    assert_eq!(mixed_approve.body["processed_count"], 2);
    assert_eq!(mixed_approve.body["approved_count"], 1);
    assert_eq!(mixed_approve.body["already_target_count"], 1);
    assert_eq!(
        mixed_approve.body["items"][0]["outcome"],
        "already_registered"
    );
    assert_eq!(mixed_approve.body["items"][0]["ticket_issued"], false);
    assert_eq!(mixed_approve.body["items"][1]["outcome"], "approved");
    assert_eq!(mixed_approve.body["items"][1]["ticket_issued"], true);
    assert_eq!(
        outbox_count(ctx, "attendee_application.reviewed").await,
        outbox_after_first + 1
    );
    assert_eq!(
        scalar(
            ctx,
            &format!(
                "SELECT count(*)::bigint FROM event_tickets et \
                 JOIN event_participations ep ON ep.id = et.participation_id \
                 WHERE ep.pid = '{p1}'"
            )
        )
        .await,
        1
    );

    // Simulate missing ticket on `p2`, then run 100%-idempotent replay of `[p1, p2]` on full event (`2/2`):
    // succeeds `200`, restores `p2`'s ticket, 0 outbox rows added!
    exec(
        ctx,
        &format!(
            "DELETE FROM event_tickets WHERE participation_id = \
             (SELECT id FROM event_participations WHERE pid = '{p2}')"
        ),
    )
    .await;
    let replay = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p2] })),
    )
    .await;
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(replay.body["approved_count"], 0);
    assert_eq!(replay.body["already_target_count"], 2);
    assert_eq!(replay.body["items"][1]["outcome"], "already_registered");
    assert_eq!(replay.body["items"][1]["ticket_issued"], false);
    assert_eq!(
        outbox_count(ctx, "attendee_application.reviewed").await,
        outbox_after_first + 1
    );
    assert_eq!(
        scalar(
            ctx,
            &format!(
                "SELECT count(*)::bigint FROM event_tickets et \
                 JOIN event_participations ep ON ep.id = et.participation_id \
                 WHERE ep.pid = '{p2}'"
            )
        )
        .await,
        1
    );

    // Atomic conflict: reject `[p3 (pending), p1 (registered)]` -> 409 invalid_state_transition,
    // `p3` remains untouched `"pending"`!
    let conflict = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [p3, p1],
            "review_note": "Should roll back atomically"
        })),
    )
    .await;
    assert_eq!(conflict.status, 409, "{}", conflict.body);
    assert_eq!(conflict.code(), "invalid_state_transition");
    assert_eq!(conflict.body["errors"]["to"], "rejected");
    assert_eq!(
        conflict.body["errors"]["conflicting_registrations"],
        json!([{ "registration_id": p1, "status": "registered" }])
    );
    assert_eq!(status_of(ctx, &p3).await, "pending");
    assert_all_clean(ctx).await;
}

#[tokio::test]
#[serial]
async fn batch_review_precedence_and_validation_guards() {
    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (admin_id, _, admin_tok) = admin(&server, ctx, "guard-admin@example.test").await;
    let (_, _, user_tok) = user(&server, ctx, "guard-regular@example.test").await;
    let (_, _, u1_tok) = user(&server, ctx, "guard-u1@example.test").await;
    let (u2_id, _, u2_tok) = user(&server, ctx, "guard-u2@example.test").await;
    let (u3_id, _, u3_tok) = user(&server, ctx, "guard-u3@example.test").await;
    let _ = admin_id;

    let event_a = published(ctx, &[("capacity", "1")]).await;
    let event_b = published(ctx, &[("capacity", "5")]).await;

    let p_self = apply_reg(&server, &admin_tok, &event_a).await;
    let p1 = apply_reg(&server, &u1_tok, &event_a).await;
    let p2 = apply_reg(&server, &u2_tok, &event_a).await;
    let p3_other_ev = apply_reg(&server, &u3_tok, &event_b).await;
    let _ = u3_id;

    // 401 unauthenticated, 403 non-admin
    let unauth = post(
        &server,
        None,
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1] })),
    )
    .await;
    assert_eq!(unauth.status, 401);

    let non_admin = post(
        &server,
        Some(&user_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1] })),
    )
    .await;
    assert_eq!(non_admin.status, 403);

    // 400 validation_failed cases: empty, >50, duplicates, bad decision, blank reject note
    let empty_ids = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [] })),
    )
    .await;
    assert_eq!(empty_ids.status, 400);
    assert_eq!(empty_ids.code(), "validation_failed");
    assert_eq!(
        empty_ids.body["errors"]["registration_ids"][0]["code"],
        "length"
    );

    let too_many: Vec<String> = (0..51).map(|_| Uuid::new_v4().to_string()).collect();
    let over_max = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": too_many })),
    )
    .await;
    assert_eq!(over_max.status, 400);
    assert_eq!(
        over_max.body["errors"]["registration_ids"][0]["code"],
        "length"
    );

    let dup = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p1] })),
    )
    .await;
    assert_eq!(dup.status, 400);
    assert_eq!(
        dup.body["errors"]["registration_ids"][0]["code"],
        "duplicate_ids"
    );

    let missing_note = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "reject", "registration_ids": [p1], "review_note": "   " })),
    )
    .await;
    assert_eq!(missing_note.status, 400);
    assert!(missing_note.body["errors"]["review_note"].is_array());

    let bad_dec = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "waitlist", "registration_ids": [p1] })),
    )
    .await;
    assert_eq!(bad_dec.status, 400);
    assert_eq!(
        bad_dec.body["errors"]["decision"][0]["code"],
        "invalid_value"
    );

    // 404 precedence before 403 self-review when cross-event ID is included
    let cross_event = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p_self, p3_other_ev] })),
    )
    .await;
    assert_eq!(cross_event.status, 404);

    // 403 self-review across ENTIRE batch BEFORE 409 event_full (`capacity = 1`, requested = 2)!
    let self_batch = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p_self] })),
    )
    .await;
    assert_eq!(self_batch.status, 403);
    assert_eq!(self_batch.code(), "cannot_review_own_submission");

    // 409 event_full (`capacity=1, registered=0, seats_remaining=1, requested_count=2`) -> rollback both!
    let full = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p2] })),
    )
    .await;
    assert_eq!(full.status, 409);
    assert_eq!(full.code(), "event_full");
    assert_eq!(
        full.body["errors"],
        json!({
            "capacity": 1,
            "registered_count": 0,
            "seats_remaining": 1,
            "requested_count": 2,
        })
    );
    assert_eq!(status_of(ctx, &p1).await, "pending");
    assert_eq!(status_of(ctx, &p2).await, "pending");

    // Suspend u2 -> 409 applicant_not_active on approve (even when capacity=1 checked after!)
    // Use event_b or suspend u2 on event_a: p2 only requested 1 seat <= seats_remaining(1) -> applicant_not_active!
    suspend(ctx, u2_id).await;
    let inactive_approve = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p1, p2] })),
    )
    .await;
    assert_eq!(inactive_approve.status, 409);
    assert_eq!(inactive_approve.code(), "applicant_not_active");
    assert_eq!(
        inactive_approve.body["errors"]["registration_ids"],
        json!([p2])
    );
    assert_eq!(status_of(ctx, &p1).await, "pending");

    // Q57: reject ALLOWS rejecting a suspended applicant!
    let inactive_reject = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [p2],
            "review_note": "Account suspended"
        })),
    )
    .await;
    assert_eq!(inactive_reject.status, 200, "{}", inactive_reject.body);
    assert_eq!(status_of(ctx, &p2).await, "rejected");

    // Draft event precedence: 404 NotFound MUST beat 403 self-review (`p_self`) & 409 invalid_state_transition (`p2`).
    exec(
        ctx,
        &format!("UPDATE events SET status = 'draft', published_at = NULL WHERE pid = '{event_a}'"),
    )
    .await;
    let draft_precedence = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{event_a}/registrations/batch-review"),
        Some(json!({ "decision": "approve", "registration_ids": [p_self, p2] })),
    )
    .await;
    assert_eq!(draft_precedence.status, 404, "{}", draft_precedence.body);
    exec(
        ctx,
        &format!(
            "UPDATE events SET status = 'published', published_at = now() WHERE pid = '{event_a}'"
        ),
    )
    .await;

    assert_all_clean(ctx).await;
}

#[tokio::test]
#[serial]
async fn concurrent_batch_approvals_preserve_capacity_and_invariants() {
    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (_, _, admin_a_tok) = admin(&server, ctx, "conc-admin-a@example.test").await;
    let (_, _, admin_b_tok) = admin(&server, ctx, "conc-admin-b@example.test").await;
    let event_pid = published(ctx, &[("capacity", "2")]).await;

    let (_, _, u1_tok) = user(&server, ctx, "conc-u1@example.test").await;
    let (_, _, u2_tok) = user(&server, ctx, "conc-u2@example.test").await;
    let (_, _, u3_tok) = user(&server, ctx, "conc-u3@example.test").await;
    let (_, _, u4_tok) = user(&server, ctx, "conc-u4@example.test").await;

    let p1 = apply_reg(&server, &u1_tok, &event_pid).await;
    let p2 = apply_reg(&server, &u2_tok, &event_pid).await;
    let p3 = apply_reg(&server, &u3_tok, &event_pid).await;
    let p4 = apply_reg(&server, &u4_tok, &event_pid).await;

    let barrier = Barrier::new(2);
    let f1 = async {
        barrier.wait().await;
        post(
            &server,
            Some(&admin_a_tok),
            &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
            Some(json!({ "decision": "approve", "registration_ids": [p1, p2] })),
        )
        .await
    };
    let f2 = async {
        barrier.wait().await;
        post(
            &server,
            Some(&admin_b_tok),
            &format!("/api/v1/admin/events/{event_pid}/registrations/batch-review"),
            Some(json!({ "decision": "approve", "registration_ids": [p4, p3] })),
        )
        .await
    };

    let (r1, r2) = tokio::join!(f1, f2);
    let mut statuses = [r1.status, r2.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409], "r1={} r2={}", r1.body, r2.body);
    let failed = if r1.status == 409 { &r1 } else { &r2 };
    assert_eq!(failed.code(), "event_full");

    let ev = event_row(ctx, &event_pid).await;
    assert_eq!(ev.general_registered_count, 2);
    assert_eq!(ev.registered_count, 2);
    assert_all_clean(ctx).await;

    // Reverse-ordered overlapping lock test on another event with ample capacity -> zero deadlock!
    let event2_pid = published(ctx, &[("capacity", "5")]).await;
    let (_, _, v1_tok) = user(&server, ctx, "conc-v1@example.test").await;
    let (_, _, v2_tok) = user(&server, ctx, "conc-v2@example.test").await;
    let (_, _, v3_tok) = user(&server, ctx, "conc-v3@example.test").await;
    let q1 = apply_reg(&server, &v1_tok, &event2_pid).await;
    let q2 = apply_reg(&server, &v2_tok, &event2_pid).await;
    let q3 = apply_reg(&server, &v3_tok, &event2_pid).await;

    let barrier2 = Barrier::new(2);
    let g1 = async {
        barrier2.wait().await;
        post(
            &server,
            Some(&admin_a_tok),
            &format!("/api/v1/admin/events/{event2_pid}/registrations/batch-review"),
            Some(json!({ "decision": "approve", "registration_ids": [q1, q2] })),
        )
        .await
    };
    let g2 = async {
        barrier2.wait().await;
        // Reverse order on shared q2 -> lock order must still be ascending `id`!
        post(
            &server,
            Some(&admin_b_tok),
            &format!("/api/v1/admin/events/{event2_pid}/registrations/batch-review"),
            Some(json!({ "decision": "approve", "registration_ids": [q3, q2] })),
        )
        .await
    };
    let (jr1, jr2) = tokio::join!(g1, g2);
    assert_eq!(jr1.status, 200, "{}", jr1.body);
    assert_eq!(jr2.status, 200, "{}", jr2.body);
    let ev2 = event_row(ctx, &event2_pid).await;
    assert_eq!(ev2.general_registered_count, 3);
    assert_eq!(ev2.registered_count, 3);
    assert_all_clean(ctx).await;

    // Suppress unused helper import warnings before Task 3 tests are appended.
    let _ = (create_user, login, TEST_PASSWORD);
}

#[tokio::test]
#[serial]
async fn stale_hours_filter_and_stale_pending_count_across_admin_endpoints() {
    use super::v17_kit::get;
    use crate::support::insert_event;

    let boot = boot_test::<App>().await.unwrap();
    let server = app_server(&boot);
    let ctx = &boot.app_context;

    let (admin_id, _, admin_tok) = admin(&server, ctx, "stale-api-admin@example.test").await;
    let e_pub = insert_event(
        ctx,
        admin_id,
        "published",
        &[
            ("title", "'Stale Live Event'"),
            ("capacity", "10"),
            ("starts_at", "now() + interval '5 days'"),
            ("ends_at", "now() + interval '5 days 2 hours'"),
        ],
    )
    .await;
    let e_cancel = insert_event(
        ctx,
        admin_id,
        "published",
        &[
            ("title", "'Stale Cancelled Event'"),
            ("capacity", "10"),
            ("starts_at", "now() + interval '5 days'"),
            ("ends_at", "now() + interval '5 days 2 hours'"),
        ],
    )
    .await;
    let e_started = insert_event(
        ctx,
        admin_id,
        "published",
        &[
            ("title", "'Stale Started Event'"),
            ("capacity", "10"),
            ("starts_at", "now() + interval '2 days'"),
            ("ends_at", "now() + interval '3 days'"),
        ],
    )
    .await;

    let (_, _, u1_tok) = user(&server, ctx, "stale-api-u1@example.test").await;
    let (_, _, u2_tok) = user(&server, ctx, "stale-api-u2@example.test").await;
    let (_, _, u3_tok) = user(&server, ctx, "stale-api-u3@example.test").await;
    let (_, _, u4_tok) = user(&server, ctx, "stale-api-u4@example.test").await;

    // Seed e_pub applications
    let p_old_direct = apply_reg(&server, &u1_tok, &e_pub).await;
    let p_old_promoted = apply_reg(&server, &u2_tok, &e_pub).await;
    let p_recent_promoted = apply_reg(&server, &u3_tok, &e_pub).await;
    let p_fresh = apply_reg(&server, &u4_tok, &e_pub).await;

    exec(
        ctx,
        &format!(
            "UPDATE event_participations SET registered_at = now() - interval '60 hours' WHERE pid = '{p_old_direct}'"
        ),
    )
    .await;
    exec(
        ctx,
        &format!(
            "UPDATE event_participations SET registered_at = now() - interval '90 hours' WHERE pid IN ('{p_old_promoted}', '{p_recent_promoted}')"
        ),
    )
    .await;
    exec(
        ctx,
        &format!(
            "UPDATE attendee_applications SET waitlisted_at = now() - interval '90 hours', promoted_at = now() - interval '60 hours' \
             WHERE participation_id = (SELECT id FROM event_participations WHERE pid = '{p_old_promoted}')"
        ),
    )
    .await;
    exec(
        ctx,
        &format!(
            "UPDATE attendee_applications SET waitlisted_at = now() - interval '90 hours', promoted_at = now() - interval '12 hours' \
             WHERE participation_id = (SELECT id FROM event_participations WHERE pid = '{p_recent_promoted}')"
        ),
    )
    .await;
    exec(
        ctx,
        &format!(
            "UPDATE event_participations SET registered_at = now() - interval '6 hours' WHERE pid = '{p_fresh}'"
        ),
    )
    .await;

    // Seed stale pending rows on started + cancelled events -> must NOT inflate stale_pending_count
    let p_started_old = apply_reg(&server, &u1_tok, &e_started).await;
    exec(
        ctx,
        &format!(
            "UPDATE event_participations SET registered_at = now() - interval '60 hours' WHERE pid = '{p_started_old}'"
        ),
    )
    .await;
    exec(
        ctx,
        &format!(
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '1 hour' \
             WHERE pid = '{e_started}'"
        ),
    )
    .await;
    let _u5 = create_user(ctx, "stale-api-u5@example.test", TEST_PASSWORD, true).await;
    let u5_tok = login(&server, "stale-api-u5@example.test", TEST_PASSWORD).await;
    let p_cancel_old = apply_reg(&server, &u5_tok, &e_cancel).await;
    exec(
        ctx,
        &format!(
            "UPDATE event_participations SET registered_at = now() - interval '60 hours' WHERE pid = '{p_cancel_old}'"
        ),
    )
    .await;
    let cancel_res = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{e_cancel}/cancel"),
        Some(json!({ "reason": "Cancelled for stale_pending_count check" })),
    )
    .await;
    assert_eq!(cancel_res.status, 200, "{}", cancel_res.body);

    // 1. API-30 (admin events list)
    let ev_list = get(&server, Some(&admin_tok), "/api/v1/admin/events", &[]).await;
    assert_eq!(ev_list.status, 200, "{}", ev_list.body);
    let ev_items = ev_list.body["data"].as_array().unwrap();
    let find_ev = |pid: &str| {
        ev_items
            .iter()
            .find(|item| item["id"] == pid)
            .unwrap_or_else(|| panic!("missing event {pid}"))
    };
    assert_eq!(find_ev(&e_pub)["stale_pending_count"], 2);
    assert_eq!(find_ev(&e_cancel)["stale_pending_count"], 0);
    assert_eq!(find_ev(&e_started)["stale_pending_count"], 0);

    // 2. API-32 (PATCH admin event returns AdminEventView)
    let ev_detail = super::v17_kit::patch(
        &server,
        &admin_tok,
        &format!("/api/v1/admin/events/{e_pub}"),
        json!({ "title": "Stale Live Event" }),
    )
    .await;
    assert_eq!(ev_detail.status, 200, "{}", ev_detail.body);
    assert_eq!(ev_detail.body["stale_pending_count"], 2);

    // 3. API-36 (event registrations): default + omitted status with stale_hours=48 + validation
    let att_default = get(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{e_pub}/registrations"),
        &[],
    )
    .await;
    assert_eq!(att_default.status, 200, "{}", att_default.body);
    assert_eq!(att_default.body["summary"]["stale_pending_count"], 2);

    let att_stale = get(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{e_pub}/registrations"),
        &[("stale_hours", "48")],
    )
    .await;
    assert_eq!(att_stale.status, 200, "{}", att_stale.body);
    assert_eq!(att_stale.body["meta"]["total_items"], 2);
    let att_ids: Vec<&str> = att_stale.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert!(att_ids.contains(&p_old_direct.as_str()));
    assert!(att_ids.contains(&p_old_promoted.as_str()));
    assert!(!att_ids.contains(&p_recent_promoted.as_str()));
    assert!(!att_ids.contains(&p_fresh.as_str()));
    let first_att = &att_stale.body["data"][0];
    assert_eq!(first_att["attendee"]["status"], "active");
    assert_eq!(first_att["review"]["can_reject"], true);

    let att_bad_status = get(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{e_pub}/registrations"),
        &[("status", "registered"), ("stale_hours", "48")],
    )
    .await;
    assert_eq!(att_bad_status.status, 400);
    assert_eq!(
        att_bad_status.body["errors"]["status"][0]["code"],
        "requires_pending_status"
    );

    for bad_hours in ["0", "721"] {
        let bad_range = get(
            &server,
            Some(&admin_tok),
            &format!("/api/v1/admin/events/{e_pub}/registrations"),
            &[("stale_hours", bad_hours)],
        )
        .await;
        assert_eq!(bad_range.status, 400, "stale_hours={bad_hours}");
        assert!(bad_range.body["errors"]["stale_hours"].is_array());
    }

    // 4. API-52 (global admin registrations queue)
    let q_all = get(
        &server,
        Some(&admin_tok),
        "/api/v1/admin/registrations",
        &[],
    )
    .await;
    assert_eq!(q_all.status, 200, "{}", q_all.body);
    assert_eq!(q_all.body["stale_pending_count"], 2);

    let q_ev_stale = get(
        &server,
        Some(&admin_tok),
        "/api/v1/admin/registrations",
        &[("event_id", &e_pub), ("stale_hours", "48")],
    )
    .await;
    assert_eq!(q_ev_stale.status, 200, "{}", q_ev_stale.body);
    assert_eq!(q_ev_stale.body["meta"]["total_items"], 2);
    assert_eq!(q_ev_stale.body["stale_pending_count"], 2);

    let q_cancel = get(
        &server,
        Some(&admin_tok),
        "/api/v1/admin/registrations",
        &[("event_id", &e_cancel)],
    )
    .await;
    assert_eq!(q_cancel.status, 200);
    assert_eq!(q_cancel.body["stale_pending_count"], 0);

    let q_bad_status = get(
        &server,
        Some(&admin_tok),
        "/api/v1/admin/registrations",
        &[("status", "registered"), ("stale_hours", "48")],
    )
    .await;
    assert_eq!(q_bad_status.status, 400);
    assert_eq!(
        q_bad_status.body["errors"]["status"][0]["code"],
        "requires_pending_status"
    );

    // Batch reject both stale rows on e_pub -> stale_pending_count drops 2 -> 0 everywhere!
    let clear = post(
        &server,
        Some(&admin_tok),
        &format!("/api/v1/admin/events/{e_pub}/registrations/batch-review"),
        Some(json!({
            "decision": "reject",
            "registration_ids": [p_old_direct, p_old_promoted],
            "review_note": "Cleared stale backlog"
        })),
    )
    .await;
    assert_eq!(clear.status, 200, "{}", clear.body);

    let ev_after = super::v17_kit::patch(
        &server,
        &admin_tok,
        &format!("/api/v1/admin/events/{e_pub}"),
        json!({ "title": "Stale Live Event" }),
    )
    .await;
    assert_eq!(ev_after.status, 200, "{}", ev_after.body);
    assert_eq!(ev_after.body["stale_pending_count"], 0);
    let q_after = get(
        &server,
        Some(&admin_tok),
        "/api/v1/admin/registrations",
        &[],
    )
    .await;
    assert_eq!(q_after.body["stale_pending_count"], 0);
    assert_all_clean(ctx).await;
}
