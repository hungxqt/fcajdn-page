//! Owner-written logical backup heartbeat model (Wave 4 Finding 26).
//!
//! `backup_runs` rows are inserted exclusively by `deploy/backup.sh` and `deploy/release.sh`
//! connecting as `app_owner`. Under `deploy/postgres/harden.sql`, `app_runtime` holds `SELECT`
//! only and never writes to this table.

use sea_orm::{
    ActiveModelBehavior, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
};

pub use super::_entities::backup_runs::{ActiveModel, Column, Entity, Model};
pub type BackupRuns = Entity;

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Return the most recent TOC-verified backup heartbeat (`WHERE toc_verified = true`) using
    /// `ix_backup_runs_completed_at`. Returns `None` when none has been recorded yet.
    ///
    /// # Errors
    /// Propagates any database query error.
    pub async fn latest_verified<C: ConnectionTrait>(db: &C) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::TocVerified.eq(true))
            .order_by_desc(Column::CompletedAt)
            .order_by_desc(Column::Id)
            .one(db)
            .await
    }
}
