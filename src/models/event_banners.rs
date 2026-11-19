//! Event cover banner metadata, attempt identity, tombstones, and lifecycle helpers
//! (Finding 7, design `2026-11-17-event-banners-and-safe-markdown.md`).

use std::{collections::HashMap, str::FromStr};

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::_entities::event_banners::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const BANNER_CONTENT_TYPE: &str = "image/webp";
pub const BANNER_MAX_SIZE_BYTES: i64 = 5_242_880;
pub const BANNER_OUTPUT_MAX_WIDTH: i32 = 1280;
pub const BANNER_OUTPUT_MAX_HEIGHT: i32 = 720;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BannerStatus {
    Pending,
    Active,
    Retired,
}

impl BannerStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

impl FromStr for BannerStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "retired" => Ok(Self::Retired),
            other => Err(AppError::Internal(format!(
                "unknown event_banners status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BannerRetiredReason {
    Failed,
    Expired,
    Replaced,
    Removed,
    EventDeleted,
}

impl BannerRetiredReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::Replaced => "replaced",
            Self::Removed => "removed",
            Self::EventDeleted => "event_deleted",
        }
    }
}

impl FromStr for BannerRetiredReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "failed" => Ok(Self::Failed),
            "expired" => Ok(Self::Expired),
            "replaced" => Ok(Self::Replaced),
            "removed" => Ok(Self::Removed),
            "event_deleted" => Ok(Self::EventDeleted),
            other => Err(AppError::Internal(format!(
                "unknown event_banners retired_reason: {other}"
            ))),
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if !this.pid.is_set() {
                this.pid = ActiveValue::Set(Uuid::new_v4());
            }
        } else {
            this.updated_at = ActiveValue::Set(Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Canonical S3 object key (`event-banners/<event_pid>/<banner_pid>.webp`, Finding 7 §2.1).
    #[must_use]
    pub fn object_key_for_pids(event_pid: Uuid, banner_pid: Uuid) -> String {
        format!("event-banners/{event_pid}/{banner_pid}.webp")
    }

    pub fn status_enum(&self) -> Result<BannerStatus, AppError> {
        self.status.parse()
    }

    pub fn retired_reason_enum(&self) -> Result<Option<BannerRetiredReason>, AppError> {
        self.retired_reason.as_deref().map(str::parse).transpose()
    }

    /// Find a banner row by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Find a banner row by public UUID scoped to an event.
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

    /// Find the active banner for an event (if any).
    pub async fn find_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(BannerStatus::Active.as_str()))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on the event's active banner (must be called after locking `events`).
    pub async fn find_active_for_event_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(BannerStatus::Active.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on the event's pending banner (must be called after locking `events`).
    pub async fn find_pending_for_event_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(BannerStatus::Pending.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Batch load active banners keyed by `event_id` (Finding 7 §3.1).
    pub async fn find_active_for_events<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::EventId.is_in(event_ids.iter().copied()))
            .filter(Column::Status.eq(BannerStatus::Active.as_str()))
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|m| m.event_id.map(|eid| (eid, m)))
            .collect())
    }

    /// Alias of [`Self::find_active_for_events`].
    pub async fn find_active_map_for_events<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        Self::find_active_for_events(db, event_ids).await
    }

    /// Find a banner attempt scoped to `(event_pid, attempt_id)`.
    pub async fn find_by_event_pid_and_attempt<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
        attempt_id: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventPid.eq(event_pid))
            .filter(Column::AttemptId.eq(attempt_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on `(event_pid, attempt_id)` (must be called after locking `events`).
    pub async fn find_by_event_pid_and_attempt_for_update(
        tx: &DatabaseTransaction,
        event_pid: Uuid,
        attempt_id: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventPid.eq(event_pid))
            .filter(Column::AttemptId.eq(attempt_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Retire all `pending`/`active` banners for `event_id` (`retired_reason = 'event_deleted'`,
    /// `event_id = NULL`, `purge_after = now()`, `next_cleanup_at = now()`) and unlink any
    /// already-retired rows before hard-deleting a `draft` event (`API-33`).
    pub async fn retire_for_deleted_event_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<u64, AppError> {
        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?;
        if rows.is_empty() {
            return Ok(0);
        }
        let now = Utc::now();
        let mut retired_count = 0_u64;
        for row in rows {
            let is_retired = row.status == BannerStatus::Retired.as_str();
            let mut am = row.into_active_model();
            am.event_id = Set(None);
            if !is_retired {
                am.status = Set(BannerStatus::Retired.as_str().to_string());
                am.retired_reason =
                    Set(Some(BannerRetiredReason::EventDeleted.as_str().to_string()));
                am.retired_at = Set(Some(now.into()));
                am.purge_after = Set(Some(now.into()));
                am.next_cleanup_at = Set(Some(now.into()));
                retired_count += 1;
            }
            am.updated_at = Set(now.into());
            am.update(tx).await?;
        }
        Ok(retired_count)
    }

    /// Lock non-retired rows for `event_id` plus any row matching `(event_pid, attempt_id)` in ascending `id` order.
    pub async fn lock_non_retired_and_attempt_ordered(
        tx: &DatabaseTransaction,
        event_id: i64,
        event_pid: Uuid,
        attempt_id: Option<Uuid>,
    ) -> Result<Vec<Self>, AppError> {
        let mut cond = Condition::any().add(
            Condition::all()
                .add(Column::EventId.eq(event_id))
                .add(Column::Status.ne(BannerStatus::Retired.as_str())),
        );
        if let Some(aid) = attempt_id {
            cond = cond.add(
                Condition::all()
                    .add(Column::EventPid.eq(event_pid))
                    .add(Column::AttemptId.eq(aid)),
            );
        }
        Ok(Entity::find()
            .filter(cond)
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }
}
