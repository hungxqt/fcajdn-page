//! One row per admin contribution write (`contribution_operations`, design 4.2): insert-only.

use loco_rs::prelude::*;

pub use super::_entities::contribution_operations::{self, ActiveModel, Column, Entity, Model};

pub type ContributionOperations = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "contribution_operations is insert-only".to_string(),
            ));
        }
        Ok(self)
    }
}

impl Model {
    /// The actor's operation for an idempotency key.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_actor_key<C: ConnectionTrait>(
        db: &C,
        actor_user_id: i64,
        idempotency_key: Uuid,
    ) -> std::result::Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::ActorUserId.eq(actor_user_id))
            .filter(Column::IdempotencyKey.eq(idempotency_key))
            .one(db)
            .await
    }
}
