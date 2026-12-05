//! Poll option domain model (`event_poll_options`, `P2-F01`).

use loco_rs::prelude::DateTimeWithTimeZone;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    EntityTrait, QueryFilter, QueryOrder,
};
use uuid::Uuid;

pub use super::_entities::event_poll_options::{self, ActiveModel, Column, Entity, Model};
use super::event_polls::NormalizedPollOption;
use crate::errors::AppError;

pub type EventPollOptions = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

impl Model {
    /// List options for one poll ordered by `display_order ASC, id ASC`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_for_poll<C: ConnectionTrait>(
        db: &C,
        poll_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::PollId.eq(poll_id))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// List options for multiple polls ordered by `poll_id ASC, display_order ASC, id ASC`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_for_polls<C: ConnectionTrait>(
        db: &C,
        poll_ids: &[i64],
    ) -> Result<Vec<Self>, AppError> {
        if poll_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::PollId.is_in(poll_ids.iter().copied()))
            .order_by_asc(Column::PollId)
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Replace all options on an un-opened draft poll inside an open transaction.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn replace_for_draft_poll_in_tx(
        tx: &DatabaseTransaction,
        poll_id: i64,
        options: &[NormalizedPollOption],
        now: DateTimeWithTimeZone,
    ) -> Result<Vec<Self>, AppError> {
        Entity::delete_many()
            .filter(Column::PollId.eq(poll_id))
            .exec(tx)
            .await?;

        let mut created = Vec::with_capacity(options.len());
        for opt in options {
            let model = ActiveModel {
                pid: Set(Uuid::new_v4()),
                poll_id: Set(poll_id),
                label: Set(opt.label.clone()),
                display_order: Set(opt.display_order),
                is_correct: Set(opt.is_correct),
                created_at: Set(now),
                ..Default::default()
            }
            .insert(tx)
            .await?;
            created.push(model);
        }
        Ok(created)
    }
}
