//! `contributions_reconcile` (ADR-057, FEAT-004; design 4.9; AC 29, 30, 31, 49): queue repair on
//! an event completed 90 days ago, the orphan sweep, stale and live runs, report snapshots,
//! points mismatches reported but not repaired, and zero drift after a backfill.

use event_platform::{
    app::App,
    models::{contribution_backfill_runs::RunScope, events},
    services::{
        contributions::reconcile::{assert_planning_snapshot, begin_planning_snapshot},
        feature_switches,
    },
    tasks::contributions_reconcile::{
        report_scopes_in_snapshot, run_reconcile, Drift, ReconcileOptions, ReconcileOutcome,
        ReconcileStats,
    },
};
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;

use super::contributions_backfill::{apply_opts, backfill, seed_history};
use crate::{
    services::contributions_reconcile::{
        checked_in_attendee, complete, completed_event, entries, exec, hold_ledger_lock, member,
        moderate_question, past_published_event, question, rerun_events, scalar_i64,
    },
    support::create_admin,
};

fn report(scope: RunScope) -> ReconcileOptions {
    ReconcileOptions {
        scope,
        ..ReconcileOptions::default()
    }
}

fn repair(scope: RunScope) -> ReconcileOptions {
    ReconcileOptions {
        repair: true,
        scope,
        ..ReconcileOptions::default()
    }
}

async fn reconcile(ctx: &AppContext, opts: ReconcileOptions) -> ReconcileStats {
    match run_reconcile(ctx, opts).await.expect("reconcile succeeds") {
        ReconcileOutcome::Finished { stats, .. } => *stats,
        ReconcileOutcome::Skipped => panic!("the run was skipped"),
    }
}

async fn stored_drift(ctx: &AppContext) -> serde_json::Value {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT stats -> 'drift' AS drift FROM contribution_backfill_runs ORDER BY id DESC LIMIT 1",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "drift")
        .unwrap()
}

#[tokio::test]
#[serial]
async fn ac29_report_lists_the_queue_and_repair_fixes_an_event_completed_90_days_ago() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rc29-admin@example.test").await;
    let alice = member(ctx, "lb-rc29-alice@example.test").await;
    let (event_id, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    // A second connection holds the ledger lock past lock_timeout: the hook fails, the
    // completion commits and leaves one marker.
    let holder = hold_ledger_lock(ctx).await;
    assert_eq!(complete(ctx).await.completed_count, 1);
    holder.rollback().await.unwrap();
    exec(
        ctx,
        "UPDATE events SET completed_at = now() - interval '90 days',
                starts_at = now() - interval '90 days 3 hours', ends_at = now() - interval '90 days'
          WHERE id = $1",
        vec![event_id.into()],
    )
    .await;
    assert!(entries(ctx).await.is_empty());

    let stats = reconcile(ctx, report(RunScope::Recent)).await;
    assert_eq!(stats.drift.queue_backlog, 1);
    assert_eq!(stats.queue_listed.len(), 1);
    assert_eq!(stats.queue_listed[0]["hook"], "event_completed");
    assert_eq!(
        stats.window_events, 0,
        "the event is outside the recent window"
    );
    assert!(entries(ctx).await.is_empty(), "report mode writes nothing");
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_reconcile_queue",
            vec![]
        )
        .await,
        1,
        "report mode does not drain the queue"
    );
    assert_eq!(stored_drift(ctx).await["queue_backlog"], 1);

    let stats = reconcile(ctx, repair(RunScope::Recent)).await;
    assert_eq!(stats.queue_drained, 1);
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, "event_attendance");
    assert_eq!(rows[0].system_reason.as_deref(), Some("reconcile_repair"));
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_reconcile_queue",
            vec![]
        )
        .await,
        0
    );
    assert_eq!(
        reconcile(ctx, report(RunScope::All)).await.drift,
        Drift::default()
    );
}

#[tokio::test]
#[serial]
async fn ac29_report_counts_missing_and_stale_awards_and_repair_writes_them() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rcms-admin@example.test").await;
    let alice = member(ctx, "lb-rcms-alice@example.test").await;
    let bob = member(ctx, "lb-rcms-bob@example.test").await;
    let (event_id, _) = completed_event(ctx, admin.id).await;
    let alice_check_in = checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    assert_eq!(rerun_events(ctx, &[event_id]).await, 1);
    // Bob's check-in arrives without a hook (missing award); Alice's disappears (stale award).
    checked_in_attendee(ctx, event_id, bob.id, admin.id).await;
    exec(
        ctx,
        "DELETE FROM event_check_ins WHERE id = $1",
        vec![alice_check_in.into()],
    )
    .await;

    let stats = reconcile(ctx, report(RunScope::Recent)).await;
    assert_eq!(stats.drift.missing_award, 1);
    assert_eq!(stats.drift.stale_award, 1);
    assert_eq!(entries(ctx).await.len(), 1);

    let stats = reconcile(ctx, repair(RunScope::Recent)).await;
    assert_eq!(stats.rows_written, 2);
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), 3);
    assert!(rows[1..]
        .iter()
        .all(|r| r.system_reason.as_deref() == Some("reconcile_repair")));
    assert_eq!(
        reconcile(ctx, report(RunScope::All)).await.drift,
        Drift::default()
    );
}

#[tokio::test]
#[serial]
async fn ac30_orphaned_awards_are_listed_by_report_and_reversed_by_repair() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rc30-admin@example.test").await;
    let alice = member(ctx, "lb-rc30-alice@example.test").await;
    let (event_id, event_pid) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    assert_eq!(rerun_events(ctx, &[event_id]).await, 1);

    // Delete the event without the deletion hook.
    let tx = ctx.db.begin().await.unwrap();
    events::Model::hard_delete_with_relations_in_tx(&tx, event_id)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let stats = reconcile(ctx, report(RunScope::All)).await;
    assert_eq!(stats.drift.orphaned_award, 1);
    assert_eq!(entries(ctx).await.len(), 1);

    let stats = reconcile(ctx, repair(RunScope::Recent)).await;
    assert_eq!(stats.orphans_reversed, 1);
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].entry_type, "reversal");
    assert_eq!(rows[1].system_reason.as_deref(), Some("event_deleted"));
    assert_eq!(rows[1].event_id, None);
    assert_eq!(rows[1].event_pid, Some(event_pid));
    assert_eq!(
        reconcile(ctx, report(RunScope::All)).await.drift,
        Drift::default()
    );
}

#[tokio::test]
#[serial]
async fn ac31_a_stale_repair_run_is_interrupted_and_a_live_one_makes_the_scheduled_repair_exit_0() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rc31-admin@example.test").await;
    let alice = member(ctx, "lb-rc31-alice@example.test").await;
    let (event_id, _) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    let live = scalar_i64(
        ctx,
        "INSERT INTO contribution_backfill_runs (mode, scope, status, triggered_by)
         VALUES ('repair', 'recent', 'running', 'scheduler') RETURNING id",
        vec![],
    )
    .await;
    let mut vars = task::Vars::default();
    vars.cli.insert("mode".into(), "repair".into());
    vars.cli.insert("scope".into(), "recent".into());
    vars.cli.insert("triggered_by".into(), "scheduler".into());
    run_task::<App>(ctx, Some(&"contributions_reconcile".to_string()), &vars)
        .await
        .expect("a live repair run makes the scheduled repair exit 0");
    assert!(
        entries(ctx).await.is_empty(),
        "the skipped run wrote nothing"
    );
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_backfill_runs",
            vec![]
        )
        .await,
        1
    );

    exec(
        ctx,
        "UPDATE contribution_backfill_runs SET heartbeat_at = now() - interval '11 minutes' WHERE id = $1",
        vec![live.into()],
    )
    .await;
    let stats = reconcile(ctx, repair(RunScope::Recent)).await;
    assert_eq!(stats.rows_written, 1);
    let (status, error): (String, Option<String>) = {
        let row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT status, error FROM contribution_backfill_runs WHERE id = $1",
                [live.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        (
            row.try_get("", "status").unwrap(),
            row.try_get("", "error").unwrap(),
        )
    };
    assert_eq!(status, "interrupted");
    assert_eq!(error.as_deref(), Some("stale heartbeat"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ac49_a_qa_hide_committed_during_a_report_batch_is_not_drift() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rc49-admin@example.test").await;
    let alice = member(ctx, "lb-rc49-alice@example.test").await;
    let (event_id, event_pid) = completed_event(ctx, admin.id).await;
    let (_, question_pid) = question(ctx, event_id, alice.id, false, None).await;
    moderate_question(ctx, &admin, event_pid, question_pid, "answered").await;
    assert_eq!(entries(ctx).await.len(), 1, "the hook awarded the question");

    // The report batch's snapshot is taken by its first statement.
    let snapshot = begin_planning_snapshot(&ctx.db).await.unwrap();
    // A hide commits on another connection while the batch runs (the hook writes the reversal).
    moderate_question(ctx, &admin, event_pid, question_pid, "hidden").await;
    assert_eq!(entries(ctx).await.len(), 2);
    let counts = report_scopes_in_snapshot(&snapshot, &[event_id], &[])
        .await
        .unwrap();
    snapshot.commit().await.unwrap();
    assert_eq!(
        counts,
        (0, 0),
        "one snapshot shows the source and its ledger rows together"
    );

    // Report batches refuse any other isolation.
    let read_committed = ctx.db.begin().await.unwrap();
    assert!(assert_planning_snapshot(&read_committed).await.is_err());
    assert!(report_scopes_in_snapshot(&read_committed, &[event_id], &[])
        .await
        .is_err());
    read_committed.rollback().await.unwrap();
    assert_eq!(
        reconcile(ctx, report(RunScope::All)).await.drift,
        Drift::default()
    );
}

#[tokio::test]
#[serial]
async fn points_mismatches_are_reported_and_never_repaired() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-rcpm-admin@example.test").await;
    let alice = member(ctx, "lb-rcpm-alice@example.test").await;
    let (event_id, _) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    assert_eq!(rerun_events(ctx, &[event_id]).await, 1);
    // A backdated rule version written outside a re-score.
    exec(
        ctx,
        "INSERT INTO contribution_rules (kind, points, enabled, effective_from, created_by, reason)
         VALUES ('event_attendance', 15, TRUE, now() - interval '1 day', $1, 'Backdated for a test')",
        vec![admin.id.into()],
    )
    .await;

    let stats = reconcile(ctx, report(RunScope::All)).await;
    assert_eq!(stats.drift.points_mismatch, 1);
    assert_eq!(stats.drift.missing_award + stats.drift.stale_award, 0);
    assert_eq!(stored_drift(ctx).await["points_mismatch"], 1);

    let stats = reconcile(ctx, repair(RunScope::All)).await;
    assert_eq!(
        stats.rows_written, 0,
        "points are changed only by a re-score"
    );
    assert_eq!(stats.drift.points_mismatch, 1);
    assert_eq!(entries(ctx).await.len(), 1);
    assert_eq!(entries(ctx).await[0].points, 10);
}

#[tokio::test]
#[serial]
async fn ac16_zero_drift_after_a_backfill_unblocks_the_rollout_guard() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    seed_history(ctx, "rc-bf").await;

    let before = reconcile(ctx, report(RunScope::All)).await;
    assert_eq!(
        before.drift.missing_award, 6,
        "the empty ledger misses every award"
    );
    let status = feature_switches::rollout_status(&ctx.db).await.unwrap();
    assert!(status.missing.contains(&"backfill_apply"));

    backfill(ctx, apply_opts()).await;
    let after = reconcile(ctx, report(RunScope::All)).await;
    assert_eq!(after.drift, Drift::default());
    assert_eq!(after.invariants.total(), 0);
    let drift = stored_drift(ctx).await;
    for key in feature_switches::DRIFT_KEYS {
        assert_eq!(drift[key], 0, "{key}");
    }
    let status = feature_switches::rollout_status(&ctx.db).await.unwrap();
    assert!(status.missing.is_empty(), "{:?}", status.missing);
    // A repair after the backfill writes nothing either.
    assert_eq!(reconcile(ctx, repair(RunScope::All)).await.rows_written, 0);
}
