//! Event participation model (design 6.5). Unifies Attendee and Speaker participation
//! on an event-by-event basis.
//!
//! A user may have at most one active participation (registered, pending, or approved)
//! per event across all participation types (enforced by `uq_event_participations_active`).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{prelude::DateTimeWithTimeZone, DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::event_participations::{self, ActiveModel, Column, Entity, Model};
use super::events::EventStatus;
use crate::errors::AppError;

/// Statuses that occupy the `uq_event_participations_active` slot of an `(event, user)`
/// (v1.7 adds `waitlisted`).
pub const ACTIVE_STATUSES: [&str; 4] = ["registered", "pending", "waitlisted", "approved"];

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
    Waitlisted,
    Pending,
    Registered,
    Rejected,
    Cancelled,
}

impl RegistrationStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waitlisted => "waitlisted",
            Self::Pending => "pending",
            Self::Registered => "registered",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
        }
    }
}

impl FromStr for RegistrationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "waitlisted" => Ok(Self::Waitlisted),
            "pending" => Ok(Self::Pending),
            "registered" => Ok(Self::Registered),
            "rejected" => Ok(Self::Rejected),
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
        ("attendee", "rejected", _) => "rejected",
        ("attendee", "waitlisted", EventStatus::Cancelled) => "event_cancelled",
        ("attendee", "waitlisted", EventStatus::Completed) => "event_completed",
        ("attendee", "waitlisted", EventStatus::Draft | EventStatus::Published) => "waitlisted",
        ("attendee", "pending", EventStatus::Cancelled) => "event_cancelled",
        ("attendee", "pending", EventStatus::Completed) => "event_completed",
        ("attendee", "pending", EventStatus::Draft | EventStatus::Published) => "pending",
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

/// Time-aware effective status for any participation (design 6.5, v1.4 `application_expired`).
#[must_use]
pub fn effective_status_for_participation_at(
    participation_type: &str,
    status: &str,
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: chrono::DateTime<chrono::Utc>,
) -> &'static str {
    if participation_type == "attendee"
        && status == "pending"
        && event_status == EventStatus::Published
        && now >= event_starts_at.to_utc()
    {
        return "application_expired";
    }
    if participation_type == "attendee"
        && status == "waitlisted"
        && event_status == EventStatus::Published
        && now >= event_starts_at.to_utc()
    {
        return "waitlist_expired";
    }
    effective_status_for_participation(participation_type, status, event_status)
}

/// Time-aware effective status for Attendee registrations (design 6.5, 8.7.1).
#[must_use]
pub fn effective_attendee_status(
    registration: RegistrationStatus,
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: chrono::DateTime<chrono::Utc>,
) -> &'static str {
    if registration == RegistrationStatus::Pending
        && event_status == EventStatus::Published
        && now >= event_starts_at.to_utc()
    {
        return "application_expired";
    }
    if registration == RegistrationStatus::Waitlisted
        && event_status == EventStatus::Published
        && now >= event_starts_at.to_utc()
    {
        return "waitlist_expired";
    }
    effective_status(registration, event_status)
}

/// Backward compatibility helper for Attendee registrations without start-time comparison.
#[must_use]
pub const fn effective_status(
    registration: RegistrationStatus,
    event: EventStatus,
) -> &'static str {
    match (registration, event) {
        (RegistrationStatus::Cancelled, _) => "cancelled",
        (RegistrationStatus::Rejected, _) => "rejected",
        (RegistrationStatus::Waitlisted, EventStatus::Cancelled) => "event_cancelled",
        (RegistrationStatus::Waitlisted, EventStatus::Completed) => "event_completed",
        (RegistrationStatus::Waitlisted, EventStatus::Draft | EventStatus::Published) => {
            "waitlisted"
        }
        (RegistrationStatus::Pending, EventStatus::Cancelled) => "event_cancelled",
        (RegistrationStatus::Pending, EventStatus::Completed) => "event_completed",
        (RegistrationStatus::Pending, EventStatus::Draft | EventStatus::Published) => "pending",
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

    /// `SELECT ... FOR UPDATE` locking all participations (across types and history) for
    /// `(event_id, user_id)` in ascending `id` order (design 6.11.8).
    pub async fn find_all_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` locking all attendee participation rows (including historical
    /// `cancelled`/`rejected` rows) for `(event_id, user_id)` in ascending `id` order.
    pub async fn find_attendee_rows_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Count all `attendee` participations for `(event_id, user_id)` across all statuses
    /// (including pre-v1.4 historical rows, design 2.3.5 / Q55 `max_applications_per_event`).
    pub async fn count_attendee_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<u64> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .count(db)
            .await?)
    }

    /// Count `attendee` participations in `pending` status for one event (design 6.4, §5.5 acyclic).
    pub async fn pending_application_count_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<i64> {
        let count = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .count(db)
            .await?;
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// Batch-count `pending` attendee applications keyed by `event_id` (design 8.6.1 API-30, §5.5).
    pub async fn pending_application_counts_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, i64>> {
        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(i64, i64)> = Entity::find()
            .select_only()
            .column(Column::EventId)
            .column_as(Column::Id.count(), "pending_count")
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .filter(Column::EventId.is_in(event_ids.iter().copied()))
            .group_by(Column::EventId)
            .into_tuple::<(i64, i64)>()
            .all(db)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// Count `attendee` participations in `pending` status for one user (design 2.8 FR-ADM-01 API-44).
    pub async fn pending_application_count_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<i64> {
        let count = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .count(db)
            .await?;
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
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
            .filter(Column::Status.is_in(ACTIVE_STATUSES))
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
            assert_eq!(
                effective_status(RegistrationStatus::Rejected, event),
                "rejected"
            );
        }
        assert_eq!(
            effective_status(RegistrationStatus::Pending, EventStatus::Published),
            "pending"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Pending, EventStatus::Cancelled),
            "event_cancelled"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Pending, EventStatus::Completed),
            "event_completed"
        );
        assert_eq!(
            effective_status(RegistrationStatus::Pending, EventStatus::Draft),
            "pending"
        );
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

        let now = chrono::Utc::now();
        let future: DateTimeWithTimeZone = (now + chrono::Duration::hours(1)).into();
        let past: DateTimeWithTimeZone = (now - chrono::Duration::seconds(1)).into();
        let exact: DateTimeWithTimeZone = now.into();
        assert_eq!(
            effective_attendee_status(
                RegistrationStatus::Pending,
                EventStatus::Published,
                future,
                now
            ),
            "pending"
        );
        assert_eq!(
            effective_attendee_status(
                RegistrationStatus::Pending,
                EventStatus::Published,
                past,
                now
            ),
            "application_expired"
        );
        assert_eq!(
            effective_attendee_status(
                RegistrationStatus::Pending,
                EventStatus::Published,
                exact,
                now
            ),
            "application_expired"
        );
        assert_eq!(
            effective_attendee_status(
                RegistrationStatus::Pending,
                EventStatus::Cancelled,
                past,
                now
            ),
            "event_cancelled"
        );
        assert_eq!(
            effective_attendee_status(
                RegistrationStatus::Pending,
                EventStatus::Completed,
                past,
                now
            ),
            "event_completed"
        );
    }

    #[test]
    fn effective_status_for_participation_table() {
        let now = chrono::Utc::now();
        let future: DateTimeWithTimeZone = (now + chrono::Duration::hours(1)).into();
        let past: DateTimeWithTimeZone = (now - chrono::Duration::hours(1)).into();
        assert_eq!(
            effective_status_for_participation("attendee", "pending", EventStatus::Published),
            "pending"
        );
        assert_eq!(
            effective_status_for_participation("attendee", "rejected", EventStatus::Published),
            "rejected"
        );
        assert_eq!(
            effective_status_for_participation_at(
                "attendee",
                "pending",
                EventStatus::Published,
                past,
                now
            ),
            "application_expired"
        );
        assert_eq!(
            effective_status_for_participation_at(
                "attendee",
                "pending",
                EventStatus::Published,
                future,
                now
            ),
            "pending"
        );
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
    fn waitlisted_effective_status_table() {
        let now = chrono::Utc::now();
        let future: DateTimeWithTimeZone = (now + chrono::Duration::hours(1)).into();
        let past: DateTimeWithTimeZone = (now - chrono::Duration::hours(1)).into();
        let exact: DateTimeWithTimeZone = now.into();
        for (event, starts, expected) in [
            (EventStatus::Published, future, "waitlisted"),
            (EventStatus::Published, past, "waitlist_expired"),
            (EventStatus::Published, exact, "waitlist_expired"),
            (EventStatus::Cancelled, past, "event_cancelled"),
            (EventStatus::Cancelled, future, "event_cancelled"),
            (EventStatus::Completed, past, "event_completed"),
        ] {
            assert_eq!(
                effective_attendee_status(RegistrationStatus::Waitlisted, event, starts, now),
                expected,
                "{event:?}"
            );
            assert_eq!(
                effective_status_for_participation_at("attendee", "waitlisted", event, starts, now),
                expected,
                "{event:?}"
            );
        }
        assert_eq!(
            effective_status(RegistrationStatus::Waitlisted, EventStatus::Published),
            "waitlisted"
        );
        assert_eq!(
            effective_status_for_participation("attendee", "waitlisted", EventStatus::Published),
            "waitlisted"
        );
        assert_eq!(ACTIVE_STATUSES.len(), 4);
        assert!(ACTIVE_STATUSES.contains(&"waitlisted"));
    }

    #[test]
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            RegistrationStatus::Waitlisted,
            RegistrationStatus::Pending,
            RegistrationStatus::Registered,
            RegistrationStatus::Rejected,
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
