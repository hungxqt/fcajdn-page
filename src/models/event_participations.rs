//! Event participation model (design 6.5). Unifies Attendee and Speaker participation
//! on an event-by-event basis.
//!
//! A user may have at most one active participation (registered, pending, or approved)
//! per event across all participation types (enforced by `uq_event_participations_active`).

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::event_participations::{self, ActiveModel, Column, Entity, Model};
use super::events::EventStatus;
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipationType {
    Attendee,
    Speaker,
}

impl ParticipationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attendee => "attendee",
            Self::Speaker => "speaker",
        }
    }
}

impl FromStr for ParticipationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "attendee" => Ok(Self::Attendee),
            "speaker" => Ok(Self::Speaker),
            other => Err(AppError::Internal(format!(
                "unknown participation type in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Registered,
    Cancelled,
}

impl RegistrationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Cancelled => "cancelled",
        }
    }
}

impl FromStr for RegistrationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "registered" => Ok(Self::Registered),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(AppError::Internal(format!(
                "unknown registration status in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerParticipationStatus {
    Pending,
    Approved,
    Rejected,
    Withdrawn,
}

impl SpeakerParticipationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
        }
    }
}

impl FromStr for SpeakerParticipationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "rejected" => Ok(Self::Rejected),
            "withdrawn" => Ok(Self::Withdrawn),
            other => Err(AppError::Internal(format!(
                "unknown speaker participation status in database: {other}"
            ))),
        }
    }
}

/// The effective status shown to the user, derived from the participation and its event (design 6.5).
#[must_use]
pub fn effective_status_for_participation(
    participation_type: &str,
    status: &str,
    event_status: EventStatus,
) -> &'static str {
    match (participation_type, status, event_status) {
        ("attendee", "cancelled", _) => "cancelled",
        ("attendee", "registered", EventStatus::Cancelled) => "event_cancelled",
        ("attendee", "registered", EventStatus::Completed) => "event_completed",
        ("attendee", "registered", EventStatus::Draft | EventStatus::Published) => "registered",
        ("speaker", "pending", EventStatus::Cancelled) => "event_cancelled",
        ("speaker", "pending", EventStatus::Completed) => "event_completed",
        ("speaker", "pending", EventStatus::Draft | EventStatus::Published) => "pending",
        ("speaker", "approved", EventStatus::Cancelled) => "event_cancelled",
        ("speaker", "approved", EventStatus::Completed) => "event_completed",
        ("speaker", "approved", EventStatus::Draft | EventStatus::Published) => "approved",
        ("speaker", "rejected", _) => "rejected",
        ("speaker", "withdrawn", _) => "withdrawn",
        _ => "unknown",
    }
}

/// Backward compatibility helper for Attendee registrations.
#[must_use]
pub const fn effective_status(
    registration: RegistrationStatus,
    event: EventStatus,
) -> &'static str {
    match (registration, event) {
        (RegistrationStatus::Cancelled, _) => "cancelled",
        (RegistrationStatus::Registered, EventStatus::Cancelled) => "event_cancelled",
        (RegistrationStatus::Registered, EventStatus::Completed) => "event_completed",
        (RegistrationStatus::Registered, EventStatus::Draft | EventStatus::Published) => {
            "registered"
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    pub fn participation_type_enum(&self) -> Result<ParticipationType, AppError> {
        self.participation_type.parse()
    }

    pub fn registration_status_enum(&self) -> Result<RegistrationStatus, AppError> {
        self.status.parse()
    }

    /// Backward compatibility alias for registration_status_enum.
    pub fn status_enum(&self) -> Result<RegistrationStatus, AppError> {
        self.registration_status_enum()
    }

    pub fn speaker_status_enum(&self) -> Result<SpeakerParticipationStatus, AppError> {
        self.status.parse()
    }

    /// `SELECT ... FOR UPDATE` by (event_id, user_id) for an attendee participation.
    pub async fn find_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Self::find_attendee_for_update(tx, event_id, user_id).await
    }

    /// `SELECT ... FOR UPDATE` by (event_id, user_id, participation_type).
    pub async fn find_by_type_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
        participation_type: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(participation_type))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` for an attendee participation.
    pub async fn find_attendee_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Self::find_by_type_for_update(tx, event_id, user_id, ParticipationType::Attendee.as_str())
            .await
    }

    /// `SELECT ... FOR UPDATE` finding any active participation for (event_id, user_id).
    pub async fn find_active_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.is_in(["registered", "pending", "approved"]))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by public id.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find participation by public id if owned by `user_id`.
    pub async fn find_own_by_pid<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Find attendee participation by public id if owned by `user_id`.
    pub async fn find_own_attendee_by_pid<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .one(db)
            .await?)
    }

    /// Reactivates a cancelled attendee registration or creates a new one (design 6.5).
    /// Returns `None` if the user is already actively registered.
    pub async fn reactivate_or_create_attendee(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        let existing = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?;

        if let Some(existing) = existing {
            if existing.status == RegistrationStatus::Registered.as_str() {
                return Ok(None);
            }
            let mut active: ActiveModel = existing.into();
            active.status = ActiveValue::Set(RegistrationStatus::Registered.as_str().to_string());
            active.registered_at = ActiveValue::Set(chrono::Utc::now().into());
            active.cancelled_at = ActiveValue::Set(None);
            active.updated_at = ActiveValue::Set(chrono::Utc::now().into());
            let updated = active.update(tx).await?;
            Ok(Some(updated))
        } else {
            let new_model = ActiveModel {
                pid: ActiveValue::Set(Uuid::new_v4()),
                event_id: ActiveValue::Set(event_id),
                user_id: ActiveValue::Set(user_id),
                participation_type: ActiveValue::Set(
                    ParticipationType::Attendee.as_str().to_string(),
                ),
                status: ActiveValue::Set(RegistrationStatus::Registered.as_str().to_string()),
                registered_at: ActiveValue::Set(chrono::Utc::now().into()),
                cancelled_at: ActiveValue::Set(None),
                ..Default::default()
            };
            let inserted = new_model.insert(tx).await?;
            Ok(Some(inserted))
        }
    }

    /// Backward compatibility wrapper for `reactivate_or_create_attendee`.
    pub async fn upsert_registered(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Self::reactivate_or_create_attendee(tx, event_id, user_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENTS: [EventStatus; 4] = [
        EventStatus::Draft,
        EventStatus::Published,
        EventStatus::Cancelled,
        EventStatus::Completed,
    ];

    #[test]
    fn effective_status_table() {
        for event in EVENTS {
            assert_eq!(
                effective_status(RegistrationStatus::Cancelled, event),
                "cancelled"
            );
        }
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Published),
            "registered"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Cancelled),
            "event_cancelled"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Completed),
            "event_completed"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Registered, EventStatus::Draft),
            "registered"
        );
    }

    #[test]
    fn effective_status_for_participation_table() {
        assert_eq!(
            effective_status_for_participation("attendee", "cancelled", EventStatus::Published),
            "cancelled"
        );
        assert_eq!(
            effective_status_for_participation("attendee", "registered", EventStatus::Cancelled),
            "event_cancelled"
        );
        assert_eq!(
            effective_status_for_participation("speaker", "pending", EventStatus::Published),
            "pending"
        );
        assert_eq!(
            effective_status_for_participation("speaker", "approved", EventStatus::Published),
            "approved"
        );
        assert_eq!(
            effective_status_for_participation("speaker", "rejected", EventStatus::Published),
            "rejected"
        );
        assert_eq!(
            effective_status_for_participation("speaker", "withdrawn", EventStatus::Published),
            "withdrawn"
        );
    }

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            RegistrationStatus::Registered,
            RegistrationStatus::Cancelled,
        ] {
            assert_eq!(s.as_str().parse::<RegistrationStatus>().unwrap(), s);
        }
        assert!("nope".parse::<RegistrationStatus>().is_err());

        for t in [ParticipationType::Attendee, ParticipationType::Speaker] {
            assert_eq!(t.as_str().parse::<ParticipationType>().unwrap(), t);
        }
        assert!("nope".parse::<ParticipationType>().is_err());

        for p in [
            SpeakerParticipationStatus::Pending,
            SpeakerParticipationStatus::Approved,
            SpeakerParticipationStatus::Rejected,
            SpeakerParticipationStatus::Withdrawn,
        ] {
            assert_eq!(p.as_str().parse::<SpeakerParticipationStatus>().unwrap(), p);
        }
        assert!("nope".parse::<SpeakerParticipationStatus>().is_err());
    }
}
