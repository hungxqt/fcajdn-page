//! Event participation model (design 6.5). Unifies Attendee and Speaker participation
//! on an event-by-event basis.
//!
//! A user may have at most one active participation (registered, pending, or approved)
//! per event across all participation types (enforced by `uq_event_participations_active`).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, sea_query::Expr, DatabaseTransaction, DbBackend,
    FromQueryResult, JoinType, QuerySelect, RelationTrait, Select, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::event_participations::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use super::events::EventStatus;
use crate::errors::AppError;

/// Legacy union of all active statuses across both participation types. The database now keeps
/// one active row per type (`uq_ep_active_*_per_event_user`); callers that assumed a single active
/// row per `(event, user)` are migrated to [`active_statuses_for`] in Task 3 (v1.7 added
/// `waitlisted`, v1.10 `revision_requested`).
pub const ACTIVE_STATUSES: [&str; 4] = ["registered", "pending", "revision_requested", "approved"];

/// Active attendee statuses (`uq_ep_active_attendee_per_event_user`).
pub const ACTIVE_ATTENDEE_STATUSES: [&str; 2] = ["registered", "pending"];

/// Active speaker statuses (`uq_ep_active_speaker_per_event_user`).
pub const ACTIVE_SPEAKER_STATUSES: [&str; 3] = ["pending", "revision_requested", "approved"];

/// Active co-speaker statuses (`uq_ep_active_co_speaker_per_event_user`).
pub const ACTIVE_CO_SPEAKER_STATUSES: [&str; 1] = ["approved"];

/// The active statuses of one participation type (at most one active row per type, `INV-03`).
#[must_use]
pub fn active_statuses_for(participation_type: ParticipationType) -> &'static [&'static str] {
    match participation_type {
        ParticipationType::Attendee => &ACTIVE_ATTENDEE_STATUSES,
        ParticipationType::Speaker => &ACTIVE_SPEAKER_STATUSES,
        ParticipationType::CoSpeaker => &ACTIVE_CO_SPEAKER_STATUSES,
    }
}

/// Who cancelled an attendee row (`event_participations.cancelled_by`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelledBy {
    User,
    Admin,
    System,
}

/// Pre-event RSVP reconfirmation lifecycle (`event_participations.reconfirmation_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconfirmationStatus {
    NotRequested,
    Pending,
    Confirmed,
    Released,
    AutoReleased,
}

impl ReconfirmationStatus {
    pub const ALL: [Self; 5] = [
        Self::NotRequested,
        Self::Pending,
        Self::Confirmed,
        Self::Released,
        Self::AutoReleased,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotRequested => "not_requested",
            Self::Pending => "pending",
            Self::Confirmed => "confirmed",
            Self::Released => "released",
            Self::AutoReleased => "auto_released",
        }
    }
}

impl FromStr for ReconfirmationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "not_requested" => Ok(Self::NotRequested),
            "pending" => Ok(Self::Pending),
            "confirmed" => Ok(Self::Confirmed),
            "released" => Ok(Self::Released),
            "auto_released" => Ok(Self::AutoReleased),
            other => Err(AppError::Internal(format!(
                "unknown event_participations.reconfirmation_status in database: {other}"
            ))),
        }
    }
}

/// `cancel_reason` stored when approving a speaker proposal closes the user's attendee row.
/// The user-facing `closed_reason: "converted_to_speaker"` is derived from it.
pub const CONVERTED_TO_SPEAKER_REASON: &str = "Converted to speaker";

impl CancelledBy {
    pub const ALL: [Self; 3] = [Self::User, Self::Admin, Self::System];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Admin => "admin",
            Self::System => "system",
        }
    }
}

impl FromStr for CancelledBy {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "admin" => Ok(Self::Admin),
            "system" => Ok(Self::System),
            other => Err(AppError::Internal(format!(
                "unknown event_participations.cancelled_by in database: {other}"
            ))),
        }
    }
}

/// Primary 1:1 relation from `event_participations` (`id, participation_type`) to
/// `attendee_applications` (`participation_id, participation_type`).
#[must_use]
pub fn attendee_application_relation() -> sea_orm::RelationDef {
    super::_entities::attendee_applications::Relation::EventParticipations
        .def()
        .rev()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipationType {
    Attendee,
    Speaker,
    CoSpeaker,
}

impl ParticipationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attendee => "attendee",
            Self::Speaker => "speaker",
            Self::CoSpeaker => "co_speaker",
        }
    }
}

impl FromStr for ParticipationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "attendee" => Ok(Self::Attendee),
            "speaker" => Ok(Self::Speaker),
            "co_speaker" => Ok(Self::CoSpeaker),
            other => Err(AppError::Internal(format!(
                "unknown participation type in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Pending,
    Registered,
    Rejected,
    Cancelled,
    Revoked,
}

impl RegistrationStatus {
    pub const ALL: [Self; 5] = [
        Self::Pending,
        Self::Registered,
        Self::Rejected,
        Self::Cancelled,
        Self::Revoked,
    ];

    /// Statuses that occupy the attendee slot of an `(event, user)`; mirrored by the predicate of
    /// `uq_ep_active_attendee_per_event_user`. `waitlisted` is a legacy status (Phase 2 removes it)
    /// and no longer holds the slot.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Registered)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Registered => "registered",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Revoked => "revoked",
        }
    }
}

impl FromStr for RegistrationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "registered" => Ok(Self::Registered),
            "rejected" => Ok(Self::Rejected),
            "cancelled" => Ok(Self::Cancelled),
            "revoked" => Ok(Self::Revoked),
            other => Err(AppError::Internal(format!(
                "unknown registration status in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerParticipationStatus {
    Pending,
    RevisionRequested,
    Approved,
    Rejected,
    Withdrawn,
    Revoked,
}

impl SpeakerParticipationStatus {
    pub const ALL: [Self; 6] = [
        Self::Pending,
        Self::RevisionRequested,
        Self::Approved,
        Self::Rejected,
        Self::Withdrawn,
        Self::Revoked,
    ];

    /// Statuses that occupy the speaker slot of an `(event, user)`; mirrored by the predicate of
    /// `uq_ep_active_speaker_per_event_user`.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::RevisionRequested | Self::Approved
        )
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::RevisionRequested => "revision_requested",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
            Self::Revoked => "revoked",
        }
    }
}

impl FromStr for SpeakerParticipationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "revision_requested" => Ok(Self::RevisionRequested),
            "approved" => Ok(Self::Approved),
            "rejected" => Ok(Self::Rejected),
            "withdrawn" => Ok(Self::Withdrawn),
            "revoked" => Ok(Self::Revoked),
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
        ("attendee", "revoked", _) => "revoked",
        ("attendee", "pending", EventStatus::Cancelled) => "event_cancelled",
        ("attendee", "pending", EventStatus::Completed) => "event_completed",
        ("attendee", "pending", EventStatus::Draft | EventStatus::Published) => "pending",
        ("attendee", "registered", EventStatus::Cancelled) => "event_cancelled",
        ("attendee", "registered", EventStatus::Completed) => "event_completed",
        ("attendee", "registered", EventStatus::Draft | EventStatus::Published) => "registered",
        ("speaker", "pending", EventStatus::Cancelled) => "event_cancelled",
        ("speaker", "pending", EventStatus::Completed) => "event_completed",
        ("speaker", "pending", EventStatus::Draft | EventStatus::Published) => "pending",
        ("speaker", "revision_requested", EventStatus::Cancelled) => "event_cancelled",
        ("speaker", "revision_requested", EventStatus::Completed) => "event_completed",
        ("speaker", "revision_requested", EventStatus::Draft | EventStatus::Published) => {
            "revision_requested"
        }
        ("speaker", "approved", EventStatus::Cancelled) => "event_cancelled",
        ("speaker", "approved", EventStatus::Completed) => "event_completed",
        ("speaker", "approved", EventStatus::Draft | EventStatus::Published) => "approved",
        ("speaker", "rejected", _) => "rejected",
        ("speaker", "withdrawn", _) => "withdrawn",
        ("speaker", "revoked", _) => "revoked",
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
        (RegistrationStatus::Revoked, _) => "revoked",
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

#[derive(Debug, Clone, FromQueryResult)]
pub struct RosterRow {
    pub application_id: Option<i64>,
    pub name: String,
    pub email: String,
    pub participation_type: String,
    pub status: String,
    pub topic_title: Option<String>,
    pub ticket_code: Option<String>,
    pub checked_in_at: Option<DateTimeWithTimeZone>,
    pub registered_at: DateTimeWithTimeZone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosterInclude {
    Confirmed,
    All,
}

impl RosterInclude {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some("all") => Self::All,
            _ => Self::Confirmed,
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
    pub async fn find_roster_for_event<C: ConnectionTrait + sea_orm::TransactionTrait>(
        db: &C,
        event_id: i64,
        include: RosterInclude,
        participation_type: Option<&str>,
    ) -> ModelResult<Vec<RosterRow>> {
        let tx = db
            .begin_with_config(
                Some(sea_orm::IsolationLevel::RepeatableRead),
                Some(sea_orm::AccessMode::ReadOnly),
            )
            .await?;

        #[derive(Debug, FromQueryResult)]
        struct RegclassRow {
            has_tickets: bool,
            has_check_ins: bool,
        }
        let reg = RegclassRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT (to_regclass('event_tickets') IS NOT NULL) AS has_tickets, \
             (to_regclass('event_check_ins') IS NOT NULL) AS has_check_ins",
        ))
        .one(&tx)
        .await?
        .unwrap_or(RegclassRow {
            has_tickets: false,
            has_check_ins: false,
        });

        let ticket_col = if reg.has_tickets {
            "et.ticket_code"
        } else {
            "NULL::varchar AS ticket_code"
        };
        let ticket_join = if reg.has_tickets {
            "LEFT JOIN event_tickets et ON et.participation_id = ep.id"
        } else {
            ""
        };
        let (check_in_col, check_in_join) = match (reg.has_tickets, reg.has_check_ins) {
            (true, true) => (
                "COALESCE(ci_by_ticket.checked_in_at, CASE WHEN ep.status IN ('registered', 'approved') THEN ci_by_person.checked_in_at END) AS checked_in_at",
                "LEFT JOIN event_check_ins ci_by_ticket ON ci_by_ticket.ticket_id = et.id \
                 LEFT JOIN event_check_ins ci_by_person ON ci_by_person.event_id = ep.event_id AND ci_by_person.user_id = ep.user_id",
            ),
            (false, true) => (
                "CASE WHEN ep.status IN ('registered', 'approved') THEN ci_by_person.checked_in_at END AS checked_in_at",
                "LEFT JOIN event_check_ins ci_by_person ON ci_by_person.event_id = ep.event_id AND ci_by_person.user_id = ep.user_id",
            ),
            (_, false) => ("NULL::timestamptz AS checked_in_at", ""),
        };

        let status_filter = match include {
            RosterInclude::Confirmed => "AND ep.status IN ('registered', 'approved')",
            RosterInclude::All => "",
        };
        let mut params: Vec<Value> = vec![event_id.into()];
        let type_filter = if let Some(pt) = participation_type {
            params.push(pt.into());
            "AND ep.participation_type = $2::text"
        } else {
            ""
        };

        let sql = format!(
            r"SELECT aa.id AS application_id, u.name, u.email, ep.participation_type, ep.status, ss.topic_title,
       {ticket_col}, {check_in_col}, ep.registered_at
  FROM event_participations ep
  JOIN users u ON u.id = ep.user_id
  LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
  LEFT JOIN speaker_submissions ss ON ss.participation_id = ep.id
  {ticket_join}
  {check_in_join}
 WHERE ep.event_id = $1::bigint
   {status_filter}
   {type_filter}
 ORDER BY ep.participation_type DESC, lower(u.name) ASC, ep.id ASC"
        );

        let rows = RosterRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            &sql,
            params,
        ))
        .all(&tx)
        .await?;
        sea_orm::TransactionSession::commit(tx).await?;
        Ok(rows)
    }

    /// Project one CSV row per attendee using only one-to-one joins.
    /// The caller supplies the ordered attendee selection with its users join.
    pub async fn find_attendee_roster<C: ConnectionTrait>(
        db: &C,
        attendees: Select<Entity>,
        limit: u64,
    ) -> Result<Vec<RosterRow>, DbErr> {
        use super::_entities::{attendee_applications, event_check_ins, event_tickets, users};

        let person_check_in = Entity::belongs_to(event_check_ins::Entity)
            .from((Column::EventId, Column::UserId))
            .to((
                event_check_ins::Column::EventId,
                event_check_ins::Column::UserId,
            ))
            .into();
        attendees
            .join(JoinType::LeftJoin, attendee_application_relation())
            .join(JoinType::LeftJoin, Relation::EventTickets.def())
            .join(
                JoinType::LeftJoin,
                event_tickets::Relation::EventCheckIns.def(),
            )
            .join_as(JoinType::LeftJoin, person_check_in, "check_in_by_person")
            .select_only()
            .column_as(attendee_applications::Column::Id, "application_id")
            .column(users::Column::Name)
            .column(users::Column::Email)
            .column(Column::ParticipationType)
            .column(Column::Status)
            .expr_as(Expr::cust("NULL::text"), "topic_title")
            .column(event_tickets::Column::TicketCode)
            .expr_as(
                Expr::cust(
                    r#"COALESCE("event_check_ins"."checked_in_at",
                          CASE WHEN "event_participations"."status" = 'registered'
                               THEN "check_in_by_person"."checked_in_at" END)"#,
                ),
                "checked_in_at",
            )
            .column(Column::RegisteredAt)
            .limit(limit)
            .into_model::<RosterRow>()
            .all(db)
            .await
    }

    pub fn participation_type_enum(&self) -> Result<ParticipationType, AppError> {
        self.participation_type.parse()
    }

    pub fn registration_status_enum(&self) -> Result<RegistrationStatus, AppError> {
        self.status.parse()
    }

    /// Backward compatibility alias for `registration_status_enum`.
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

    /// The active speaker row of `(event_id, user_id)`, if any. At most one exists
    /// (`uq_ep_active_speaker_per_event_user`), so `.one()` is exact here.
    pub async fn find_active_speaker<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Speaker.as_str()))
            .filter(Column::Status.is_in(ACTIVE_SPEAKER_STATUSES))
            .one(db)
            .await?)
    }

    /// The active approved co-speaker row of `(event_id, user_id)`, if any.
    pub async fn find_active_co_speaker<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::CoSpeaker.as_str()))
            .filter(Column::Status.is_in(ACTIVE_CO_SPEAKER_STATUSES))
            .one(db)
            .await?)
    }

    /// Ensure an active `co_speaker/approved` participation exists for `(event_id, user_id)` inside `tx`.
    pub async fn ensure_approved_co_speaker_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        if let Some(existing) = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::CoSpeaker.as_str()))
            .filter(Column::Status.eq("approved"))
            .lock_exclusive()
            .one(tx)
            .await?
        {
            return Ok(existing);
        }
        Self::insert_participation(
            tx,
            event_id,
            user_id,
            ParticipationType::CoSpeaker,
            "approved",
            now,
        )
        .await
    }

    /// Transition an active `co_speaker/approved` participation row to `target_status` (`revoked` or `withdrawn`).
    pub async fn close_co_speaker_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
        target_status: &str,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Vec<i64>> {
        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::CoSpeaker.as_str()))
            .filter(Column::Status.eq("approved"))
            .all(tx)
            .await?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = rows.into_iter().map(|r| r.id).collect();
        Entity::update_many()
            .col_expr(Column::Status, Expr::value(target_status))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.is_in(ids.clone()))
            .filter(Column::Status.eq("approved"))
            .exec(tx)
            .await?;
        Ok(ids)
    }

    /// The attendee row a viewer sees for `(event_id, user_id)`, with its applicant-visible status:
    /// `registered`, else `pending`, else `revoked`, else the latest `rejected` row. A `cancelled`
    /// history is invisible.
    pub async fn find_viewer_attendee<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<(Self, RegistrationStatus)>> {
        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.is_in([
                RegistrationStatus::Registered.as_str(),
                RegistrationStatus::Pending.as_str(),
                RegistrationStatus::Revoked.as_str(),
                RegistrationStatus::Rejected.as_str(),
            ]))
            .all(db)
            .await?;
        let mut best: Option<(Self, RegistrationStatus)> = None;
        for row in rows {
            let Ok(visible) = RegistrationStatus::from_str(&row.status) else {
                continue;
            };
            let rank = |s: RegistrationStatus| match s {
                RegistrationStatus::Registered => 0,
                RegistrationStatus::Pending => 1,
                RegistrationStatus::Revoked => 2,
                _ => 3,
            };
            let better = best
                .as_ref()
                .is_none_or(|(cur, cur_vis)| (rank(visible), -row.id) < (rank(*cur_vis), -cur.id));
            if better {
                best = Some((row, visible));
            }
        }
        Ok(best)
    }

    /// The `(participation_type, status)` pair that decides admission-based policies (online URL,
    /// shared-slide download) for a viewer who may hold an attendee and a speaker row at once:
    /// an admitting row first (`speaker/approved`, then `attendee/registered`), otherwise the
    /// attendee side (`pending`), otherwise the active speaker row.
    pub async fn find_viewer_admission_pair<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<(String, String)>> {
        let speaker = Self::find_active_speaker(db, event_id, user_id).await?;
        let co_speaker = Self::find_active_co_speaker(db, event_id, user_id).await?;
        let attendee = Self::find_viewer_attendee(db, event_id, user_id)
            .await?
            .filter(|(_, visible)| {
                !matches!(
                    visible,
                    RegistrationStatus::Rejected | RegistrationStatus::Revoked
                )
            });
        if let Some(s) = speaker.as_ref().filter(|s| s.status == "approved") {
            return Ok(Some((s.participation_type.clone(), s.status.clone())));
        }
        if let Some(cs) = co_speaker {
            return Ok(Some((cs.participation_type, cs.status)));
        }
        if let Some((a, visible)) = attendee {
            return Ok(Some((
                a.participation_type.clone(),
                visible.as_str().to_string(),
            )));
        }
        Ok(speaker.map(|s| (s.participation_type, s.status)))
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

    /// Parse `reconfirmation_status` into [`ReconfirmationStatus`].
    ///
    /// # Errors
    /// `AppError::Internal` if the database value is outside `ck_event_participations_reconfirmation_status`.
    pub fn reconfirmation_status_enum(&self) -> Result<ReconfirmationStatus, AppError> {
        self.reconfirmation_status.parse()
    }

    /// Lock all `attendee/pending` rows for `event_id` in ascending `id` order (`5.13.2` step `(2)`).
    pub async fn find_pending_attendees_for_event_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Lock all `attendee` rows matching `pids` on `event_id` in ascending `id` order (`API-86`).
    pub async fn find_attendees_by_pids_for_event_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        pids: &[Uuid],
    ) -> ModelResult<Vec<Self>> {
        if pids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Pid.is_in(pids.iter().copied()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Lock all `attendee` rows matching `pids` on `event_id` in ascending `id` order (`API-116`).
    pub async fn find_event_attendees_by_pids_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        pids: &[Uuid],
    ) -> ModelResult<Vec<Self>> {
        Self::find_attendees_by_pids_for_event_for_update(tx, event_id, pids).await
    }

    /// Count stale `attendee/pending` rows on a single upcoming `published` event (`Q57`/`Q60`).
    ///
    /// Staleness is measured from `ep.registered_at`.
    pub async fn stale_pending_count_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        stale_hours: u32,
    ) -> ModelResult<i64> {
        let map = Self::stale_pending_counts_by_event_ids(db, &[event_id], stale_hours).await?;
        Ok(map.get(&event_id).copied().unwrap_or(0))
    }

    /// Batch-count stale `attendee/pending` rows keyed by `event_id` across upcoming `published`
    /// events in a single query (`Q57`/`Q60`).
    pub async fn stale_pending_counts_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
        stale_hours: u32,
    ) -> ModelResult<HashMap<i64, i64>> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            event_id: i64,
            cnt: i64,
        }

        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let hours = i32::try_from(stale_hours.max(1)).unwrap_or(i32::MAX);
        let rows = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT ep.event_id, COUNT(*) AS cnt
               FROM event_participations ep
               JOIN events e ON e.id = ep.event_id
              WHERE ep.event_id = ANY($1::bigint[])
                AND ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND ep.registered_at <= now() - make_interval(hours => $2)
              GROUP BY ep.event_id",
            vec![Value::from(event_ids.to_vec()), hours.into()],
        ))
        .all(db)
        .await?;

        Ok(rows.into_iter().map(|r| (r.event_id, r.cnt)).collect())
    }

    /// Count stale `attendee/pending` rows for the global admin review queue (`API-52`),
    /// optionally scoped to a single event PID (`Q57`/`Q60`).
    pub async fn stale_pending_count_for_queue<C: ConnectionTrait>(
        db: &C,
        event_pid: Option<Uuid>,
        stale_hours: u32,
    ) -> ModelResult<i64> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            cnt: i64,
        }

        let hours = i32::try_from(stale_hours.max(1)).unwrap_or(i32::MAX);
        let event_pid_val = Value::Uuid(event_pid);
        let row = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(*) AS cnt
               FROM event_participations ep
               JOIN events e ON e.id = ep.event_id
              WHERE ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND ep.registered_at <= now() - make_interval(hours => $1)
                AND ($2::uuid IS NULL OR e.pid = $2)",
            vec![hours.into(), event_pid_val],
        ))
        .one(db)
        .await?;

        Ok(row.map_or(0, |r| r.cnt))
    }
    async fn insert_participation<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        participation_type: ParticipationType,
        status: &str,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        let model = ActiveModel {
            pid: sea_orm::ActiveValue::Set(Uuid::new_v4()),
            event_id: sea_orm::ActiveValue::Set(event_id),
            user_id: sea_orm::ActiveValue::Set(user_id),
            participation_type: sea_orm::ActiveValue::Set(participation_type.as_str().to_string()),
            status: sea_orm::ActiveValue::Set(status.to_string()),
            registered_at: sea_orm::ActiveValue::Set(now),
            cancelled_at: sea_orm::ActiveValue::Set(None),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(model, db).await?)
    }

    /// Insert a new `pending` `speaker` participation row inside an active transaction (`API-21`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_pending_speaker<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        Self::insert_participation(
            db,
            event_id,
            user_id,
            ParticipationType::Speaker,
            SpeakerParticipationStatus::Pending.as_str(),
            now,
        )
        .await
    }

    /// Find any participation row by primary key `id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).one(db).await?)
    }

    /// `SELECT ... FOR SHARE` by primary key `id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_id_for_share(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).lock_shared().one(tx).await?)
    }

    /// `SELECT ... FOR UPDATE` by primary key `id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_id_for_update(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).lock_exclusive().one(tx).await?)
    }

    /// Insert a new `attendee` participation row inside an active transaction (`API-17`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_attendee<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        status: RegistrationStatus,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        Self::insert_participation(
            db,
            event_id,
            user_id,
            ParticipationType::Attendee,
            status.as_str(),
            now,
        )
        .await
    }

    /// Guarded `pending -> registered` attendee approval setting `registered_at`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if the expected `pending` row did not transition, or a DB error.
    pub async fn guarded_approve_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        Self::guarded_approve_attendee_with_reconfirmation(tx, participation_id, false, now).await
    }

    /// Guarded `pending -> registered` attendee transition, optionally initializing
    /// `reconfirmation_status = 'confirmed'` when approved inside the reconfirmation window.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if the expected `pending` row did not transition, or a DB error.
    pub async fn guarded_approve_attendee_with_reconfirmation(
        tx: &DatabaseTransaction,
        participation_id: i64,
        confirm_reconfirmation: bool,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let mut query = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RegistrationStatus::Registered.as_str()),
            )
            .col_expr(Column::RegisteredAt, Expr::value(now))
            .col_expr(Column::UpdatedAt, Expr::value(now));
        if confirm_reconfirmation {
            query = query
                .col_expr(
                    Column::ReconfirmationStatus,
                    Expr::value(ReconfirmationStatus::Confirmed.as_str()),
                )
                .col_expr(Column::ReconfirmationRespondedAt, Expr::value(Some(now)));
        }
        let result = query
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 participation approval transition for id {participation_id}, affected {}",
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("updated participation missing".into()))
    }

    /// Guarded `from_status -> revoked` attendee transition that records revocation cancel log
    /// (`cancelled_at`, `cancelled_from_status`, `cancelled_by`, `cancel_reason`).
    ///
    /// # Errors
    /// Returns `AppError::Internal` if zero rows matched `from_status`, or a DB error.
    pub async fn guarded_revoke_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        from_status: RegistrationStatus,
        reason: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Self, AppError> {
        let now_fixed = now.fixed_offset();
        let result = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RegistrationStatus::Revoked.as_str()),
            )
            .col_expr(Column::CancelledAt, Expr::value(Some(now_fixed)))
            .col_expr(
                Column::CancelledFromStatus,
                Expr::value(Some(from_status.as_str().to_string())),
            )
            .col_expr(
                Column::CancelledBy,
                Expr::value(Some(CancelledBy::Admin.as_str().to_string())),
            )
            .col_expr(Column::CancelReason, Expr::value(Some(reason.to_string())))
            .col_expr(Column::UpdatedAt, Expr::value(now_fixed))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(from_status.as_str()))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 participation revocation ({} -> revoked) for id {participation_id}, affected {}",
                from_status.as_str(),
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("revoked participation missing".into()))
    }

    /// Guarded `registered` RSVP confirmation update (`not_requested | pending -> confirmed`).
    pub async fn guarded_confirm_reconfirmation(
        tx: &DatabaseTransaction,
        participation_id: i64,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let result = Entity::update_many()
            .col_expr(
                Column::ReconfirmationStatus,
                Expr::value(ReconfirmationStatus::Confirmed.as_str()),
            )
            .col_expr(Column::ReconfirmationRespondedAt, Expr::value(Some(now)))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(RegistrationStatus::Registered.as_str()))
            .filter(Column::ReconfirmationStatus.is_in([
                ReconfirmationStatus::NotRequested.as_str(),
                ReconfirmationStatus::Pending.as_str(),
            ]))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 reconfirmation confirmation transition for id {participation_id}, affected {}",
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("confirmed participation missing".into()))
    }

    /// Guarded `registered -> cancelled` transition for RSVP seat release or opt-in auto-release.
    pub async fn guarded_release_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        reconfirmation_status: ReconfirmationStatus,
        cancelled_by: CancelledBy,
        cancel_reason: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Self, AppError> {
        let now_fixed = now.fixed_offset();
        let result = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RegistrationStatus::Cancelled.as_str()),
            )
            .col_expr(Column::CancelledAt, Expr::value(Some(now_fixed)))
            .col_expr(
                Column::CancelledFromStatus,
                Expr::value(Some(RegistrationStatus::Registered.as_str().to_string())),
            )
            .col_expr(
                Column::CancelledBy,
                Expr::value(Some(cancelled_by.as_str().to_string())),
            )
            .col_expr(
                Column::CancelReason,
                Expr::value(Some(cancel_reason.to_string())),
            )
            .col_expr(
                Column::ReconfirmationStatus,
                Expr::value(reconfirmation_status.as_str()),
            )
            .col_expr(
                Column::ReconfirmationRespondedAt,
                Expr::value(Some(now_fixed)),
            )
            .col_expr(Column::UpdatedAt, Expr::value(now_fixed))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(RegistrationStatus::Registered.as_str()))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 participation RSVP release for id {participation_id}, affected {}",
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("released participation missing".into()))
    }

    /// Guarded attendee status transition (`from_status -> to_status`) enforcing `WHERE status = from_status`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if zero rows matched `from_status`, or a DB error.
    pub async fn guarded_transition_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        from_status: RegistrationStatus,
        to_status: RegistrationStatus,
        cancelled_at: Option<chrono::DateTime<chrono::Utc>>,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let mut query = Entity::update_many()
            .col_expr(Column::Status, Expr::value(to_status.as_str()))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(from_status.as_str()));

        if let Some(ts) = cancelled_at {
            query = query.col_expr(Column::CancelledAt, Expr::value(Some(ts.fixed_offset())));
        }

        let result = query.exec(tx).await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 participation transition ({} -> {}) for id {participation_id}, affected {}",
                from_status.as_str(),
                to_status.as_str(),
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("updated participation missing".into()))
    }

    /// Guarded `from_status -> cancelled` attendee transition that writes the cancel log
    /// (`cancelled_at`, `cancelled_from_status`, `cancelled_by`, `cancel_reason`; plan 2.7).
    ///
    /// `logged_from_status` is `None` when the applicant-visible state was not a real approval
    /// state (a masked rejection), so the row can never be counted by tracking.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if zero rows matched `from_status`, or a DB error.
    pub async fn guarded_cancel_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        from_status: RegistrationStatus,
        logged_from_status: Option<RegistrationStatus>,
        cancelled_by: CancelledBy,
        cancel_reason: Option<String>,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Self, AppError> {
        let now_fixed = now.fixed_offset();
        let result = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RegistrationStatus::Cancelled.as_str()),
            )
            .col_expr(Column::CancelledAt, Expr::value(Some(now_fixed)))
            .col_expr(
                Column::CancelledFromStatus,
                Expr::value(logged_from_status.map(|s| s.as_str().to_string())),
            )
            .col_expr(
                Column::CancelledBy,
                Expr::value(Some(cancelled_by.as_str().to_string())),
            )
            .col_expr(Column::CancelReason, Expr::value(cancel_reason))
            .col_expr(Column::UpdatedAt, Expr::value(now_fixed))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::Status.eq(from_status.as_str()))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 participation cancellation ({} -> cancelled) for id {participation_id}, affected {}",
                from_status.as_str(),
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("updated participation missing".into()))
    }

    /// Guarded speaker transition (`from_status -> to_status`) enforcing `WHERE status = from_status`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if zero rows matched `from_status`, or a DB error.
    pub async fn guarded_transition_speaker(
        tx: &DatabaseTransaction,
        participation_id: i64,
        from_status: SpeakerParticipationStatus,
        to_status: SpeakerParticipationStatus,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let result = Entity::update_many()
            .col_expr(Column::Status, Expr::value(to_status.as_str()))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.eq(participation_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Speaker.as_str()))
            .filter(Column::Status.eq(from_status.as_str()))
            .exec(tx)
            .await?;
        if result.rows_affected != 1 {
            return Err(AppError::Internal(format!(
                "expected 1 speaker transition ({} -> {}) for id {participation_id}, affected {}",
                from_status.as_str(),
                to_status.as_str(),
                result.rows_affected
            )));
        }
        Entity::find_by_id(participation_id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("updated speaker participation missing".into()))
    }

    /// Aggregate `attendee` participation counts by status for one event (`API-36`).
    ///
    /// # Errors
    /// A database error.
    pub async fn attendee_status_counts_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<AttendeeStatusCounts> {
        let status_counts: Vec<(String, i64)> = Entity::find()
            .select_only()
            .column(Column::Status)
            .column_as(Column::Id.count(), "cnt")
            .filter(Column::EventId.eq(event_id))
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .group_by(Column::Status)
            .into_tuple::<(String, i64)>()
            .all(db)
            .await?;

        let mut counts = AttendeeStatusCounts::default();
        for (st, cnt) in status_counts {
            match st.as_str() {
                "pending" => counts.pending = cnt,
                "rejected" => counts.rejected = cnt,
                "cancelled" => counts.cancelled = cnt,
                "revoked" => counts.revoked = cnt,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// Reconfirmation summary totals for one event (`API-36` / `P1-F04`).
    pub async fn reconfirmation_counts_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<ReconfirmationCounts> {
        #[derive(Debug, FromQueryResult)]
        struct Row {
            reconfirmation_status: String,
            status: String,
            cnt: i64,
        }

        let rows = Row::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT reconfirmation_status, status, COUNT(*)::bigint AS cnt \
               FROM event_participations \
              WHERE event_id = $1::bigint \
                AND participation_type = 'attendee' \
              GROUP BY reconfirmation_status, status",
            vec![event_id.into()],
        ))
        .all(db)
        .await?;

        let mut counts = ReconfirmationCounts::default();
        for r in rows {
            match (r.reconfirmation_status.as_str(), r.status.as_str()) {
                ("confirmed", "registered") => counts.confirmed += r.cnt,
                ("pending", "registered") => counts.pending += r.cnt,
                ("not_requested", "registered") => counts.not_requested += r.cnt,
                ("released", _) => counts.released += r.cnt,
                ("auto_released", _) => counts.auto_released += r.cnt,
                _ => {}
            }
        }
        Ok(counts)
    }
}

/// RSVP reconfirmation summary counts for one event (`API-36`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReconfirmationCounts {
    pub confirmed: i64,
    pub pending: i64,
    pub released: i64,
    pub auto_released: i64,
    pub not_requested: i64,
}

/// Non-registered attendee participation status totals for one event (`API-36`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttendeeStatusCounts {
    pub pending: i64,
    pub rejected: i64,
    pub cancelled: i64,
    pub revoked: i64,
}

impl ActiveModel {
    async fn set_speaker_status<C: ConnectionTrait>(
        mut self,
        db: &C,
        status: SpeakerParticipationStatus,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = sea_orm::ActiveValue::Set(status.as_str().to_string());
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Transition a speaker participation to `approved` (`API-40`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_approved<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.set_speaker_status(db, SpeakerParticipationStatus::Approved, now)
            .await
    }

    /// Transition a speaker participation to `rejected` (`API-41`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_rejected<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.set_speaker_status(db, SpeakerParticipationStatus::Rejected, now)
            .await
    }

    /// Transition a speaker participation to `withdrawn` with `cancelled_at = Some(now)` (`API-25`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_withdrawn<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.cancelled_at = sea_orm::ActiveValue::Set(Some(now));
        self.set_speaker_status(db, SpeakerParticipationStatus::Withdrawn, now)
            .await
    }

    /// Transition an `approved` speaker participation to `revoked` (`API-98`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_revoked<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.set_speaker_status(db, SpeakerParticipationStatus::Revoked, now)
            .await
    }

    /// Transition a `pending` speaker participation to `revision_requested` (`API-99`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_revision_requested<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.set_speaker_status(db, SpeakerParticipationStatus::RevisionRequested, now)
            .await
    }

    /// Transition a `revision_requested` speaker participation back to `pending` (`API-100`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_speaker_pending<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.set_speaker_status(db, SpeakerParticipationStatus::Pending, now)
            .await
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
    fn status_round_trips_and_rejects_unknown() {
        for s in [
            RegistrationStatus::Pending,
            RegistrationStatus::Registered,
            RegistrationStatus::Rejected,
            RegistrationStatus::Cancelled,
            RegistrationStatus::Revoked,
        ] {
            assert_eq!(s.as_str().parse::<RegistrationStatus>().unwrap(), s);
        }
        assert!("nope".parse::<RegistrationStatus>().is_err());

        for t in [
            ParticipationType::Attendee,
            ParticipationType::Speaker,
            ParticipationType::CoSpeaker,
        ] {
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

    fn sorted(statuses: &[&'static str]) -> Vec<&'static str> {
        let mut v = statuses.to_vec();
        v.sort_unstable();
        v
    }

    #[test]
    fn active_status_sets_follow_the_state_machines_per_type() {
        let attendee: Vec<&str> = RegistrationStatus::ALL
            .iter()
            .filter(|s| s.is_active())
            .map(|s| s.as_str())
            .collect();
        let speaker: Vec<&str> = SpeakerParticipationStatus::ALL
            .iter()
            .filter(|s| s.is_active())
            .map(|s| s.as_str())
            .collect();
        assert_eq!(sorted(&attendee), sorted(&ACTIVE_ATTENDEE_STATUSES));
        assert_eq!(sorted(&speaker), sorted(&ACTIVE_SPEAKER_STATUSES));
        assert_eq!(sorted(&ACTIVE_ATTENDEE_STATUSES), ["pending", "registered"]);
        assert_eq!(
            sorted(&ACTIVE_SPEAKER_STATUSES),
            ["approved", "pending", "revision_requested"]
        );
        assert_eq!(
            active_statuses_for(ParticipationType::Attendee),
            &ACTIVE_ATTENDEE_STATUSES[..]
        );
        assert_eq!(
            active_statuses_for(ParticipationType::Speaker),
            &ACTIVE_SPEAKER_STATUSES[..]
        );
        assert_eq!(
            active_statuses_for(ParticipationType::CoSpeaker),
            &ACTIVE_CO_SPEAKER_STATUSES[..]
        );
    }

    #[test]
    fn terminal_statuses_are_not_active() {
        for s in ["rejected", "cancelled", "revoked"] {
            assert!(!s.parse::<RegistrationStatus>().unwrap().is_active(), "{s}");
        }
        for s in ["rejected", "withdrawn", "revoked"] {
            assert!(
                !s.parse::<SpeakerParticipationStatus>().unwrap().is_active(),
                "{s}"
            );
        }
    }

    #[test]
    fn cancelled_by_round_trips_and_rejects_unknown() {
        for c in CancelledBy::ALL {
            assert_eq!(c.as_str().parse::<CancelledBy>().unwrap(), c);
        }
        assert_eq!(
            CancelledBy::ALL.map(CancelledBy::as_str),
            ["user", "admin", "system"]
        );
        assert!("operator".parse::<CancelledBy>().is_err());
    }

    #[test]
    fn reconfirmation_status_round_trips_and_rejects_unknown() {
        for s in ReconfirmationStatus::ALL {
            assert_eq!(s.as_str().parse::<ReconfirmationStatus>().unwrap(), s);
        }
        assert_eq!(
            ReconfirmationStatus::ALL.map(ReconfirmationStatus::as_str),
            [
                "not_requested",
                "pending",
                "confirmed",
                "released",
                "auto_released"
            ]
        );
        assert!("waitlisted".parse::<ReconfirmationStatus>().is_err());
    }
}
