//! `contributions_backfill` (ADR-057, FEAT-004; design 4.9; AC 16, 31, 49 on fixtures): a dry run
//! writes only stats, an apply run writes the rows, `max_batches` and failures resume from the
//! cursor, a rerun writes nothing, a stale run is taken over, source tables stay unchanged.

use event_platform::{
    app::App,
    models::contribution_backfill_runs::{RunStatus, TriggeredBy},
    services::contributions::reconcile::{assert_planning_snapshot, begin_planning_snapshot},
    tasks::contributions_backfill::{run_backfill, BackfillOptions, BackfillSummary},
};
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    services::contributions_reconcile::{
        checked_in_attendee, completed_event, entries, exec, hold_ledger_lock, member,
        moderate_topic, participation, question, scalar_i64, summary, ticket, topic,
    },
    support::create_admin,
};

/// The fixture's ids.
#[derive(Debug, Clone)]
pub(crate) struct History {
    pub admin_id: i64,
    pub alice: i64,
    pub bob: i64,
    pub carol: i64,
    pub events: Vec<(i64, Uuid)>,
    pub topic_id: i64,
}

/// Pre-existing verified activity with an empty ledger (as before the feature shipped):
/// - E1: alice and bob checked in; dave is an approved speaker without a check-in (no-show);
/// - E2: alice checked in; bob's question was answered by the admin;
/// - E3: carol checked in; carol's anonymous question was answered;
/// - alice's topic was accepted by the admin.
///
/// Expected apply rows: attendance alice E1, bob E1, alice E2, carol E3; qa bob E2; topic alice.
pub(crate) async fn seed_history(ctx: &AppContext, tag: &str) -> History {
    let admin = create_admin(ctx, &format!("lb-{tag}-admin@example.test")).await;
    let alice = member(ctx, &format!("lb-{tag}-alice@example.test")).await;
    let bob = member(ctx, &format!("lb-{tag}-bob@example.test")).await;
    let carol = member(ctx, &format!("lb-{tag}-carol@example.test")).await;
    let dave = member(ctx, &format!("lb-{tag}-dave@example.test")).await;
    let e1 = completed_event(ctx, admin.id).await;
    let e2 = completed_event(ctx, admin.id).await;
    let e3 = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, e1.0, alice.id, admin.id).await;
    checked_in_attendee(ctx, e1.0, bob.id, admin.id).await;
    // A ticket makes the door check-in reachable, so no check-in means no-show.
    let dave_part = participation(ctx, e1.0, dave.id, "speaker", "approved").await;
    ticket(ctx, dave_part).await;
    checked_in_attendee(ctx, e2.0, alice.id, admin.id).await;
    question(ctx, e2.0, bob.id, false, Some(admin.id)).await;
    checked_in_attendee(ctx, e3.0, carol.id, admin.id).await;
    question(ctx, e3.0, carol.id, true, Some(admin.id)).await;
    let (topic_id, topic_pid) = topic(ctx, alice.id, "open").await;
    moderate_topic(ctx, &admin, topic_pid, "accepted_for_cfp")
        .await
        .expect("accept topic");
    wipe_ledger(ctx).await;
    History {
        admin_id: admin.id,
        alice: alice.id,
        bob: bob.id,
        carol: carol.id,
        events: vec![e1, e2, e3],
        topic_id,
    }
}

/// Remove every ledger row and reset the counters (the moderation hook above wrote one).
pub(crate) async fn wipe_ledger(ctx: &AppContext) {
    exec(ctx, "DELETE FROM contribution_entries", vec![]).await;
    exec(ctx, "DELETE FROM contribution_reconcile_queue", vec![]).await;
    exec(
        ctx,
        "UPDATE contribution_ledger_state SET revision = 0, public_revision = 0 WHERE id = 1",
        vec![],
    )
    .await;
}

pub(crate) fn apply_opts() -> BackfillOptions {
    BackfillOptions {
        dry_run: false,
        ..BackfillOptions::default()
    }
}

pub(crate) async fn backfill(ctx: &AppContext, opts: BackfillOptions) -> BackfillSummary {
    run_backfill(ctx, opts).await.expect("backfill succeeds")
}

/// A fingerprint of the source tables the backfill reads.
async fn source_fingerprint(ctx: &AppContext) -> String {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT md5(concat_ws('|',
               (SELECT string_agg(id || ':' || status || ':' || updated_at, ',' ORDER BY id) FROM events),
               (SELECT string_agg(id || ':' || checked_in_at, ',' ORDER BY id) FROM event_check_ins),
               (SELECT string_agg(id || ':' || status, ',' ORDER BY id) FROM event_participations),
               (SELECT string_agg(id || ':' || status || ':' || coalesce(answered_by, 0), ',' ORDER BY id) FROM event_questions),
               (SELECT string_agg(id || ':' || status || ':' || updated_at, ',' ORDER BY id) FROM community_topic_requests)
             )) AS f",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "f")
        .unwrap()
}

async fn run_row(
    ctx: &AppContext,
    id: i64,
) -> (
    String,
    String,
    Option<i64>,
    serde_json::Value,
    Option<String>,
) {
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT status, mode, resumed_from_run_id, cursor, error FROM contribution_backfill_runs WHERE id = $1",
            [id.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    (
        row.try_get("", "status").unwrap(),
        row.try_get("", "mode").unwrap(),
        row.try_get("", "resumed_from_run_id").unwrap(),
        row.try_get("", "cursor").unwrap(),
        row.try_get("", "error").unwrap(),
    )
}

fn sorted(mut rows: Vec<(i64, String, String, i32)>) -> Vec<(i64, String, String, i32)> {
    rows.sort();
    rows
}

fn expected(h: &History) -> Vec<(i64, String, String, i32)> {
    sorted(vec![
        (h.alice, "event_attendance".into(), "award".into(), 10),
        (h.alice, "event_attendance".into(), "award".into(), 10),
        (h.alice, "topic_proposal".into(), "award".into(), 5),
        (h.bob, "event_attendance".into(), "award".into(), 10),
        (h.bob, "qa_question".into(), "award".into(), 2),
        (h.carol, "event_attendance".into(), "award".into(), 10),
    ])
}

#[tokio::test]
#[serial]
async fn ac16_a_dry_run_writes_only_stats_and_reports_skips_by_reason() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let h = seed_history(ctx, "bf-dry").await;
    let before = source_fingerprint(ctx).await;

    let out = backfill(ctx, BackfillOptions::default()).await;

    assert_eq!(out.status, RunStatus::Completed);
    assert!(
        entries(ctx).await.is_empty(),
        "a dry run writes no ledger rows"
    );
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT revision FROM contribution_ledger_state",
            vec![]
        )
        .await,
        0
    );
    let (status, mode, _, _, _) = run_row(ctx, out.run.id).await;
    assert_eq!((status.as_str(), mode.as_str()), ("completed", "dry_run"));
    let stats: serde_json::Value = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT stats FROM contribution_backfill_runs WHERE id = $1",
            [out.run.id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "stats")
        .unwrap();
    assert_eq!(
        stats["kinds"]["event_attendance"]["would_award"]["count"],
        4
    );
    assert_eq!(
        stats["kinds"]["event_attendance"]["would_award"]["points"],
        40
    );
    assert_eq!(stats["kinds"]["qa_question"]["would_award"]["count"], 1);
    assert_eq!(stats["kinds"]["topic_proposal"]["would_award"]["count"], 1);
    assert_eq!(stats["skipped"]["anonymous_question"], 1);
    assert_eq!(stats["skipped"]["speaker_no_show"], 1);
    assert_eq!(stats["members_affected"], 3);
    assert_eq!(stats["events_planned"], 3);
    assert_eq!(stats["topics_planned"], 1);
    assert!(stats["kinds"]["event_attendance"].get("awarded").is_none());
    assert_eq!(source_fingerprint(ctx).await, before);
    let _ = h;
}

#[tokio::test]
#[serial]
async fn ac16_apply_writes_the_rows_and_a_rerun_writes_nothing() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let h = seed_history(ctx, "bf-apply").await;
    let before = source_fingerprint(ctx).await;

    let first = backfill(ctx, apply_opts()).await;
    assert_eq!(first.status, RunStatus::Completed);
    let rows = entries(ctx).await;
    assert_eq!(sorted(summary(&rows)), expected(&h));
    assert!(rows.iter().all(|r| r.origin == "backfill"
        && r.system_reason.as_deref() == Some("backfill")
        && r.backfill_run_id == Some(first.run.id)));
    assert_eq!(first.stats.rows_written, 6);
    assert_eq!(
        first.stats.to_json()["kinds"]["event_attendance"]["awarded"]["count"],
        4
    );
    // Real contribution times: attendance at the check-in time.
    let check_in_times = scalar_i64(
        ctx,
        "SELECT COUNT(*)::bigint FROM contribution_entries e
           JOIN event_check_ins c ON c.id = e.source_id AND e.source_type = 'event_check_in'
          WHERE e.contributed_at = c.checked_in_at",
        vec![],
    )
    .await;
    assert_eq!(check_in_times, 4);

    // The newest apply run completed, so a rerun starts over and writes zero rows.
    let second = backfill(ctx, apply_opts()).await;
    assert_eq!(second.status, RunStatus::Completed);
    assert!(second.run.resumed_from_run_id.is_none());
    assert_eq!(second.stats.rows_written, 0);
    assert_eq!(entries(ctx).await.len(), 6);
    assert_eq!(
        source_fingerprint(ctx).await,
        before,
        "source tables unchanged"
    );

    // The registered task runs too (default dry run).
    assert!(run_task::<App>(
        ctx,
        Some(&"contributions_backfill".to_string()),
        &task::Vars::default()
    )
    .await
    .is_ok());
}

#[tokio::test]
#[serial]
async fn ac31_max_batches_interrupts_and_the_next_apply_resumes_from_the_cursor() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let h = seed_history(ctx, "bf-max").await;
    let opts = BackfillOptions {
        batch_size: 1,
        max_batches: Some(1),
        ..apply_opts()
    };

    let first = backfill(ctx, opts).await;
    assert_eq!(first.status, RunStatus::Interrupted);
    let (status, _, _, cursor, _) = run_row(ctx, first.run.id).await;
    assert_eq!(status, "interrupted");
    assert_eq!(cursor["phase"], "events");
    assert_eq!(cursor["event_id"], h.events[0].0);
    assert_eq!(
        sorted(summary(&entries(ctx).await)),
        sorted(vec![
            (h.alice, "event_attendance".into(), "award".into(), 10),
            (h.bob, "event_attendance".into(), "award".into(), 10),
        ])
    );

    let second = backfill(
        ctx,
        BackfillOptions {
            batch_size: 1,
            ..apply_opts()
        },
    )
    .await;
    assert_eq!(second.status, RunStatus::Completed);
    assert_eq!(second.run.resumed_from_run_id, Some(first.run.id));
    assert_eq!(second.stats.rows_written, 4, "E1 is not planned again");
    assert_eq!(sorted(summary(&entries(ctx).await)), expected(&h));
}

#[tokio::test]
#[serial]
async fn ac31_a_failed_run_is_marked_failed_and_a_rerun_resumes_from_its_cursor() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let h = seed_history(ctx, "bf-fail").await;
    let one = BackfillOptions {
        batch_size: 1,
        max_batches: Some(1),
        ..apply_opts()
    };
    let first = backfill(ctx, one).await;
    assert_eq!(first.status, RunStatus::Interrupted);

    // The next batch (E2) cannot take the ledger lock: the run fails after `lock_timeout`.
    let holder = hold_ledger_lock(ctx).await;
    let failed = run_backfill(
        ctx,
        BackfillOptions {
            batch_size: 1,
            ..apply_opts()
        },
    )
    .await;
    holder.rollback().await.unwrap();
    assert!(failed.is_err());
    let failed_id = scalar_i64(
        ctx,
        "SELECT id FROM contribution_backfill_runs WHERE status = 'failed'",
        vec![],
    )
    .await;
    let (status, _, resumed_from, cursor, error) = run_row(ctx, failed_id).await;
    assert_eq!(status, "failed");
    assert_eq!(resumed_from, Some(first.run.id));
    assert_eq!(
        cursor["event_id"], h.events[0].0,
        "the cursor of the last committed batch"
    );
    let error = error.expect("error stored");
    assert!(!error.is_empty() && error.chars().count() <= 2_000);
    assert_eq!(entries(ctx).await.len(), 2);

    // The task path exits non-zero as well while the lock is held.
    let holder = hold_ledger_lock(ctx).await;
    let mut vars = task::Vars::default();
    vars.cli.insert("dry_run".into(), "false".into());
    vars.cli.insert("batch_size".into(), "1".into());
    let task_result =
        run_task::<App>(ctx, Some(&"contributions_backfill".to_string()), &vars).await;
    holder.rollback().await.unwrap();
    assert!(task_result.is_err());

    let last = backfill(ctx, apply_opts()).await;
    assert_eq!(last.status, RunStatus::Completed);
    let newest_failed = scalar_i64(
        ctx,
        "SELECT max(id) FROM contribution_backfill_runs WHERE status = 'failed'",
        vec![],
    )
    .await;
    assert_eq!(last.run.resumed_from_run_id, Some(newest_failed));
    assert_eq!(sorted(summary(&entries(ctx).await)), expected(&h));
}

#[tokio::test]
#[serial]
async fn ac31_a_stale_running_run_is_taken_over_and_a_live_one_blocks_the_cli() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let h = seed_history(ctx, "bf-stale").await;

    // A live apply run (fresh heartbeat): the CLI apply refuses and writes nothing.
    let live = scalar_i64(
        ctx,
        "INSERT INTO contribution_backfill_runs (mode, scope, status, triggered_by)
         VALUES ('apply', 'all', 'running', 'cli') RETURNING id",
        vec![],
    )
    .await;
    let refused = run_backfill(ctx, apply_opts()).await.unwrap_err();
    assert!(refused
        .to_string()
        .contains("another apply run is in progress"));
    assert!(entries(ctx).await.is_empty());
    // A dry run is never blocked by an apply run.
    assert_eq!(
        backfill(ctx, BackfillOptions::default()).await.status,
        RunStatus::Completed
    );

    // The same run, now with an 11-minute-old heartbeat and a cursor after E1.
    exec(
        ctx,
        "UPDATE contribution_backfill_runs
            SET heartbeat_at = now() - interval '11 minutes', cursor = jsonb_build_object('phase', 'events', 'event_id', $2::bigint)
          WHERE id = $1",
        vec![live.into(), h.events[0].0.into()],
    )
    .await;
    let out = backfill(
        ctx,
        BackfillOptions {
            triggered_by: TriggeredBy::Cli,
            ..apply_opts()
        },
    )
    .await;
    let (status, _, _, _, error) = run_row(ctx, live).await;
    assert_eq!(status, "interrupted");
    assert_eq!(error.as_deref(), Some("stale heartbeat"));
    assert_eq!(out.run.resumed_from_run_id, Some(live));
    assert_eq!(
        sorted(summary(&entries(ctx).await)),
        sorted(vec![
            (h.alice, "event_attendance".into(), "award".into(), 10),
            (h.alice, "topic_proposal".into(), "award".into(), 5),
            (h.bob, "qa_question".into(), "award".into(), 2),
            (h.carol, "event_attendance".into(), "award".into(), 10),
        ])
    );
    let _ = (h.admin_id, h.topic_id);
}

#[tokio::test]
#[serial]
async fn ac49_planning_snapshots_are_repeatable_read_read_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let tx = begin_planning_snapshot(&ctx.db).await.expect("snapshot");
    tx.commit().await.unwrap();
    let read_committed = ctx.db.begin().await.unwrap();
    assert!(assert_planning_snapshot(&read_committed).await.is_err());
    read_committed.rollback().await.unwrap();
}
