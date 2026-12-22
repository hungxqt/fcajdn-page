//! `contributions_backfill` (ADR-056; design 4.9; FR-PTS-30/31): credit pre-existing verified
//! activities through the reconciler, in keyset batches, resumably and idempotently.
//!
//! Phase 1 plans completed events by ascending id, phase 2 topics by ascending id. An apply batch
//! is one READ COMMITTED transaction: event locks, the ledger lock, the plan (sources read after
//! the lock), the rows (`origin = backfill`), then the run's cursor, stats and heartbeat. A dry
//! run plans each batch in one `REPEATABLE READ READ ONLY` transaction and writes only the run's
//! cursor and stats. Source tables are only read.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use loco_rs::prelude::*;
use sea_orm::{DatabaseConnection, DatabaseTransaction, DbBackend, Statement};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

use crate::{
    errors::AppError,
    models::contribution_backfill_runs::{
        Model as RunModel, RunMode, RunScope, RunStatus, StartRunError, TriggeredBy,
    },
    services::{
        begin_locking_tx,
        contributions::{
            locks::EventLocks,
            realtime,
            reconcile::{self, ApplyOptions, EventScope, PlanStats},
            rules::RuleTimeline,
            ContributionChangeSet,
        },
    },
};

pub struct ContributionsBackfill;

/// Default and bounds of `batch_size` (events or topics per batch).
pub const DEFAULT_BATCH_SIZE: u64 = 50;
pub const MAX_BATCH_SIZE: u64 = 200;

/// Parsed task variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackfillOptions {
    pub dry_run: bool,
    pub batch_size: u64,
    pub resume: bool,
    pub max_batches: Option<u64>,
    pub triggered_by: TriggeredBy,
}

impl Default for BackfillOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            batch_size: DEFAULT_BATCH_SIZE,
            resume: true,
            max_batches: None,
            triggered_by: TriggeredBy::Cli,
        }
    }
}

/// Parse `true|false`.
pub(crate) fn parse_bool(name: &str, raw: &str) -> std::result::Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "{name}:{other} is invalid; accepted values: true, false"
        )),
    }
}

/// Parse `batch_size:<1..200>`.
pub(crate) fn parse_batch_size(raw: &str) -> std::result::Result<u64, String> {
    match raw.trim().parse::<u64>() {
        Ok(n) if (1..=MAX_BATCH_SIZE).contains(&n) => Ok(n),
        _ => Err(format!(
            "batch_size:{raw} is invalid; accepted values: 1 to {MAX_BATCH_SIZE}"
        )),
    }
}

/// Parse `triggered_by:cli|scheduler`.
pub(crate) fn parse_triggered_by(raw: &str) -> std::result::Result<TriggeredBy, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cli" => Ok(TriggeredBy::Cli),
        "scheduler" => Ok(TriggeredBy::Scheduler),
        other => Err(format!(
            "triggered_by:{other} is invalid; accepted values: cli, scheduler"
        )),
    }
}

impl BackfillOptions {
    /// Read `dry_run`, `batch_size`, `resume`, `max_batches` and `triggered_by`.
    ///
    /// # Errors
    /// A message naming the variable and its accepted values.
    pub fn from_vars(vars: &task::Vars) -> std::result::Result<Self, String> {
        let mut opts = Self::default();
        if let Ok(raw) = vars.cli_arg("dry_run") {
            opts.dry_run = parse_bool("dry_run", raw)?;
        }
        if let Ok(raw) = vars.cli_arg("batch_size") {
            opts.batch_size = parse_batch_size(raw)?;
        }
        if let Ok(raw) = vars.cli_arg("resume") {
            opts.resume = parse_bool("resume", raw)?;
        }
        if let Ok(raw) = vars.cli_arg("max_batches") {
            opts.max_batches = Some(match raw.trim().parse::<u64>() {
                Ok(n) if n >= 1 => n,
                _ => {
                    return Err(format!(
                        "max_batches:{raw} is invalid; accepted values: a positive integer"
                    ))
                }
            });
        }
        if let Ok(raw) = vars.cli_arg("triggered_by") {
            opts.triggered_by = parse_triggered_by(raw)?;
        }
        Ok(opts)
    }
}

/// Where the run is (stored in `contribution_backfill_runs.cursor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Events,
    Topics,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Cursor {
    #[serde(default)]
    pub phase: Phase,
    /// Last event id of a committed batch.
    #[serde(default)]
    pub event_id: i64,
    /// Last topic id of a committed batch.
    #[serde(default)]
    pub topic_id: i64,
}

impl Cursor {
    #[must_use]
    pub fn from_json(value: &Json) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    #[must_use]
    pub fn to_json(self) -> Json {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }
}

/// Run statistics across batches (design 4.9 "Stats per kind").
#[derive(Debug, Clone, Default)]
pub struct RunStats {
    pub dry_run: bool,
    pub batches: u64,
    pub events_planned: u64,
    pub topics_planned: u64,
    pub events_dropped: u64,
    pub rows_written: u64,
    pub plan: PlanStats,
    pub members: BTreeSet<i64>,
}

impl RunStats {
    fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            ..Self::default()
        }
    }

    fn add(&mut self, stats: &PlanStats) {
        for (kind, k) in &stats.kinds {
            let mine = self.plan.kinds.entry(kind.clone()).or_default();
            mine.awards += k.awards;
            mine.award_points += k.award_points;
            mine.reversals += k.reversals;
            mine.reversal_points += k.reversal_points;
            mine.already_correct += k.already_correct;
            for (reason, n) in &k.skipped {
                *mine.skipped.entry(reason.clone()).or_default() += n;
            }
        }
        self.plan.events_not_completed += stats.events_not_completed;
        self.members.extend(stats.members_affected.iter().copied());
    }

    /// Skips by reason across kinds, plus events that were not completed.
    #[must_use]
    pub fn skipped(&self) -> BTreeMap<String, u64> {
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        for k in self.plan.kinds.values() {
            for (reason, n) in &k.skipped {
                *out.entry(reason.clone()).or_default() += n;
            }
        }
        if self.plan.events_not_completed > 0 {
            *out.entry("event_not_completed".to_string()).or_default() +=
                self.plan.events_not_completed;
        }
        out
    }

    /// The `stats` JSON stored on the run.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let (award_key, reverse_key) = if self.dry_run {
            ("would_award", "would_reverse")
        } else {
            ("awarded", "reversed")
        };
        let kinds: serde_json::Map<String, Json> = self
            .plan
            .kinds
            .iter()
            .map(|(kind, k)| {
                (
                    kind.clone(),
                    json!({
                        award_key: { "count": k.awards, "points": k.award_points },
                        reverse_key: { "count": k.reversals, "points": k.reversal_points },
                        "already_correct": k.already_correct,
                        "skipped": k.skipped,
                    }),
                )
            })
            .collect();
        json!({
            "dry_run": self.dry_run,
            "batches": self.batches,
            "events_planned": self.events_planned,
            "topics_planned": self.topics_planned,
            "events_dropped": self.events_dropped,
            "rows_written": self.rows_written,
            "kinds": kinds,
            "skipped": self.skipped(),
            "members_affected": self.members.len(),
        })
    }

    /// The stdout table.
    #[must_use]
    pub fn table(&self) -> String {
        let (award, reverse) = if self.dry_run {
            ("would_award", "would_reverse")
        } else {
            ("awarded", "reversed")
        };
        let mut out = format!(
            "{:<22} {:>12} {:>8} {:>14} {:>8} {:>16}\n",
            "kind", award, "points", reverse, "points", "already_correct"
        );
        for (kind, k) in &self.plan.kinds {
            out.push_str(&format!(
                "{:<22} {:>12} {:>8} {:>14} {:>8} {:>16}\n",
                kind, k.awards, k.award_points, k.reversals, k.reversal_points, k.already_correct
            ));
        }
        out.push_str("skipped:");
        let skipped = self.skipped();
        if skipped.is_empty() {
            out.push_str(" none");
        }
        for (reason, n) in skipped {
            out.push_str(&format!(" {reason}={n}"));
        }
        out.push_str(&format!(
            "\nmembers affected: {}; batches: {}; rows written: {}\n",
            self.members.len(),
            self.batches,
            self.rows_written
        ));
        out
    }
}

/// What one apply batch did.
#[derive(Debug, Clone, Default)]
pub struct BatchOutcome {
    pub changes: ContributionChangeSet,
    pub stats: PlanStats,
    /// Events of the batch that no longer existed when locked.
    pub dropped: Vec<i64>,
    /// How long the transaction held the ledger lock (lock to commit).
    pub ledger_lock_held: Duration,
}

/// The result of a run.
#[derive(Debug, Clone)]
pub struct BackfillSummary {
    pub run: RunModel,
    pub status: RunStatus,
    pub stats: RunStats,
}

async fn next_ids(
    db: &DatabaseConnection,
    phase: Phase,
    after: i64,
    limit: u64,
) -> std::result::Result<Vec<i64>, AppError> {
    let sql = match phase {
        Phase::Events => {
            "SELECT id FROM events WHERE status = 'completed' AND id > $1 ORDER BY id LIMIT $2"
        }
        Phase::Topics => {
            "SELECT id FROM community_topic_requests WHERE id > $1 ORDER BY id LIMIT $2"
        }
        Phase::Done => return Ok(Vec::new()),
    };
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [after.into(), i64::try_from(limit).unwrap_or(50).into()],
        ))
        .await?;
    rows.iter()
        .map(|r| r.try_get::<i64>("", "id").map_err(AppError::from))
        .collect()
}

/// Lock, plan and apply one batch of events inside `tx` (READ COMMITTED, from
/// `begin_locking_tx`) with `origin = backfill`. The caller stores the cursor and commits.
///
/// # Errors
/// A database error, including `55P03` after the transaction's `lock_timeout`.
pub async fn apply_events_in_tx(
    tx: &DatabaseTransaction,
    run_id: i64,
    event_ids: &[i64],
) -> std::result::Result<(BatchOutcome, Instant), AppError> {
    let locks = EventLocks::key_share(tx, event_ids).await?;
    let dropped: Vec<i64> = event_ids
        .iter()
        .copied()
        .filter(|id| !locks.contains(*id))
        .collect();
    if !dropped.is_empty() {
        tracing::info!(
            ?dropped,
            "contributions_backfill dropped events deleted before their lock"
        );
    }
    let locked_at = Instant::now();
    let (changes, stats) = reconcile::run_events(
        tx,
        &locks,
        &locks.ids(),
        EventScope::AllMembers,
        ApplyOptions::backfill(run_id),
    )
    .await?;
    Ok((
        BatchOutcome {
            changes,
            stats,
            dropped,
            ledger_lock_held: Duration::ZERO,
        },
        locked_at,
    ))
}

/// Plan and apply one batch of topics inside `tx` with `origin = backfill`.
///
/// # Errors
/// See [`apply_events_in_tx`].
pub async fn apply_topics_in_tx(
    tx: &DatabaseTransaction,
    run_id: i64,
    topic_ids: &[i64],
) -> std::result::Result<(BatchOutcome, Instant), AppError> {
    let locked_at = Instant::now();
    let (changes, stats) =
        reconcile::run_topics(tx, topic_ids, ApplyOptions::backfill(run_id)).await?;
    Ok((
        BatchOutcome {
            changes,
            stats,
            dropped: Vec::new(),
            ledger_lock_held: Duration::ZERO,
        },
        locked_at,
    ))
}

/// Plan one batch in a `REPEATABLE READ READ ONLY` snapshot (dry run).
async fn plan_batch_read_only(
    db: &DatabaseConnection,
    phase: Phase,
    ids: &[i64],
) -> std::result::Result<PlanStats, AppError> {
    let tx = reconcile::begin_planning_snapshot(db).await?;
    let timeline = RuleTimeline::load(&tx).await?;
    let plan = match phase {
        Phase::Events => reconcile::plan_events(&tx, ids, &timeline).await?,
        Phase::Topics => reconcile::plan_topics(&tx, ids, &timeline).await?,
        Phase::Done => return Ok(PlanStats::default()),
    };
    tx.commit().await?;
    Ok(plan.stats)
}

/// One apply batch in its own transaction: rows, cursor, stats and heartbeat commit together.
async fn apply_batch(
    ctx: &AppContext,
    run: &RunModel,
    phase: Phase,
    ids: &[i64],
    next_cursor: Cursor,
    stats: &RunStats,
) -> std::result::Result<(BatchOutcome, RunStats), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let (mut outcome, locked_at) = match phase {
        Phase::Events => apply_events_in_tx(&tx, run.id, ids).await?,
        Phase::Topics => apply_topics_in_tx(&tx, run.id, ids).await?,
        Phase::Done => return Ok((BatchOutcome::default(), stats.clone())),
    };
    let mut next = stats.clone();
    next.add(&outcome.stats);
    next.batches += 1;
    next.rows_written += outcome.changes.rows_written as u64;
    next.events_dropped += outcome.dropped.len() as u64;
    match phase {
        Phase::Events => next.events_planned += (ids.len() - outcome.dropped.len()) as u64,
        Phase::Topics => next.topics_planned += ids.len() as u64,
        Phase::Done => {}
    }
    run.heartbeat_with_cursor(&tx, &next_cursor.to_json(), &next.to_json())
        .await?;
    tx.commit().await?;
    outcome.ledger_lock_held = locked_at.elapsed();
    realtime::publish_changes(ctx, &outcome.changes);
    Ok((outcome, next))
}

/// Run the backfill (design 4.9).
///
/// # Errors
/// "another apply run is in progress" when a live apply run exists; any batch error after the
/// run was marked `failed`.
pub async fn run_backfill(
    ctx: &AppContext,
    opts: BackfillOptions,
) -> std::result::Result<BackfillSummary, AppError> {
    let mode = if opts.dry_run {
        RunMode::DryRun
    } else {
        RunMode::Apply
    };
    let started = match RunModel::start_run(
        &ctx.db,
        mode,
        RunScope::All,
        opts.triggered_by,
        opts.resume && !opts.dry_run,
    )
    .await
    {
        Ok(s) => s,
        Err(StartRunError::AnotherRunInProgress) => {
            tracing::info!("contributions_backfill: another apply run is in progress");
            return Err(AppError::Internal(
                "another apply run is in progress".to_string(),
            ));
        }
        Err(StartRunError::Db(err)) => return Err(err),
    };
    let run = started.run;
    let mut cursor = Cursor::from_json(&run.cursor);
    let mut stats = RunStats::new(opts.dry_run);
    let mut batches_this_run = 0u64;

    let status = loop {
        let (after, phase) = match cursor.phase {
            Phase::Events => (cursor.event_id, Phase::Events),
            Phase::Topics => (cursor.topic_id, Phase::Topics),
            Phase::Done => break RunStatus::Completed,
        };
        let ids = match next_ids(&ctx.db, phase, after, opts.batch_size).await {
            Ok(ids) => ids,
            Err(err) => return fail(ctx, &run, &cursor, &stats, err).await,
        };
        if ids.is_empty() {
            cursor.phase = if phase == Phase::Events {
                Phase::Topics
            } else {
                Phase::Done
            };
            continue;
        }
        if opts.max_batches.is_some_and(|max| batches_this_run >= max) {
            break RunStatus::Interrupted;
        }
        let last = ids.last().copied().unwrap_or(after);
        let mut next_cursor = cursor;
        match phase {
            Phase::Events => next_cursor.event_id = last,
            Phase::Topics => next_cursor.topic_id = last,
            Phase::Done => {}
        }
        if opts.dry_run {
            let planned = match plan_batch_read_only(&ctx.db, phase, &ids).await {
                Ok(p) => p,
                Err(err) => return fail(ctx, &run, &cursor, &stats, err).await,
            };
            stats.add(&planned);
            stats.batches += 1;
            match phase {
                Phase::Events => stats.events_planned += ids.len() as u64,
                Phase::Topics => stats.topics_planned += ids.len() as u64,
                Phase::Done => {}
            }
            if let Err(err) = run
                .heartbeat_with_cursor(&ctx.db, &next_cursor.to_json(), &stats.to_json())
                .await
            {
                return fail(ctx, &run, &cursor, &stats, err.into()).await;
            }
        } else {
            match apply_batch(ctx, &run, phase, &ids, next_cursor, &stats).await {
                Ok((outcome, next)) => {
                    tracing::debug!(
                        rows = outcome.changes.rows_written,
                        lock_ms = outcome.ledger_lock_held.as_millis(),
                        "contributions_backfill batch applied"
                    );
                    stats = next;
                }
                Err(err) => return fail(ctx, &run, &cursor, &stats, err).await,
            }
        }
        cursor = next_cursor;
        batches_this_run += 1;
    };

    if let Err(err) = run
        .heartbeat_with_cursor(&ctx.db, &cursor.to_json(), &stats.to_json())
        .await
    {
        return fail(ctx, &run, &cursor, &stats, err.into()).await;
    }
    run.finish(&ctx.db, status, None).await?;
    println!("{}", stats.table());
    tracing::info!(
        run_pid = %run.pid,
        mode = mode.as_str(),
        status = status.as_str(),
        batches = stats.batches,
        rows_written = stats.rows_written,
        members_affected = stats.members.len(),
        "contributions_backfill finished"
    );
    Ok(BackfillSummary { run, status, stats })
}

async fn fail(
    ctx: &AppContext,
    run: &RunModel,
    cursor: &Cursor,
    stats: &RunStats,
    err: AppError,
) -> std::result::Result<BackfillSummary, AppError> {
    let message = err.to_string();
    tracing::error!(run_pid = %run.pid, error = %message, ?cursor, "contributions_backfill batch failed");
    if let Err(finish_err) = run.finish(&ctx.db, RunStatus::Failed, Some(&message)).await {
        tracing::error!(error = %finish_err, "contributions_backfill could not mark the run failed");
    }
    println!("{}", stats.table());
    Err(err)
}

#[async_trait]
impl Task for ContributionsBackfill {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "contributions_backfill".to_string(),
            detail: "Credit pre-existing verified activities through the contribution reconciler \
                     (completed events, then topics), in resumable keyset batches. A dry run \
                     writes only the run's statistics.
Usage:
cargo loco task contributions_backfill [dry_run:true|false] [batch_size:1..200] [resume:true|false] [max_batches:<n>]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let opts = BackfillOptions::from_vars(vars).map_err(|e| Error::string(&e))?;
        match run_backfill(app_context, opts).await {
            Ok(_) => Ok(()),
            Err(err) => {
                eprintln!("contributions_backfill failed: {err}");
                Err(Error::string(&err.to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vars_parse_with_defaults_and_bounds() {
        let opts = BackfillOptions::from_vars(&task::Vars::default()).unwrap();
        assert_eq!(opts, BackfillOptions::default());
        assert!(opts.dry_run && opts.resume);
        assert_eq!(opts.batch_size, 50);

        let mut vars = task::Vars::default();
        vars.cli.insert("dry_run".into(), "false".into());
        vars.cli.insert("batch_size".into(), "200".into());
        vars.cli.insert("max_batches".into(), "1".into());
        let opts = BackfillOptions::from_vars(&vars).unwrap();
        assert!(!opts.dry_run);
        assert_eq!(opts.batch_size, 200);
        assert_eq!(opts.max_batches, Some(1));

        for (key, value) in [
            ("batch_size", "0"),
            ("batch_size", "201"),
            ("dry_run", "yes"),
            ("max_batches", "0"),
            ("triggered_by", "cron"),
        ] {
            let mut vars = task::Vars::default();
            vars.cli.insert(key.into(), value.into());
            let err = BackfillOptions::from_vars(&vars).unwrap_err();
            assert!(err.contains("accepted values"), "{err}");
        }
    }

    #[test]
    fn cursor_round_trips_and_defaults_to_the_start() {
        assert_eq!(Cursor::from_json(&json!({})), Cursor::default());
        let c = Cursor {
            phase: Phase::Topics,
            event_id: 7,
            topic_id: 3,
        };
        assert_eq!(Cursor::from_json(&c.to_json()), c);
        assert_eq!(c.to_json()["phase"], "topics");
    }
}
