//! Speaker profile model (design 6.5): one row per user, kept after a speaker is revoked.

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};

pub use super::_entities::speaker_profiles::{self, ActiveModel, Column, Entity, Model};

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if !insert {
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// The profile of a user, if any.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_user_id<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by owner.
    ///
    /// Lock order: after `users` (and after `speaker_applications`). `speaker_profiles` is not in
    /// design 5.6's list; this is the position this codebase gives it.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_user_id_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }
}
