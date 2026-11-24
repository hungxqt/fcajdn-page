//! Achievement badges catalog model.

use loco_rs::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};

pub use super::_entities::badges::{self, ActiveModel, Column, Entity, Model, Relation};

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    pub async fn list_all<C: ConnectionTrait>(db: &C) -> ModelResult<Vec<Self>> {
        Ok(Entity::find().order_by_asc(Column::Id).all(db).await?)
    }

    pub async fn find_by_slug<C: ConnectionTrait>(db: &C, slug: &str) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Slug.eq(slug)).one(db).await?)
    }
}
