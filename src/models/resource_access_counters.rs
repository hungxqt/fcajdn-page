//! Keyed access counters for derived federated resources (`P4-F02`).

use sea_orm::{ActiveModelBehavior, ConnectionTrait, DbBackend, Statement};
use uuid::Uuid;

pub use super::_entities::resource_access_counters::{self, ActiveModel, Column, Entity, Model};
use super::community_resources::ResourceSourceKind;
use crate::errors::AppError;

pub type ResourceAccessCounters = Entity;

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Atomically increment the counter for `(source_kind, target_pid)` via PostgreSQL upsert.
    /// Avoids `UPDATE` locks on `events` or `speaker_submissions`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn increment<C: ConnectionTrait>(
        db: &C,
        source_kind: ResourceSourceKind,
        target_pid: Uuid,
    ) -> Result<i64, AppError> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO resource_access_counters (source_kind, target_pid, access_count, updated_at) \
                 VALUES ($1, $2, 1, now()) \
                 ON CONFLICT (source_kind, target_pid) DO UPDATE \
                   SET access_count = resource_access_counters.access_count + 1, \
                       updated_at = now() \
                 RETURNING access_count",
                [source_kind.as_str().into(), target_pid.into()],
            ))
            .await?
            .ok_or_else(|| {
                AppError::Internal("resource_access_counters upsert returned no row".into())
            })?;
        row.try_get("", "access_count").map_err(Into::into)
    }
}
