//! v1.10 Waitlist Fairness Remediation request & audit tests (`TC-FAIR-01..23`, design `8.24`,
//! `15.14.1` gates `V92`–`V95`):
//! - (A1) Two-step lifecycle preservation: `waitlisted` and `pending` (`direct_pending`,
//!   `promoted_waitlist`, `targeted_extra` `'allocated'`) occupy 0 seats, get `409 ticket_not_issued`
//!   on `API-70`, hide `online_url` on `API-15` & `API-76`, and rejected/cancelled lose rights while
//!   re-applying inserts a new row up to `max_applications_per_event`.
//! - (A2) Approval priority fairness (`API-50` Test #10): preserves `registered_at` across
//!   `waitlisted -> pending`, partitions `queue_category`, blocks out-of-order general approval
//!   (`409 approval_priority_violation` with `head_registration_id`, `priority_rank`, `ahead_count`,
//!   even when `general_seats_remaining > 1`), validates `override_reason`, writes
//!   `attendee_approval_priority_audits`, allows out-of-order rejection (`API-51`, `API-69`), and
//!   forbids admin self-approval/self-promotion (`403 forbidden`).
//! - (A3) Two-ledger isolation: `'allocated'` extra slots never leak into `API-14`/`API-15` public
//!   fields (`capacity`, `registered_count`, `seats_remaining`, `waitlist_available`) and cannot be
//!   consumed by `API-17`, `auto_fifo`, or ordinary `API-50` approval.
//! - (A4) Standardized 4 promote mechanisms (`API-67`, `API-68` `over_capacity_confirmation_required`,
//!   `pending_backlog_limit_reached`, admin self-inclusion guard) + speaker fallback compatibility.

use std::sync::Arc;

use event_platform::{app::App, settings::AppSettings};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use serde_json::json;
use serial_test::serial;

use super::v17_kit::{
    admin, assert_invariant, event_row, exec, get, patch, post, published, scalar, seed_registered,
    status_of, suspend, text, user, Reply, REASON,
};

const SECRET_URL: &str = "https://meet.example.test/v110-fairness-room";

async fn apply(request: &TestServer, token: &str, event: &str) -> Reply {
    post(
        request,
        Some(token),
        &format!("/api/v1/events/{event}/registrations"),
        Some(json!({ "reason": REASON })),
    )
    .await
}

async fn join(request: &TestServer, token: &str, event: &str) -> Reply {
    post(
        request,
        Some(token),
        &format!("/api/v1/events/{event}/waitlist"),
        Some(json!({ "reason": REASON })),
    )
    .await
}

fn id(r: &Reply) -> String {
    r.body["id"].as_str().unwrap().to_string()
}

/// TC-FAIR-01..04 (A1): Two-step lifecycle preservation across `waitlisted`, `direct_pending`,
/// `promoted_waitlist`, and `targeted_extra` (`allocated`), plus `API-17`/`API-65` entry guards
/// and `max_applications_per_event`.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_fair_01_to_04_two_step_lifecycle_entry_guards_and_zero_premature_privileges() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "fair01-adm@example.com").await;
        let (_, _, u1_tok) = user(&request, &ctx, "fair01-u1@example.com").await;
        let (_, _, u2_tok) = user(&request, &ctx, "fair01-u2@example.com").await;
        let (_, _, u3_tok) = user(&request, &ctx, "fair01-u3@example.com").await;
        let (_, _, u4_tok) = user(&request, &ctx, "fair01-u4@example.com").await;

        let event = published(
            &ctx,
            &[
                ("capacity", "1"),
                ("location_type", "'hybrid'"),
                ("online_url", &format!("'{SECRET_URL}'")),
            ],
        )
        .await;

        // Available event with empty waitlist rejects direct waitlist join (`event_not_full`).
        let early_wl = join(&request, &u1_tok, &event).await;
        assert_eq!((early_wl.status, early_wl.code()), (409, "event_not_full"));

        // u1 applies (`direct_pending`) -> 0 seats occupied!
        let r1 = apply(&request, &u1_tok, &event).await;
        assert_eq!(r1.status, 201, "{}", r1.body);
        let reg1 = id(&r1);
        let ev_db = event_row(&ctx, &event).await;
        assert_eq!(ev_db.general_registered_count, 0);
        assert_eq!(ev_db.extra_registered_count, 0);
        assert_eq!(ev_db.registered_count, 0);

        // Temporarily fill general seat via u4 (apply + priority override approve) so u2 & u3 join waitlist,
        // then u4 cancels so `auto_fifo` promotes u2 (`promoted_waitlist`) while u3 stays `waitlisted`.
        let r4 = apply(&request, &u4_tok, &event).await;
        let reg4 = id(&r4);
        let app4 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{reg4}/approve"),
            Some(json!({
                "override_priority": true,
                "override_reason": "Seed seat holder to open waitlist"
            })),
        )
        .await;
        assert_eq!(app4.status, 200, "{}", app4.body);

        let w2 = join(&request, &u2_tok, &event).await;
        let w3 = join(&request, &u3_tok, &event).await;
        assert_eq!((w2.status, w3.status), (201, 201));
        let reg2 = id(&w2);
        let reg3 = id(&w3);

        // Cancel u4 -> general seat frees up, but u1 is already direct_pending (1 open slot = 1 - 0 - 1 = 0),
        // AND waitlist is non-empty (`u2`, `u3`), so direct `apply` by a new user is STILL blocked (`event_full` + `waitlist_available: true`)!
        let c4 = post(
            &request,
            Some(&u4_tok),
            &format!("/api/v1/me/registrations/{reg4}/cancel"),
            None,
        )
        .await;
        assert_eq!(c4.status, 200);

        let (_, _, u5_tok) = user(&request, &ctx, "fair01-u5@example.com").await;
        let bypass = apply(&request, &u5_tok, &event).await;
        assert_eq!((bypass.status, bypass.code()), (409, "event_full"));
        assert_eq!(bypass.body["errors"]["waitlist_available"], true);

        // Promote u2 via API-68 (`confirm_over_capacity: true`) -> `promoted_waitlist` pending;
        // Grant targeted extra slot to u3 via API-86 -> `targeted_extra` `'allocated'` pending;
        // u5 joins waitlist so we also have a live `waitlisted` participant!
        let prom2 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
            Some(json!({ "count": 1, "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(prom2.status, 200, "{}", prom2.body);

        // u5 joins waitlist BEFORE u3's waitlist entry is promoted onto targeted_extra (so waitlist is still non-empty):
        let w5 = join(&request, &u5_tok, &event).await;
        assert_eq!(w5.status, 201, "{}", w5.body);
        let reg5 = id(&w5);

        let grant3 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&reg3],
                "grant_reason": "Targeted partner nominee"
            })),
        )
        .await;
        assert_eq!(grant3.status, 201, "{}", grant3.body);

        // ALL FOUR unapproved states (`direct_pending` reg1, `promoted_waitlist` reg2,
        // `targeted_extra` `'allocated'` reg3, `waitlisted` reg5) occupy 0 seats, get 409 ticket_not_issued,
        // and never see `online_url` on API-15 or API-76!
        let ev_db = event_row(&ctx, &event).await;
        assert_eq!(ev_db.general_registered_count, 0);
        assert_eq!(ev_db.extra_registered_count, 0);
        assert_eq!(ev_db.registered_count, 0);
        assert_eq!(ev_db.allocated_extra_count, 1);

        for (tok, reg_pid) in [
            (&u1_tok, &reg1),
            (&u2_tok, &reg2),
            (&u3_tok, &reg3),
            (&u5_tok, &reg5),
        ] {
            let tkt = get(
                &request,
                Some(tok),
                &format!("/api/v1/me/participations/{reg_pid}/ticket"),
                &[],
            )
            .await;
            assert_eq!((tkt.status, tkt.code()), (409, "ticket_not_issued"));

            let detail = get(&request, Some(tok), &format!("/api/v1/events/{event}"), &[]).await;
            assert_eq!(detail.status, 200);
            assert!(detail.body["location"]["online_url"].is_null());

            let ics = request
                .get(&format!("/api/v1/events/{event}/calendar.ics"))
                .authorization_bearer(tok)
                .await;
            assert_eq!(ics.status_code(), 200);
            assert!(!ics.text().contains(SECRET_URL));
        }

        // Admin approves `targeted_extra` u3 (`API-50`) -> ONLY now does u3 become `registered`,
        // receive a QR ticket, and see `online_url`!
        let app3 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{reg3}/approve"),
            None,
        )
        .await;
        assert_eq!(app3.status, 200, "{}", app3.body);
        assert_eq!(app3.body["capacity_source"], "targeted_extra");
        assert_eq!(app3.body["extra_slot"]["status"], "consumed");

        let tkt3 = get(
            &request,
            Some(&u3_tok),
            &format!("/api/v1/me/participations/{reg3}/ticket"),
            &[],
        )
        .await;
        assert_eq!(tkt3.status, 200, "{}", tkt3.body);
        let detail3 = get(
            &request,
            Some(&u3_tok),
            &format!("/api/v1/events/{event}"),
            &[],
        )
        .await;
        assert_eq!(detail3.body["location"]["online_url"], SECRET_URL);

        // Rejecting u2 (`API-51`) revokes eligibility; re-joining waitlist inserts a NEW row up to `max_applications_per_event` (default 5).
        let max_apps = AppSettings::get(&ctx)
            .unwrap()
            .registration
            .max_applications_per_event;
        let rej2 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{reg2}/reject"),
            Some(json!({ "review_note": "Incomplete profile" })),
        )
        .await;
        assert_eq!(rej2.status, 200);

        let mut prev_reg = reg2.clone();
        for _ in 1..max_apps {
            let w_next = join(&request, &u2_tok, &event).await;
            assert_eq!(w_next.status, 201, "{}", w_next.body);
            let next_id = id(&w_next);
            assert_ne!(next_id, prev_reg);
            let _ = post(
                &request,
                Some(&u2_tok),
                &format!("/api/v1/me/registrations/{next_id}/cancel"),
                None,
            )
            .await;
            prev_reg = next_id;
        }
        let w_over = join(&request, &u2_tok, &event).await;
        assert_eq!(
            (w_over.status, w_over.code()),
            (409, "application_limit_reached")
        );

        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FAIR-05..12 (A2 — Test #10): Approval priority cannot be silently bypassed, provenance
/// preserved across `waitlisted -> pending`, priority override audit recorded, rejection works at
/// any rank, and Admin self-actions are strictly `403 forbidden`.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_fair_05_to_12_approval_priority_fairness_audit_and_self_action_guards() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin1_tok) = admin(&request, &ctx, "fair05-adm1@example.com").await;
        let (_, _, admin2_tok) = admin(&request, &ctx, "fair05-adm2@example.com").await;
        let (_, _, u_early_wl_tok) = user(&request, &ctx, "fair05-wl@example.com").await;
        let (_, _, u_direct_tok) = user(&request, &ctx, "fair05-dir@example.com").await;
        let (_, _, u_late_tok) = user(&request, &ctx, "fair05-late@example.com").await;
        let (_, _, holder_tok) = user(&request, &ctx, "fair05-hold@example.com").await;

        let event = published(&ctx, &[("capacity", "1")]).await;

        // Holder fills capacity=1 so `u_early_wl` joins waitlist FIRST (`t1`).
        let h_reg = id(&apply(&request, &holder_tok, &event).await);
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/registrations/{h_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );

        let wl_reply = join(&request, &u_early_wl_tok, &event).await;
        assert_eq!(wl_reply.status, 201);
        let wl_reg = id(&wl_reply);
        let orig_registered_at = text(
            &ctx,
            &format!("SELECT registered_at::text FROM event_participations WHERE pid = '{wl_reg}'"),
        )
        .await
        .unwrap();

        // Increase capacity from 1 -> 5 via API-84 (`general_seats_remaining = 4 > 1`!):
        // `u_early_wl` is auto-promoted to `pending` (`promoted_waitlist`, `auto_fifo`, original `registered_at` preserved!).
        let cap_up = patch(
            &request,
            &admin1_tok,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({ "capacity": 5, "reason": "Opened main auditorium" }),
        )
        .await;
        assert_eq!(cap_up.status, 200, "{}", cap_up.body);
        assert_eq!(cap_up.body["auto_promoted_count"], 1);

        let after_registered_at = text(
            &ctx,
            &format!("SELECT registered_at::text FROM event_participations WHERE pid = '{wl_reg}'"),
        )
        .await
        .unwrap();
        assert_eq!(
            orig_registered_at, after_registered_at,
            "registered_at must be preserved across waitlisted -> pending"
        );

        // Now `u_direct` (`t2`) and `u_late` (`t3`) apply directly (`direct_pending`).
        let dir_reg = id(&apply(&request, &u_direct_tok, &event).await);
        let late_reg = id(&apply(&request, &u_late_tok, &event).await);

        // Check API-52 `sort=priority` and `queue_category` partitioning.
        let queue = get(
            &request,
            Some(&admin1_tok),
            "/api/v1/admin/registrations",
            &[
                ("event_id", &event),
                ("status", "pending"),
                ("sort", "priority"),
            ],
        )
        .await;
        assert_eq!(queue.status, 200, "{}", queue.body);
        let items = queue.body["data"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["id"], wl_reg);
        assert_eq!(items[0]["queue_category"], "promoted_waitlist");
        assert_eq!(items[0]["application"]["promotion_mode"], "auto_fifo");
        assert_eq!(items[0]["application"]["original_waitlist_position"], 1);
        assert_eq!(items[0]["priority_rank"], 1);
        assert_eq!(items[0]["ahead_count"], 0);
        assert_eq!(items[0]["requires_priority_override"], false);
        assert_eq!(items[0]["review"]["can_approve"], true);

        assert_eq!(items[1]["id"], dir_reg);
        assert_eq!(items[1]["queue_category"], "direct_pending");
        assert_eq!(items[1]["priority_rank"], 2);
        assert_eq!(items[1]["ahead_count"], 1);
        assert_eq!(items[1]["requires_priority_override"], true);
        assert_eq!(items[1]["review"]["can_approve"], false);
        assert_eq!(
            items[1]["review"]["can_approve_with_priority_override"],
            true
        );
        assert_eq!(
            items[1]["review"]["approve_blocked_reason"],
            "priority_ahead"
        );

        // Attempting to approve rank #3 (`late_reg`) without `override_priority` MUST fail with
        // `409 approval_priority_violation` even though `general_seats_remaining == 4 > 1`!
        let viol = post(
            &request,
            Some(&admin1_tok),
            &format!("/api/v1/admin/registrations/{late_reg}/approve"),
            None,
        )
        .await;
        assert_eq!(
            (viol.status, viol.code()),
            (409, "approval_priority_violation"),
            "{}",
            viol.body
        );
        assert_eq!(viol.body["errors"]["head_registration_id"], wl_reg);
        assert_eq!(viol.body["errors"]["priority_rank"], 3);
        assert_eq!(viol.body["errors"]["ahead_count"], 2);
        assert_eq!(viol.body["errors"]["general_seats_remaining"], 4);

        // Sending `override_priority: true` with missing/blank `override_reason` -> 400 validation_failed.
        for bad_body in [
            json!({ "override_priority": true }),
            json!({ "override_priority": true, "override_reason": "   " }),
        ] {
            let bad = post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/registrations/{late_reg}/approve"),
                Some(bad_body),
            )
            .await;
            assert_eq!((bad.status, bad.code()), (400, "validation_failed"));
        }

        // Approving rank #3 with valid `override_priority: true` + `override_reason` -> 200 OK + 1 audit row!
        let ok_ovr = post(
            &request,
            Some(&admin1_tok),
            &format!("/api/v1/admin/registrations/{late_reg}/approve"),
            Some(json!({
                "override_priority": true,
                "override_reason": "Keynote sponsor delegate requiring early travel confirmation"
            })),
        )
        .await;
        assert_eq!(ok_ovr.status, 200, "{}", ok_ovr.body);
        assert_eq!(
            ok_ovr.body["application"]["approval_priority_overridden"],
            true
        );
        assert_eq!(
            ok_ovr.body["application"]["approval_override_reason"],
            "Keynote sponsor delegate requiring early travel confirmation"
        );
        assert_eq!(
            ok_ovr.body["application"]["approval_priority_rank_at_decision"],
            3
        );
        let audit_rows = scalar(
            &ctx,
            "SELECT count(*)::bigint FROM attendee_approval_priority_audits",
        )
        .await;
        assert_eq!(audit_rows, 1);

        // Rejecting out-of-order (`dir_reg`, currently rank #2) works without override!
        let rej_dir = post(
            &request,
            Some(&admin1_tok),
            &format!("/api/v1/admin/registrations/{dir_reg}/reject"),
            Some(json!({ "review_note": "Duplicate org entry" })),
        )
        .await;
        assert_eq!(rej_dir.status, 200);

        // Admin self-action guards across all endpoints (`403 forbidden`):
        // Force event full (`capacity = 2`, currently 2 registered: holder + late_reg) so `admin1` joins waitlist.
        let _ = patch(
            &request,
            &admin1_tok,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({ "capacity": 2, "reason": "Cap at 2 for self-action tests" }),
        )
        .await;
        // Reject remaining pending `wl_reg` so waitlist is clean, then admin1 joins waitlist.
        let _ = post(
            &request,
            Some(&admin1_tok),
            &format!("/api/v1/admin/registrations/{wl_reg}/reject"),
            Some(json!({ "review_note": "Close before self-guard check" })),
        )
        .await;
        let adm_wl = join(&request, &admin1_tok, &event).await;
        assert_eq!(adm_wl.status, 201);
        let adm_reg = id(&adm_wl);

        // Self-promote (API-67), self-reject waitlist (API-69), self-batch-promote (API-68), self-grant extra slot (API-86) -> 403!
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/waitlist/{adm_reg}/promote"),
                None,
            )
            .await
            .status,
            403
        );
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/waitlist/{adm_reg}/reject"),
                Some(json!({ "review_note": "self" })),
            )
            .await
            .status,
            403
        );
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
                Some(json!({ "count": 1, "confirm_over_capacity": true })),
            )
            .await
            .status,
            403
        );
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/events/{event}/extra-slots"),
                Some(json!({
                    "registration_ids": [&adm_reg],
                    "grant_reason": "self grant"
                })),
            )
            .await
            .status,
            403
        );

        // Even after `auto_fifo` promotes `admin1` to `pending` (when capacity increases 2 -> 3 by `admin2`),
        // `admin1` STILL cannot self-approve (`403 forbidden`), and cannot self-revoke an extra slot granted by `admin2` (`403 forbidden`)!
        let _ = patch(
            &request,
            &admin2_tok,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({ "capacity": 3, "reason": "Auto-promote admin1" }),
        )
        .await;
        assert_eq!(status_of(&ctx, &adm_reg).await, "pending");
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/registrations/{adm_reg}/approve"),
                None,
            )
            .await
            .status,
            403
        );

        let g_adm = post(
            &request,
            Some(&admin2_tok),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&adm_reg],
                "grant_reason": "Granted by peer admin"
            })),
        )
        .await;
        assert_eq!(g_adm.status, 201, "{}", g_adm.body);
        let adm_alloc_id = g_adm.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            post(
                &request,
                Some(&admin1_tok),
                &format!("/api/v1/admin/extra-slots/{adm_alloc_id}/revoke"),
                Some(json!({ "reason": "self revoke" })),
            )
            .await
            .status,
            403
        );

        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FAIR-13..23 (A3 & A4): Two-ledger isolation (zero public leakage, ordinary `approve` never
/// consumes `allocated` extra slots), batch promotion backlog cap & over-capacity confirmation, and
/// speaker-fallback compatibility.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_fair_13_to_23_two_ledger_isolation_batch_caps_and_speaker_fallback() {
    fn set_waitlist_cap(ctx: &AppContext, max_over: i64, max_outstanding: i64) {
        let mut next = (*AppSettings::get(ctx).expect("settings")).clone();
        next.waitlist.max_over_capacity_pending_per_event = max_over;
        next.waitlist.max_outstanding_pending_per_event = max_outstanding;
        ctx.shared_store.insert(Arc::new(next));
    }

    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "fair13-adm@example.com").await;
        let (_, _, gen_pend_tok) = user(&request, &ctx, "fair13-gp@example.com").await;
        let (_, _, wl1_tok) = user(&request, &ctx, "fair13-w1@example.com").await;
        let (_, _, wl2_tok) = user(&request, &ctx, "fair13-w2@example.com").await;
        let (_, _, outsider_tok) = user(&request, &ctx, "fair13-out@example.com").await;
        let (_, _, spk_tok) = user(&request, &ctx, "fair13-spk@example.com").await;

        let event = published(
            &ctx,
            &[("capacity", "2"), ("speaker_applications_enabled", "true")],
        )
        .await;
        // `gen_pend` applies while seats are open (`1/2`), then we seed 2 confirmed general attendees so `2/2` is full!
        let gp_reg = id(&apply(&request, &gen_pend_tok, &event).await);
        seed_registered(&ctx, &event, 2).await;

        let w1_reg = id(&join(&request, &wl1_tok, &event).await);
        let w2_reg = id(&join(&request, &wl2_tok, &event).await);

        // Grant 2 targeted extra slots (`allocated`) to `w1` & `w2`, and approve `w1` (`consumed`).
        let grant = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&w1_reg, &w2_reg],
                "grant_reason": "2 VIP academic guests"
            })),
        )
        .await;
        assert_eq!(grant.status, 201, "{}", grant.body);
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{w1_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );

        // Public EventSummaryView (`API-14`) & EventView (`API-15`) MUST show `capacity = 2`,
        // `registered_count = 2` (NOT 3!), `seats_remaining = 0`, `waitlist_available = true`!
        let pub_detail = get(
            &request,
            Some(&outsider_tok),
            &format!("/api/v1/events/{event}"),
            &[],
        )
        .await;
        assert_eq!(pub_detail.status, 200);
        assert_eq!(pub_detail.body["capacity"], 2);
        assert_eq!(pub_detail.body["registered_count"], 2);
        assert_eq!(pub_detail.body["seats_remaining"], 0);
        assert_eq!(pub_detail.body["registration_window"]["waitlist_available"], true);
        assert_eq!(pub_detail.body["viewer"]["can_join_waitlist"], true);

        let pub_list = get(&request, None, "/api/v1/events", &[]).await;
        let summary_ev = pub_list.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == event)
            .unwrap();
        assert_eq!(summary_ev["capacity"], 2);
        assert_eq!(summary_ev["registered_count"], 2);
        assert_eq!(summary_ev["seats_remaining"], 0);

        // Direct `apply` (`API-17`) is rejected (`409 event_full`), AND ordinary `API-50` approve for `gp_reg`
        // is rejected (`409 event_full`) even though `w2_reg` has an unused `'allocated'` extra slot!
        let direct = apply(&request, &outsider_tok, &event).await;
        assert_eq!((direct.status, direct.code()), (409, "event_full"));

        let ord_app = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{gp_reg}/approve"),
            None,
        )
        .await;
        assert_eq!((ord_app.status, ord_app.code()), (409, "event_full"), "{}", ord_app.body);
        assert_eq!(ord_app.body["errors"]["base_capacity"], 2);
        assert_eq!(ord_app.body["errors"]["general_registered_count"], 2);
        assert_eq!(ord_app.body["errors"]["can_grant_extra_slot"], true);

        // Speaker submission with attendee fallback rejected on this full event -> enters waitlist cleanly!
        let sub = post(
            &request,
            Some(&spk_tok),
            &format!("/api/v1/events/{event}/speaker-submissions"),
            Some(json!({
                "topic_title": "Zero-Copy Serialization",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Vẫn muốn tham dự để trao đổi chuyên môn với cộng đồng."
            })),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.body);
        let sub_id = id(&sub);
        let rej_sub = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
            Some(json!({ "review_note": "Track full" })),
        )
        .await;
        assert_eq!(rej_sub.status, 200, "{}", rej_sub.body);
        assert_eq!(
            rej_sub.body["attendee_fallback"]["intent_status"],
            "activated"
        );

        // A4: `effective_pending_cap` (`409 pending_backlog_limit_reached`) & `409 over_capacity_confirmation_required`.
        // Set `max_pending_factor = 1, min_pending_cap = 1`: on `event` (`capacity = 2`), cap = `max(2*1, 1) = 2`.
        // Currently `gp_reg` is `eligible_general_pending` (1/2). Add 2 more waiters (`outsider` + one more) so queue has 3 waiters (`spk`, `outsider`, `u_extra`).
        set_waitlist_cap(&ctx, 2, 2);
        let _ = join(&request, &outsider_tok, &event).await;
        let (_, _, u_extra_tok) = user(&request, &ctx, "fair13-ux@example.com").await;
        let _ = join(&request, &u_extra_tok, &event).await;

        // Promoting 1 without `confirm_over_capacity` -> `409 over_capacity_confirmation_required` (`open_general_review_slots = 0`).
        let over_err = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
            Some(json!({ "count": 1 })),
        )
        .await;
        assert_eq!(
            (over_err.status, over_err.code()),
            (409, "over_capacity_confirmation_required")
        );
        assert_eq!(over_err.body["errors"]["open_general_review_slots"], 0);
        assert_eq!(over_err.body["errors"]["candidate_promote_count"], 1);

        // Promoting 2 with `confirm_over_capacity: true` exceeds `effective_pending_cap = 2` (1 existing + 2 = 3 > 2)
        // -> `409 pending_backlog_limit_reached`!
        let cap_err = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
            Some(json!({ "count": 2, "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(
            (cap_err.status, cap_err.code()),
            (409, "pending_backlog_limit_reached"),
            "{}",
            cap_err.body
        );

        // Promoting 1 with `confirm_over_capacity: true` fits `effective_pending_cap = 2` (1 + 1 == 2) -> 200 OK!
        let ok_batch = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
            Some(json!({ "count": 1, "confirm_over_capacity": true })),
        )
        .await;
        assert_eq!(ok_batch.status, 200, "{}", ok_batch.body);
        assert_eq!(ok_batch.body["promoted_count"], 1);

        // Reset `exec` unused-import silence check via SQL verification of `promotion_mode = 'admin_batch'`.
        exec(&ctx, "SELECT 1").await;
        let batch_modes = scalar(
            &ctx,
            "SELECT count(*)::bigint FROM attendee_applications WHERE promotion_mode = 'admin_batch'",
        )
        .await;
        assert_eq!(batch_modes, 1);

        // Suspended users on waitlist are skipped without losing `registered_at`.
        let (_, w_susp_pid, _) = user(&request, &ctx, "fair13-susp@example.com").await;
        let w_susp_id = scalar(
            &ctx,
            &format!("SELECT id FROM users WHERE pid = '{w_susp_pid}'"),
        )
        .await;
        suspend(&ctx, w_susp_id).await;

        assert_invariant(&ctx).await;
    })
    .await;
}
