//! Ledger writer lock and revision counters (`contribution_ledger_state`, design 3.6, 4.3).
//!
//! Every transaction that writes ledger rows takes this one row lock after its event locks, and
//! bumps `revision` once. Revisions therefore commit in order, and once revision `R` is visible
//! every row with `revision <= R` is a complete snapshot.

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, DbBackend, Statement};

pub use super::_entities::contribution_ledger_state::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, services::contributions::locks::EventLocks};

pub type ContributionLedgerState = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

/// Counters after a bump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revisions {
    pub revision: i64,
    pub public_revision: i64,
}

impl Model {
    /// Take the ledger writer lock and return the current revision.
    ///
    /// The caller proves with `_events` that it already locked every event it may write rows for
    /// (design 4.3 step 1). Writers must run in READ COMMITTED: a REPEATABLE READ writer would
    /// plan from a snapshot older than the lock (AC 36).
    ///
    /// # Errors
    /// `AppError::Internal` outside READ COMMITTED; a database error, including `55P03` after the
    /// caller's `lock_timeout`.
    pub async fn lock_for_write(
        tx: &DatabaseTransaction,
        _events: &EventLocks,
    ) -> std::result::Result<i64, AppError> {
        let isolation = tx
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT current_setting('transaction_isolation') AS isolation",
            ))
            .await?
            .map(|row| row.try_get::<String>("", "isolation"))
            .transpose()?
            .unwrap_or_default();
        if isolation != "read committed" {
            return Err(AppError::Internal(
                "ledger writers must run in READ COMMITTED".to_string(),
            ));
        }
        let row = tx
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT revision FROM contribution_ledger_state WHERE id = 1 FOR UPDATE",
            ))
            .await?
            .ok_or_else(|| AppError::Internal("contribution_ledger_state row missing".into()))?;
        Ok(row.try_get("", "revision")?)
    }

    /// Bump both counters once for the writing transaction (design 4.3 step 5). The caller holds
    /// the lock from [`Self::lock_for_write`].
    ///
    /// # Errors
    /// A database error.
    pub async fn bump(
        tx: &DatabaseTransaction,
        touched_public: bool,
    ) -> std::result::Result<Revisions, AppError> {
        let row = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE contribution_ledger_state
                    SET revision = revision + 1,
                        public_revision = public_revision + CASE WHEN $1 THEN 1 ELSE 0 END,
                        updated_at = now()
                  WHERE id = 1
                 RETURNING revision, public_revision",
                [touched_public.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("contribution_ledger_state row missing".into()))?;
        Ok(Revisions {
            revision: row.try_get("", "revision")?,
            public_revision: row.try_get("", "public_revision")?,
        })
    }

    /// Current counters without a lock (the notice watcher, reads).
    ///
    /// # Errors
    /// A database error.
    pub async fn current<C: ConnectionTrait>(db: &C) -> std::result::Result<Revisions, AppError> {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT revision, public_revision FROM contribution_ledger_state WHERE id = 1",
            ))
            .await?
            .ok_or_else(|| AppError::Internal("contribution_ledger_state row missing".into()))?;
        Ok(Revisions {
            revision: row.try_get("", "revision")?,
            public_revision: row.try_get("", "public_revision")?,
        })
    }
}
