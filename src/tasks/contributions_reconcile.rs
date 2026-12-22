//! `contributions_reconcile` (ADR-056; design 4.9; FR-PTS-32): the consistency task.
//!
//! Order of work: (1) the repair queue, (2) the orphan sweep, (3) the window of recent (or all)
//! events and topics, (4) the ledger invariants. Report mode reads every batch in one
//! `REPEATABLE READ READ ONLY` transaction and never writes ledger rows; repair mode fixes
//! entitlement drift with `system_reason = reconcile_repair`. Points mismatches are only
//! reported: changing points needs a deliberate re-score. Repair runs are never resumed.
//!
//! The run's `stats.drift` holds exactly the integer keys the rollout guard reads
//! (`services::feature_switches::DRIFT_KEYS`).

use loco_rs::prelude::*;
use sea_orm::{DatabaseConnection, DatabaseTransaction, DbBackend, Statement};
use serde::Serialize;
use serde_json::{json, Value as Json};
use uuid::Uuid;

use super::contributions_backfill::{parse_batch_size, parse_triggered_by, DEFAULT_BATCH_SIZE};
use crate::{
    errors::AppError,
    models::{
        contribution_backfill_runs::{
            Model as RunModel, RunMode, RunScope, RunStatus, StartRunError, TriggeredBy,
        },
        contribution_entries::NewEntry,
        contribution_ledger_state,
    },
    services::{
        begin_locking_tx,
        contributions::{
            locks::EventLocks,
            queue, realtime,
            reconcile::{self, ApplyOptions, Plan},
            rules::RuleTimeline,
            ContributionChangeSet, EntryType, Origin, SystemReason,
        },
    },
    settings::AppSettings,
};

pub struct ContributionsReconcile;

/// Orphaned awards reversed per repair transaction.
const ORPHAN_BATCH: u64 = 200;
/// Queue markers listed in a report.
const QUEUE_LIST_LIMIT: u64 = 50;

/// Parsed task variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileOptions {
    pub repair: bool,
    pub scope: RunScope,
    pub batch_size: u64,
    pub triggered_by: TriggeredBy,
}

impl Default for ReconcileOptions {
    fn default() -> Self {
        Self {
            repair: false,
            scope: RunScope::Recent,
            batch_size: DEFAULT_BATCH_SIZE,
            triggered_by: TriggeredBy::Cli,
        }
    }
}

impl ReconcileOptions {
    /// Read `mode`, `scope`, `batch_size` and `triggered_by`.
    ///
    /// # Errors
    /// A message naming the variable and its accepted values.
    pub fn from_vars(vars: &task::Vars) -> std::result::Result<Self, String> {
        let mut opts = Self::default();
        if let Ok(raw) = vars.cli_arg("mode") {
            opts.repair = match raw.trim().to_ascii_lowercase().as_str() {
                "report" => false,
                "repair" => true,
                other => {
                    return Err(format!(
                        "mode:{other} is invalid; accepted values: report, repair"
                    ))
                }
            };
        }
        if let Ok(raw) = vars.cli_arg("scope") {
            opts.scope = match raw.trim().to_ascii_lowercase().as_str() {
                "recent" => RunScope::Recent,
                "all" => RunScope::All,
                other => {
                    return Err(format!(
                        "scope:{other} is invalid; accepted values: recent, all"
                    ))
                }
            };
        }
        if let Ok(raw) = vars.cli_arg("batch_size") {
            opts.batch_size = parse_batch_size(raw)?;
        }
        if let Ok(raw) = vars.cli_arg("triggered_by") {
            opts.triggered_by = parse_triggered_by(raw)?;
        }
        Ok(opts)
    }

    const fn mode(self) -> RunMode {
        if self.repair {
            RunMode::Repair
        } else {
            RunMode::Report
        }
    }
}

/// The six drift counters (`stats.drift`). In report mode they count what is wrong; in repair
/// mode what the run found and fixed (points mismatches and invariants are never fixed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Drift {
    pub queue_backlog: i64,
    pub missing_award: i64,
    pub stale_award: i64,
    pub orphaned_award: i64,
    pub points_mismatch: i64,
    pub invariant_violations: i64,
}

impl Drift {
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.queue_backlog == 0
            && self.missing_award == 0
            && self.stale_award == 0
            && self.orphaned_award == 0
            && self.points_mismatch == 0
            && self.invariant_violations == 0
    }
}

/// The individual invariant checks of design 4.9 step 4.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Invariants {
    pub reversal_points: i64,
    pub duplicate_active_source: i64,
    pub duplicate_presence_tier: i64,
    pub revision_mismatch: i64,
}

impl Invariants {
    #[must_use]
    pub const fn total(&self) -> i64 {
        self.reversal_points
            + self.duplicate_active_source
            + self.duplicate_presence_tier
            + self.revision_mismatch
    }
}

/// Run statistics.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReconcileStats {
    pub mode: &'static str,
    pub scope: &'static str,
    pub drift: Drift,
    pub queue_drained: i64,
    pub queue_listed: Vec<Json>,
    pub orphans_reversed: i64,
    pub window_events: i64,
    pub window_topics: i64,
    pub rows_written: i64,
    pub invariants: Invariants,
    pub failed_scopes: Vec<String>,
}

/// The result of a run.
#[derive(Debug, Clone)]
pub enum ReconcileOutcome {
    /// A live run of the same mode exists (scheduled repair): nothing was done.
    Skipped,
    Finished {
        run: Box<RunModel>,
        status: RunStatus,
        stats: Box<ReconcileStats>,
    },
}

fn count_rows(plan: &Plan) -> (i64, i64) {
    let reversals = plan
        .rows
        .iter()
        .filter(|r| r.entry_type == EntryType::Reversal)
        .count();
    let awards = plan.rows.len() - reversals;
    (awards as i64, reversals as i64)
}

/// Re-plan and apply the given events and topics in `tx` (READ COMMITTED) with
/// `system_reason = reconcile_repair`: event locks first (deleted events are dropped), then the
/// ledger lock, then the plan. Shared by the queue drain and the window repair.
///
/// # Errors
/// A database error, including `55P03` after the transaction's `lock_timeout`.
pub async fn repair_scopes_in_tx(
    tx: &DatabaseTransaction,
    event_ids: &[i64],
    topic_ids: &[i64],
) -> std::result::Result<(ContributionChangeSet, (i64, i64)), AppError> {
    let locks = EventLocks::key_share(tx, event_ids).await?;
    let dropped: Vec<i64> = event_ids
        .iter()
        .copied()
        .filter(|id| !locks.contains(*id))
        .collect();
    if !dropped.is_empty() {
        tracing::info!(
            ?dropped,
            "contributions_reconcile dropped events deleted before their lock"
        );
    }
    contribution_ledger_state::Model::lock_for_write(tx, &locks).await?;
    let timeline = RuleTimeline::load(tx).await?;
    let mut plan = reconcile::plan_events(tx, &locks.ids(), &timeline).await?;
    if !topic_ids.is_empty() {
        plan.extend(reconcile::plan_topics(tx, topic_ids, &timeline).await?);
    }
    let counts = count_rows(&plan);
    let changes = reconcile::apply(tx, &locks, &plan, ApplyOptions::repair()).await?;
    Ok((changes, counts))
}

/// Plan events and topics in a `REPEATABLE READ READ ONLY` snapshot and count the rows a repair
/// would write: `(missing awards, stale awards)`.
///
/// # Errors
/// A database error.
pub async fn report_scopes(
    db: &DatabaseConnection,
    event_ids: &[i64],
    topic_ids: &[i64],
) -> std::result::Result<(i64, i64), AppError> {
    let tx = reconcile::begin_planning_snapshot(db).await?;
    let counts = report_scopes_in_snapshot(&tx, event_ids, topic_ids).await?;
    tx.commit().await?;
    Ok(counts)
}

/// [`report_scopes`] inside a snapshot the caller opened with
/// `reconcile::begin_planning_snapshot`.
///
/// # Errors
/// `AppError::Internal` outside `REPEATABLE READ READ ONLY`; a database error.
pub async fn report_scopes_in_snapshot(
    tx: &DatabaseTransaction,
    event_ids: &[i64],
    topic_ids: &[i64],
) -> std::result::Result<(i64, i64), AppError> {
    reconcile::assert_planning_snapshot(tx).await?;
    let timeline = RuleTimeline::load(tx).await?;
    let mut plan = reconcile::plan_events(tx, event_ids, &timeline).await?;
    if !topic_ids.is_empty() {
        plan.extend(reconcile::plan_topics(tx, topic_ids, &timeline).await?);
    }
    Ok(count_rows(&plan))
}

/// Ledger invariants plus active automatic awards whose points differ from the enabled rule in
/// force at their `contributed_at`.
async fn check_invariants<C: ConnectionTrait>(
    db: &C,
) -> std::result::Result<(Invariants, i64), AppError> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "WITH active AS (
               SELECT e.* FROM contribution_entries e
                WHERE e.entry_type = 'award'
                  AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
             )
             SELECT
               (SELECT COUNT(*) FROM contribution_entries r
                  JOIN contribution_entries t ON t.id = r.reverses_entry_id
                 WHERE r.points <> -t.points)::bigint AS reversal_points,
               (SELECT COUNT(*) FROM (
                  SELECT 1 FROM active WHERE source_type IS NOT NULL
                   GROUP BY source_type, source_id, kind HAVING COUNT(*) > 1) d)::bigint
                 AS duplicate_active_source,
               (SELECT COUNT(*) FROM (
                  SELECT 1 FROM active
                   WHERE kind IN ('speaker_talk', 'co_speaker_talk', 'event_attendance')
                     AND event_pid IS NOT NULL
                   GROUP BY member_user_id, event_pid HAVING COUNT(*) > 1) d)::bigint
                 AS duplicate_presence_tier,
               (SELECT CASE WHEN s.revision = COALESCE((SELECT MAX(revision) FROM contribution_entries), 0)
                            THEN 0 ELSE 1 END
                  FROM contribution_ledger_state s WHERE s.id = 1)::bigint AS revision_mismatch,
               (SELECT COUNT(*) FROM active a
                  JOIN LATERAL (
                    SELECT r.points, r.enabled FROM contribution_rules r
                     WHERE r.kind = a.kind AND r.effective_from <= a.contributed_at
                     ORDER BY r.effective_from DESC LIMIT 1) rule ON TRUE
                 WHERE a.source_type IS NOT NULL AND rule.enabled
                   AND rule.points IS NOT NULL AND rule.points <> a.points)::bigint
                 AS points_mismatch",
        ))
        .await?
        .ok_or_else(|| AppError::Internal("invariant query returned no row".into()))?;
    let invariants = Invariants {
        reversal_points: row.try_get("", "reversal_points")?,
        duplicate_active_source: row.try_get("", "duplicate_active_source")?,
        duplicate_presence_tier: row.try_get("", "duplicate_presence_tier")?,
        revision_mismatch: row
            .try_get::<Option<i64>>("", "revision_mismatch")?
            .unwrap_or(1),
    };
    let points_mismatch: i64 = row.try_get("", "points_mismatch")?;
    Ok((invariants, points_mismatch))
}

/// Event ids and pids, and topic ids, of the window (design 4.9 step 3).
async fn window(
    db: &DatabaseConnection,
    scope: RunScope,
    recent_days: u32,
) -> std::result::Result<(Vec<(i64, Uuid)>, Vec<i64>), AppError> {
    let (event_sql, topic_sql) = match scope {
        RunScope::All => (
            "SELECT id, pid FROM events WHERE status = 'completed' ORDER BY id",
            "SELECT id FROM community_topic_requests ORDER BY id",
        ),
        RunScope::Recent => (
            "SELECT id, pid FROM events
              WHERE status = 'completed'
                AND COALESCE(completed_at, ends_at) >= now() - make_interval(days => $1)
              ORDER BY id",
            "SELECT DISTINCT t.id FROM community_topic_requests t
               JOIN admin_audit_logs a ON a.target_pid = t.pid
              WHERE a.action = 'topic_request.moderated'
                AND a.created_at >= now() - make_interval(days => $1)
              ORDER BY t.id",
        ),
    };
    let values: Vec<sea_orm::Value> = match scope {
        RunScope::All => Vec::new(),
        RunScope::Recent => vec![i32::try_from(recent_days).unwrap_or(30).into()],
    };
    let events = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            event_sql,
            values.clone(),
        ))
        .await?
        .iter()
        .map(|r| Ok((r.try_get("", "id")?, r.try_get("", "pid")?)))
        .collect::<std::result::Result<Vec<_>, DbErr>>()?;
    let topics = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            topic_sql,
            values,
        ))
        .await?
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<std::result::Result<Vec<_>, DbErr>>()?;
    Ok((events, topics))
}

async fn heartbeat(ctx: &AppContext, run: &RunModel, phase: &str, stats: &ReconcileStats) {
    let stats_json = serde_json::to_value(stats).unwrap_or_else(|_| json!({}));
    if let Err(err) = run
        .heartbeat_with_cursor(&ctx.db, &json!({ "phase": phase }), &stats_json)
        .await
    {
        tracing::warn!(error = %err, "contributions_reconcile heartbeat failed");
    }
}

/// Repair: drain the queue until it is empty. A failed batch rolls back, so its markers stay
/// queued for the next run, and the drain stops.
async fn drain_queue(ctx: &AppContext, opts: ReconcileOptions, stats: &mut ReconcileStats) {
    stats.drift.queue_backlog = queue::backlog(&ctx.db).await.unwrap_or(0);
    loop {
        let result: std::result::Result<Option<(ContributionChangeSet, usize)>, AppError> = async {
            let tx = begin_locking_tx(&ctx.db).await?;
            let scopes = queue::drain_batch(&tx, opts.batch_size).await?;
            if scopes.is_empty() {
                tx.rollback().await?;
                return Ok(None);
            }
            let mut events = Vec::new();
            let mut topics = Vec::new();
            for scope in &scopes {
                match scope {
                    queue::ReconcileScope::Event(id) => events.push(*id),
                    queue::ReconcileScope::Topic(id) => topics.push(*id),
                }
            }
            let (changes, (awards, reversals)) = repair_scopes_in_tx(&tx, &events, &topics).await?;
            tx.commit().await?;
            stats.drift.missing_award += awards;
            stats.drift.stale_award += reversals;
            Ok(Some((changes, scopes.len())))
        }
        .await;
        match result {
            Ok(None) => break,
            Ok(Some((changes, scopes))) => {
                stats.queue_drained += scopes as i64;
                stats.rows_written += changes.rows_written as i64;
                realtime::publish_changes(ctx, &changes);
            }
            Err(err) => {
                tracing::error!(error = %err, "contributions_reconcile queue batch failed");
                stats.failed_scopes.push(format!("queue: {err}"));
                break;
            }
        }
    }
}

/// Repair: reverse orphaned sourced awards with `event_deleted`. Their `event_id` is NULL, so
/// they need no event lock.
async fn sweep_orphans(ctx: &AppContext, stats: &mut ReconcileStats) {
    loop {
        let result: std::result::Result<ContributionChangeSet, AppError> = async {
            let tx = begin_locking_tx(&ctx.db).await?;
            contribution_ledger_state::Model::lock_for_write(&tx, &EventLocks::default()).await?;
            let orphans = reconcile::orphan_awards(&tx, ORPHAN_BATCH).await?;
            if orphans.is_empty() {
                tx.rollback().await?;
                return Ok(ContributionChangeSet::default());
            }
            let rows = orphans
                .iter()
                .map(|row| {
                    NewEntry::reversal_of(row, Origin::System, Some(SystemReason::EventDeleted))
                })
                .collect::<std::result::Result<Vec<_>, DbErr>>()?;
            let changes = reconcile::insert_rows(&tx, &rows).await?;
            tx.commit().await?;
            Ok(changes)
        }
        .await;
        match result {
            Ok(changes) if changes.is_empty() => break,
            Ok(changes) => {
                stats.drift.orphaned_award += changes.rows_written as i64;
                stats.orphans_reversed += changes.rows_written as i64;
                stats.rows_written += changes.rows_written as i64;
                realtime::publish_changes(ctx, &changes);
            }
            Err(err) => {
                tracing::error!(error = %err, "contributions_reconcile orphan sweep failed");
                stats.failed_scopes.push(format!("orphans: {err}"));
                break;
            }
        }
    }
}

/// Run the consistency task (design 4.9).
///
/// # Errors
/// A database error outside a batch; a failed run after it was marked `failed`.
pub async fn run_reconcile(
    ctx: &AppContext,
    opts: ReconcileOptions,
) -> std::result::Result<ReconcileOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let recent_days = settings.contributions.reconcile_recent_days;
    let mode = opts.mode();
    let run = match RunModel::start_run(&ctx.db, mode, opts.scope, opts.triggered_by, false).await {
        Ok(s) => s.run,
        Err(StartRunError::AnotherRunInProgress) => {
            tracing::info!(
                mode = mode.as_str(),
                "contributions_reconcile: another run of this mode is in progress; skipping"
            );
            return Ok(ReconcileOutcome::Skipped);
        }
        Err(StartRunError::Db(err)) => return Err(err),
    };
    let mut stats = ReconcileStats {
        mode: mode.as_str(),
        scope: opts.scope.as_str(),
        ..ReconcileStats::default()
    };
    match execute(ctx, opts, recent_days, &run, &mut stats).await {
        Ok(()) => {}
        Err(err) => {
            stats.failed_scopes.push(err.to_string());
        }
    }
    heartbeat(ctx, &run, "done", &stats).await;
    let status = if stats.failed_scopes.is_empty() {
        RunStatus::Completed
    } else {
        RunStatus::Failed
    };
    let error = (!stats.failed_scopes.is_empty()).then(|| stats.failed_scopes.join("; "));
    run.finish(&ctx.db, status, error.as_deref()).await?;
    if stats.drift.is_clean() {
        tracing::info!(run_pid = %run.pid, mode = mode.as_str(), scope = opts.scope.as_str(), "contributions_reconcile found no drift");
    } else {
        tracing::warn!(
            run_pid = %run.pid,
            mode = mode.as_str(),
            scope = opts.scope.as_str(),
            drift = ?stats.drift,
            "contributions_reconcile found drift"
        );
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&stats).unwrap_or_default()
    );
    if status == RunStatus::Failed {
        return Err(AppError::Internal(format!(
            "contributions_reconcile failed: {}",
            error.unwrap_or_default()
        )));
    }
    Ok(ReconcileOutcome::Finished {
        run: Box::new(run),
        status,
        stats: Box::new(stats),
    })
}

async fn execute(
    ctx: &AppContext,
    opts: ReconcileOptions,
    recent_days: u32,
    run: &RunModel,
    stats: &mut ReconcileStats,
) -> std::result::Result<(), AppError> {
    let batch = usize::try_from(opts.batch_size).unwrap_or(50);

    // 1. Queue.
    if opts.repair {
        drain_queue(ctx, opts, stats).await;
    } else {
        let tx = reconcile::begin_planning_snapshot(&ctx.db).await?;
        stats.drift.queue_backlog = queue::backlog(&tx).await?;
        let listed = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT scope_type, scope_id, hook, error_code FROM contribution_reconcile_queue
                  ORDER BY id LIMIT $1",
                [i64::try_from(QUEUE_LIST_LIMIT).unwrap_or(50).into()],
            ))
            .await?;
        for r in listed {
            stats.queue_listed.push(json!({
                "scope_type": r.try_get::<String>("", "scope_type")?,
                "scope_id": r.try_get::<i64>("", "scope_id")?,
                "hook": r.try_get::<String>("", "hook")?,
                "error_code": r.try_get::<Option<String>>("", "error_code")?,
            }));
        }
        tx.commit().await?;
    }
    heartbeat(ctx, run, "queue", stats).await;

    // 2. Orphan sweep.
    if opts.repair {
        sweep_orphans(ctx, stats).await;
    } else {
        let tx = reconcile::begin_planning_snapshot(&ctx.db).await?;
        stats.drift.orphaned_award = reconcile::orphan_award_count(&tx).await?;
        tx.commit().await?;
    }
    heartbeat(ctx, run, "orphans", stats).await;

    // 3. Window.
    let (events, topics) = window(&ctx.db, opts.scope, recent_days).await?;
    stats.window_events = events.len() as i64;
    stats.window_topics = topics.len() as i64;
    for chunk in events.chunks(batch) {
        let ids: Vec<i64> = chunk.iter().map(|(id, _)| *id).collect();
        if opts.repair {
            let result: std::result::Result<ContributionChangeSet, AppError> = async {
                let tx = begin_locking_tx(&ctx.db).await?;
                let (changes, (awards, reversals)) = repair_scopes_in_tx(&tx, &ids, &[]).await?;
                tx.commit().await?;
                stats.drift.missing_award += awards;
                stats.drift.stale_award += reversals;
                Ok(changes)
            }
            .await;
            match result {
                Ok(changes) => {
                    stats.rows_written += changes.rows_written as i64;
                    realtime::publish_changes(ctx, &changes);
                }
                Err(err) => {
                    tracing::error!(error = %err, "contributions_reconcile window batch failed");
                    for (_, pid) in chunk {
                        stats.failed_scopes.push(format!("event:{pid}"));
                    }
                }
            }
        } else {
            let (awards, reversals) = report_scopes(&ctx.db, &ids, &[]).await?;
            stats.drift.missing_award += awards;
            stats.drift.stale_award += reversals;
        }
        heartbeat(ctx, run, "window", stats).await;
    }
    for chunk in topics.chunks(batch) {
        if opts.repair {
            let result: std::result::Result<ContributionChangeSet, AppError> = async {
                let tx = begin_locking_tx(&ctx.db).await?;
                let (changes, (awards, reversals)) = repair_scopes_in_tx(&tx, &[], chunk).await?;
                tx.commit().await?;
                stats.drift.missing_award += awards;
                stats.drift.stale_award += reversals;
                Ok(changes)
            }
            .await;
            match result {
                Ok(changes) => {
                    stats.rows_written += changes.rows_written as i64;
                    realtime::publish_changes(ctx, &changes);
                }
                Err(err) => {
                    tracing::error!(error = %err, "contributions_reconcile topic batch failed");
                    for id in chunk {
                        stats.failed_scopes.push(format!("topic:{id}"));
                    }
                }
            }
        } else {
            let (awards, reversals) = report_scopes(&ctx.db, &[], chunk).await?;
            stats.drift.missing_award += awards;
            stats.drift.stale_award += reversals;
        }
        heartbeat(ctx, run, "window", stats).await;
    }

    // 4. Invariants and points mismatches (reported only).
    let tx = reconcile::begin_planning_snapshot(&ctx.db).await?;
    let (invariants, points_mismatch) = check_invariants(&tx).await?;
    tx.commit().await?;
    stats.invariants = invariants;
    stats.drift.invariant_violations = invariants.total();
    stats.drift.points_mismatch = points_mismatch;
    Ok(())
}

#[async_trait]
impl Task for ContributionsReconcile {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "contributions_reconcile".to_string(),
            detail:
                "Contribution ledger consistency: drain the repair queue, sweep orphaned \
                     awards, plan recent (or all) events and topics, and check the ledger \
                     invariants. Report mode never writes ledger rows; repair mode fixes \
                     entitlement drift. Points mismatches are only reported.
Usage:
cargo loco task contributions_reconcile [mode:report|repair] [scope:recent|all] [batch_size:1..200]"
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let opts = ReconcileOptions::from_vars(vars).map_err(|e| Error::string(&e))?;
        match run_reconcile(app_context, opts).await {
            Ok(_) => Ok(()),
            Err(err) => {
                eprintln!("contributions_reconcile failed: {err}");
                Err(Error::string(&err.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vars_parse_with_defaults() {
        let opts = ReconcileOptions::from_vars(&task::Vars::default()).unwrap();
        assert_eq!(opts, ReconcileOptions::default());
        assert_eq!(opts.mode(), RunMode::Report);
        let mut vars = task::Vars::default();
        vars.cli.insert("mode".into(), "repair".into());
        vars.cli.insert("scope".into(), "all".into());
        let opts = ReconcileOptions::from_vars(&vars).unwrap();
        assert_eq!(opts.mode(), RunMode::Repair);
        assert_eq!(opts.scope, RunScope::All);
        for (key, value) in [("mode", "fix"), ("scope", "week"), ("batch_size", "500")] {
            let mut vars = task::Vars::default();
            vars.cli.insert(key.into(), value.into());
            assert!(ReconcileOptions::from_vars(&vars)
                .unwrap_err()
                .contains("accepted values"));
        }
    }

    #[test]
    fn drift_serializes_exactly_the_rollout_keys() {
        let drift = serde_json::to_value(Drift::default()).unwrap();
        let keys: Vec<&String> = drift.as_object().unwrap().keys().collect();
        let mut expected: Vec<&str> = crate::services::feature_switches::DRIFT_KEYS.to_vec();
        expected.sort_unstable();
        let mut keys: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(keys, expected);
        assert!(Drift::default().is_clean());
        assert!(drift.as_object().unwrap().values().all(Json::is_i64));
    }
}
