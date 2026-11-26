//! Per-(event, user) self-service participation restrictions created by admin revocation.
//!
//! When an organizer/admin revokes a user's attendee registration or speaker proposal on an event,
//! an `active` restriction is recorded on `(event_id, user_id)` so self-service attendee
//! registrations, speaker proposals, and co-speaker acceptances for the same event are blocked.
//! Restrictions do not expire on logout, are never cleared by rejections, and may only be lifted
//! explicitly by a global admin with an audit trail.

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    sea_query::Expr, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use uuid::Uuid;

pub use super::_entities::event_participation_restrictions::{
    self, ActiveModel, Column, Entity, Model,
};
use crate::errors::AppError;

pub type EventParticipationRestrictions = Entity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestrictionStatus {
    Active,
    Lifted,
}

impl RestrictionStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Lifted => "lifted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestrictionSourceType {
    Attendee,
    Speaker,
}

impl RestrictionSourceType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attendee => "attendee",
            Self::Speaker => "speaker",
        }
    }
}

impl Model {
    /// Return the currently `active` restriction for `(event_id, user_id)`, if any.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(RestrictionStatus::Active.as_str()))
            .one(db)
            .await
    }

    /// Lock and return the currently `active` restriction for `(event_id, user_id)` (`FOR UPDATE`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_for_event_user_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(RestrictionStatus::Active.as_str()))
            .lock_exclusive()
            .one(tx)
            .await
    }

    /// Return the most recent restriction (active or lifted) for `(event_id, user_id)`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_latest_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .order_by_desc(Column::Id)
            .one(db)
            .await
    }

    /// Batch-load currently `active` restrictions for a set of user IDs on one event.
    ///
    /// # Errors
    /// A database error.
    pub async fn active_map_for_event_users<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_ids: &[i64],
    ) -> Result<HashMap<i64, Self>, DbErr> {
        if user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.is_in(user_ids.iter().copied()))
            .filter(Column::Status.eq(RestrictionStatus::Active.as_str()))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|row| (row.user_id, row)).collect())
    }

    /// Batch-load currently `active` restrictions for a set of `(event_id, user_id)` pairs.
    ///
    /// # Errors
    /// A database error.
    pub async fn active_map_for_pairs<C: ConnectionTrait>(
        db: &C,
        pairs: &[(i64, i64)],
    ) -> Result<HashMap<(i64, i64), Self>, DbErr> {
        if pairs.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_pairs: Vec<(i64, i64)> = pairs.to_vec();
        unique_pairs.sort_unstable();
        unique_pairs.dedup();
        let mut cond = sea_orm::Condition::any();
        for (event_id, user_id) in unique_pairs {
            cond = cond.add(
                sea_orm::Condition::all()
                    .add(Column::EventId.eq(event_id))
                    .add(Column::UserId.eq(user_id)),
            );
        }
        let rows = Entity::find()
            .filter(Column::Status.eq(RestrictionStatus::Active.as_str()))
            .filter(cond)
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| ((row.event_id, row.user_id), row))
            .collect())
    }

    /// Ensure an `active` self-service revocation restriction exists for `(event_id, user_id)` in `tx`.
    ///
    /// If an active restriction already exists for the pair (for instance when both an attendee
    /// application and a speaker proposal on the same event are revoked), returns the existing
    /// active row without violating `uq_event_participation_restrictions_active`.
    ///
    /// # Errors
    /// Returns a database error if locking or insertion fails.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_active_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
        source_participation_id: i64,
        source_type: RestrictionSourceType,
        reason: &str,
        created_by: i64,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        if let Some(existing) =
            Self::find_active_for_event_user_for_update(tx, event_id, user_id).await?
        {
            return Ok(existing);
        }
        let inserted = ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event_id),
            user_id: Set(user_id),
            source_participation_id: Set(source_participation_id),
            source_participation_type: Set(source_type.as_str().to_string()),
            status: Set(RestrictionStatus::Active.as_str().to_string()),
            reason: Set(reason.to_string()),
            created_by: Set(Some(created_by)),
            created_at: Set(now),
            lifted_by: Set(None),
            lifted_at: Set(None),
            lift_reason: Set(None),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(tx)
        .await?;
        Ok(inserted)
    }

    /// Explicitly lift the `active` self-service restriction on `(event_id, user_id)` inside `tx`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if an unexpected multi-row update occurs, or a DB error.
    pub async fn lift_active_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
        lifted_by: i64,
        lift_reason: &str,
        now: DateTimeWithTimeZone,
    ) -> Result<Option<Self>, AppError> {
        let Some(active) =
            Self::find_active_for_event_user_for_update(tx, event_id, user_id).await?
        else {
            return Ok(None);
        };
        let update = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RestrictionStatus::Lifted.as_str()),
            )
            .col_expr(Column::LiftedBy, Expr::value(Some(lifted_by)))
            .col_expr(Column::LiftedAt, Expr::value(Some(now)))
            .col_expr(
                Column::LiftReason,
                Expr::value(Some(lift_reason.to_string())),
            )
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.eq(active.id))
            .filter(Column::Status.eq(RestrictionStatus::Active.as_str()))
            .exec(tx)
            .await?;
        if update.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 active restriction lift for id {}, affected {}",
                active.id, update.rows_affected
            )));
        }
        let updated = Entity::find_by_id(active.id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("lifted restriction row missing".into()))?;
        Ok(Some(updated))
    }

    /// Touch timestamp helper when no rows matched.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.status == RestrictionStatus::Active.as_str()
    }

    /// Current UTC timestamp alias.
    #[must_use]
    pub fn now_fixed() -> DateTimeWithTimeZone {
        Utc::now().fixed_offset()
    }
}
