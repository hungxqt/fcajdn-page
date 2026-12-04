//! Domain model and transactional lock helpers for `event_photos`.

use std::{fmt, str::FromStr};

use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::model::ModelResult;
use sea_orm::{
    entity::prelude::*,
    query::{QueryOrder, QuerySelect},
    Condition, ConnectionTrait, DatabaseBackend, DatabaseTransaction, DbErr, FromQueryResult,
    PaginatorTrait, Set, Statement,
};
use serde::{Deserialize, Serialize};

pub use super::_entities::event_photos::{ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoStatus {
    Pending,
    Active,
    Retired,
}

impl PhotoStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

impl fmt::Display for PhotoStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PhotoStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "retired" => Ok(Self::Retired),
            other => Err(AppError::Internal(format!(
                "invalid event_photos.status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoRetiredReason {
    DeletedByOrganizer,
    TakedownApproved,
    UploadFailed,
    PendingExpired,
    EventDeleted,
}

impl PhotoRetiredReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeletedByOrganizer => "deleted_by_organizer",
            Self::TakedownApproved => "takedown_approved",
            Self::UploadFailed => "upload_failed",
            Self::PendingExpired => "pending_expired",
            Self::EventDeleted => "event_deleted",
        }
    }
}

impl fmt::Display for PhotoRetiredReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PhotoRetiredReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "deleted_by_organizer" => Ok(Self::DeletedByOrganizer),
            "takedown_approved" => Ok(Self::TakedownApproved),
            "upload_failed" => Ok(Self::UploadFailed),
            "pending_expired" => Ok(Self::PendingExpired),
            "event_deleted" => Ok(Self::EventDeleted),
            other => Err(AppError::Internal(format!(
                "invalid event_photos.retired_reason '{other}'"
            ))),
        }
    }
}

#[async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let now = Utc::now().fixed_offset();
        if insert {
            if !self.created_at.is_set() {
                self.created_at = Set(now);
            }
            if !self.updated_at.is_set() {
                self.updated_at = Set(now);
            }
        } else {
            self.updated_at = Set(now);
        }
        Ok(self)
    }
}

#[derive(Debug, FromQueryResult)]
struct NextOrderRow {
    next_order: i32,
}

#[derive(Debug, FromQueryResult)]
struct UnpurgedKeysRow {
    thumb_object_key: String,
    full_object_key: String,
}

impl Model {
    /// Canonical `(thumb_object_key, full_object_key)` under `prefix` (`event-photos/`).
    #[must_use]
    pub fn object_keys_for_pids(
        prefix: &str,
        event_pid: Uuid,
        photo_pid: Uuid,
    ) -> (String, String) {
        let base = prefix.trim_end_matches('/');
        (
            format!("{base}/{event_pid}/{photo_pid}_thumb.webp"),
            format!("{base}/{event_pid}/{photo_pid}_full.webp"),
        )
    }

    pub fn status_enum(&self) -> Result<PhotoStatus, AppError> {
        self.status.parse()
    }

    pub fn retired_reason_enum(&self) -> Result<Option<PhotoRetiredReason>, AppError> {
        self.retired_reason.as_deref().map(str::parse).transpose()
    }

    pub async fn find_by_pid_and_event<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::EventId.eq(event_id))
            .one(db)
            .await?)
    }

    pub async fn find_by_pid_and_event_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::EventId.eq(event_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    pub async fn find_by_attempt_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        attempt_id: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UploadAttemptId.eq(attempt_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock all active photos for `event_id` in deterministic `id ASC` order.
    pub async fn lock_all_active_for_event_ordered(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(PhotoStatus::Active.as_str()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Count active plus unexpired `pending` uploads so concurrent uploads never overshoot event quota.
    pub async fn count_quota_reserved_for_event_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        now: DateTime<FixedOffset>,
    ) -> ModelResult<u64> {
        let active_or_unexpired = Condition::any()
            .add(Column::Status.eq(PhotoStatus::Active.as_str()))
            .add(
                Condition::all()
                    .add(Column::Status.eq(PhotoStatus::Pending.as_str()))
                    .add(Column::UploadExpiresAt.gt(now)),
            );
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(active_or_unexpired)
            .count(tx)
            .await?)
    }

    /// Compute the next sequential `display_order` for a newly activated photo.
    pub async fn next_display_order_for_event_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<i32, AppError> {
        let row = NextOrderRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COALESCE(MAX(display_order), -1) + 1 AS next_order
             FROM event_photos
             WHERE event_id = $1 AND status = 'active'",
            [event_id.into()],
        ))
        .one(tx)
        .await?;
        Ok(row.map_or(0, |r| r.next_order))
    }

    pub async fn count_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<u64> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(PhotoStatus::Active.as_str()))
            .count(db)
            .await?)
    }

    pub async fn list_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        featured_only: bool,
        limit: u64,
        offset: u64,
    ) -> ModelResult<(Vec<Self>, u64)> {
        let mut q = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(PhotoStatus::Active.as_str()));
        if featured_only {
            q = q.filter(Column::IsFeatured.eq(true));
        }
        let total = q.clone().count(db).await?;
        let items = q
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .limit(limit)
            .offset(offset)
            .all(db)
            .await?;
        Ok((items, total))
    }

    pub async fn list_all_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(PhotoStatus::Active.as_str()))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Collect unpurged variant object keys before hard-deleting an event via `f_hard_delete_event`.
    pub async fn collect_unpurged_object_keys_for_event(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Vec<String>> {
        let rows = UnpurgedKeysRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT thumb_object_key, full_object_key
             FROM event_photos
             WHERE event_id = $1 AND purged_at IS NULL
             ORDER BY id ASC
             FOR UPDATE",
            [event_id.into()],
        ))
        .all(tx)
        .await?;
        let mut keys = Vec::with_capacity(rows.len() * 2);
        for row in rows {
            keys.push(row.thumb_object_key);
            keys.push(row.full_object_key);
        }
        Ok(keys)
    }
}
