//! v1.10 Stalled-Pending Monitoring (`TC-FAIR-24..28`, gate `V96`) and Periodic Waitlist
//! Reconciliation + Account Suspend/Reactivate Triggers (`TC-FAIR-34..39`, gate `V98`).

use event_platform::{app::App, services::ops};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use serde_json::json;
use serial_test::serial;

use crate::{
    requests::v17_kit::{
        admin, assert_invariant, event_row, exec, get, outbox_count, post, published, scalar,
        seed_registered, status_of, suspend, user, REASON,
    },
    support::{insert_event, reload},
};

/// TC-FAIR-24..28 (A5): Stalled pending applications (`>= 48h`), `API-52?stalled=true|false`,
/// `ops::collect_snapshot` ignoring past/started/completed/cancelled events, `reconcile_waitlist`
/// `24h` cooldown bucket deduplication for `admin.stalled_pending_alert`, `dry_run:true` no-write
/// guarantee, and zero auto-rejection.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_fair_24_to_28_stalled_pending_monitoring_alert_dedup_and_past_event_exclusion() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, _, admin_token) = admin(&request, &ctx, "stall-adm@example.com").await;
        let (_, _, u_old_tok) = user(&request, &ctx, "stall-old@example.com").await;
        let (_, _, u_fresh_tok) = user(&request, &ctx, "stall-fresh@example.com").await;
        let (_, _, u_past_tok) = user(&request, &ctx, "stall-past@example.com").await;

        let live_ev = published(&ctx, &[("capacity", "5")]).await;
        let started_ev = published(&ctx, &[("capacity", "5")]).await;
        let completed_ev = insert_event(&ctx, admin_id, "completed", &[("capacity", "5")]).await;
        let _ = completed_ev;

        let old_reg = post(
            &request,
            Some(&u_old_tok),
            &format!("/api/v1/events/{live_ev}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let fresh_reg = post(
            &request,
            Some(&u_fresh_tok),
            &format!("/api/v1/events/{live_ev}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let past_reg = post(
            &request,
            Some(&u_past_tok),
            &format!("/api/v1/events/{started_ev}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Backdate both `old_reg` (on live_ev) and `past_reg` (on started_ev) by 72 hours (> 48h threshold),
        // then move `started_ev.starts_at` into the past!
        exec(
            &ctx,
            &format!(
                "UPDATE attendee_applications SET submitted_at = now() - interval '72 hours' \
                 WHERE participation_id IN (SELECT id FROM event_participations WHERE pid IN ('{old_reg}', '{past_reg}'))"
            ),
        )
        .await;
        exec(
            &ctx,
            &format!(
                "UPDATE event_participations SET registered_at = now() - interval '72 hours' \
                 WHERE pid IN ('{old_reg}', '{past_reg}')"
            ),
        )
        .await;
        let started_id = event_row(&ctx, &started_ev).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET published_at = now() - interval '4 days', \
                 starts_at = now() - interval '2 hours', \
                 ends_at = now() + interval '1 hour', \
                 registration_closes_at = NULL WHERE id = {started_id}"
            ),
        )
        .await;

        // 1. `API-53` & `API-52?stalled=true|false`:
        let old_detail = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/registrations/{old_reg}"),
            &[],
        )
        .await;
        assert_eq!(old_detail.status, 200);
        assert_eq!(old_detail.body["is_stalled"], true);
        assert!(old_detail.body["pending_age_seconds"].as_i64().unwrap() >= 72 * 3600 - 60);

        let stalled_only = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/registrations",
            &[("status", "pending"), ("stalled", "true")],
        )
        .await;
        assert_eq!(stalled_only.status, 200, "{}", stalled_only.body);
        assert_eq!(stalled_only.body["meta"]["total_items"], 1);
        assert_eq!(stalled_only.body["data"][0]["id"], old_reg);

        let not_stalled = get(
            &request,
            Some(&admin_token),
            "/api/v1/admin/registrations",
            &[("status", "pending"), ("stalled", "false")],
        )
        .await;
        assert_eq!(not_stalled.status, 200);
        assert_eq!(not_stalled.body["meta"]["total_items"], 2); // `fresh_reg` + expired `past_reg`

        // 2. `ops::collect_snapshot` & `ops_report` task count ONLY live `old_reg`, ignoring `past_reg`!
        for ev_pid in [&live_ev, &started_ev, &completed_ev] {
            let eid = event_row(&ctx, ev_pid).await.id;
            exec(
                &ctx,
                &crate::support::outbox_insert_sql(
                    eid,
                    &[
                        ("status", "'pending'"),
                        ("dedupe_key", &format!("'event.published:{eid}'")),
                    ],
                ),
            )
            .await;
        }
        let snap = ops::collect_snapshot(&ctx).await.expect("ops snapshot");
        assert_eq!(snap.stalled_pending_count, 1);
        assert_eq!(snap.v110_capacity_invariant_drift, 0);
        // 3. `dry_run:true` emits 0 outbox rows; real run (`ops_report` or `reconcile_waitlist`)
        //    emits 1 `admin.stalled_pending_alert` outbox per 24h bucket and NEVER auto-rejects `old_reg`!
        let mut dry_vars = task::Vars::default();
        dry_vars.cli.insert("dry_run".to_string(), "true".to_string());
        run_task::<App>(&ctx, Some(&"reconcile_waitlist".to_string()), &dry_vars)
            .await
            .unwrap();
        assert_eq!(outbox_count(&ctx, "admin.stalled_pending_alert").await, 0);

        run_task::<App>(
            &ctx,
            Some(&"ops_report".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("ops_report succeeds");
        assert_eq!(outbox_count(&ctx, "admin.stalled_pending_alert").await, 1);

        for _ in 0..3 {
            run_task::<App>(
                &ctx,
                Some(&"reconcile_waitlist".to_string()),
                &task::Vars::default(),
            )
            .await
            .unwrap();
        }
        assert_eq!(
            outbox_count(&ctx, "admin.stalled_pending_alert").await,
            1,
            "24h cooldown bucket must deduplicate repeated runs"
        );
        assert_eq!(status_of(&ctx, &old_reg).await, "pending");
        assert_eq!(status_of(&ctx, &fresh_reg).await, "pending");

        assert_invariant(&ctx).await;
    })
    .await;
}

/// TC-FAIR-34..39 (A7): Post-commit `tx2` waitlist reconciliation on `API-45` (`suspend` of general
/// `pending` user) and `API-46` (`reactivate` of `waitlisted` user without bumping `token_version`),
/// plus `reconcile_waitlist` periodic recovery & 3x idempotency ignoring past/closed events.
#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_fair_34_to_39_suspend_reactivate_triggers_and_reconcile_waitlist_idempotency() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _, admin_token) = admin(&request, &ctx, "rec-adm@example.com").await;
        let (_, u_pend_pid, u_pend_tok) = user(&request, &ctx, "rec-up@example.com").await;
        let (u_wl_susp_id, u_wl_susp_pid, u_wl_susp_tok) =
            user(&request, &ctx, "rec-uws@example.com").await;
        let (_, _, u_wl2_tok) = user(&request, &ctx, "rec-uw2@example.com").await;
        let (_, _, tmp_tok) = user(&request, &ctx, "rec-tmp@example.com").await;

        // Setup `event`: capacity 2 -> `tmp` + `u_pend` apply, `tmp` approved, shrink capacity to 1,
        // `u_wl_susp` & `u_wl2` join waitlist, `tmp` cancels -> `general_registered = 0`, `u_pend` holds
        // the single open review slot (`1 - 0 - 1 = 0`), while `u_wl_susp` and `u_wl2` wait!
        let event = published(&ctx, &[("capacity", "2")]).await;
        let tmp_reg = post(
            &request,
            Some(&tmp_tok),
            &format!("/api/v1/events/{event}/registrations"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let pend_reg = post(
            &request,
            Some(&u_pend_tok),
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
                &format!("/api/v1/admin/registrations/{tmp_reg}/approve"),
                None,
            )
            .await
            .status,
            200
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{event}/capacity"))
                .authorization_bearer(&admin_token)
                .json(&json!({ "capacity": 1, "reason": "Cap 1" }))
                .await
                .status_code(),
            200
        );
        let wl_susp_reg = post(
            &request,
            Some(&u_wl_susp_tok),
            &format!("/api/v1/events/{event}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let wl2_reg = post(
            &request,
            Some(&u_wl2_tok),
            &format!("/api/v1/events/{event}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Suspend `u_wl_susp` via SQL first so when `u_pend` is suspended via API-45,
        // `tx2` skips suspended `u_wl_susp` (preserving `registered_at`!) and promotes `u_wl2`!
        suspend(&ctx, u_wl_susp_id).await;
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
        assert_eq!(status_of(&ctx, &wl2_reg).await, "waitlisted");

        // 1. `API-45` (`POST /api/v1/admin/users/{id}/suspend`) on `u_pend` frees the general review slot
        //    and runs `tx2`, promoting `wl2_reg` -> `pending` (`auto_fifo`)!
        let susp_resp = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{u_pend_pid}/suspend"),
            Some(json!({ "reason": "Policy violation" })),
        )
        .await;
        assert_eq!(susp_resp.status, 200, "{}", susp_resp.body);
        assert_eq!(status_of(&ctx, &pend_reg).await, "pending");
        assert_eq!(status_of(&ctx, &wl_susp_reg).await, "waitlisted");
        assert_eq!(status_of(&ctx, &wl2_reg).await, "pending");

        // 2. Increase capacity to 2 (`1` open review slot, only suspended `u_wl_susp` is on waitlist),
        //    then call `API-46` (`POST /api/v1/admin/users/{id}/reactivate`):
        //    `token_version` MUST NOT change, AND `tx2` promotes `wl_susp_reg` -> `pending`!
        let tv_before = reload(&ctx, u_wl_susp_id).await.token_version;
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{event}/capacity"))
                .authorization_bearer(&admin_token)
                .json(&json!({ "capacity": 2, "reason": "Add second seat" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(status_of(&ctx, &wl_susp_reg).await, "waitlisted");

        let react_resp = post(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{u_wl_susp_pid}/reactivate"),
            None,
        )
        .await;
        assert_eq!(react_resp.status, 200, "{}", react_resp.body);
        assert_eq!(reload(&ctx, u_wl_susp_id).await.token_version, tv_before);
        assert_eq!(status_of(&ctx, &wl_susp_reg).await, "pending");

        // 3. Periodic `reconcile_waitlist` task recovers SQL-drifted open-slot events, ignores
        //    started/completed/cancelled events, and is 100% idempotent across 3 consecutive runs!
        let drifted_live = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &drifted_live, 1).await;
        let (_, _, d_tok) = user(&request, &ctx, "rec-drift@example.com").await;
        let drift_wl = post(
            &request,
            Some(&d_tok),
            &format!("/api/v1/events/{drifted_live}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        // Bump capacity in raw SQL (simulating a missed `tx2` after lock contention):
        let dl_id = event_row(&ctx, &drifted_live).await.id;
        exec(
            &ctx,
            &format!("UPDATE events SET capacity = 2 WHERE id = {dl_id}"),
        )
        .await;

        let drifted_started = published(&ctx, &[("capacity", "1")]).await;
        seed_registered(&ctx, &drifted_started, 1).await;
        let (_, _, ds_tok) = user(&request, &ctx, "rec-ds@example.com").await;
        let ds_wl = post(
            &request,
            Some(&ds_tok),
            &format!("/api/v1/events/{drifted_started}/waitlist"),
            Some(json!({ "reason": REASON })),
        )
        .await
        .body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let ds_id = event_row(&ctx, &drifted_started).await.id;
        exec(
            &ctx,
            &format!(
                "UPDATE events SET capacity = 2, published_at = now() - interval '2 days', \
                 starts_at = now() - interval '15 minutes', registration_closes_at = NULL \
                 WHERE id = {ds_id}"
            ),
        )
        .await;

        let ob_before = outbox_count(&ctx, "waitlist.promoted").await;
        for _ in 0..3 {
            run_task::<App>(
                &ctx,
                Some(&"reconcile_waitlist".to_string()),
                &task::Vars::default(),
            )
            .await
            .unwrap();
        }
        assert_eq!(status_of(&ctx, &drift_wl).await, "pending");
        assert_eq!(
            status_of(&ctx, &ds_wl).await,
            "waitlisted",
            "started event must never be auto-promoted by reconcile_waitlist"
        );
        assert_eq!(outbox_count(&ctx, "waitlist.promoted").await, ob_before + 1);
        let _ = scalar(&ctx, "SELECT 1::bigint").await;

        assert_invariant(&ctx).await;
    })
    .await;
}
