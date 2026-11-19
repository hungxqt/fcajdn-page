//! User avatar metadata, attempt identity, tombstones, and lifecycle helpers
//! (design 4.6, 6.15, 8.13, 8.18).

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, Condition, DatabaseTransaction, DbBackend, DbErr,
    FromQueryResult, QueryOrder, QuerySelect, Statement,
};
use uuid::Uuid;

pub use super::_entities::user_avatars::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub const AVATAR_CONTENT_TYPE: &str = "image/webp";
pub const AVATAR_MAX_SIZE_BYTES: i64 = 2_097_152;
pub const AVATAR_OUTPUT_MAX_DIMENSION: i32 = 512;

/// Input parameters for inserting a new `pending` avatar upload attempt.
#[derive(Debug, Clone)]
pub struct NewPendingAvatarParams {
    pub pid: Uuid,
    pub user_id: i64,
    pub attempt_id: Uuid,
    pub object_key: String,
    pub base_version: i64,
    pub content_type: String,
    pub size_bytes: i64,
    pub width: i32,
    pub height: i32,
    pub sha256: String,
    pub upload_expires_at: DateTime<Utc>,
}

/// Summary metrics computed at the end of an avatar cleanup pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, FromQueryResult)]
pub struct AvatarCleanupMetrics {
    pub oldest_pending_age_secs: Option<i64>,
    pub retired_unpurged_count: i64,
}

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

    /// Find an avatar row by storage `object_key`.
    pub async fn find_by_object_key<C: ConnectionTrait>(
        db: &C,
        object_key: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ObjectKey.eq(object_key))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on all non-retired rows for `user_id`, optionally also including
    /// `attempt_id`, ordered by `id ASC` for deadlock-free locking.
    pub async fn lock_non_retired_and_attempt_ordered(
        tx: &DatabaseTransaction,
        user_id: i64,
        attempt_id: Option<Uuid>,
    ) -> ModelResult<Vec<Self>> {
        let mut filter = Condition::any().add(Column::Status.ne(AvatarStatus::Retired.as_str()));
        if let Some(id) = attempt_id {
            filter = filter.add(Column::AttemptId.eq(id));
        }
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(filter)
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Insert a `pending` avatar attempt row inside `tx`, returning raw `DbErr` so callers can
    /// inspect constraint violations (`uq_user_avatars_attempt`, `uq_user_avatars_one_pending`).
    pub async fn insert_pending_attempt(
        tx: &DatabaseTransaction,
        params: NewPendingAvatarParams,
    ) -> Result<Self, DbErr> {
        ActiveModel {
            pid: ActiveValue::Set(params.pid),
            user_id: ActiveValue::Set(params.user_id),
            attempt_id: ActiveValue::Set(params.attempt_id),
            object_key: ActiveValue::Set(Some(params.object_key)),
            status: ActiveValue::Set(AvatarStatus::Pending.as_str().to_string()),
            retired_reason: ActiveValue::Set(None),
            base_version: ActiveValue::Set(params.base_version),
            content_type: ActiveValue::Set(Some(params.content_type)),
            size_bytes: ActiveValue::Set(Some(params.size_bytes)),
            width: ActiveValue::Set(Some(params.width)),
            height: ActiveValue::Set(Some(params.height)),
            sha256: ActiveValue::Set(Some(params.sha256)),
            upload_expires_at: ActiveValue::Set(Some(params.upload_expires_at.into())),
            activated_at: ActiveValue::Set(None),
            retired_at: ActiveValue::Set(None),
            purge_after: ActiveValue::Set(None),
            object_deleted_at: ActiveValue::Set(None),
            next_cleanup_at: ActiveValue::Set(None),
            cleanup_attempts: ActiveValue::Set(0),
            ..Default::default()
        }
        .insert(tx)
        .await
    }

    /// Insert a `retired` (`abandoned`) tombstone row with `object_key = NULL` (API-60).
    pub async fn insert_abandoned_tombstone(
        tx: &DatabaseTransaction,
        user_id: i64,
        attempt_id: Uuid,
        base_version: i64,
        now: DateTime<Utc>,
        purge_after: DateTime<Utc>,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            pid: ActiveValue::Set(Uuid::new_v4()),
            user_id: ActiveValue::Set(user_id),
            attempt_id: ActiveValue::Set(attempt_id),
            object_key: ActiveValue::Set(None),
            status: ActiveValue::Set(AvatarStatus::Retired.as_str().to_string()),
            retired_reason: ActiveValue::Set(Some(
                AvatarRetiredReason::Abandoned.as_str().to_string(),
            )),
            base_version: ActiveValue::Set(base_version),
            content_type: ActiveValue::Set(None),
            size_bytes: ActiveValue::Set(None),
            width: ActiveValue::Set(None),
            height: ActiveValue::Set(None),
            sha256: ActiveValue::Set(None),
            upload_expires_at: ActiveValue::Set(None),
            activated_at: ActiveValue::Set(None),
            retired_at: ActiveValue::Set(Some(now.into())),
            purge_after: ActiveValue::Set(Some(purge_after.into())),
            object_deleted_at: ActiveValue::Set(None),
            next_cleanup_at: ActiveValue::Set(None),
            cleanup_attempts: ActiveValue::Set(0),
            ..Default::default()
        }
        .insert(tx)
        .await?)
    }

    /// `SELECT ... FOR UPDATE` on expired `pending` rows for a batch of locked `user_ids`.
    pub async fn find_expired_pending_for_users(
        tx: &DatabaseTransaction,
        user_ids: &[i64],
        now: DateTime<Utc>,
    ) -> ModelResult<Vec<Self>> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::UserId.is_in(user_ids.iter().copied()))
            .filter(Column::Status.eq(AvatarStatus::Pending.as_str()))
            .filter(Column::UploadExpiresAt.lt(now))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` on a `retired` row whose storage object has not been deleted yet.
    pub async fn find_retired_unpurged_by_id_for_update(
        tx: &DatabaseTransaction,
        row_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(row_id)
            .filter(Column::Status.eq(AvatarStatus::Retired.as_str()))
            .filter(Column::ObjectDeletedAt.is_null())
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find retired avatar rows eligible for storage object deletion at `now`.
    pub async fn find_purge_candidates<C: ConnectionTrait>(
        db: &C,
        now: DateTime<Utc>,
        limit: u64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::Status.eq(AvatarStatus::Retired.as_str()))
            .filter(Column::ObjectKey.is_not_null())
            .filter(Column::ObjectDeletedAt.is_null())
            .filter(Column::PurgeAfter.lte(now))
            .filter(
                Condition::any()
                    .add(Column::NextCleanupAt.is_null())
                    .add(Column::NextCleanupAt.lte(now)),
            )
            .order_by_asc(Column::PurgeAfter)
            .order_by_asc(Column::Id)
            .limit(limit)
            .all(db)
            .await?)
    }

    /// Aggregate oldest `pending` upload age and count of unpurged `retired` rows with storage objects.
    pub async fn cleanup_metrics<C: ConnectionTrait>(
        db: &C,
        now: DateTime<Utc>,
    ) -> ModelResult<AvatarCleanupMetrics> {
        Ok(AvatarCleanupMetrics::find_by_statement(
            Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT
                    EXTRACT(EPOCH FROM ($1 - min(created_at) FILTER (WHERE status = 'pending')))::bigint AS oldest_pending_age_secs,
                    count(*) FILTER (
                        WHERE status = 'retired'
                          AND object_key IS NOT NULL
                          AND object_deleted_at IS NULL
                    )::bigint AS retired_unpurged_count
                 FROM user_avatars",
                [now.into()],
            ),
        )
        .one(db)
        .await?
        .unwrap_or_default())
    }
}

impl ActiveModel {
    /// Transition an avatar row (`pending` or `active`) to `retired` with `reason` and `purge_after`.
    pub async fn mark_retired<C: ConnectionTrait>(
        mut self,
        db: &C,
        reason: AvatarRetiredReason,
        now: DateTime<Utc>,
        purge_after: DateTime<Utc>,
    ) -> ModelResult<Model> {
        self.status = ActiveValue::Set(AvatarStatus::Retired.as_str().to_string());
        self.retired_reason = ActiveValue::Set(Some(reason.as_str().to_string()));
        self.retired_at = ActiveValue::Set(Some(now.into()));
        self.purge_after = ActiveValue::Set(Some(purge_after.into()));
        Ok(self.update(db).await?)
    }

    /// Promote a `pending` avatar row to `active`, returning raw `DbErr` so callers can detect
    /// `uq_user_avatars_one_active` invariant violations.
    pub async fn mark_active<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTime<Utc>,
    ) -> Result<Model, DbErr> {
        self.status = ActiveValue::Set(AvatarStatus::Active.as_str().to_string());
        self.activated_at = ActiveValue::Set(Some(now.into()));
        self.update(db).await
    }

    /// Stamp `object_deleted_at` and clear `next_cleanup_at` after successful storage purge.
    pub async fn mark_object_deleted<C: ConnectionTrait>(
        mut self,
        db: &C,
        deleted_at: DateTime<Utc>,
    ) -> ModelResult<Model> {
        self.object_deleted_at = ActiveValue::Set(Some(deleted_at.into()));
        self.next_cleanup_at = ActiveValue::Set(None);
        Ok(self.update(db).await?)
    }

    /// Record a failed storage deletion attempt with exponential backoff target timestamp.
    pub async fn record_cleanup_failure<C: ConnectionTrait>(
        mut self,
        db: &C,
        new_attempts: i32,
        next_cleanup_at: DateTime<Utc>,
    ) -> ModelResult<Model> {
        self.cleanup_attempts = ActiveValue::Set(new_attempts);
        self.next_cleanup_at = ActiveValue::Set(Some(next_cleanup_at.into()));
        Ok(self.update(db).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_status_and_reason_round_trip_and_reject_unknown_values() {
        for (raw, expected) in [
            ("pending", AvatarStatus::Pending),
            ("active", AvatarStatus::Active),
            ("retired", AvatarStatus::Retired),
        ] {
            assert_eq!(raw.parse::<AvatarStatus>().unwrap(), expected);
            assert_eq!(expected.as_str(), raw);
        }
        assert!("unknown".parse::<AvatarStatus>().is_err());

        for (raw, expected) in [
            ("failed", AvatarRetiredReason::Failed),
            ("abandoned", AvatarRetiredReason::Abandoned),
            ("expired", AvatarRetiredReason::Expired),
            ("replaced", AvatarRetiredReason::Replaced),
            ("removed", AvatarRetiredReason::Removed),
        ] {
            assert_eq!(raw.parse::<AvatarRetiredReason>().unwrap(), expected);
            assert_eq!(expected.as_str(), raw);
        }
        assert!("invalid_reason".parse::<AvatarRetiredReason>().is_err());
    }

    #[test]
    fn object_key_for_pids_uses_canonical_webp_prefix() {
        let owner = Uuid::nil();
        let avatar = Uuid::max();
        assert_eq!(
            Model::object_key_for_pids(owner, avatar),
            format!("avatars/{owner}/{avatar}.webp")
        );
    }
}
