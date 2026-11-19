//! Append-only approval priority override audit trail (`attendee_approval_priority_audits`,
//! design `6.20.3`, `FR-FAIR-02`, `API-50`).

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{prelude::DateTimeWithTimeZone, ActiveValue::Set, DatabaseTransaction, QueryOrder};
use uuid::Uuid;

pub use super::_entities::attendee_approval_priority_audits::{
    ActiveModel, Column, Entity, Model, Relation,
};
use crate::errors::AppError;

pub const OVERRIDE_REASON_MIN_LENGTH: usize = 1;
pub const OVERRIDE_REASON_MAX_LENGTH: usize = 500;

pub const CATEGORY_DIRECT_PENDING: &str = "direct_pending";
pub const CATEGORY_PROMOTED_WAITLIST: &str = "promoted_waitlist";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityAuditQueueCategory {
    DirectPending,
    PromotedWaitlist,
}

impl PriorityAuditQueueCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DirectPending => CATEGORY_DIRECT_PENDING,
            Self::PromotedWaitlist => CATEGORY_PROMOTED_WAITLIST,
        }
    }
}

impl FromStr for PriorityAuditQueueCategory {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            CATEGORY_DIRECT_PENDING => Ok(Self::DirectPending),
            CATEGORY_PROMOTED_WAITLIST => Ok(Self::PromotedWaitlist),
            other => Err(AppError::Internal(format!(
                "unknown attendee_approval_priority_audits.selected_queue_category: {other}"
            ))),
        }
    }
}

/// Parameters to append one immutable approval-priority override audit row at the leaf step of
/// `API-50`.
#[derive(Debug, Clone)]
pub struct NewApprovalPriorityAudit<'a> {
    pub event_id: i64,
    pub selected_participation_id: i64,
    pub selected_application_id: i64,
    pub selected_user_id: i64,
    pub selected_registered_at: DateTimeWithTimeZone,
    pub selected_queue_category: PriorityAuditQueueCategory,
    pub priority_rank: i64,
    pub ahead_count: i64,
    pub skipped_head_participation_id: i64,
    pub skipped_head_user_id: i64,
    pub skipped_head_registered_at: DateTimeWithTimeZone,
    pub general_seats_remaining_before: i32,
    pub actor_id: i64,
    pub override_reason: &'a str,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "attendee_approval_priority_audits is append-only".to_string(),
            ));
        }
        let mut this = self;
        if !this.pid.is_set() {
            this.pid = Set(Uuid::new_v4());
        }
        Ok(this)
    }
}

impl Model {
    /// Parse `selected_queue_category` into [`PriorityAuditQueueCategory`].
    ///
    /// # Errors
    /// `AppError::Internal` if the stored value is unknown.
    pub fn selected_queue_category_enum(&self) -> Result<PriorityAuditQueueCategory, AppError> {
        self.selected_queue_category.parse()
    }

    /// Insert one immutable approval priority override audit record inside an open transaction.
    ///
    /// # Errors
    /// A database error (including constraint violations).
    pub async fn record_in_tx(
        tx: &DatabaseTransaction,
        entry: NewApprovalPriorityAudit<'_>,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            event_id: Set(entry.event_id),
            selected_participation_id: Set(entry.selected_participation_id),
            selected_application_id: Set(entry.selected_application_id),
            selected_user_id: Set(entry.selected_user_id),
            selected_registered_at: Set(entry.selected_registered_at),
            selected_queue_category: Set(entry.selected_queue_category.as_str().to_string()),
            priority_rank: Set(entry.priority_rank),
            ahead_count: Set(entry.ahead_count),
            skipped_head_participation_id: Set(entry.skipped_head_participation_id),
            skipped_head_user_id: Set(entry.skipped_head_user_id),
            skipped_head_registered_at: Set(entry.skipped_head_registered_at),
            general_seats_remaining_before: Set(entry.general_seats_remaining_before),
            actor_id: Set(entry.actor_id),
            override_reason: Set(entry.override_reason.to_string()),
            ..Default::default()
        }
        .insert(tx)
        .await?)
    }

    /// Find the priority override audit record for a given `selected_participation_id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_selected_participation_id<C: ConnectionTrait>(
        db: &C,
        selected_participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SelectedParticipationId.eq(selected_participation_id))
            .one(db)
            .await?)
    }

    /// List all priority override audit records for an event (`created_at DESC, id DESC`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_round_trips_and_rejects_unknown() {
        for c in [
            PriorityAuditQueueCategory::DirectPending,
            PriorityAuditQueueCategory::PromotedWaitlist,
        ] {
            assert_eq!(c.as_str().parse::<PriorityAuditQueueCategory>().unwrap(), c);
        }
        assert!("targeted_extra"
            .parse::<PriorityAuditQueueCategory>()
            .is_err());
    }
}
