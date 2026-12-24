//! Concurrency of the admin contribution operations (ADR-057, FEAT-002; design 2.4 AC 46, R3-4):
//! the no-negative check and idempotency are race-free under the ledger lock, an admin write and
//! a hook serialize, an admin reversal racing a hard delete never deadlocks in either lock order,
//! and an admin adjustment racing an account deactivation keeps the global lock order.

use std::{sync::Arc, time::Duration as StdDuration};

use event_platform::{
    app::App,
    errors::AppError,
    models::{_entities::users, user_sessions},
    services::{
        contributions::admin::{self, EntryBody, ReverseBody, WriteActor, WriteOutcome},
        events as event_service, identity,
        step_up::{self, StepUpAction, StepUpMethod},
    },
    settings::AppSettings,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;
use uuid::Uuid;

use super::contributions_reconcile::{
    checked_in_attendee, completed_event, entries, hold_ledger_lock, member, moderate_question,
    question, rerun_events, scalar_i64,
};
use crate::{
    requests::admin_contributions::{adjustment, contributed_at, grant, key, special},
    support::{create_admin, TEST_PASSWORD},
};

#[derive(Clone)]
struct Admin {
    user: users::Model,
    session_id: i64,
}

async fn session_id(ctx: &AppContext, user: &users::Model) -> i64 {
    user_sessions::create(&ctx.db, user.id, 3600)
        .await
        .expect("session")
        .session
        .id
}

async fn manager(ctx: &AppContext, email: &str) -> Admin {
    let user = create_admin(ctx, email).await;
    grant(ctx, user.id, "contributions.manage").await;
    let session_id = session_id(ctx, &user).await;
    Admin { user, session_id }
}

async fn proof(ctx: &AppContext, admin: &Admin) -> String {
    let settings = AppSettings::get(ctx).unwrap();
    let (_, raw, _) = step_up::issue_proof_in_conn(
        &ctx.db,
        &settings,
        admin.user.id,
        admin.session_id,
        admin.user.token_version,
        StepUpMethod::Password,
        StepUpAction::AdminSecurityAction,
        None,
    )
    .await
    .expect("proof");
    raw.expose().to_string()
}

fn actor<'a>(admin: &Admin, token: &'a str) -> WriteActor<'a> {
    WriteActor {
        user_id: admin.user.id,
        token_version: admin.user.token_version,
        session_id: admin.session_id,
        step_up_token: Some(token),
    }
}

fn entry_body(value: Value) -> EntryBody {
    serde_json::from_value(value).expect("entry body")
}

async fn record(
    ctx: &AppContext,
    admin: &Admin,
    member: &users::Model,
    body: Value,
) -> Result<WriteOutcome, AppError> {
    let token = proof(ctx, admin).await;
    admin::record_entry(
        ctx,
        actor(admin, &token),
        &member.pid.to_string(),
        &entry_body(body),
    )
    .await
}

async fn reverse(
    ctx: &AppContext,
    admin: &Admin,
    token: &str,
    entry_pid: Uuid,
) -> Result<WriteOutcome, AppError> {
    let body: ReverseBody = serde_json::from_value(json!({
        "internal_reason": "Reviewed by the team",
        "idempotency_key": key(),
    }))
    .unwrap();
    admin::reverse_entry(ctx, actor(admin, token), &entry_pid.to_string(), &body).await
}

fn is_deadlock(err: &AppError) -> bool {
    err.to_string().contains("40P01") || err.to_string().contains("deadlock")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn two_admins_deducting_near_zero_exactly_one_succeeds() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = manager(ctx, "lb-x1-a@example.test").await;
    let b = manager(ctx, "lb-x1-b@example.test").await;
    let c = manager(ctx, "lb-x1-c@example.test").await;
    let alice = member(ctx, "lb-x1-alice@example.test").await;
    record(ctx, &a, &alice, special(10, None, &key()))
        .await
        .expect("seed award");

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for admin in [b, c] {
        let ctx = ctx.clone();
        let alice = alice.clone();
        let barrier = barrier.clone();
        handles.push(tokio::spawn(async move {
            let token = proof(&ctx, &admin).await;
            barrier.wait().await;
            admin::record_entry(
                &ctx,
                actor(&admin, &token),
                &alice.pid.to_string(),
                &entry_body(adjustment(-10, &key())),
            )
            .await
        }));
    }
    let mut ok = 0;
    for handle in handles {
        match handle.await.unwrap() {
            Ok(_) => ok += 1,
            Err(AppError::ContributionTotalNegative { total_after }) => {
                assert_eq!(total_after, -10)
            }
            Err(other) => panic!("unexpected {other}"),
        }
    }
    assert_eq!(ok, 1);
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT SUM(points)::bigint FROM contribution_entries WHERE member_user_id = $1",
            vec![alice.id.into()],
        )
        .await,
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn two_identical_requests_racing_write_one_operation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = manager(ctx, "lb-x2-a@example.test").await;
    let alice = member(ctx, "lb-x2-alice@example.test").await;
    let body = special(10, None, &key());

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let ctx = ctx.clone();
        let a = a.clone();
        let alice = alice.clone();
        let body = body.clone();
        let barrier = barrier.clone();
        handles.push(tokio::spawn(async move {
            let token = proof(&ctx, &a).await;
            barrier.wait().await;
            admin::record_entry(
                &ctx,
                actor(&a, &token),
                &alice.pid.to_string(),
                &entry_body(body),
            )
            .await
        }));
    }
    let mut outcomes = Vec::new();
    for handle in handles {
        outcomes.push(handle.await.unwrap().expect("both succeed"));
    }
    assert_eq!(outcomes.iter().filter(|o| !o.replayed).count(), 1);
    assert_eq!(outcomes[0].result, outcomes[1].result);
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_operations",
            vec![]
        )
        .await,
        1
    );
    assert_eq!(entries(ctx).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn an_admin_write_racing_a_hook_both_commit() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = manager(ctx, "lb-x3-a@example.test").await;
    let moderator = create_admin(ctx, "lb-x3-mod@example.test").await;
    let alice = member(ctx, "lb-x3-alice@example.test").await;
    for _ in 0..3 {
        let (event_id, event_pid) = completed_event(ctx, a.user.id).await;
        let (_, question_pid) = question(ctx, event_id, alice.id, false, None).await;
        let token = proof(ctx, &a).await;
        let barrier = Arc::new(Barrier::new(2));
        let (b1, b2) = (barrier.clone(), barrier.clone());
        let (ctx1, ctx2) = (ctx.clone(), ctx.clone());
        let (a1, alice1, moderator1) = (a.clone(), alice.clone(), moderator.clone());
        let write = tokio::spawn(async move {
            b1.wait().await;
            admin::record_entry(
                &ctx1,
                actor(&a1, &token),
                &alice1.pid.to_string(),
                &entry_body(special(5, Some(event_pid), &key())),
            )
            .await
        });
        let hook = tokio::spawn(async move {
            b2.wait().await;
            moderate_question(&ctx2, &moderator1, event_pid, question_pid, "answered").await;
        });
        write.await.unwrap().expect("admin write commits");
        hook.await.unwrap();
        let rows = scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_entries e JOIN events ev ON ev.pid = e.event_pid
              WHERE ev.id = $1",
            vec![event_id.into()],
        )
        .await;
        assert_eq!(rows, 2, "the special contribution and the question award");
    }
}

/// AC 46: an admin reversal against a concurrent hard delete of the entry's event.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac46_admin_reversal_racing_a_hard_delete_never_deadlocks_in_either_order() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = manager(ctx, "lb-x4-a@example.test").await;
    let alice = member(ctx, "lb-x4-alice@example.test").await;

    for admin_first in [true, false] {
        let (event_id, event_pid) = completed_event(ctx, a.user.id).await;
        checked_in_attendee(ctx, event_id, alice.id, a.user.id).await;
        assert_eq!(rerun_events(ctx, &[event_id]).await, 1);
        let award: Uuid = entries(ctx)
            .await
            .into_iter()
            .rev()
            .find(|r| r.event_pid == Some(event_pid) && r.entry_type == "award")
            .unwrap()
            .pid;
        let token = proof(ctx, &a).await;
        let ledger = hold_ledger_lock(ctx).await;

        let reversal_ctx = ctx.clone();
        let reversal_admin = a.clone();
        let deletion_ctx = ctx.clone();
        let deletion_admin = a.user.clone();
        let spawn_reversal = move || {
            tokio::spawn(
                async move { reverse(&reversal_ctx, &reversal_admin, &token, award).await },
            )
        };
        let spawn_deletion = move || {
            tokio::spawn(async move {
                event_service::delete(
                    &deletion_ctx,
                    &deletion_admin.to_actor().unwrap(),
                    &event_pid.to_string(),
                )
                .await
            })
        };
        let (reversal, deletion) = if admin_first {
            let r = spawn_reversal();
            tokio::time::sleep(StdDuration::from_millis(400)).await;
            let d = spawn_deletion();
            (r, d)
        } else {
            let d = spawn_deletion();
            tokio::time::sleep(StdDuration::from_millis(400)).await;
            let r = spawn_reversal();
            (r, d)
        };
        tokio::time::sleep(StdDuration::from_millis(400)).await;
        ledger.rollback().await.unwrap();

        deletion
            .await
            .unwrap()
            .unwrap_or_else(|e| panic!("deletion failed (admin_first={admin_first}): {e}"));
        match reversal.await.unwrap() {
            Ok(outcome) => {
                assert!(
                    admin_first,
                    "the reversal wins only when it locked the event first"
                );
                assert_eq!(outcome.result["entries"][0]["points"], -10);
            }
            Err(AppError::ContributionEntryNotReversible { reason }) => {
                assert!(!admin_first);
                assert_eq!(reason, "already_reversed");
            }
            Err(err) => {
                assert!(
                    !is_deadlock(&err),
                    "40P01 (admin_first={admin_first}): {err}"
                );
                panic!("unexpected error (admin_first={admin_first}): {err}");
            }
        }
        // The award is reversed exactly once, by the admin or by the deletion.
        let reversals = scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_entries r
               JOIN contribution_entries e ON e.id = r.reverses_entry_id
              WHERE e.pid = $1",
            vec![award.into()],
        )
        .await;
        assert_eq!(reversals, 1);
    }
}

/// R3-4: an admin adjustment on a completed event against `deactivate_account` by an attendee
/// of the same event. Deactivation locks the event `FOR UPDATE` and then every active admin
/// `FOR UPDATE`; the admin write locks the event before any user, so no cycle forms.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn r3_4_admin_adjustment_racing_an_attendee_deactivation_keeps_the_lock_order() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let a = manager(ctx, "lb-x5-a@example.test").await;
    let alice = member(ctx, "lb-x5-alice@example.test").await;

    for round in 0..3 {
        let (event_id, event_pid) = completed_event(ctx, a.user.id).await;
        let attendee = member(ctx, &format!("lb-x5-attendee{round}@example.test")).await;
        checked_in_attendee(ctx, event_id, attendee.id, a.user.id).await;
        let attendee_session = session_id(ctx, &attendee).await;
        let token = proof(ctx, &a).await;

        let barrier = Arc::new(Barrier::new(2));
        let (b1, b2) = (barrier.clone(), barrier.clone());
        let (ctx1, ctx2) = (ctx.clone(), ctx.clone());
        let (a1, alice1) = (a.clone(), alice.clone());
        let write = tokio::spawn(async move {
            b1.wait().await;
            admin::record_entry(
                &ctx1,
                actor(&a1, &token),
                &alice1.pid.to_string(),
                &entry_body(json!({
                    "entry_type": "award",
                    "kind": "organizer_duty",
                    "contributed_at": contributed_at(),
                    "event_id": event_pid,
                    "internal_reason": "Organized the event",
                    "idempotency_key": key(),
                })),
            )
            .await
        });
        let attendee1 = attendee.clone();
        let deactivation = tokio::spawn(async move {
            b2.wait().await;
            identity::deactivate_account(
                &ctx2,
                &attendee1.to_actor().unwrap(),
                attendee1.token_version,
                attendee_session,
                Some(TEST_PASSWORD),
                None,
                None,
            )
            .await
        });
        let written = write.await.unwrap();
        let deactivated = deactivation.await.unwrap();
        if let Err(err) = &written {
            assert!(!is_deadlock(err), "admin write deadlocked: {err}");
        }
        if let Err(err) = &deactivated {
            assert!(!is_deadlock(err), "deactivation deadlocked: {err}");
        }
        written.expect("admin write commits");
        deactivated.expect("deactivation commits");
    }
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_entries WHERE member_user_id = $1",
            vec![alice.id.into()],
        )
        .await,
        3
    );
}
