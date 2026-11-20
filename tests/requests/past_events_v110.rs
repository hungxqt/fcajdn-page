//! v1.10 Past, Started, Completed & Cancelled Event Write-Gate Matrix, Rescheduling Revival, and
//! Post-Event Parity (`TC-FAIR-29..33`, design `8.24`, `15.14.1` gate `V97`):
//! 1. Started `published` event (`now >= starts_at`): `effective_status` = `waitlist_expired` /
//!    `application_expired` / `extra_slot.effective_status = "expired"`, `pending_age_seconds = null`,
//!    `is_stalled = false`, `active_allocated_extra_count = 0` (`effective_capacity == base_capacity +
//!    consumed_extra_count`); blocks `API-50/67/68/84/86/88` per `8.24.2`; allows `API-32` non-capacity
//!    metadata edits (`200 OK`) and `API-51`/`API-69` backlog cleanup rejections (`200 OK`).
//! 2. `complete_past_events` task (`ends_at <= now()`): atomically transitions lingering `'allocated'`
//!    extra slots to `'expired'` and sets `allocated_extra_count = 0`; `API-85`, `API-87`, `API-30`,
//!    `API-36`, `API-52` (`lifecycle=all|active|expired`), `API-66` (`lifecycle=all|active|expired`),
//!    and `API-18/19` all return `200 OK` across started/completed/cancelled events.
//! 3. Confirmed `targeted_extra` attendees have 100% parity with `general` attendees on `completed`
//!    events: QR ticket (`API-70`), `.ics` (`API-76`), check-in & attendance/no-show (`API-71/72/77`),
//!    post-event feedback (`API-78..83`), `purge_history`, and `check_registration_counters`.
//! 4. `API-32` rescheduling `new_starts_at > now` on a started `published` event revives live
//!    eligibility + `'allocated'` extra slots + runs `auto_fifo` atomically in-transaction.

use chrono::{Duration, Utc};
use event_platform::app::App;
use loco_rs::{boot::run_task, task, testing::prelude::*};
use serde_json::json;
use serial_test::serial;

use super::v17_kit::{
    admin, assert_invariant, event_row, exec, get, patch, post, published, scalar, seed_registered,
    status_of, user, REASON,
};

/// TC-FAIR-29..32: Started `published` event write-gate matrix, non-capacity metadata edit,
/// rescheduling revival (`new_starts_at > now` + `auto_fifo`), `complete_past_events` atomic
/// extra-slot expiration, and `lifecycle=all|active|expired` read filters on `API-52` & `API-66`.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_fair_29_to_32_started_and_completed_write_gates_reschedule_revival_and_lifecycle_filters(
) {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "past01-adm@example.com").await;
        let (_, _, u_gen_pend_tok) = user(&request, &ctx, "past01-gp@example.com").await;
        let (_, _, u_xslot_pend_tok) = user(&request, &ctx, "past01-xp@example.com").await;
        let (_, _, u_xslot_reg_tok) = user(&request, &ctx, "past01-xr@example.com").await;
        let (_, _, u_wl1_tok) = user(&request, &ctx, "past01-w1@example.com").await;
        let (_, _, u_wl2_tok) = user(&request, &ctx, "past01-w2@example.com").await;

        let live_other = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &live_other, 1).await;
        let (_, _, u_live_wl_tok) = user(&request, &ctx, "past01-lwl@example.com").await;
        let live_wl_reg = post(
            &request,
            Some(&u_live_wl_tok),
            &format!("/api/v1/events/{live_other}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();

        let event = published(&ctx, &[("capacity", "2")]).await;
        // `u_gen_pend` applies while 1 seat is open (`0/2`), then 2 general seats are seeded (`2/2`).
        let gp_reg = post(
            &request,
            Some(&u_gen_pend_tok),
            &format!("/api/v1/events/{event}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        seed_registered(&ctx, &event, 2).await;

        // `u_xslot_pend`, `u_xslot_reg`, `u_wl1`, `u_wl2` join waitlist.
        let mut wl_ids = Vec::new();
        for tok in [&u_xslot_pend_tok, &u_xslot_reg_tok, &u_wl1_tok, &u_wl2_tok] {
            let r = post(
                &request,
                Some(tok),
                &format!("/api/v1/events/{event}/waitlist"),
                Some(json!({ "reason": REASON })),
            )
            .await;
            assert_eq!(r.status, 201);
            wl_ids.push(r.body["id"].as_str().unwrap().to_string());
        }
        let (xp_reg, xr_reg, wl1_reg, wl2_reg) = (
            wl_ids[0].clone(),
            wl_ids[1].clone(),
            wl_ids[2].clone(),
            wl_ids[3].clone(),
        );

        // Grant extra slots to `xp_reg` and `xr_reg`; approve `xr_reg` (`consumed`), leave `xp_reg` `'allocated'`.
        let grant = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            Some(json!({
                "registration_ids": [&xp_reg, &xr_reg],
                "grant_reason": "2 speakers' guests"
            })),
        )
        .await;
        assert_eq!(grant.status, 201, "{}", grant.body);
        let xp_alloc_id = grant.body["allocations"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{xr_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );

        // Backdate `gp_reg` submitted_at by 72h, then move `event` into started-in-progress state (`starts_at = now - 30m, ends_at = now + 90m`).
        let ev_id = event_row(&ctx, &event).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE attendee_applications SET submitted_at = now() - interval '72 hours' \
                 WHERE participation_id = (SELECT id FROM event_participations WHERE pid = '{gp_reg}')"
            ),
        )
        .await;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET published_at = now() - interval '2 days', \
                 starts_at = now() - interval '30 minutes', \
                 ends_at = now() + interval '90 minutes', \
                 registration_closes_at = NULL, cancellation_deadline = NULL \
                 WHERE id = {ev_id}"
            ),
        )
        .await;

        // 1. Read assertions on started `published` event:
        //    `active_allocated_extra_count = 0`, `effective_capacity = 2 + 1 = 3` (NOT 4!),
        //    `stalled_pending_count = 0`, `pending_age_seconds = null`, `is_stalled = false`!
        let cap_started = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/capacity"),
            &[],
        )
        .await;
        assert_eq!(cap_started.status, 200, "{}", cap_started.body);
        assert_eq!(cap_started.body["is_expired"], true);
        assert_eq!(cap_started.body["base_capacity"], 2);
        assert_eq!(cap_started.body["allocated_extra_count"], 1);
        assert_eq!(cap_started.body["active_allocated_extra_count"], 0);
        assert_eq!(cap_started.body["consumed_extra_count"], 1);
        assert_eq!(cap_started.body["expired_extra_count"], 1);
        assert_eq!(cap_started.body["effective_capacity"], 3);
        assert_eq!(cap_started.body["stalled_pending_count"], 0);
        assert!(cap_started.body["oldest_pending_age_seconds"].is_null());

        let gp_admin = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{gp_reg}"),
            &[],
        )
        .await;
        assert_eq!(gp_admin.status, 200);
        assert_eq!(gp_admin.body["effective_status"], "application_expired");
        assert!(gp_admin.body["pending_age_seconds"].is_null());
        assert_eq!(gp_admin.body["is_stalled"], false);
        assert!(gp_admin.body["priority_rank"].is_null());
        assert_eq!(gp_admin.body["review"]["can_approve"], false);
        assert_eq!(
            gp_admin.body["review"]["can_approve_with_priority_override"],
            false
        );
        assert_eq!(gp_admin.body["review"]["approve_blocked_reason"], "started");
        assert_eq!(gp_admin.body["review"]["can_reject"], true);

        let xp_admin = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{xp_reg}"),
            &[],
        )
        .await;
        assert_eq!(xp_admin.body["extra_slot"]["status"], "allocated");
        assert_eq!(xp_admin.body["extra_slot"]["effective_status"], "expired");

        // API-87 `?status=expired` includes the started event's lingering `'allocated'` slot!
        let xslots_exp = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/extra-slots"),
            &[("status", "expired")],
        )
        .await;
        assert_eq!(xslots_exp.status, 200);
        assert_eq!(xslots_exp.body["meta"]["total_items"], 1);
        assert_eq!(xslots_exp.body["data"][0]["id"], xp_alloc_id);
        assert_eq!(xslots_exp.body["data"][0]["effective_status"], "expired");

        // API-52 & API-66 `lifecycle=active|expired|all` filters:
        let wl_active = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/waitlist",
            &[("lifecycle", "active")],
        )
        .await;
        assert_eq!(wl_active.status, 200, "{}", wl_active.body);
        assert_eq!(wl_active.body["meta"]["total_items"], 1);
        assert_eq!(wl_active.body["data"][0]["id"], live_wl_reg);

        let wl_expired = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/waitlist",
            &[("lifecycle", "expired")],
        )
        .await;
        assert_eq!(wl_expired.status, 200, "{}", wl_expired.body);
        assert_eq!(wl_expired.body["meta"]["total_items"], 2);
        assert_eq!(wl_expired.body["data"][0]["effective_status"], "waitlist_expired");

        let reg_expired = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/registrations",
            &[("status", "pending"), ("lifecycle", "expired")],
        )
        .await;
        assert_eq!(reg_expired.status, 200);
        assert_eq!(reg_expired.body["meta"]["total_items"], 2);

        // 2. Write-gate blocks on started `published` event (`409 event_not_open_for_registration { reason: "started" }`):
        for blocked in [
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{gp_reg}/approve"),
                None,
            )
            .await,
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/waitlist/{wl1_reg}/promote"),
                None,
            )
            .await,
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
                Some(json!({ "count": 1, "confirm_over_capacity": true })),
            )
            .await,
            patch(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{event}/capacity"),
                json!({ "capacity": 5, "reason": "too late" }),
            )
            .await,
            patch(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{event}"),
                json!({ "capacity": 5 }),
            )
            .await,
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/extra-slots"),
                Some(json!({ "registration_ids": [&wl1_reg], "grant_reason": "too late" })),
            )
            .await,
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/extra-slots/{xp_alloc_id}/revoke"),
                Some(json!({ "reason": "too late" })),
            )
            .await,
        ] {
            assert_eq!(
                (blocked.status, blocked.code()),
                (409, "event_not_open_for_registration"),
                "{}",
                blocked.body
            );
            assert_eq!(blocked.body["errors"]["reason"], "started");
        }

        // Non-capacity metadata edit via API-32 on started `published` event SUCCEEDS (`200 OK`)!
        let meta_ok = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({ "title": "Updated Live Workshop Title" }),
        )
        .await;
        assert_eq!(meta_ok.status, 200, "{}", meta_ok.body);
        assert_eq!(meta_ok.body["title"], "Updated Live Workshop Title");

        // Backlog cleanup rejection via API-69 (`wl2_reg`) on started `published` event SUCCEEDS (`200 OK`)!
        let rej_wl2 = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/waitlist/{wl2_reg}/reject"),
            Some(json!({ "review_note": "Event already started" })),
        )
        .await;
        assert_eq!(rej_wl2.status, 200, "{}", rej_wl2.body);

        // 3. Rescheduling `new_starts_at > now` + increasing capacity `2 -> 4` via API-32 revives live
        //    eligibility, revives `xp_alloc_id` (`effective_status = "allocated"`), AND runs `auto_fifo`
        //    promoting `wl1_reg` -> `pending` in the same TX!
        let new_start = (Utc::now() + Duration::days(3))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let new_end = (Utc::now() + Duration::days(3) + Duration::hours(2))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let revived = patch(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}"),
            json!({
                "starts_at": new_start,
                "ends_at": new_end,
                "capacity": 4,
                "capacity_change_reason": "Postponed to larger room"
            }),
        )
        .await;
        assert_eq!(revived.status, 200, "{}", revived.body);
        assert_eq!(revived.body["active_allocated_extra_count"], 1);
        assert_eq!(status_of(&ctx, &wl1_reg).await, "pending");

        // 4. Move `ends_at <= now` and run `complete_past_events` task:
        //    lingering `'allocated'` `xp_alloc_id` transitions atomically to `'expired'` and `allocated_extra_count = 0`!
        exec(
            &ctx,
            &format!(
                "UPDATE events SET starts_at = now() - interval '3 hours', \
                 ends_at = now() - interval '1 hour' WHERE id = {ev_id}"
            ),
        )
        .await;
        run_task::<App>(
            &ctx,
            Some(&"complete_past_events".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("complete_past_events succeeds");

        let ev_completed = event_row(&ctx, &event).await;
        assert_eq!(ev_completed.status, "completed");
        assert_eq!(ev_completed.allocated_extra_count, 0);
        assert_eq!(ev_completed.extra_registered_count, 1);
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*)::bigint FROM event_extra_slot_allocations \
                     WHERE pid = '{xp_alloc_id}' AND status = 'expired'"
                )
            )
            .await,
            1
        );

        // Read endpoints (`API-85`, `API-87`, `API-30`, `API-36`, `API-18/19`) all return `200 OK` on `completed`!
        assert_eq!(
            get(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/capacity"),
                &[],
            )
            .await
            .status,
            200
        );
        assert_eq!(
            get(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/extra-slots"),
                &[],
            )
            .await
            .status,
            200
        );
        assert_eq!(
            get(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/registrations"),
                &[],
            )
            .await
            .status,
            200
        );
        assert_eq!(
            get(
                &request,
                Some(&u_gen_pend_tok),
                &format!("/api/v1/me/registrations/{gp_reg}"),
                &[],
            )
            .await
            .status,
            200
        );

        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FAIR-33: Confirmed `targeted_extra` attendees enjoy 100% post-event parity with `general`
/// attendees: QR ticket (`API-70`), `.ics` (`API-76`), check-in & attendance/no-show (`API-71/72/77`),
/// post-event feedback (`API-78..83`), `purge_history`, and `check_registration_counters`.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_fair_33_confirmed_targeted_extra_attendee_post_event_full_parity() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "parity-adm@example.com").await;
        let (_, _, gen_tok) = user(&request, &ctx, "parity-gen@example.com").await;
        let (_, x_checked_pid, x_checked_tok) =
            user(&request, &ctx, "parity-xchk@example.com").await;
        let (_, x_noshow_pid, x_noshow_tok) = user(&request, &ctx, "parity-xns@example.com").await;

        let event = published(
            &ctx,
            &[
                ("capacity", "1"),
                ("starts_at", "now() + interval '20 minutes'"),
                ("ends_at", "now() + interval '2 hours'"),
            ],
        )
        .await;

        // `gen_tok` takes the 1 general seat (`capacity_source = 'general'`).
        let gen_reg = post(
            &request,
            Some(&gen_tok),
            &format!("/api/v1/events/{event}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/registrations/{gen_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );

        // `x_checked` and `x_noshow` join waitlist, receive targeted extra slots, and get approved (`capacity_source = 'targeted_extra'`).
        let xc_reg = post(
            &request,
            Some(&x_checked_tok),
            &format!("/api/v1/events/{event}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let xn_reg = post(
            &request,
            Some(&x_noshow_tok),
            &format!("/api/v1/events/{event}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();

        assert_eq!(
            post(
                &request,
                Some(&admin_token),
                &format!("/api/v1/admin/events/{event}/extra-slots"),
                Some(json!({
                    "registration_ids": [&xc_reg, &xn_reg],
                    "grant_reason": "Partner guests"
                })),
            )
            .await
            .status,
            201
        );
        for r_pid in [&xc_reg, &xn_reg] {
            assert_eq!(
                post(
                    &request,
                    Some(&admin_token),
                    &format!("/api/v1/admin/registrations/{r_pid}/approve"),
                    None,
                )
                .await
                .status,
                200
            );
        }

        // API-70 QR ticket + API-71 door check-in for `x_checked`:
        let tkt_xc = get(
            &request,
            Some(&x_checked_tok),
            &format!("/api/v1/me/participations/{xc_reg}/ticket"),
            &[],
        )
        .await;
        assert_eq!(tkt_xc.status, 200, "{}", tkt_xc.body);
        let ticket_id = tkt_xc.body["ticket_id"].as_str().unwrap().to_string();

        let chk = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/check-ins"),
            Some(json!({ "method": "manual", "ticket_id": ticket_id })),
        )
        .await;
        assert_eq!(chk.status, 201, "{}", chk.body);

        // Complete the event (`ends_at <= now` -> `complete_past_events`):
        let ev_id = event_row(&ctx, &event).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET published_at = now() - interval '2 days', \
                 starts_at = now() - interval '3 hours', \
                 ends_at = now() - interval '1 hour', \
                 registration_closes_at = NULL, cancellation_deadline = NULL \
                 WHERE id = {ev_id}"
            ),
        )
        .await;
        run_task::<App>(
            &ctx,
            Some(&"complete_past_events".to_string()),
            &task::Vars::default(),
        )
        .await
        .unwrap();

        // API-70 ticket & API-76 `.ics` remain accessible on `completed` event for `targeted_extra` attendee!
        assert_eq!(
            get(
                &request,
                Some(&x_checked_tok),
                &format!("/api/v1/me/participations/{xc_reg}/ticket"),
                &[],
            )
            .await
            .status,
            200
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{event}/calendar.ics"))
                .authorization_bearer(&x_checked_tok)
                .await
                .status_code(),
            200
        );

        // API-72 check-in list & API-77 attendance history (`checked_in_count = 1` for `x_checked`, `no_show_count = 1` for `x_noshow`):
        let chk_list = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/check-ins"),
            &[],
        )
        .await;
        assert_eq!(chk_list.status, 200);
        assert_eq!(chk_list.body["meta"]["total_items"], 1);

        // API-44 (`attendance_summary`) + API-77 (`?outcome=checked_in|no_show`):
        let u_xc_det = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{x_checked_pid}"),
            &[],
        )
        .await;
        assert_eq!(u_xc_det.status, 200, "{}", u_xc_det.body);
        assert_eq!(
            u_xc_det.body["attendance_summary"]["checked_in_attendee_count"],
            1
        );
        assert_eq!(u_xc_det.body["attendance_summary"]["no_show_count"], 0);

        let att_xc = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{x_checked_pid}/attendance"),
            &[("outcome", "checked_in")],
        )
        .await;
        assert_eq!(att_xc.status, 200, "{}", att_xc.body);
        assert_eq!(att_xc.body["meta"]["total_items"], 1);

        let u_xn_det = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{x_noshow_pid}"),
            &[],
        )
        .await;
        assert_eq!(u_xn_det.status, 200, "{}", u_xn_det.body);
        assert_eq!(
            u_xn_det.body["attendance_summary"]["checked_in_attendee_count"],
            0
        );
        assert_eq!(u_xn_det.body["attendance_summary"]["no_show_count"], 1);

        let att_xn = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{x_noshow_pid}/attendance"),
            &[("outcome", "no_show")],
        )
        .await;
        assert_eq!(att_xn.status, 200, "{}", att_xn.body);
        assert_eq!(att_xn.body["meta"]["total_items"], 1);

        // API-78..83 post-event feedback submission & summary by `targeted_extra` attendee:
        let fb_get = get(
            &request,
            Some(&x_checked_tok),
            &format!("/api/v1/events/{event}/my-feedback"),
            &[],
        )
        .await;
        assert_eq!(fb_get.status, 200, "{}", fb_get.body);

        let fb_put = request
            .put(&format!("/api/v1/events/{event}/my-feedback"))
            .authorization_bearer(&x_checked_tok)
            .json(&json!({
                "overall_rating": 5,
                "comment": "Excellent Rust deep dive even via targeted extra slot!"
            }))
            .await;
        assert_eq!(fb_put.status_code(), 201, "{}", fb_put.text());

        let fb_sum = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{event}/feedback-summary"),
            &[],
        )
        .await;
        assert_eq!(fb_sum.status, 200, "{}", fb_sum.body);
        assert_eq!(fb_sum.body["registered_attendee_count"], 3);
        assert_eq!(fb_sum.body["overall"]["rating_count"], 1);

        // `purge_history` and `check_registration_counters` tasks both run cleanly with 0 errors!
        run_task::<App>(
            &ctx,
            Some(&"purge_history".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("purge_history succeeds");
        run_task::<App>(
            &ctx,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("check_registration_counters succeeds");

        assert_invariant(&ctx).await;
    })
    .await;
}
