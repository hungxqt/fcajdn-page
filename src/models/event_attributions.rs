//! Event attribution ledger model (`event_attributions`, `P2-F05`).

use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};

pub use super::_entities::event_attributions::{self, ActiveModel, Column, Entity, Model};

pub type EventAttributions = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Load all recorded attribution rows for a user (newest first) for personal data exports.
    ///
    /// # Errors
    /// Returns `sea_orm::DbErr` if the query fails.
    pub async fn list_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<Vec<Self>, sea_orm::DbErr> {
        Entity::find()
            .filter(Column::UserId.eq(user_id))
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await
    }
}
