//! Single-use recovery code hashes (`user_recovery_codes`).
//!
//! Recovery codes are stored solely as 64-char SHA-256 hex digests and closed in place via
//! `used_at` / `revoked_at` without `DELETE` (`deploy/postgres/harden.sql`).

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    sea_query::Expr, ActiveValue::Set, ConnectionTrait, DatabaseTransaction, IntoActiveModel,
    QueryOrder, QuerySelect,
};

pub use super::_entities::user_recovery_codes::{ActiveModel, Column, Entity, Model};

pub type UserRecoveryCodes = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// Insert a batch of freshly hashed recovery codes inside `tx`.
    ///
    /// # Errors
    /// Returns a database error if the insert fails.
    pub async fn insert_batch_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        code_hashes: &[String],
        now: DateTime<Utc>,
    ) -> ModelResult<()> {
        if code_hashes.is_empty() {
            return Ok(());
        }
        let now_offset = now.fixed_offset();
        let models: Vec<ActiveModel> = code_hashes
            .iter()
            .map(|code_hash| ActiveModel {
                user_id: Set(user_id),
                code_hash: Set(code_hash.clone()),
                used_at: Set(None),
                revoked_at: Set(None),
                created_at: Set(now_offset),
                ..Default::default()
            })
            .collect();
        Entity::insert_many(models).exec(tx).await?;
        Ok(())
    }

    /// Lock all active (`used_at IS NULL AND revoked_at IS NULL`) recovery codes for `user_id`
    /// in ascending `id` order `FOR UPDATE`.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_active_for_user_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .filter(Column::RevokedAt.is_null())
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Mark an active recovery code as consumed (`used_at = now`).
    ///
    /// # Errors
    /// Returns a database error or model validation error if already closed.
    pub async fn consume_in_tx(
        self,
        tx: &DatabaseTransaction,
        now: DateTime<Utc>,
    ) -> ModelResult<Self> {
        if self.used_at.is_some() || self.revoked_at.is_some() {
            return Err(ModelError::Message(
                "recovery code is already consumed or revoked".to_string(),
            ));
        }
        let mut am = self.into_active_model();
        am.used_at = Set(Some(now.fixed_offset()));
        Ok(am.update(tx).await?)
    }

    /// Revoke all currently unused recovery codes for `user_id` (`revoked_at = now`).
    ///
    /// # Errors
    /// Returns a database error if the update fails.
    pub async fn revoke_unused_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        now: DateTime<Utc>,
    ) -> ModelResult<u64> {
        let res = Entity::update_many()
            .col_expr(Column::RevokedAt, Expr::value(Some(now.fixed_offset())))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .filter(Column::RevokedAt.is_null())
            .exec(tx)
            .await?;
        Ok(res.rows_affected)
    }

    /// Count active unused recovery codes for `user_id`.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn count_available_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<u32> {
        let count = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::UsedAt.is_null())
            .filter(Column::RevokedAt.is_null())
            .count(db)
            .await?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }
}
