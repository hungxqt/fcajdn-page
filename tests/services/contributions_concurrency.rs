//! Concurrency of the contribution hooks (ADR-056, design 2.4 AC 7, 4.6): two connections
//! completing the same event, syncing the same check-in or moderating the same question produce
//! one award; a topic moderation racing an event deletion never deadlocks.

use std::sync::Arc;

use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::{
        event_check_ins::{CheckInMethod, Model as CheckInModel, SyncCheckInItemInput},
        events,
    },
    services::{
        event_qa::{self, ModerateQuestionInput},
        events as event_service,
    },
};
use loco_rs::testing::prelude::*;
use serial_test::serial;
use tokio::sync::Barrier;

use super::contributions_reconcile::{
    checked_in_attendee, completed_event, entries, member, moderate_topic, participation,
    past_published_event, question, summary, ticket, topic,
};
use crate::support::create_admin;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac7_concurrent_completions_award_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-c1-admin@example.test").await;
    let alice = member(ctx, "lb-c1-alice@example.test").await;
    let (event_id, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let b = barrier.clone();
        let db = ctx.db.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            events::Model::complete_past_with_outbox(&db).await
        }));
    }
    let mut completed = 0;
    for h in handles {
        completed += h
            .await
            .unwrap()
            .expect("completion succeeds")
            .completed_count;
    }
    assert_eq!(completed, 1);
    assert_eq!(
        summary(&entries(ctx).await),
        vec![(alice.id, "event_attendance".into(), "award".into(), 10)]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac7_concurrent_syncs_of_the_same_check_in_award_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin1 = create_admin(ctx, "lb-c2-a1@example.test").await;
    let admin2 = create_admin(ctx, "lb-c2-a2@example.test").await;
    let alice = member(ctx, "lb-c2-alice@example.test").await;
    let (event_id, event_pid) = past_published_event(ctx, admin1.id).await;
    let part = participation(ctx, event_id, alice.id, "attendee", "registered").await;
    let (_, code) = ticket(ctx, part).await;
    events::Model::complete_past_with_outbox(&ctx.db)
        .await
        .unwrap();
    assert!(entries(ctx).await.is_empty());

    let scanned_at =
        (Utc::now() - Duration::minutes(90)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for admin in [admin1.clone(), admin2.clone()] {
        let b = barrier.clone();
        let db = ctx.db.clone();
        let code = code.clone();
        let scanned_at = scanned_at.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            CheckInModel::sync_batch_at(
                &db,
                &admin.to_actor().unwrap(),
                admin.token_version,
                event_pid,
                vec![SyncCheckInItemInput {
                    ticket_id: code,
                    method: CheckInMethod::Qr,
                    scanned_at,
                }],
                Utc::now(),
            )
            .await
        }));
    }
    let mut new = 0;
    for h in handles {
        new += h.await.unwrap().expect("sync succeeds").checked_in_count;
    }
    assert_eq!(new, 1);
    assert_eq!(
        summary(&entries(ctx).await),
        vec![(alice.id, "event_attendance".into(), "award".into(), 10)]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac7_concurrent_answers_of_the_same_question_award_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin1 = create_admin(ctx, "lb-c3-a1@example.test").await;
    let admin2 = create_admin(ctx, "lb-c3-a2@example.test").await;
    let alice = member(ctx, "lb-c3-alice@example.test").await;
    let (event_id, event_pid) = completed_event(ctx, admin1.id).await;

    for round in 0..3 {
        let (_, q_pid) = question(ctx, event_id, alice.id, false, None).await;
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for admin in [admin1.clone(), admin2.clone()] {
            let b = barrier.clone();
            let ctx = ctx.clone();
            handles.push(tokio::spawn(async move {
                b.wait().await;
                event_qa::admin_moderate(
                    &ctx,
                    &admin.to_actor().unwrap(),
                    &event_pid.to_string(),
                    &q_pid.to_string(),
                    ModerateQuestionInput {
                        is_pinned: None,
                        status: Some("answered".to_string()),
                    },
                )
                .await
                .map(|_| ())
            }));
        }
        for h in handles {
            h.await.unwrap().expect("moderation succeeds");
        }
        let rows = entries(ctx).await;
        assert_eq!(rows.len(), round + 1, "{:?}", summary(&rows));
        assert!(rows.iter().all(|r| r.entry_type == "award"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_topic_moderation_racing_an_event_deletion_never_deadlocks() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-c4-admin@example.test").await;
    let alice = member(ctx, "lb-c4-alice@example.test").await;
    let author = member(ctx, "lb-c4-author@example.test").await;

    for _ in 0..4 {
        let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
        checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
        events::Model::complete_past_with_outbox(&ctx.db)
            .await
            .unwrap();
        // The topic targets the event, so the hard delete touches the topic row while the
        // moderation holds it and waits for the ledger lock.
        let (topic_id, topic_pid) = topic(ctx, author.id, "open").await;
        super::contributions_reconcile::exec(
            ctx,
            "UPDATE community_topic_requests SET target_event_id = $1 WHERE id = $2",
            vec![event_id.into(), topic_id.into()],
        )
        .await;

        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let ctx1 = ctx.clone();
        let admin1 = admin.clone();
        let deletion = tokio::spawn(async move {
            b1.wait().await;
            event_service::delete(&ctx1, &admin1.to_actor().unwrap(), &event_pid.to_string()).await
        });
        let b2 = barrier.clone();
        let ctx2 = ctx.clone();
        let admin2 = admin.clone();
        let moderation = tokio::spawn(async move {
            b2.wait().await;
            moderate_topic(&ctx2, &admin2, topic_pid, "accepted_for_cfp").await
        });
        deletion
            .await
            .unwrap()
            .expect("deletion succeeds without 40P01");
        moderation
            .await
            .unwrap()
            .expect("moderation succeeds without 40P01");

        let rows = entries(ctx).await;
        let attendance: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == "event_attendance" && r.event_pid == Some(event_pid))
            .collect();
        assert_eq!(attendance.len(), 2, "award plus event_deleted reversal");
        assert!(rows.iter().any(|r| r.kind == "topic_proposal"
            && r.source_id == Some(topic_id)
            && r.entry_type == "award"));
    }
}

// ---------------------------------------------------------------------------------------------
// AC 46 (FEAT-004): a backfill apply batch and a repair batch racing an event hard delete, in
// both lock orders. No transaction fails with 40P01.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Batch {
    BackfillApply,
    Repair,
}

async fn run_batch(
    batch: Batch,
    tx: &sea_orm::DatabaseTransaction,
    run_id: i64,
    event_id: i64,
) -> Result<(), event_platform::errors::AppError> {
    match batch {
        Batch::BackfillApply => event_platform::tasks::contributions_backfill::apply_events_in_tx(
            tx,
            run_id,
            &[event_id],
        )
        .await
        .map(|_| ()),
        Batch::Repair => event_platform::tasks::contributions_reconcile::repair_scopes_in_tx(
            tx,
            &[event_id],
            &[],
        )
        .await
        .map(|_| ()),
    }
}

async fn apply_run_id(ctx: &loco_rs::app::AppContext) -> i64 {
    use event_platform::models::contribution_backfill_runs::{
        Model, RunMode, RunScope, TriggeredBy,
    };
    Model::start_run(
        &ctx.db,
        RunMode::Apply,
        RunScope::All,
        TriggeredBy::Cli,
        false,
    )
    .await
    .unwrap()
    .run
    .id
}

/// The batch locks the event first: the deletion waits, then reverses the new sourced award.
async fn writer_first(batch: Batch, tag: &str) {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, &format!("lb-46{tag}w-admin@example.test")).await;
    let alice = member(ctx, &format!("lb-46{tag}w-alice@example.test")).await;
    let (event_id, event_pid) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    let run_id = apply_run_id(ctx).await;

    let tx = event_platform::services::begin_locking_tx(&ctx.db)
        .await
        .unwrap();
    run_batch(batch, &tx, run_id, event_id)
        .await
        .expect("the batch plans and writes the award");
    let ctx_del = ctx.clone();
    let admin_del = admin.clone();
    let deletion = tokio::spawn(async move {
        event_service::delete(
            &ctx_del,
            &admin_del.to_actor().unwrap(),
            &event_pid.to_string(),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(
        !deletion.is_finished(),
        "the deletion waits for the batch's event lock"
    );
    tx.commit().await.expect("the batch commits without 40P01");
    deletion
        .await
        .unwrap()
        .expect("the deletion succeeds without 40P01");

    let rows = entries(ctx).await;
    assert_eq!(
        summary(&rows),
        vec![
            (alice.id, "event_attendance".into(), "award".into(), 10),
            (alice.id, "event_attendance".into(), "reversal".into(), -10),
        ]
    );
    assert_eq!(rows[1].system_reason.as_deref(), Some("event_deleted"));
    assert_eq!(rows[1].event_id, None);
}

/// The deletion locks the event first (its hook waits for the ledger lock a second connection
/// holds): the batch then finds the event gone and drops it from its plan.
async fn deletion_first(batch: Batch, tag: &str) {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, &format!("lb-46{tag}d-admin@example.test")).await;
    let alice = member(ctx, &format!("lb-46{tag}d-alice@example.test")).await;
    let bob = member(ctx, &format!("lb-46{tag}d-bob@example.test")).await;
    let (event_id, event_pid) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    // Alice already holds a sourced award, so the deletion hook needs the ledger lock.
    assert_eq!(
        super::contributions_reconcile::rerun_events(ctx, &[event_id]).await,
        1
    );
    // Bob's check-in has no award yet: the batch would write it.
    checked_in_attendee(ctx, event_id, bob.id, admin.id).await;
    let run_id = apply_run_id(ctx).await;

    let holder = super::contributions_reconcile::hold_ledger_lock(ctx).await;
    let ctx_del = ctx.clone();
    let admin_del = admin.clone();
    let deletion = tokio::spawn(async move {
        event_service::delete(
            &ctx_del,
            &admin_del.to_actor().unwrap(),
            &event_pid.to_string(),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let ctx_batch = ctx.clone();
    let writer = tokio::spawn(async move {
        let tx = event_platform::services::begin_locking_tx(&ctx_batch.db).await?;
        run_batch(batch, &tx, run_id, event_id).await?;
        tx.commit().await?;
        Ok::<(), event_platform::errors::AppError>(())
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(
        !deletion.is_finished(),
        "the deletion hook waits for the ledger lock"
    );
    holder.rollback().await.unwrap();
    deletion
        .await
        .unwrap()
        .expect("the deletion succeeds without 40P01");
    writer
        .await
        .unwrap()
        .expect("the batch succeeds without 40P01 and drops the deleted event");

    let rows = entries(ctx).await;
    assert_eq!(
        summary(&rows),
        vec![
            (alice.id, "event_attendance".into(), "award".into(), 10),
            (alice.id, "event_attendance".into(), "reversal".into(), -10),
        ],
        "no award for bob: the batch dropped the deleted event"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac46_a_backfill_apply_batch_that_locks_first_makes_the_deletion_wait() {
    writer_first(Batch::BackfillApply, "b").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac46_a_backfill_apply_batch_drops_an_event_the_deletion_locked_first() {
    deletion_first(Batch::BackfillApply, "b").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac46_a_repair_batch_that_locks_first_makes_the_deletion_wait() {
    writer_first(Batch::Repair, "r").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac46_a_repair_batch_drops_an_event_the_deletion_locked_first() {
    deletion_first(Batch::Repair, "r").await;
}
