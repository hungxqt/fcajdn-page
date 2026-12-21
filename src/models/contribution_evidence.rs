//! Evidence of admin contribution operations (`contribution_evidence`, design 4.2, 4.7).

use loco_rs::prelude::*;

pub use super::_entities::contribution_evidence::{self, ActiveModel, Column, Entity, Model};

pub type ContributionEvidence = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// # Errors
    /// A database error.
    pub async fn find_by_pid<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> std::result::Result<Option<Self>, DbErr> {
        Entity::find().filter(Column::Pid.eq(pid)).one(db).await
    }
}
