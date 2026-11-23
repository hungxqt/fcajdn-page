//! v1.7 concurrency proofs (design 6.11.10, 7.10.1 R19..R27; PLAN WS4). Calls are released together
//! by one `Barrier`, each on its own task and pool connection, over several rounds. After every
//! round: no duplicate active participation, `registered_count = COUNT(registered) <= capacity`
//! (19.3.1 + 19.3.6 via `World::assert_invariant`), and at most one fallback activation.

use std::{future::Future, pin::Pin, sync::Arc};

use event_platform::{
    authz::Actor,
    errors::AppError,
    services::{
        events::{self, EventPatch},
        registrations,
        speaker_submissions::{self, NewProposalInput},
        waitlist,
    },
};
use sea_orm::ConnectionTrait;
use serial_test::serial;
use tokio::sync::Barrier;

use super::waitlist_service::{world, World, VALID_REASON};

type Out = Result<(), AppError>;
type Job = Pin<Box<dyn Future<Output = Out> + Send>>;

const ROUNDS: usize = 4;
const FALLBACK_REASON: &str = "Nếu không được trình bày, tôi vẫn muốn tham dự sự kiện này.";

fn code(out: &Out) -> &'static str {
    match out {
        Ok(()) => "ok",
        Err(e) => e.code(),
    }
}

fn codes(outs: &[Out]) -> Vec<&'static str> {
    outs.iter().map(code).collect()
}

/// Run every job at once (one barrier), returning outcomes in job order.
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
        outs.push(h.await.expect("task"));
    }
    outs
}

fn assert_allowed(outs: &[Out], allowed: &[&str], what: &str) {
    for out in outs {
        assert!(
            allowed.contains(&code(out)),
            "{what}: unexpected {out:?} (allowed {allowed:?})"
        );
    }
}

async fn n(w: &World, sql: &str) -> i64 {
    super::waitlist_service::scalar(&w.ctx, sql).await
}

/// No `(event, user)` holds two active rows (the unique index makes this impossible; checked anyway).
async fn assert_no_duplicates(w: &World) {
    assert_eq!(
        n(
            w,
            "SELECT count(*) AS n FROM (SELECT event_id, user_id FROM event_participations \
             WHERE status IN ('registered','pending','waitlisted','approved','revision_requested') \
             GROUP BY event_id, user_id HAVING count(*) > 1) d"
        )
        .await,
        0
    );
    w.assert_invariant().await;
}

async fn speaker_with_fallback(w: &World, actor: &Actor, event_pid: &str) -> String {
    let (sub, _, _, _) = speaker_submissions::submit_proposal(
        &w.ctx,
        actor,
        event_pid,
        NewProposalInput {
            topic_title: "Concurrency in Rust".to_string(),
            topic_description: None,
            speaker_bio: None,
            tags: Vec::new(),
            estimated_duration_minutes: None,
            notes_to_admin: None,
            attendee_fallback_requested: Some(true),
            attendee_fallback_reason: Some(FALLBACK_REASON.to_string()),
            attendee_fallback_answers: Vec::new(),
            speaker_share_slides: None,
            save_as_default_bio: None,
        },
    )
    .await
    .expect("submit proposal");
    sub.pid.to_string()
}

async fn activations(w: &World, sub_pid: &str) -> i64 {
    n(
        w,
        &format!(
            "SELECT count(*) AS n FROM attendee_applications a JOIN speaker_submissions s \
             ON s.id = a.source_speaker_submission_id WHERE s.pid = '{sub_pid}'"
        ),
    )
    .await
}

fn reject_job(w: &World, admin: &Actor, sub: &str) -> Job {
    let (ctx, admin, sub) = (w.ctx.clone(), admin.clone(), sub.to_string());
    Box::pin(async move {
        speaker_submissions::admin_reject(&ctx, &admin, &sub, "Chưa phù hợp".to_string())
            .await
            .map(|_| ())
    })
}

fn apply_job(w: &World, actor: &Actor, event: &str) -> Job {
    let (ctx, actor, event) = (w.ctx.clone(), actor.clone(), event.to_string());
    Box::pin(async move {
        registrations::apply(&ctx, &actor, &event, VALID_REASON)
            .await
            .map(|_| ())
    })
}

fn approve_job(w: &World, admin: &Actor, reg: &str) -> Job {
    let (ctx, admin, reg) = (w.ctx.clone(), admin.clone(), reg.to_string());
    Box::pin(async move {
        registrations::approve(&ctx, &admin, &reg, None)
            .await
            .map(|_| ())
    })
}

/// R20: speaker rejection (fallback) vs another user's application, and vs the same user's
/// application, on the last seat. Never two active rows for one user, at most one activation.
#[tokio::test]
#[serial]
async fn speaker_reject_vs_attendee_apply() {
    let w = world().await;
    let admin = w.admin_actor.clone();
    for round in 0..ROUNDS {
        let speakers = w.users(&format!("sp{round}-"), 1).await;
        let others = w.users(&format!("ot{round}-"), 1).await;
        let (event, _) = w.event(1, &[], &[]).await;
        let sub = speaker_with_fallback(&w, &speakers[0].clone(), &event).await;

        let outs = all(vec![
            reject_job(&w, &admin, &sub),
            apply_job(&w, &others[0].clone(), &event),
            // The speaker themselves races a direct application.
            apply_job(&w, &speakers[0].clone(), &event),
        ])
        .await;
        assert_eq!(code(&outs[0]), "ok", "reject must always commit: {outs:?}");
        assert_eq!(code(&outs[1]), "ok", "{outs:?}");
        assert_allowed(
            &outs[2..],
            &[
                "participation_conflict",
                "already_applied",
                "already_waitlisted",
                "event_full",
            ],
            "same-user apply",
        );
        assert_eq!(activations(&w, &sub).await, 1);
        assert_no_duplicates(&w).await;
    }
}

/// R21: speaker rejection vs approval of the last seat. Whatever the order, the fallback lands in
/// exactly one place consistent with the seat state, and the seat is consumed once.
#[tokio::test]
#[serial]
async fn speaker_reject_vs_last_seat_approval() {
    let w = world().await;
    let admins = w.admins("rev-a-", 2).await;
    for round in 0..ROUNDS {
        let speakers = w.users(&format!("sp{round}-"), 1).await;
        let applicants = w.users(&format!("ap{round}-"), 1).await;
        let (event, _) = w.event(1, &[], &[]).await;
        let sub = speaker_with_fallback(&w, &speakers[0].clone(), &event).await;
        let (reg, _, _) =
            registrations::apply(&w.ctx, &applicants[0].clone(), &event, VALID_REASON)
                .await
                .unwrap();
        let reg = reg.pid.to_string();

        let outs = all(vec![
            reject_job(&w, &admins[0].clone(), &sub),
            approve_job(&w, &admins[1].clone(), &reg),
        ])
        .await;
        assert_eq!(codes(&outs), ["ok", "ok"]);
        assert_eq!(w.event_row(&event).await.registered_count, 1);
        assert_eq!(activations(&w, &sub).await, 1);
        let fallback_status = n(
            &w,
            &format!(
                "SELECT count(*) AS n FROM event_participations p \
                 JOIN attendee_applications a ON a.participation_id = p.id \
                 JOIN speaker_submissions s ON s.id = a.source_speaker_submission_id \
                 WHERE s.pid = '{sub}' AND p.status IN ('pending','waitlisted')"
            ),
        )
        .await;
        assert_eq!(fallback_status, 1);
        assert_no_duplicates(&w).await;
    }
}

/// R22: many admins approve different pending rows for one seat at once: exactly one wins.
#[tokio::test]
#[serial]
async fn parallel_approvals_for_one_seat() {
    let w = world().await;
    let admins = w.admins("rev-p-", 5).await;
    for round in 0..ROUNDS {
        let applicants = w.users(&format!("ap{round}-"), 5).await;
        let (event, _) = w.event(1, &[], &[]).await;
        let mut regs = Vec::new();
        for a in &applicants {
            let (p, _, _) = registrations::apply(&w.ctx, a, &event, VALID_REASON)
                .await
                .unwrap();
            regs.push(p.pid.to_string());
        }
        let jobs = regs
            .iter()
            .zip(admins.iter())
            .map(|(reg, admin)| approve_job(&w, admin, reg))
            .collect();
        let outs = all(jobs).await;
        assert_eq!(
            codes(&outs).iter().filter(|c| **c == "ok").count(),
            1,
            "{outs:?}"
        );
        assert_allowed(
            &outs,
            &["ok", "event_full", "approval_priority_violation"],
            "approvals",
        );
        assert_eq!(w.event_row(&event).await.registered_count, 1);
        assert_no_duplicates(&w).await;
    }
}

/// R23/R26: a confirmed attendee cancels (auto-promotion) while admins run promote-next twice.
/// Every waitlisted row is promoted at most once, in FIFO order, with one outbox row each.
#[tokio::test]
#[serial]
async fn cancel_vs_promote_next_vs_promote_next() {
    let w = world().await;
    let admins = w.admins("rev-c-", 2).await;
    for round in 0..ROUNDS {
        let holders = w.users(&format!("h{round}-"), 1).await;
        let waiters = w.users(&format!("w{round}-"), 4).await;
        let (event, _) = w.event(1, &holders, &[]).await;
        let regs = w.join_all(&waiters, &event).await;
        let holder_reg = n(
            &w,
            &format!(
                "SELECT count(*) AS n FROM event_participations WHERE user_id = {} AND status = 'registered'",
                holders[0].id
            ),
        )
        .await;
        assert_eq!(holder_reg, 1);
        let holder_pid: String = w
            .ctx
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                format!(
                    "SELECT pid::text AS pid FROM event_participations WHERE user_id = {} AND status = 'registered'",
                    holders[0].id
                ),
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "pid")
            .unwrap();

        let (ctx, holder) = (w.ctx.clone(), holders[0].clone());
        let cancel: Job = Box::pin(async move {
            registrations::cancel(&ctx, &holder, &holder_pid)
                .await
                .map(|_| ())
        });
        let mut jobs = vec![cancel];
        for admin in &admins {
            let (ctx, admin, event) = (w.ctx.clone(), admin.clone(), event.clone());
            jobs.push(Box::pin(async move {
                waitlist::promote_next(&ctx, &admin, &event, Some(1), true)
                    .await
                    .map(|_| ())
            }));
        }
        let outs = all(jobs).await;
        assert_eq!(codes(&outs), ["ok", "ok", "ok"], "{outs:?}");

        let mut statuses = Vec::new();
        for r in &regs {
            statuses.push(w.status_of(r).await);
        }
        // Both admin batches always promote; the auto-promotion of the cancel only fires when it
        // commits before an admin batch filled the single review slot (D1 slot rule). Either way
        // the promoted rows are a FIFO prefix with no gaps and the tail still waits.
        let promoted = statuses.iter().take_while(|s| *s == "pending").count();
        assert!((2..=3).contains(&promoted), "round {round}: {statuses:?}");
        assert!(
            statuses[promoted..].iter().all(|s| s == "waitlisted"),
            "round {round}: promotions skipped a FIFO row: {statuses:?}"
        );
        assert_eq!(
            n(
                &w,
                &format!(
                    "SELECT count(*) AS n FROM outbox_events WHERE event_type = 'waitlist.promoted' \
                     AND (payload->>'application_id')::bigint IN (SELECT a.id FROM attendee_applications a \
                     JOIN event_participations p ON p.id = a.participation_id \
                     WHERE p.pid IN ('{}','{}','{}','{}'))",
                    regs[0], regs[1], regs[2], regs[3]
                ),
            )
            .await,
            i64::try_from(promoted).unwrap()
        );
        assert_eq!(w.event_row(&event).await.registered_count, 0);
        assert_no_duplicates(&w).await;
    }
}

/// R24: duplicate fallback processing — several admins reject the same submission at once.
#[tokio::test]
#[serial]
async fn duplicate_speaker_rejections_activate_once() {
    let w = world().await;
    let admins = w.admins("rev-d-", 4).await;
    for round in 0..ROUNDS {
        let speakers = w.users(&format!("sp{round}-"), 1).await;
        let (event, _) = w.event(2, &[], &[]).await;
        let sub = speaker_with_fallback(&w, &speakers[0].clone(), &event).await;
        let jobs = admins.iter().map(|a| reject_job(&w, a, &sub)).collect();
        let outs = all(jobs).await;
        assert_eq!(codes(&outs), ["ok"; 4], "{outs:?}");
        assert_eq!(activations(&w, &sub).await, 1);
        assert_eq!(
            n(
                &w,
                &format!(
                    "SELECT count(*) AS n FROM speaker_submission_fallbacks f JOIN speaker_submissions s \
                     ON s.id = f.submission_id WHERE s.pid = '{sub}' AND f.intent_status = 'activated'"
                ),
            )
            .await,
            1
        );
        assert_no_duplicates(&w).await;
    }
    assert_eq!(
        w.outbox_type_count("attendee_application.received").await,
        ROUNDS as i64
    );
}

/// R25: two admins promote the FIFO head (API-67) at once: one transition, one outbox row;
/// a double API-65 by the same user creates one row.
#[tokio::test]
#[serial]
async fn simultaneous_promotions_and_double_join() {
    let w = world().await;
    let admins = w.admins("rev-s-", 2).await;
    for round in 0..ROUNDS {
        let holders = w.users(&format!("h{round}-"), 1).await;
        let waiters = w.users(&format!("w{round}-"), 2).await;
        let (event, _) = w.event(1, &holders, &[]).await;
        let regs = w.join_all(&waiters, &event).await;

        let jobs = admins
            .iter()
            .map(|admin| {
                let (ctx, admin, reg) = (w.ctx.clone(), admin.clone(), regs[0].clone());
                Box::pin(async move {
                    waitlist::promote(&ctx, &admin, &reg, false, None)
                        .await
                        .map(|_| ())
                }) as Job
            })
            .collect();
        let outs = all(jobs).await;
        assert_eq!(codes(&outs), ["ok", "ok"], "{outs:?}");
        assert_eq!(w.status_of(&regs[0]).await, "pending");
        assert_eq!(w.status_of(&regs[1]).await, "waitlisted");

        let joiner = w.users(&format!("j{round}-"), 1).await.remove(0);
        let jobs = (0..2)
            .map(|_| {
                let (ctx, event, joiner) = (w.ctx.clone(), event.clone(), joiner.clone());
                Box::pin(async move {
                    waitlist::join(&ctx, &joiner, &event, VALID_REASON)
                        .await
                        .map(|_| ())
                }) as Job
            })
            .collect();
        let outs = all(jobs).await;
        let mut c = codes(&outs);
        c.sort_unstable();
        assert_eq!(c, ["already_waitlisted", "ok"], "{outs:?}");
        assert_no_duplicates(&w).await;
    }
    assert_eq!(
        w.outbox_type_count("waitlist.promoted").await,
        ROUNDS as i64
    );
}

/// R27: event cancellation vs join / approval / promotion — whichever commits first, the other
/// observes a consistent state and the counter stays exact.
#[tokio::test]
#[serial]
async fn event_cancel_vs_pending_and_waitlist_transitions() {
    let w = world().await;
    let admins = w.admins("rev-e-", 2).await;
    for round in 0..ROUNDS {
        let holders = w.users(&format!("h{round}-"), 1).await;
        let applicants = w.users(&format!("a{round}-"), 1).await;
        let waiters = w.users(&format!("w{round}-"), 2).await;
        let (event, _) = w.event(2, &holders, &[]).await;
        let (p, _, _) = registrations::apply(&w.ctx, &applicants[0].clone(), &event, VALID_REASON)
            .await
            .unwrap();
        w.set_event(w.event_row(&event).await.id, "capacity = 1")
            .await;
        let regs = w.join_all(&waiters[..1], &event).await;

        let (ctx, admin, ev) = (w.ctx.clone(), admins[0].clone(), event.clone());
        let cancel_event: Job = Box::pin(async move {
            events::cancel(&ctx, &admin, &ev, "Thời tiết xấu".to_string())
                .await
                .map(|_| ())
        });
        let (ctx2, admin2, reg0) = (w.ctx.clone(), admins[1].clone(), regs[0].clone());
        let promote: Job = Box::pin(async move {
            waitlist::promote(&ctx2, &admin2, &reg0, false, None)
                .await
                .map(|_| ())
        });
        let (ctx3, joiner, ev3) = (w.ctx.clone(), waiters[1].clone(), event.clone());
        let join: Job = Box::pin(async move {
            waitlist::join(&ctx3, &joiner, &ev3, VALID_REASON)
                .await
                .map(|_| ())
        });
        let approve = approve_job(&w, &admins[1].clone(), &p.pid.to_string());
        let outs = all(vec![cancel_event, promote, join, approve]).await;
        assert_eq!(code(&outs[0]), "ok", "{outs:?}");
        assert_allowed(
            &outs[1..],
            &["ok", "event_not_open_for_registration", "event_full"],
            "after cancel",
        );
        let e = w.event_row(&event).await;
        assert_eq!(e.status, "cancelled");
        assert!(e.registered_count <= e.capacity);
        assert_no_duplicates(&w).await;
    }
}

/// Capacity decrease racing a cancellation with a waiting list: the decrease never drops below
/// `registered_count`, promotion never overbooks, and the counter stays exact.
#[tokio::test]
#[serial]
async fn capacity_decrease_vs_cancellation_promotion() {
    let w = world().await;
    let admin = w.admin_actor.clone();
    for round in 0..ROUNDS {
        let holders = w.users(&format!("h{round}-"), 3).await;
        let waiters = w.users(&format!("w{round}-"), 2).await;
        let (event, _) = w.event(3, &holders, &[]).await;
        let regs = w.join_all(&waiters, &event).await;
        let holder_pid: String = w
            .ctx
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                format!(
                    "SELECT pid::text AS pid FROM event_participations WHERE user_id = {} AND status = 'registered'",
                    holders[0].id
                ),
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "pid")
            .unwrap();

        let (ctx, holder) = (w.ctx.clone(), holders[0].clone());
        let cancel: Job = Box::pin(async move {
            registrations::cancel(&ctx, &holder, &holder_pid)
                .await
                .map(|_| ())
        });
        let (ctx2, ev, admin) = (w.ctx.clone(), event.clone(), admin.clone());
        let shrink: Job = Box::pin(async move {
            events::update(
                &ctx2,
                &admin,
                &ev,
                EventPatch {
                    capacity: Some(2),
                    ..EventPatch::default()
                },
            )
            .await
            .map(|_| ())
        });
        let outs = all(vec![cancel, shrink]).await;
        assert_eq!(code(&outs[0]), "ok", "{outs:?}");
        assert_allowed(
            &outs[1..],
            &["ok", "capacity_below_registrations"],
            "shrink",
        );

        let e = w.event_row(&event).await;
        assert_eq!(e.registered_count, 2);
        assert!(e.registered_count <= e.capacity);
        // With capacity 2 and 2 registered no review slot is open; with capacity 3 one is.
        let promoted = {
            let mut k = 0;
            for r in &regs {
                if w.status_of(r).await == "pending" {
                    k += 1;
                }
            }
            k
        };
        let expected = usize::try_from(e.capacity - e.registered_count).unwrap();
        assert!(promoted <= 1, "round {round}: promoted {promoted}");
        assert!(
            promoted == expected || (promoted == 1 && expected == 0),
            "round {round}: promoted {promoted}, capacity {} registered {}",
            e.capacity,
            e.registered_count
        );
        assert_no_duplicates(&w).await;
    }
}
