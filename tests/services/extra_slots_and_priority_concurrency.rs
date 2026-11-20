//! v1.10 PostgreSQL barrier concurrency proofs (`TC-CON-22..30`, design `7.16.2` `R39..R48`,
//! `15.14.1` gates `V93`, `V99`, `V100`).
//!
//! Concurrent tasks synchronize on a `tokio::sync::Barrier` over real pool connections across
//! multiple rounds. After every round we assert:
//! - zero `500` / internal errors and zero `40P01` deadlocks;
//! - zero duplicate active participations and zero duplicate active extra-slot allocations;
//! - `EventModel::registration_counter_mismatches` and all 6 checks of
//!   `EventModel::reconcile_v110_invariants` (`§19.3.10`) report `0` drift!

use std::{future::Future, pin::Pin, sync::Arc};

use event_platform::{
    authz::Role,
    errors::AppError,
    models::events::Model as EventModel,
    services::{
        admin_users,
        events::{self, EventPatch},
        registrations,
        waitlist::{self, GrantExtraSlotsInput},
    },
};
use serial_test::serial;
use tokio::sync::Barrier;

use super::waitlist_service::{actor_of, scalar, world, World, VALID_REASON};
use crate::support::create_user;

type Out = Result<(), AppError>;
type Job = Pin<Box<dyn Future<Output = Out> + Send>>;

const ROUNDS: usize = 4;

fn code(out: &Out) -> &'static str {
    match out {
        Ok(()) => "ok",
        Err(e) => e.code(),
    }
}

fn codes(outs: &[Out]) -> Vec<&'static str> {
    outs.iter().map(code).collect()
}

async fn all(jobs: Vec<Job>) -> Vec<Out> {
    let barrier = Arc::new(Barrier::new(jobs.len()));
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                job.await
            })
        })
        .collect();
    let mut outs = Vec::with_capacity(handles.len());
    for h in handles {
        let out = h.await.expect("concurrency task panicked");
        if let Err(ref err) = out {
            assert_ne!(
                err.code(),
                "internal_error",
                "unexpected 500 / deadlock error: {err:?}"
            );
        }
        outs.push(out);
    }
    outs
}

fn assert_allowed(outs: &[Out], allowed: &[&str], label: &str) {
    for out in outs {
        assert!(
            allowed.contains(&code(out)),
            "{label}: unexpected {out:?} (allowed {allowed:?})"
        );
    }
}

async fn assert_v110_clean(w: &World) {
    assert_eq!(
        scalar(
            &w.ctx,
            "SELECT count(*) AS n FROM (SELECT event_id, user_id FROM event_participations \
             WHERE status IN ('registered','pending','waitlisted','approved','revision_requested') \
             GROUP BY event_id, user_id HAVING count(*) > 1) d"
        )
        .await,
        0,
        "duplicate active participations"
    );
    assert_eq!(
        scalar(
            &w.ctx,
            "SELECT count(*) AS n FROM (SELECT participation_id FROM event_extra_slot_allocations \
             WHERE status IN ('allocated','consumed') \
             GROUP BY participation_id HAVING count(*) > 1) d"
        )
        .await,
        0,
        "duplicate active extra-slot allocations"
    );
    w.assert_invariant().await;
    let v110 = EventModel::reconcile_v110_invariants(&w.ctx.db)
        .await
        .expect("reconcile_v110_invariants");
    assert!(v110.is_clean(), "19.3.10 drift: {v110:?}");
}

/// TC-CON-22 (R39): Concurrent approvals for the last general seat (both FIFO #1 vs #2 without
/// override, and multiple priority-override approvals racing for 1 remaining general seat).
#[tokio::test]
#[serial]
async fn tc_con_22_r39_two_admins_approving_last_general_seat_and_priority_override_race() {
    let w = world().await;
    let admins = w.admins("con22-adm-", 4).await;

    for round in 0..ROUNDS {
        let applicants = w.users(&format!("con22-u{round}-"), 4).await;
        let (event, _) = w.event(1, &[], &[]).await;
        let mut regs = Vec::new();
        for a in &applicants {
            let (p, _, _) = registrations::apply(&w.ctx, a, &event, VALID_REASON)
                .await
                .unwrap();
            regs.push(p.pid.to_string());
        }

        let jobs: Vec<Job> = regs
            .iter()
            .enumerate()
            .zip(admins.iter())
            .map(|((idx, reg), adm)| {
                let (ctx, adm, reg) = (w.ctx.clone(), adm.clone(), reg.clone());
                let ovr = idx >= 2;
                let reason = ovr.then(|| "Urgent travel confirmation".to_string());
                Box::pin(async move {
                    registrations::approve_v110(&ctx, &adm, &reg, None, ovr, reason)
                        .await
                        .map(|_| ())
                }) as Job
            })
            .collect();

        let outs = all(jobs).await;
        assert_eq!(
            codes(&outs).iter().filter(|c| **c == "ok").count(),
            1,
            "round {round}: {outs:?}"
        );
        assert_allowed(
            &outs,
            &["ok", "event_full", "approval_priority_violation"],
            "R39 last general seat race",
        );
        let ev = w.event_row(&event).await;
        assert_eq!(ev.general_registered_count, 1);
        assert_eq!(ev.extra_registered_count, 0);
        assert_eq!(ev.registered_count, 1);
        assert_v110_clean(&w).await;
    }
}

/// TC-CON-23 (R40): Concurrent `grant_extra_slots` for the same waitlisted/pending beneficiary +
/// concurrent `approve` on the same participation.
#[tokio::test]
#[serial]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_con_23_r40_concurrent_targeted_extra_slot_grant_and_approval() {
    let w = world().await;
    let admins = w.admins("con23-adm-", 4).await;

    for round in 0..ROUNDS {
        let holders = w.users(&format!("con23-h{round}-"), 1).await;
        let waiters = w.users(&format!("con23-w{round}-"), 2).await;
        let (event, _) = w.event(1, &holders, &[("venue_capacity_limit", "3")]).await;
        let regs = w.join_all(&waiters, &event).await;
        let target_reg = regs[0].clone();

        let mut jobs: Vec<Job> = Vec::new();
        for adm in &admins[..3] {
            let (ctx, adm, ev, reg) = (
                w.ctx.clone(),
                adm.clone(),
                event.clone(),
                target_reg.clone(),
            );
            jobs.push(Box::pin(async move {
                let ids = [reg];
                waitlist::grant_extra_slots(
                    &ctx,
                    &adm,
                    &ev,
                    GrantExtraSlotsInput {
                        registration_ids: &ids,
                        grant_reason: "Concurrent VIP grant",
                        override_fifo: false,
                        fifo_override_reason: None,
                    },
                )
                .await
                .map(|_| ())
            }));
        }
        {
            let (ctx, adm, reg) = (w.ctx.clone(), admins[3].clone(), target_reg.clone());
            jobs.push(Box::pin(async move {
                registrations::approve(&ctx, &adm, &reg, None)
                    .await
                    .map(|_| ())
            }));
        }

        let outs = all(jobs).await;
        assert_eq!(
            codes(&outs[..3]).iter().filter(|c| **c == "ok").count(),
            1,
            "exactly 1 grant must win: {outs:?}"
        );
        assert_allowed(
            &outs[..3],
            &[
                "ok",
                "extra_slot_already_allocated",
                "extra_slot_ineligible_status",
            ],
            "R40 concurrent grants",
        );
        assert_allowed(
            &outs[3..],
            &["ok", "registration_not_pending", "event_full"],
            "R40 concurrent approve",
        );
        assert_v110_clean(&w).await;
    }
}

/// TC-CON-24 (R41) & TC-CON-25 (R42): Concurrent batch promotions (`promote_next`) + concurrent
/// capacity expansion (`adjust_capacity` & `events::update`) racing `approve`.
#[tokio::test]
#[serial]
async fn tc_con_24_25_r41_r42_concurrent_batch_promotions_capacity_expansion_and_approvals() {
    let w = world().await;
    let admins = w.admins("con24-adm-", 4).await;

    for round in 0..ROUNDS {
        let holders = w.users(&format!("con24-h{round}-"), 1).await;
        let waiters = w.users(&format!("con24-w{round}-"), 5).await;
        let (event, _) = w
            .event(1, &holders, &[("venue_capacity_limit", "10")])
            .await;
        let regs = w.join_all(&waiters, &event).await;

        let mut jobs: Vec<Job> = Vec::new();
        // Admin 0 & 1: concurrent `promote_next`
        for (idx, adm) in admins[..2].iter().enumerate() {
            let (ctx, adm, ev) = (w.ctx.clone(), adm.clone(), event.clone());
            let confirm = idx == 0;
            jobs.push(Box::pin(async move {
                waitlist::promote_next(&ctx, &adm, &ev, Some(2), confirm)
                    .await
                    .map(|_| ())
            }));
        }
        // Admin 2: `adjust_capacity` 1 -> 3 (triggers `auto_fifo`!)
        {
            let (ctx, adm, ev) = (w.ctx.clone(), admins[2].clone(), event.clone());
            jobs.push(Box::pin(async move {
                events::adjust_capacity(&ctx, &adm, &ev, 3, None, "Expand under race")
                    .await
                    .map(|_| ())
            }));
        }
        // Admin 3: `approve` head waiter `regs[0]`
        {
            let (ctx, adm, reg0) = (w.ctx.clone(), admins[3].clone(), regs[0].clone());
            jobs.push(Box::pin(async move {
                registrations::approve(&ctx, &adm, &reg0, None)
                    .await
                    .map(|_| ())
            }));
        }

        let outs = all(jobs).await;
        assert_allowed(
            &outs[..2],
            &["ok", "over_capacity_confirmation_required"],
            "R41 batch promote",
        );
        assert_eq!(code(&outs[2]), "ok", "R42 capacity adjust: {outs:?}");
        // If `promote_next(confirm=true)` wins the event lock before `adjust_capacity(1 -> 3)`,
        // `regs[0]` enters `pending` while general capacity is still 1/1, so an interleaved
        // `approve` before expansion validly hits `GeneralCapacityFull` (`"event_full"`).
        assert_allowed(
            &outs[3..],
            &["ok", "registration_not_pending", "event_full"],
            "R42 approve",
        );
        assert_v110_clean(&w).await;
    }
}

/// TC-CON-26 (R43) & TC-CON-27 (R44/R45): Targeted extra-slot `approve` vs `revoke_extra_slot` vs
/// applicant `cancel` / Admin `reject` races.
#[tokio::test]
#[serial]
#[ignore = "legacy targeted extra-slot flow: curated registration T-01 forbids capacity_source = targeted_extra; retired with the extra-slot code in Task 3 / Phase 2"]
async fn tc_con_26_27_r43_to_r45_targeted_approve_vs_revoke_vs_cancel_and_reject() {
    let w = world().await;
    let admins = w.admins("con26-adm-", 3).await;

    for round in 0..ROUNDS {
        let holders = w.users(&format!("con26-h{round}-"), 1).await;
        let waiters = w.users(&format!("con26-w{round}-"), 2).await;
        let (event, _) = w.event(1, &holders, &[]).await;
        let regs = w.join_all(&waiters, &event).await;

        let grant = waitlist::grant_extra_slots(
            &w.ctx,
            &admins[0],
            &event,
            GrantExtraSlotsInput {
                registration_ids: &regs,
                grant_reason: "Race test allocations",
                override_fifo: false,
                fifo_override_reason: None,
            },
        )
        .await
        .unwrap();
        let alloc0 = grant.allocations[0].allocation.pid.to_string();
        let alloc1 = grant.allocations[1].allocation.pid.to_string();

        // Sub-race A (R43): `approve(regs[0])` vs `revoke_extra_slot(alloc0)` on full general capacity!
        let approve0: Job = {
            let (ctx, adm, reg) = (w.ctx.clone(), admins[0].clone(), regs[0].clone());
            Box::pin(async move {
                registrations::approve(&ctx, &adm, &reg, None)
                    .await
                    .map(|_| ())
            })
        };
        let revoke0: Job = {
            let (ctx, adm, alloc) = (w.ctx.clone(), admins[1].clone(), alloc0.clone());
            Box::pin(async move {
                waitlist::revoke_extra_slot(&ctx, &adm, &alloc, "Revoke under race")
                    .await
                    .map(|_| ())
            })
        };
        let outs_a = all(vec![approve0, revoke0]).await;
        assert_eq!(
            codes(&outs_a).iter().filter(|c| **c == "ok").count(),
            1,
            "round {round} R43: exactly one of approve vs revoke wins on full event: {outs_a:?}"
        );
        assert_allowed(
            &outs_a,
            &["ok", "event_full", "extra_slot_not_revocable"],
            "R43 approve vs revoke",
        );

        // Sub-race B (R44/R45): applicant `cancel(regs[1])` vs Admin `reject(regs[1])` vs `approve(regs[1])` vs `revoke(alloc1)`
        let cancel1: Job = {
            let (ctx, usr, reg) = (w.ctx.clone(), waiters[1].clone(), regs[1].clone());
            Box::pin(async move { registrations::cancel(&ctx, &usr, &reg).await.map(|_| ()) })
        };
        let reject1: Job = {
            let (ctx, adm, reg) = (w.ctx.clone(), admins[0].clone(), regs[1].clone());
            Box::pin(async move {
                registrations::reject(&ctx, &adm, &reg, "Reject under race")
                    .await
                    .map(|_| ())
            })
        };
        let approve1: Job = {
            let (ctx, adm, reg) = (w.ctx.clone(), admins[1].clone(), regs[1].clone());
            Box::pin(async move {
                registrations::approve(&ctx, &adm, &reg, None)
                    .await
                    .map(|_| ())
            })
        };
        let revoke1: Job = {
            let (ctx, adm, alloc) = (w.ctx.clone(), admins[2].clone(), alloc1.clone());
            Box::pin(async move {
                waitlist::revoke_extra_slot(&ctx, &adm, &alloc, "Revoke under race")
                    .await
                    .map(|_| ())
            })
        };
        let outs_b = all(vec![cancel1, reject1, approve1, revoke1]).await;
        assert_allowed(
            &outs_b,
            &[
                "ok",
                "registration_not_active",
                "registration_not_pending",
                "event_full",
                "extra_slot_not_revocable",
            ],
            "R44/R45 multi-way race",
        );
        assert_v110_clean(&w).await;
    }
}

/// TC-CON-28..30 (R46, R47, R48): Event cancellation + account `suspend`/`reactivate`/`change_role`
/// racing `approve_v110`, `grant_extra_slots`, `adjust_capacity`, and `events::update` ->
/// `0` `40P01` deadlocks and `0` `§19.3.10` drift!
#[tokio::test]
#[serial]
async fn tc_con_28_to_30_r46_to_r48_event_cancel_and_account_mutations_vs_v110_locks_zero_deadlock()
{
    let w = world().await;
    let admins = w.admins("con28-adm-", 4).await;

    for round in 0..ROUNDS {
        // 1. R46: `events::cancel` vs `grant_extra_slots` + `adjust_capacity` + `approve`
        let holders = w.users(&format!("con28-h{round}-"), 1).await;
        let waiters = w.users(&format!("con28-w{round}-"), 2).await;
        let (ev_canc, _) = w.event(1, &holders, &[]).await;
        let canc_regs = w.join_all(&waiters, &ev_canc).await;
        let pre_grant = waitlist::grant_extra_slots(
            &w.ctx,
            &admins[0],
            &ev_canc,
            GrantExtraSlotsInput {
                registration_ids: &canc_regs[..1],
                grant_reason: "Pre-cancel extra slot",
                override_fifo: false,
                fifo_override_reason: None,
            },
        )
        .await
        .unwrap();
        let _ = pre_grant;

        let j_cancel_ev: Job = {
            let (ctx, adm, ev) = (w.ctx.clone(), admins[0].clone(), ev_canc.clone());
            Box::pin(async move {
                events::cancel(&ctx, &adm, &ev, "Cancel event under race".to_string())
                    .await
                    .map(|_| ())
            })
        };
        let j_grant: Job = {
            let (ctx, adm, ev, r1) = (
                w.ctx.clone(),
                admins[1].clone(),
                ev_canc.clone(),
                canc_regs[1].clone(),
            );
            Box::pin(async move {
                let ids = [r1];
                waitlist::grant_extra_slots(
                    &ctx,
                    &adm,
                    &ev,
                    GrantExtraSlotsInput {
                        registration_ids: &ids,
                        grant_reason: "Grant vs event cancel",
                        override_fifo: false,
                        fifo_override_reason: None,
                    },
                )
                .await
                .map(|_| ())
            })
        };
        let j_cap: Job = {
            let (ctx, adm, ev) = (w.ctx.clone(), admins[2].clone(), ev_canc.clone());
            Box::pin(async move {
                events::adjust_capacity(&ctx, &adm, &ev, 4, None, "Cap vs cancel")
                    .await
                    .map(|_| ())
            })
        };
        let j_app: Job = {
            let (ctx, adm, r0) = (w.ctx.clone(), admins[3].clone(), canc_regs[0].clone());
            Box::pin(async move {
                registrations::approve(&ctx, &adm, &r0, None)
                    .await
                    .map(|_| ())
            })
        };
        let outs_r46 = all(vec![j_cancel_ev, j_grant, j_cap, j_app]).await;
        assert_eq!(code(&outs_r46[0]), "ok");
        assert_eq!(w.event_row(&ev_canc).await.allocated_extra_count, 0);
        assert_v110_clean(&w).await;

        // 2. R47/R48: `suspend`, `reactivate`, and `change_role` racing `approve_v110`,
        //    `grant_extra_slots`, and `events::update` (sorted `users.id` lock order proof!).
        let target_u = create_user(
            &w.ctx,
            &format!("con28-tu-{round}@example.test"),
            crate::support::TEST_PASSWORD,
            true,
        )
        .await;
        let react_u = create_user(
            &w.ctx,
            &format!("con28-ru-{round}@example.test"),
            crate::support::TEST_PASSWORD,
            true,
        )
        .await;
        let role_adm = w
            .admins(&format!("con28-radm-{round}-"), 1)
            .await
            .pop()
            .unwrap();

        let (ev_lock, _) = w.event(2, &[], &[]).await;
        let (p_tu, _, _) =
            registrations::apply(&w.ctx, &actor_of(&target_u), &ev_lock, VALID_REASON)
                .await
                .unwrap();
        let p_tu_pid = p_tu.pid.to_string();

        // Fill `ev_lock` temporarily via `events::update(capacity=0)` isn't valid (`>=1`), so create a 1-seat event for `react_u` waitlist:
        let hs = w.users(&format!("con28-lh-{round}-"), 1).await;
        let (ev_wl, _) = w.event(1, &hs, &[]).await;
        let _ = w.join(&actor_of(&react_u), &ev_wl).await;
        w.suspend(&actor_of(&react_u)).await;

        let tu_pid = target_u.pid.to_string();
        let ru_pid = react_u.pid.to_string();
        let role_adm_pid = role_adm.pid.to_string();

        let j_susp: Job = {
            let (ctx, adm) = (w.ctx.clone(), admins[0].clone());
            Box::pin(async move {
                admin_users::suspend(&ctx, &adm, &tu_pid, "Suspend under race".to_string())
                    .await
                    .map(|_| ())
            })
        };
        let j_react: Job = {
            let (ctx, adm) = (w.ctx.clone(), admins[1].clone());
            Box::pin(async move {
                admin_users::reactivate(&ctx, &adm, &ru_pid)
                    .await
                    .map(|_| ())
            })
        };
        let j_role: Job = {
            let (ctx, adm) = (w.ctx.clone(), admins[2].clone());
            Box::pin(async move {
                admin_users::change_role(&ctx, &adm, &role_adm_pid, Role::User)
                    .await
                    .map(|_| ())
            })
        };
        let j_actor_op: Job = {
            let (ctx, radm, ev, reg) = (w.ctx.clone(), role_adm, ev_lock.clone(), p_tu_pid.clone());
            Box::pin(async move {
                if round % 2 == 0 {
                    registrations::approve_v110(&ctx, &radm, &reg, None, false, None)
                        .await
                        .map(|_| ())
                } else {
                    events::update(
                        &ctx,
                        &radm,
                        &ev,
                        EventPatch {
                            capacity: Some(4),
                            capacity_change_reason: Some("Expand while role changes".to_string()),
                            ..Default::default()
                        },
                    )
                    .await
                    .map(|_| ())
                }
            })
        };

        let outs_r48 = all(vec![j_susp, j_react, j_role, j_actor_op]).await;
        assert_eq!(code(&outs_r48[0]), "ok");
        assert_eq!(code(&outs_r48[1]), "ok");
        assert_eq!(code(&outs_r48[2]), "ok");
        assert_allowed(
            &outs_r48[3..],
            &["ok", "forbidden", "applicant_not_active"],
            "R47/R48 lock-ordering race",
        );
        assert_v110_clean(&w).await;
    }
}
