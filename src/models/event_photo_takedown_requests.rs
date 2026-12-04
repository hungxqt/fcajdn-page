//! Domain model and lock helpers for `event_photo_takedown_requests`.

use std::{fmt, str::FromStr};

use async_trait::async_trait;
use chrono::Utc;
use loco_rs::model::ModelResult;
use sea_orm::{
    entity::prelude::*,
    query::{QueryOrder, QuerySelect},
    ConnectionTrait, DatabaseTransaction, DbErr, PaginatorTrait, Set,
};
use serde::{Deserialize, Serialize};

pub use super::_entities::event_photo_takedown_requests::{
    ActiveModel, Column, Entity, Model, Relation,
};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakedownStatus {
    Pending,
    ApprovedRemoved,
    Dismissed,
}

impl TakedownStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::ApprovedRemoved => "approved_removed",
            Self::Dismissed => "dismissed",
        }
    }
}

impl fmt::Display for TakedownStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TakedownStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "approved_removed" => Ok(Self::ApprovedRemoved),
            "dismissed" => Ok(Self::Dismissed),
            other => Err(AppError::Internal(format!(
                "invalid event_photo_takedown_requests.status '{other}'"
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

impl Model {
    pub fn status_enum(&self) -> Result<TakedownStatus, AppError> {
        self.status.parse()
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

    pub async fn find_pending_for_photo_and_user_for_update(
        tx: &DatabaseTransaction,
        photo_id: i64,
        requester_user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::PhotoId.eq(photo_id))
            .filter(Column::RequesterUserId.eq(requester_user_id))
            .filter(Column::Status.eq(TakedownStatus::Pending.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock all pending takedown requests on `photo_id` in deterministic `id ASC` order.
    pub async fn lock_pending_for_photo_ordered(
        tx: &DatabaseTransaction,
        photo_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::PhotoId.eq(photo_id))
            .filter(Column::Status.eq(TakedownStatus::Pending.as_str()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    pub async fn count_pending_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<u64> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(TakedownStatus::Pending.as_str()))
            .count(db)
            .await?)
    }
}
