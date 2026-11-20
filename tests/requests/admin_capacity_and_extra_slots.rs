//! v1.10 Workstream B (`TC-CAP-01..16`, `API-84`, `API-85`, `API-32`, `API-36`, gate `V99`) and
//! Workstream C (`TC-XSLOT-01..24`, `API-86`, `API-87`, `API-88`, gate `V100`) request & DB audit tests.

use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;

use super::v17_kit::{
    admin, assert_invariant, event_row, exec, get, keys, outbox_count, patch, post, published,
    scalar, seed_registered, status_of, user, Reply, REASON,
};
use crate::support::{insert_event, valid_event_body};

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

/// TC-CAP-01..16: `API-84` (`PATCH .../capacity`), `API-85` (`GET .../capacity`), `API-32` shared
/// capacity logic, `venue_capacity_limit` ceiling, `capacity_below_registrations` floor,
/// `event_capacity_audits` (no-op suppression & `ON DELETE SET NULL` draft deletion preservation),
/// and synchronous `auto_fifo` promotion preserving `event_extra_slot_allocations`.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_cap_01_to_16_normal_capacity_expansion_venue_limits_audits_and_auto_fifo() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, _, admin_token) = admin(&request, &ctx, "cap-adm@example.com").await;
        let (_, _, plain_token) = user(&request, &ctx, "cap-plain@example.com").await;
        let (_, _, w1_tok) = user(&request, &ctx, "cap-w1@example.com").await;
        let (_, _, w2_tok) = user(&request, &ctx, "cap-w2@example.com").await;
        let (_, _, w3_tok) = user(&request, &ctx, "cap-w3@example.com").await;

        // 1. Draft creation with `venue_capacity_limit`, capacity PATCH on draft (0 auto_fifo),
        //    and draft deletion preserving `event_capacity_audits` with `event_id IS NULL` + `event_pid`!
        let mut draft_body = valid_event_body();
        draft_body["capacity"] = json!(10);
        draft_body["venue_capacity_limit"] = json!(15);
        let draft_res = post(&request, Some(&admin_token), "/api/v1/admin/events", Some(draft_body)).await;
        assert_eq!(draft_res.status, 201, "{}", draft_res.body);
        let draft_pid = id(&draft_res);
        assert_eq!(draft_res.body["venue_capacity_limit"], 15);

        let draft_cap = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{draft_pid}/capacity"),
            json!({
                "capacity": 12,
                "reason": "Adjust draft room layout"
            }),
        )
        .await;
        assert_eq!(draft_cap.status, 200, "{}", draft_cap.body);
        assert_eq!(draft_cap.body["base_capacity"], 12);
        assert_eq!(draft_cap.body["auto_promoted_count"], 0);

        // No-op capacity PATCH does NOT append a duplicate audit row!
        let noop_cap = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{draft_pid}/capacity"),
            json!({
                "capacity": 12,
                "reason": "Identical capacity should not write audit"
            }),
        )
        .await;
        assert_eq!(noop_cap.status, 200);
        assert_eq!(
            scalar(
                &ctx,
                &format!("SELECT count(*)::bigint FROM event_capacity_audits WHERE event_pid = '{draft_pid}'")
            )
            .await,
            1
        );

        // Delete draft -> audit row survives with `event_id IS NULL` and `event_pid = draft_pid`!
        let del = request
            .delete(&format!("/api/v1/admin/events/{draft_pid}"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(del.status_code(), 204);
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_capacity_audits \
                     WHERE event_pid = '{draft_pid}' AND event_id IS NULL"
                )
            )
            .await,
            1
        );

        // 2. Authz, `deny_unknown_fields`, and `reason` validation on `API-84`:
        let event = insert_event(
            &ctx,
            admin_id,
            "published",
            &[("capacity", "2"), ("venue_capacity_limit", "5")],
        )
        .await;
        seed_registered(&ctx, &event, 2).await;

        assert_eq!(
            get(
                &request,
                Some(&plain_token),
                &format!("/api/v1/admin/events/{event}/capacity"),
                &[],
            )
            .await
            .status,
            403
        );
        for bad_patch in [
            json!({ "capacity": 3 }),
            json!({ "capacity": 3, "reason": "   " }),
            json!({ "capacity": 0, "reason": "zero" }),
            json!({ "capacity": 3, "reason": "ok", "unexpected_key": 1 }),
        ] {
            let r = patch(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{event}/capacity"),
                bad_patch,
            )
            .await;
            assert!(matches!(r.status, 400 | 422), "expected 400: {} {}", r.status, r.body);
        }

        // 3. Waitlist + extra slot interactions with `venue_capacity_limit = 5`:
        let r_w1 = id(&join(&request, &w1_tok, &event).await);
        let r_w2 = id(&join(&request, &w2_tok, &event).await);
        let r_w3 = id(&join(&request, &w3_tok, &event).await);

        // Grant 1 extra slot (`allocated_extra_count = 1`) to `r_w3` with `override_fifo: true`:
        let grant_w3 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r_w3],
                "grant_reason": "External speaker guest",
                "override_fifo": true,
                "fifo_override_reason": "Guest speaker contract clause"
            })),
        )
        .await;
        assert_eq!(grant_w3.status, 201, "{}", grant_w3.body);
        let w3_alloc_id = grant_w3.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Requesting `capacity = 5` fails (`5 + 1 allocated_extra = 6 > venue_capacity_limit 5`)!
        let over_venue = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({ "capacity": 5, "reason": "Exceeds physical hall limit" }),
        )
        .await;
        assert_eq!(
            (over_venue.status, over_venue.code()),
            (409, "capacity_exceeds_venue_limit"),
            "{}",
            over_venue.body
        );
        assert_eq!(over_venue.body["errors"]["requested_capacity"], 5);
        assert_eq!(over_venue.body["errors"]["active_extra_capacity"], 1);
        assert_eq!(over_venue.body["errors"]["effective_capacity"], 6);
        assert_eq!(over_venue.body["errors"]["venue_capacity_limit"], 5);

        // Lowering `venue_capacity_limit` to `2` via `API-32` ALSO fails (`2 + 1 = 3 > 2`)!
        let low_venue = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "venue_capacity_limit": 2 }),
        )
        .await;
        assert_eq!(
            (low_venue.status, low_venue.code()),
            (409, "capacity_exceeds_venue_limit")
        );

        // Lowering `capacity` below `general_registered_count = 2` fails (`409 capacity_below_registrations`)!
        let below_reg = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({ "capacity": 1, "reason": "Try shrinking below confirmed general seats" }),
        )
        .await;
        assert_eq!(
            (below_reg.status, below_reg.code()),
            (409, "capacity_below_registrations")
        );
        assert_eq!(below_reg.body["errors"]["general_registered_count"], 2);

        // Increasing `capacity` from `2 -> 4` (within `4 + 1 <= 5`) succeeds, records audit,
        // triggers `auto_fifo` for BOTH `r_w1` and `r_w2`, and keeps `w3_alloc_id` intact!
        let expand = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({
                "capacity": 4,
                "reason": "Opened side balcony (+2 seats)"
            }),
        )
        .await;
        assert_eq!(expand.status, 200, "{}", expand.body);
        assert_eq!(expand.body["base_capacity"], 4);
        assert_eq!(expand.body["auto_promoted_count"], 2);
        assert_eq!(expand.body["allocated_extra_count"], 1);
        assert_eq!(expand.body["effective_capacity"], 5);
        assert_eq!(expand.body["recent_audits"][0]["source_endpoint"], "capacity_patch");
        assert_eq!(expand.body["recent_audits"][0]["previous_capacity"], 2);
        assert_eq!(expand.body["recent_audits"][0]["new_capacity"], 4);
        assert_eq!(expand.body["recent_audits"][0]["auto_promoted_count"], 2);

        assert_eq!(status_of(&ctx, &r_w1).await, "pending");
        assert_eq!(status_of(&ctx, &r_w2).await, "pending");
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{w3_alloc_id}' AND status = 'allocated'"
                )
            )
            .await,
            1
        );

        // Clearing `venue_capacity_limit` (`null`) via `API-84` works and records audit;
        // `API-32` changing `capacity` without `capacity_change_reason` records default Vietnamese reason!
        let clear_limit = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/capacity"),
            json!({
                "capacity": 4,
                "venue_capacity_limit": Value::Null,
                "reason": "Moved to open plaza"
            }),
        )
        .await;
        assert_eq!(clear_limit.status, 200, "{}", clear_limit.body);
        // NOT NULL since the curated registration migration: clearing the limit stores the global maximum.
        assert_eq!(clear_limit.body["venue_capacity_limit"], 100_000);

        let api32_cap = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "capacity": 6 }),
        )
        .await;
        assert_eq!(api32_cap.status, 200, "{}", api32_cap.body);

        // `API-85` returns `200 OK` on `cancelled` and `completed` events too, while `API-84` returns `409 invalid_state_transition`!
        let canc_ev = insert_event(&ctx, admin_id, "cancelled", &[]).await;
        let comp_ev = insert_event(&ctx, admin_id, "completed", &[]).await;
        for closed_ev in [&canc_ev, &comp_ev] {
            assert_eq!(
                get(
                    &request,
                    Some(&admin_token),
                    &format!("/api/v1/admin/events/{closed_ev}/capacity"),
                    &[],
                )
                .await
                .status,
                200
            );
            let p = patch(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{closed_ev}/capacity"),
                json!({ "capacity": 20, "reason": "closed" }),
            )
            .await;
            assert_eq!((p.status, p.code()), (409, "invalid_state_transition"));
        }

        // `API-36` (`GET /admin/events/{id}/registrations`) exposes `capacity_source` & two-ledger summary!
        let api36 = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/registrations"),
            &[],
        )
        .await;
        assert_eq!(api36.status, 200, "{}", api36.body);
        assert_eq!(api36.body["summary"]["base_capacity"], 6);
        assert_eq!(api36.body["summary"]["general_registered"], 2);
        assert_eq!(api36.body["summary"]["allocated_extra"], 1);
        assert_eq!(api36.body["summary"]["effective_capacity"], 7);
        assert_eq!(api36.body["data"][0]["capacity_source"], "general");
        let _ = keys(&api36.body["summary"]);

        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-XSLOT-01..24: Full lifecycle of targeted extra-slot allocations (`API-86`, `API-87`, `API-88`):
/// batch FIFO (`#1, #2` no override vs `#1, #3` skipping `#2`), duplicate guard, granting to general
/// `pending` frees a review slot + triggers `auto_fifo`, approval (`allocated -> consumed`),
/// revocation (`allocated -> revoked`, keeps `pending`, 0 `auto_fifo`), withdrawal (`released_withdrawn`),
/// rejection (`released_rejected`), confirmed `targeted_extra` cancellation (`released_cancelled` with
/// 0 general `auto_fifo` and 0 public seat exposure!), and event cancellation (`voided_event_cancelled`).
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_xslot_01_to_24_targeted_extra_slots_batch_fifo_revoke_release_and_isolation() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "xs-adm@example.com").await;
        let (_, _, u_gp_tok) = user(&request, &ctx, "xs-gp@example.com").await;
        let (_, _, w1_tok) = user(&request, &ctx, "xs-w1@example.com").await;
        let (_, _, w2_tok) = user(&request, &ctx, "xs-w2@example.com").await;
        let (_, _, w3_tok) = user(&request, &ctx, "xs-w3@example.com").await;
        let (_, _, w4_tok) = user(&request, &ctx, "xs-w4@example.com").await;
        let (_, _, w5_tok) = user(&request, &ctx, "xs-w5@example.com").await;
        let (_, _, w6_tok) = user(&request, &ctx, "xs-w6@example.com").await;

        // 1. Granting to an existing general `pending` applicant frees 1 general review slot and
        //    immediately auto-promotes the FIFO head of the waitlist (`FR-XSLOT-04`)!
        let ev_convert = published(&ctx, &[("capacity", "1")]).await;
        let gp_reg = id(&apply(&request, &u_gp_tok, &ev_convert).await);
        // Seed a waitlist entry directly (simulating a user who joined when capacity was lower):
        exec(
            &ctx,
            &format!("UPDATE events SET capacity = 1 WHERE pid = '{ev_convert}'"),
        )
        .await;
        // Because `gp_reg` is pending (`0/1` registered, empty waitlist), temporarily set `registered_count = 1, general_registered_count = 1`?
        // Better: have a temporary holder take capacity=1 on a 2-seat event shrunk to 1!
        let (_, _, tmp_tok) = user(&request, &ctx, "xs-tmp@example.com").await;
        let ev_c2 = published(&ctx, &[("capacity", "2")]).await;
        let tmp_reg = id(&apply(&request, &tmp_tok, &ev_c2).await);
        let gp2_reg = id(&apply(&request, &u_gp_tok, &ev_c2).await);
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{tmp_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );
        assert_eq!(
            patch(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{ev_c2}/capacity"),
                json!({ "capacity": 1, "reason": "Shrink to 1" }),
            )
            .await
            .status,
            200
        );
        // Now `ev_c2` has `capacity = 1, general_registered = 1`, `gp2_reg` is general `pending` (`open_general_review_slots = 0`),
        // and `w1_tok` joins waitlist; then `tmp_tok` cancels -> `general_registered = 0`, `gp2_reg` holds the ONLY open review slot (`1 - 0 - 1 = 0`), so `w1` stays `waitlisted`!
        let w1_conv = id(&join(&request, &w1_tok, &ev_c2).await);
        assert_eq!(
            post(
                &request,
                Some(&tmp_tok),
                &format!("/api/v1/me/registrations/{tmp_reg}/cancel"),
                None,
            )
            .await
            .status,
            200
        );
        assert_eq!(status_of(&ctx, &w1_conv).await, "waitlisted");

        // Now grant targeted extra slot to `gp2_reg` -> frees the general review slot -> `w1_conv` auto-promotes to `pending`!
        let conv_grant = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{ev_c2}/extra-slots"),
            Some(json!({
                "registration_ids": [&gp2_reg],
                "grant_reason": "Move gp2 onto partner extra slot"
            })),
        )
        .await;
        assert_eq!(conv_grant.status, 201, "{}", conv_grant.body);
        assert_eq!(conv_grant.body["promoted_from_waitlist_count"], 0);
        assert_eq!(conv_grant.body["auto_promoted_general_count"], 1);
        assert_eq!(status_of(&ctx, &w1_conv).await, "pending");
        let _ = gp_reg;

        // 2. Main lifecycle & batch FIFO matrix on full event (`capacity = 1, general_registered = 1`):
        let event = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &event, 1).await;

        let r1 = id(&join(&request, &w1_tok, &event).await);
        let r2 = id(&join(&request, &w2_tok, &event).await);
        let r3 = id(&join(&request, &w3_tok, &event).await);
        let r4 = id(&join(&request, &w4_tok, &event).await);
        let r5 = id(&join(&request, &w5_tok, &event).await);
        let r6 = id(&join(&request, &w6_tok, &event).await);

        // Validation: empty array & duplicate UUIDs -> 400 validation_failed.
        for bad in [
            json!({ "registration_ids": [], "grant_reason": "empty" }),
            json!({ "registration_ids": [&r1, &r1], "grant_reason": "dup" }),
        ] {
            assert_eq!(
                post(
                    &request,
                    Some(&admin_token),
                    &format!("/api/v1/admin/events/{event}/extra-slots"),
                    Some(bad),
                )
                .await
                .status,
                400
            );
        }

        // Selecting `[r1, r3]` (skipping `r2`) WITHOUT `override_fifo: true` -> `409 waitlist_fifo_violation`!
        let fifo_err = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r1, &r3],
                "grant_reason": "Skip #2 without override"
            })),
        )
        .await;
        assert_eq!(
            (fifo_err.status, fifo_err.code()),
            (409, "waitlist_fifo_violation"),
            "{}",
            fifo_err.body
        );
        assert_eq!(
            fifo_err.body["errors"]["first_unselected_head_registration_id"],
            r2
        );

        // Selecting contiguous prefix `[r1, r2]` needs NO `override_fifo` -> `201 Created`!
        let g12 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r1, &r2],
                "grant_reason": "Top 2 waitlist prefix"
            })),
        )
        .await;
        assert_eq!(g12.status, 201, "{}", g12.body);
        assert_eq!(g12.body["granted_count"], 2);
        assert_eq!(g12.body["promoted_from_waitlist_count"], 2);
        assert_eq!(outbox_count(&ctx, "extra_slot.allocated").await, 3); // 1 from ev_c2 + 2 here
        let alloc1_id = g12.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let alloc2_id = g12.body["allocations"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Duplicate grant to `r1` -> `409 extra_slot_already_allocated`!
        let dup_grant = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r1],
                "grant_reason": "Duplicate grant"
            })),
        )
        .await;
        assert_eq!(
            (dup_grant.status, dup_grant.code()),
            (409, "extra_slot_already_allocated")
        );

        // Remaining waitlist is `[r3 (#1), r4 (#2), r5 (#3), r6 (#4)]`.
        // Selecting `[r3, r5]` (skipping `r4`) WITH `override_fifo: true` + `fifo_override_reason` -> `201`,
        // AND `r3` (which did NOT skip anyone) stores `fifo_override = false, fifo_override_reason = null`,
        // while `r5` stores `fifo_override = true` + reason in BOTH `esa` and `aa.promotion_override_reason`!
        let g35 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r3, &r5],
                "grant_reason": "Co-organizer delegates",
                "override_fifo": true,
                "fifo_override_reason": "Selected co-organizer #3 ahead of #2"
            })),
        )
        .await;
        assert_eq!(g35.status, 201, "{}", g35.body);
        assert_eq!(g35.body["allocations"][0]["fifo_override"], false);
        assert!(g35.body["allocations"][0]["fifo_override_reason"].is_null());
        assert_eq!(g35.body["allocations"][1]["fifo_override"], true);
        assert_eq!(
            g35.body["allocations"][1]["fifo_override_reason"],
            "Selected co-organizer #3 ahead of #2"
        );
        let alloc3_id = g35.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let alloc5_id = g35.body["allocations"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 3. Approve `r1` (`API-50`) -> `allocated -> consumed`, `extra_registered_count = 1`, `registered_count = 2`.
        //    Revoking `consumed` `alloc1_id` -> `409 extra_slot_not_revocable { current_status: "consumed" }`!
        let app1 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{r1}/approve"),
            None,
        )
        .await;
        assert_eq!(app1.status, 200);
        let rev_consumed = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/extra-slots/{alloc1_id}/revoke"),
            Some(json!({ "reason": "try revoking consumed" })),
        )
        .await;
        assert_eq!(
            (rev_consumed.status, rev_consumed.code()),
            (409, "extra_slot_not_revocable")
        );
        assert_eq!(rev_consumed.body["errors"]["current_status"], "consumed");

        // 4. Revoke `'allocated'` `alloc2_id` (`API-88`) -> `status = "revoked"`, `r2` stays `pending`,
        //    cannot consume revoked slot when event is full (`409 event_full`), and 0 `auto_fifo`!
        let rev2 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/extra-slots/{alloc2_id}/revoke"),
            Some(json!({ "reason": "Nominee changed department" })),
        )
        .await;
        assert_eq!(rev2.status, 200, "{}", rev2.body);
        assert_eq!(rev2.body["status"], "revoked");
        assert_eq!(rev2.body["participation_status"], "pending");
        assert_eq!(status_of(&ctx, &r4).await, "waitlisted");
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{r2}/approve"),
                None,
            )
            .await
            .code(),
            "event_full"
        );

        // 5. Withdraw `r3` (`API-20`) -> `alloc3_id` becomes `released_withdrawn`, 0 `auto_fifo`!
        assert_eq!(
            post(
                &request,
                Some(&w3_tok),
                &format!("/api/v1/me/registrations/{r3}/cancel"),
                None,
            )
            .await
            .status,
            200
        );
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{alloc3_id}' AND status = 'released_withdrawn'"
                )
            )
            .await,
            1
        );

        // 6. Reject `r5` (`API-51`) -> `alloc5_id` becomes `released_rejected`, 0 `auto_fifo`!
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{r5}/reject"),
                Some(json!({ "review_note": "Declined invitation" })),
            )
            .await
            .status,
            200
        );
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{alloc5_id}' AND status = 'released_rejected'"
                )
            )
            .await,
            1
        );

        // 7. CRITICAL ISOLATION: Confirmed `targeted_extra` attendee `r1` cancels (`API-20`) ->
        //    `alloc1_id` transitions `consumed -> released_cancelled`, `extra_registered_count` & `registered_count`
        //    decrement by 1, `general_registered_count` stays 1, `r4` & `r6` stay `waitlisted` (0 `auto_fifo`!),
        //    and public `seats_remaining` stays `0`!
        assert_eq!(
            post(
                &request,
                Some(&w1_tok),
                &format!("/api/v1/me/registrations/{r1}/cancel"),
                None,
            )
            .await
            .status,
            200
        );
        let ev_after_x_cancel = event_row(&ctx, &event).await;
        assert_eq!(ev_after_x_cancel.general_registered_count, 1);
        assert_eq!(ev_after_x_cancel.extra_registered_count, 0);
        assert_eq!(ev_after_x_cancel.registered_count, 1);
        assert_eq!(status_of(&ctx, &r4).await, "waitlisted");
        assert_eq!(status_of(&ctx, &r6).await, "waitlisted");
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{alloc1_id}' AND status = 'released_cancelled'"
                )
            )
            .await,
            1
        );

        // 8. Grant extra slot to `r6`, then cancel the event (`API-35`) ->
        //    `allocated -> voided_event_cancelled` and `allocated_extra_count = 0`!
        let g6 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&r6],
                "grant_reason": "Late VIP",
                "override_fifo": true,
                "fifo_override_reason": "Skip r4"
            })),
        )
        .await;
        assert_eq!(g6.status, 201);
        let alloc6_id = g6.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let canc = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/cancel"),
            Some(json!({ "reason": "Typhoon warning" })),
        )
        .await;
        assert_eq!(canc.status, 200, "{}", canc.body);
        assert_eq!(event_row(&ctx, &event).await.allocated_extra_count, 0);
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{alloc6_id}' AND status = 'voided_event_cancelled'"
                )
            )
            .await,
            1
        );

        assert_invariant(&ctx).await;
    })
    .await;
}
