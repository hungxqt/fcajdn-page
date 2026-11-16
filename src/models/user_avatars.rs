//! User avatar metadata, attempt identity, tombstones, and lifecycle helpers
//! (design 4.6, 6.15, 8.13, 8.18).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, DatabaseTransaction, DbBackend, FromQueryResult, QuerySelect,
    Statement,
};
use uuid::Uuid;

pub use super::_entities::user_avatars::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub const AVATAR_CONTENT_TYPE: &str = "image/webp";
pub const AVATAR_MAX_SIZE_BYTES: i64 = 2_097_152;
pub const AVATAR_OUTPUT_MAX_DIMENSION: i32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarStatus {
    Pending,
    Active,
    Retired,
}

impl AvatarStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

impl FromStr for AvatarStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "retired" => Ok(Self::Retired),
            other => Err(AppError::Internal(format!(
                "unknown avatar status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarRetiredReason {
    Failed,
    Abandoned,
    Expired,
    Replaced,
    Removed,
}

impl AvatarRetiredReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Abandoned => "abandoned",
            Self::Expired => "expired",
            Self::Replaced => "replaced",
            Self::Removed => "removed",
        }
    }
}

impl FromStr for AvatarRetiredReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "failed" => Ok(Self::Failed),
            "abandoned" => Ok(Self::Abandoned),
            "expired" => Ok(Self::Expired),
            "replaced" => Ok(Self::Replaced),
            "removed" => Ok(Self::Removed),
            other => Err(AppError::Internal(format!(
                "unknown avatar retired_reason: {other}"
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
            // V3: neither Loco's schema DSL nor SeaORM maintains `updated_at` on update.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Canonical private S3 object key (`avatars/<owner_pid>/<avatar_pid>.webp`, design 6.15).
    #[must_use]
    pub fn object_key_for_pids(owner_pid: Uuid, avatar_pid: Uuid) -> String {
        format!("avatars/{owner_pid}/{avatar_pid}.webp")
    }

    pub fn status_enum(&self) -> Result<AvatarStatus, AppError> {
        self.status.parse()
    }

    pub fn retired_reason_enum(&self) -> Result<Option<AvatarRetiredReason>, AppError> {
        self.retired_reason.as_deref().map(str::parse).transpose()
    }

    /// Find an avatar row by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Find an avatar row by public UUID scoped to a user.
    pub async fn find_by_pid_and_user<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Find the active avatar for a user (if any).
    pub async fn find_active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(AvatarStatus::Active.as_str()))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on the user's active avatar (must be called after locking `users`).
    pub async fn find_active_for_user_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(AvatarStatus::Active.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on the user's pending avatar (must be called after locking `users`).
    pub async fn find_pending_for_user_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(AvatarStatus::Pending.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Batch load active avatars keyed by `user_id`.
    pub async fn find_active_map_for_users<C: ConnectionTrait>(
        db: &C,
        user_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::UserId.is_in(user_ids.iter().copied()))
            .filter(Column::Status.eq(AvatarStatus::Active.as_str()))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|m| (m.user_id, m)).collect())
    }

    /// Find an avatar attempt scoped to `user_id` and `attempt_id`.
    pub async fn find_by_user_and_attempt<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        attempt_id: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::AttemptId.eq(attempt_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on `(user_id, attempt_id)` (must be called after locking `users`).
    pub async fn find_by_user_and_attempt_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
        attempt_id: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::AttemptId.eq(attempt_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Count all `user_avatars` rows (including failed/retired/tombstones) created by `user_id`
    /// since `since` for hourly upload quota enforcement (design 8.18.5, 11.19).
    pub async fn count_inits_since_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        since: DateTimeWithTimeZone,
    ) -> ModelResult<i64> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            count: i64,
        }
        let row = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT count(*)::bigint AS count
               FROM user_avatars
              WHERE user_id = $1
                AND created_at >= $2",
            [user_id.into(), since.into()],
        ))
        .one(db)
        .await?;
        Ok(row.map_or(0, |r| r.count))
    }

    /// Oldest `created_at` among rows counted in the quota window, for `Retry-After` calculation.
    pub async fn oldest_init_since_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        since: DateTimeWithTimeZone,
    ) -> ModelResult<Option<DateTimeWithTimeZone>> {
        #[derive(Debug, FromQueryResult)]
        struct MinRow {
            oldest: Option<DateTimeWithTimeZone>,
        }
        let row = MinRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT min(created_at) AS oldest
               FROM user_avatars
              WHERE user_id = $1
                AND created_at >= $2",
            [user_id.into(), since.into()],
        ))
        .one(db)
        .await?;
        Ok(row.and_then(|r| r.oldest))
    }
}
