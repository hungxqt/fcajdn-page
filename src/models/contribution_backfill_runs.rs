//! Backfill and reconcile runs (`contribution_backfill_runs`, design 4.9).
//!
//! Run bookkeeping is shared by both writing tasks. A run row is created in its own short
//! transaction ([`Model::start_run`]), every batch refreshes its heartbeat
//! ([`Model::heartbeat_with_cursor`]), and the final status is written in another short
//! transaction ([`Model::finish`]). The partial unique index
//! `uq_contribution_backfill_runs_one_running_writer` allows one `running` apply run and one
//! `running` repair run at a time.

use loco_rs::prelude::*;
use sea_orm::{DbBackend, Statement};
use serde_json::Value as Json;

pub use super::_entities::contribution_backfill_runs::{self, ActiveModel, Column, Entity, Model};
use crate::errors::{db_constraint, db_sqlstate, AppError};

pub type ContributionBackfillRuns = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

/// Longest stored error (the table's CHECK).
pub const MAX_ERROR_CHARS: usize = 2_000;

/// The partial unique index that keeps one live writer per mode.
const ONE_RUNNING_WRITER_INDEX: &str = "uq_contribution_backfill_runs_one_running_writer";

/// `contribution_backfill_runs.mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    DryRun,
    Apply,
    Report,
    Repair,
}

impl RunMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DryRun => "dry_run",
            Self::Apply => "apply",
            Self::Report => "report",
            Self::Repair => "repair",
        }
    }
}

/// `contribution_backfill_runs.scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunScope {
    All,
    Recent,
}

impl RunScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Recent => "recent",
        }
    }
}

/// `contribution_backfill_runs.triggered_by`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggeredBy {
    Cli,
    Scheduler,
}

impl TriggeredBy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Scheduler => "scheduler",
        }
    }
}

/// Final `contribution_backfill_runs.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Completed,
    Failed,
    Interrupted,
}

impl RunStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }
}

/// Why a run could not start.
#[derive(Debug)]
pub enum StartRunError {
    /// Another `running` run of the same mode has a fresh heartbeat.
    AnotherRunInProgress,
    Db(AppError),
}

impl std::fmt::Display for StartRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AnotherRunInProgress => f.write_str("another run of this mode is in progress"),
            Self::Db(err) => write!(f, "{err}"),
        }
    }
}

impl From<DbErr> for StartRunError {
    fn from(err: DbErr) -> Self {
        if is_one_running_writer_violation(
            db_sqlstate(&err).as_deref(),
            db_constraint(&err).as_deref(),
        ) {
            Self::AnotherRunInProgress
        } else {
            Self::Db(AppError::from(err))
        }
    }
}

/// `true` for the unique violation of the one-running-writer index.
#[must_use]
pub fn is_one_running_writer_violation(sqlstate: Option<&str>, constraint: Option<&str>) -> bool {
    sqlstate == Some("23505") && constraint == Some(ONE_RUNNING_WRITER_INDEX)
}

/// `error` as stored: at most [`MAX_ERROR_CHARS`] characters.
#[must_use]
pub fn truncate_error(error: &str) -> String {
    error.chars().take(MAX_ERROR_CHARS).collect()
}

/// A started run and what the start found.
#[derive(Debug, Clone)]
pub struct StartedRun {
    pub run: Model,
    /// Stale `running` runs of the same mode that the start marked `interrupted`.
    pub interrupted_stale: u64,
    /// The run this one resumes from (its cursor was copied).
    pub resumed_from: Option<Model>,
}

impl Model {
    /// Start a run in its own short transaction (design 4.9): mark `running` runs of `mode` whose
    /// heartbeat is older than 10 minutes `interrupted`, pick the run to resume from (with
    /// `resume`, the newest finished run of `mode` when it is `interrupted` or `failed`), and
    /// insert the new `running` row.
    ///
    /// # Errors
    /// [`StartRunError::AnotherRunInProgress`] when the partial unique index reports a live run
    /// of the same mode; [`StartRunError::Db`] for any other database error.
    pub async fn start_run(
        db: &DatabaseConnection,
        mode: RunMode,
        scope: RunScope,
        triggered_by: TriggeredBy,
        resume: bool,
    ) -> Result<StartedRun, StartRunError> {
        let tx = db.begin().await?;
        let stale = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contribution_backfill_runs
                    SET status = 'interrupted', finished_at = now(), error = 'stale heartbeat'
                  WHERE status = 'running' AND mode = $1
                    AND heartbeat_at < now() - interval '10 minutes'",
                [mode.as_str().into()],
            ))
            .await?
            .rows_affected();
        let resumed_from = if resume {
            Entity::find()
                .filter(Column::Mode.eq(mode.as_str()))
                .filter(Column::Status.ne("running"))
                .order_by_desc(Column::StartedAt)
                .order_by_desc(Column::Id)
                .one(&tx)
                .await?
                .filter(|r| r.status == "interrupted" || r.status == "failed")
        } else {
            None
        };
        let cursor = resumed_from
            .as_ref()
            .map_or_else(|| serde_json::json!({}), |r| r.cursor.clone());
        let row = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO contribution_backfill_runs
                   (mode, scope, status, triggered_by, resumed_from_run_id, cursor)
                 VALUES ($1, $2, 'running', $3, $4, $5)
                 RETURNING id",
                [
                    mode.as_str().into(),
                    scope.as_str().into(),
                    triggered_by.as_str().into(),
                    resumed_from.as_ref().map(|r| r.id).into(),
                    cursor.into(),
                ],
            ))
            .await?
            .ok_or_else(|| {
                StartRunError::Db(AppError::Internal("run insert returned no row".into()))
            })?;
        let id: i64 = row.try_get("", "id")?;
        let run = Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| StartRunError::Db(AppError::Internal("run row missing".into())))?;
        tx.commit().await?;
        if stale > 0 {
            tracing::warn!(
                mode = mode.as_str(),
                interrupted = stale,
                run_pid = %run.pid,
                "contribution run took over a stale running run"
            );
        }
        if let Some(from) = &resumed_from {
            tracing::warn!(
                mode = mode.as_str(),
                run_pid = %run.pid,
                resumed_from = %from.pid,
                "contribution run resumes from an earlier run's cursor"
            );
        }
        Ok(StartedRun {
            run,
            interrupted_stale: stale,
            resumed_from,
        })
    }

    /// Store the cursor and statistics and refresh the heartbeat, in the caller's transaction
    /// (an apply batch commits them with its rows).
    ///
    /// # Errors
    /// A database error.
    pub async fn heartbeat_with_cursor<C: ConnectionTrait>(
        &self,
        conn: &C,
        cursor: &Json,
        stats: &Json,
    ) -> Result<(), DbErr> {
        conn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contribution_backfill_runs
                SET cursor = $2, stats = $3, heartbeat_at = now()
              WHERE id = $1",
            [self.id.into(), cursor.clone().into(), stats.clone().into()],
        ))
        .await?;
        Ok(())
    }

    /// Write the final status (and the error, truncated to 2,000 characters) in its own short
    /// statement. A run another start already marked `interrupted` keeps that status.
    ///
    /// # Errors
    /// A database error.
    pub async fn finish(
        &self,
        db: &DatabaseConnection,
        status: RunStatus,
        error: Option<&str>,
    ) -> Result<(), DbErr> {
        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contribution_backfill_runs
                SET status = $2, error = $3, finished_at = now(), heartbeat_at = now()
              WHERE id = $1 AND status = 'running'",
            [
                self.id.into(),
                status.as_str().into(),
                error.map(truncate_error).into(),
            ],
        ))
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_one_running_writer_index_means_another_run() {
        assert!(is_one_running_writer_violation(
            Some("23505"),
            Some("uq_contribution_backfill_runs_one_running_writer")
        ));
        assert!(!is_one_running_writer_violation(
            Some("23505"),
            Some("contribution_backfill_runs_pid_key")
        ));
        assert!(!is_one_running_writer_violation(
            Some("23514"),
            Some("uq_contribution_backfill_runs_one_running_writer")
        ));
        assert!(!is_one_running_writer_violation(None, None));
    }

    #[test]
    fn other_database_errors_stay_database_errors() {
        let err = StartRunError::from(DbErr::Custom("boom".into()));
        assert!(matches!(err, StartRunError::Db(_)));
        assert_eq!(
            StartRunError::AnotherRunInProgress.to_string(),
            "another run of this mode is in progress"
        );
    }

    #[test]
    fn errors_are_truncated_to_two_thousand_characters() {
        let long = "é".repeat(2_500);
        let stored = truncate_error(&long);
        assert_eq!(stored.chars().count(), MAX_ERROR_CHARS);
        assert_eq!(truncate_error("short"), "short");
    }

    #[test]
    fn modes_scopes_and_statuses_match_the_table_checks() {
        assert_eq!(
            [
                RunMode::DryRun,
                RunMode::Apply,
                RunMode::Report,
                RunMode::Repair
            ]
            .map(RunMode::as_str),
            ["dry_run", "apply", "report", "repair"]
        );
        assert_eq!(
            [RunScope::All, RunScope::Recent].map(RunScope::as_str),
            ["all", "recent"]
        );
        assert_eq!(
            [TriggeredBy::Cli, TriggeredBy::Scheduler].map(TriggeredBy::as_str),
            ["cli", "scheduler"]
        );
        assert_eq!(
            [
                RunStatus::Completed,
                RunStatus::Failed,
                RunStatus::Interrupted
            ]
            .map(RunStatus::as_str),
            ["completed", "failed", "interrupted"]
        );
    }
}
