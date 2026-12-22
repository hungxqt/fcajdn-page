//! Members of browser account groups (`account_session_group_members`), ADR-multi-account 3.3.
//!
//! One row per user per group, pointing at that user's session in this browser. The database
//! enforces at most one group per session (INV-2), one row per user per group (INV-3) and at
//! most five members per group through `slot BETWEEN 1 AND 5` plus `UNIQUE (group_id, slot)`
//! (INV-4).

use chrono::Utc;
use sea_orm::{entity::prelude::*, ActiveValue::Set, DatabaseTransaction, QueryOrder, QuerySelect};

pub use super::_entities::account_session_group_members::{
    self, ActiveModel, Column, Entity, Model,
};
use super::_entities::account_session_groups;
use crate::errors::AppError;

pub type AccountSessionGroupMembers = Entity;

/// Maximum number of accounts per browser group (spec 3.1).
pub const MAX_ACCOUNTS_PER_GROUP: i16 = 5;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

/// The member row of `session_id` together with its group, when that group is live.
///
/// # Errors
/// Database errors.
pub async fn find_live_membership_of_session<C: ConnectionTrait>(
    db: &C,
    session_id: i64,
) -> Result<Option<(Model, account_session_groups::Model)>, AppError> {
    let row = Entity::find()
        .filter(Column::SessionId.eq(session_id))
        .find_also_related(account_session_groups::Entity)
        .filter(account_session_groups::Column::ExpiresAt.gt(Utc::now().fixed_offset()))
        .one(db)
        .await?;
    Ok(row.and_then(|(member, group)| group.map(|g| (member, g))))
}

/// A member of `group_id` by its public id (`account_id` in the API).
///
/// # Errors
/// Database errors.
pub async fn find_in_group_by_pid<C: ConnectionTrait>(
    db: &C,
    group_id: i64,
    pid: Uuid,
) -> Result<Option<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::GroupId.eq(group_id))
        .filter(Column::Pid.eq(pid))
        .one(db)
        .await?)
}

/// Lock every member row of `group_id` (`FOR UPDATE`) in ascending id order (ADR 3.8).
///
/// # Errors
/// Database errors.
pub async fn list_for_group_for_update_in_tx(
    tx: &DatabaseTransaction,
    group_id: i64,
) -> Result<Vec<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::GroupId.eq(group_id))
        .order_by_asc(Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?)
}

/// Lowest slot in `1..=MAX_ACCOUNTS_PER_GROUP` that no member uses, or `None` when full.
#[must_use]
pub fn lowest_free_slot(members: &[Model]) -> Option<i16> {
    (1..=MAX_ACCOUNTS_PER_GROUP).find(|slot| members.iter().all(|m| m.slot != *slot))
}

/// Insert a member row. Uniqueness violations map to `AccountGroupChanged`.
///
/// # Errors
/// `AccountGroupChanged` on a concurrent conflicting insert, or database errors.
pub async fn insert_in_tx(
    tx: &DatabaseTransaction,
    group_id: i64,
    user_id: i64,
    session_id: i64,
    slot: i16,
) -> Result<Model, AppError> {
    let now = Utc::now().fixed_offset();
    Ok(ActiveModel {
        pid: Set(Uuid::new_v4()),
        group_id: Set(group_id),
        user_id: Set(user_id),
        session_id: Set(Some(session_id)),
        slot: Set(slot),
        added_at: Set(now),
        last_active_at: Set(now),
        ..Default::default()
    }
    .insert(tx)
    .await?)
}

impl Model {
    /// Point this member at `session_id` and mark it active now. The caller holds the row lock.
    ///
    /// # Errors
    /// `AccountGroupChanged` when the session already belongs to another member, or database
    /// errors.
    pub async fn repoint_session_in_tx(
        self,
        tx: &DatabaseTransaction,
        session_id: i64,
    ) -> Result<Self, AppError> {
        let mut am: ActiveModel = self.into();
        am.session_id = Set(Some(session_id));
        am.last_active_at = Set(Utc::now().fixed_offset());
        Ok(am.update(tx).await?)
    }

    /// Delete this member row.
    ///
    /// # Errors
    /// Database errors.
    pub async fn delete_in_tx(self, tx: &DatabaseTransaction) -> Result<(), AppError> {
        Entity::delete_by_id(self.id).exec(tx).await?;
        Ok(())
    }

    /// Set `last_active_at = now()`.
    ///
    /// # Errors
    /// Database errors.
    pub async fn touch_last_active_in_tx(self, tx: &DatabaseTransaction) -> Result<Self, AppError> {
        let mut am: ActiveModel = self.into();
        am.last_active_at = Set(Utc::now().fixed_offset());
        Ok(am.update(tx).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(slot: i16) -> Model {
        let now = Utc::now().fixed_offset();
        Model {
            id: i64::from(slot),
            pid: Uuid::new_v4(),
            group_id: 1,
            user_id: i64::from(slot),
            session_id: Some(i64::from(slot)),
            slot,
            added_at: now,
            last_active_at: now,
        }
    }

    #[test]
    fn lowest_free_slot_starts_at_one() {
        assert_eq!(lowest_free_slot(&[]), Some(1));
    }

    #[test]
    fn lowest_free_slot_fills_gaps_first() {
        assert_eq!(lowest_free_slot(&[member(1), member(3)]), Some(2));
        assert_eq!(lowest_free_slot(&[member(2), member(1)]), Some(3));
    }

    /// MA-T15-01 (unit part): a full group has no free slot.
    #[test]
    fn lowest_free_slot_is_none_when_full() {
        let full: Vec<_> = (1..=MAX_ACCOUNTS_PER_GROUP).map(member).collect();
        assert_eq!(lowest_free_slot(&full), None);
    }
}
