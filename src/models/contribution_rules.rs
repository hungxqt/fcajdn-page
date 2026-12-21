//! Effective-dated scoring rules (`contribution_rules`, design 4.2): insert-only.

use loco_rs::prelude::*;

pub use super::_entities::contribution_rules::{self, ActiveModel, Column, Entity, Model};

pub type ContributionRules = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "contribution_rules is insert-only".to_string(),
            ));
        }
        Ok(self)
    }
}

impl Model {
    /// The rule in force for `kind` at `at`: the greatest `effective_from <= at`.
    ///
    /// # Errors
    /// A database error.
    pub async fn in_force<C: ConnectionTrait>(
        db: &C,
        kind: &str,
        at: DateTimeWithTimeZone,
    ) -> std::result::Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::Kind.eq(kind))
            .filter(Column::EffectiveFrom.lte(at))
            .order_by_desc(Column::EffectiveFrom)
            .order_by_desc(Column::Id)
            .one(db)
            .await
    }
}
