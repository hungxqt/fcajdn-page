//! Per-admin contribution capabilities (`admin_capability_grants`, design 3.5). Granted and
//! revoked only by the operator CLI and by a role change.

use loco_rs::prelude::*;

pub use super::_entities::admin_capability_grants::{self, ActiveModel, Column, Entity, Model};

pub type AdminCapabilityGrants = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Active (not revoked) grants of a user, ordered by capability.
    ///
    /// # Errors
    /// A database error.
    pub async fn active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> std::result::Result<Vec<Self>, DbErr> {
        Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
            .order_by_asc(Column::Capability)
            .all(db)
            .await
    }
}
