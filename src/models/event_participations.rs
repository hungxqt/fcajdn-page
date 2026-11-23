//! Event participation model (design 6.5). Unifies Attendee and Speaker participation
//! on an event-by-event basis.
//!
//! A user may have at most one active participation (registered, pending, or approved)
//! per event across all participation types (enforced by `uq_event_participations_active`).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, sea_query::Expr, DatabaseTransaction, DbBackend,
    FromQueryResult, QuerySelect, RelationTrait, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::event_participations::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use super::events::EventStatus;
use crate::errors::AppError;

/// Statuses that occupy the `uq_event_participations_active` slot of an `(event, user)`
/// (v1.7 adds `waitlisted`, v1.10 adds `revision_requested`).
pub const ACTIVE_STATUSES: [&str; 5] = [
    "registered",
    "pending",
    "waitlisted",
    "revision_requested",
    "approved",
];

pub const CAPACITY_SOURCE_GENERAL: &str = "general";
pub const CAPACITY_SOURCE_TARGETED_EXTRA: &str = "targeted_extra";

/// `event_participations.capacity_source` (`ck_event_participations_capacity_source`, v1.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacitySource {
    General,
    TargetedExtra,
}

impl CapacitySource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::General => CAPACITY_SOURCE_GENERAL,
            Self::TargetedExtra => CAPACITY_SOURCE_TARGETED_EXTRA,
        }
    }
}

impl FromStr for CapacitySource {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            CAPACITY_SOURCE_GENERAL => Ok(Self::General),
            CAPACITY_SOURCE_TARGETED_EXTRA => Ok(Self::TargetedExtra),
            other => Err(AppError::Internal(format!(
                "unknown event_participations.capacity_source in database: {other}"
            ))),
        }
    }
}

/// Disjoint three-way queue provenance classification (`8.24.3`, `FR-FAIR-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueCategory {
    DirectPending,
    PromotedWaitlist,
    TargetedExtra,
}

impl QueueCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DirectPending => "direct_pending",
            Self::PromotedWaitlist => "promoted_waitlist",
            Self::TargetedExtra => "targeted_extra",
        }
    }

    /// Disjoint classification (`8.24.3`):
    /// - `TargetedExtra` when an active (`allocated | consumed`) extra-slot allocation exists OR
    ///   `capacity_source == Some("targeted_extra")`
    /// - else `PromotedWaitlist` when `waitlisted_at` is present
    /// - else `DirectPending`
    #[must_use]
    pub fn classify(
        capacity_source: Option<&str>,
        has_active_extra_slot: bool,
        waitlisted_at_present: bool,
    ) -> Self {
        if has_active_extra_slot || capacity_source == Some(CAPACITY_SOURCE_TARGETED_EXTRA) {
            Self::TargetedExtra
        } else if waitlisted_at_present {
            Self::PromotedWaitlist
        } else {
            Self::DirectPending
        }
    }

    /// Parse `queue_category` query filter on `API-52` (`None` / `"all"` -> `Ok(None)`).
    ///
    /// # Errors
    /// `AppError::ValidationFailed` on `"queue_category"` when unknown.
    pub fn parse_filter(raw: Option<&str>) -> Result<Option<Self>, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(None),
            Some("direct_pending") => Ok(Some(Self::DirectPending)),
            Some("promoted_waitlist") => Ok(Some(Self::PromotedWaitlist)),
            Some("targeted_extra") => Ok(Some(Self::TargetedExtra)),
            Some(_) => Err(AppError::validation(
                "queue_category",
                "invalid_queue_category",
                "Giá trị queue_category không hợp lệ.",
            )),
        }
    }
}

/// Server-side `lifecycle` filter for `API-52` and `API-66` (`8.24.3`: `"all" | "active" | "expired"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LifecycleFilter {
    #[default]
    All,
    /// `e.status = 'published' AND e.starts_at > now()`.
    Active,
    /// `NOT (e.status = 'published' AND e.starts_at > now())`.
    Expired,
}

impl LifecycleFilter {
    /// Parse `lifecycle` query param (`"all"` default, `"active"`, `"expired"`).
    ///
    /// # Errors
    /// `AppError::ValidationFailed` on `"lifecycle"` with code `"invalid_lifecycle"`.
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("active") => Ok(Self::Active),
            Some("expired") => Ok(Self::Expired),
            Some(_) => Err(AppError::validation(
                "lifecycle",
                "invalid_lifecycle",
                "Giá trị lifecycle không hợp lệ.",
            )),
        }
    }
}

/// Primary 1:1 relation from `event_participations` (`id, participation_type`) to
/// `attendee_applications` (`participation_id, participation_type`).
#[must_use]
pub fn attendee_application_relation() -> sea_orm::RelationDef {
    super::_entities::attendee_applications::Relation::EventParticipations1
        .def()
        .rev()
}

/// Priority rank row within `eligible_general_pending` for an event (`(registered_at ASC, id ASC)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralPendingPriorityItem {
    pub participation_id: i64,
    pub participation_pid: Uuid,
    pub user_id: i64,
    pub registered_at: DateTimeWithTimeZone,
    pub priority_rank: i64,
}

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
    RevisionRequested,
    Approved,
    Rejected,
    Withdrawn,
    Revoked,
}

impl SpeakerParticipationStatus {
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

    pub fn capacity_source_enum(&self) -> Result<Option<CapacitySource>, AppError> {
        self.capacity_source.as_deref().map(str::parse).transpose()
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

    /// Batch-count `waitlisted` attendee participations keyed by `event_id` (`API-121`).
    pub async fn waitlisted_counts_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, i64>> {
        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(i64, i64)> = Entity::find()
            .select_only()
            .column(Column::EventId)
            .column_as(Column::Id.count(), "waitlisted_count")
            .filter(Column::ParticipationType.eq(ParticipationType::Attendee.as_str()))
            .filter(Column::Status.eq(RegistrationStatus::Waitlisted.as_str()))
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
    /// Staleness is measured from `COALESCE(aa.promoted_at, ep.registered_at)` so waitlist-promoted
    /// entries are given a fair review window from their promotion timestamp.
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
               LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
              WHERE ep.event_id = ANY($1::bigint[])
                AND ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND COALESCE(aa.promoted_at, ep.registered_at)
                    <= now() - make_interval(hours => $2)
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
               LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
              WHERE ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND COALESCE(aa.promoted_at, ep.registered_at)
                    <= now() - make_interval(hours => $1)
                AND ($2::uuid IS NULL OR e.pid = $2)",
            vec![hours.into(), event_pid_val],
        ))
        .one(db)
        .await?;

        Ok(row.map_or(0, |r| r.cnt))
    }

    /// Count `eligible_general_pending` for a single event (`FR-FAIR-02`, `FR-FAIR-03`):
    /// `0` when the event is not `published` or has already started (`starts_at <= now()`).
    pub async fn eligible_general_pending_count_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<i64> {
        let map = Self::eligible_general_pending_counts_by_event_ids(db, &[event_id]).await?;
        Ok(map.get(&event_id).copied().unwrap_or(0))
    }

    /// Batch-count `eligible_general_pending` keyed by `event_id` (`FR-FAIR-02`, `FR-FAIR-03`).
    pub async fn eligible_general_pending_counts_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, i64>> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            event_id: i64,
            cnt: i64,
        }

        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT ep.event_id, COUNT(*) AS cnt
               FROM event_participations ep
               JOIN events e ON e.id = ep.event_id
               JOIN users u ON u.id = ep.user_id
              WHERE ep.event_id = ANY($1::bigint[])
                AND ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND u.status = 'active'
                AND NOT EXISTS (
                  SELECT 1 FROM event_extra_slot_allocations esa
                   WHERE esa.participation_id = ep.id
                     AND esa.status = 'allocated'
                )
              GROUP BY ep.event_id",
            vec![Value::from(event_ids.to_vec())],
        ))
        .all(db)
        .await?;

        Ok(rows.into_iter().map(|r| (r.event_id, r.cnt)).collect())
    }

    /// Count active `attendee/pending` rows holding an `'allocated'` targeted extra slot on a live
    /// `published` upcoming event (`FR-FAIR-03` `targeted_pending_count`).
    pub async fn targeted_pending_count_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<i64> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            cnt: i64,
        }

        let row = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(*) AS cnt
               FROM event_participations ep
               JOIN events e ON e.id = ep.event_id
               JOIN users u ON u.id = ep.user_id
               JOIN event_extra_slot_allocations esa
                 ON esa.participation_id = ep.id AND esa.status = 'allocated'
              WHERE ep.event_id = $1
                AND ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND u.status = 'active'",
            vec![event_id.into()],
        ))
        .one(db)
        .await?;

        Ok(row.map_or(0, |r| r.cnt))
    }

    /// Compute deterministic 1-based FIFO approval-priority ranks (`(ep.registered_at ASC, ep.id ASC)`)
    /// across `eligible_general_pending` for `event_id` (`FR-FAIR-02`). Returns an empty list if
    /// the event is not `published` or `starts_at <= now()`.
    pub async fn eligible_general_pending_priority_ranks<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Vec<GeneralPendingPriorityItem>> {
        #[derive(Debug, FromQueryResult)]
        struct RankRow {
            participation_id: i64,
            participation_pid: Uuid,
            user_id: i64,
            registered_at: DateTimeWithTimeZone,
        }

        let rows = RankRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT ep.id AS participation_id,
                    ep.pid AS participation_pid,
                    ep.user_id,
                    ep.registered_at
               FROM event_participations ep
               JOIN events e ON e.id = ep.event_id
               JOIN users u ON u.id = ep.user_id
              WHERE ep.event_id = $1
                AND ep.participation_type = 'attendee'
                AND ep.status = 'pending'
                AND e.status = 'published'
                AND e.starts_at > now()
                AND u.status = 'active'
                AND NOT EXISTS (
                  SELECT 1 FROM event_extra_slot_allocations esa
                   WHERE esa.participation_id = ep.id
                     AND esa.status = 'allocated'
                )
              ORDER BY ep.registered_at ASC, ep.id ASC",
            vec![event_id.into()],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .enumerate()
            .map(|(idx, r)| GeneralPendingPriorityItem {
                participation_id: r.participation_id,
                participation_pid: r.participation_pid,
                user_id: r.user_id,
                registered_at: r.registered_at,
                priority_rank: i64::try_from(idx + 1).unwrap_or(i64::MAX),
            })
            .collect())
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

    /// Insert a new `attendee` participation row inside an active transaction (`API-17`, waitlist).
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

    /// Guarded `pending -> registered` attendee approval setting `capacity_source` and `registered_at`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if the expected `pending` row did not transition, or a DB error.
    pub async fn guarded_approve_attendee(
        tx: &DatabaseTransaction,
        participation_id: i64,
        capacity_source: CapacitySource,
        now: DateTimeWithTimeZone,
    ) -> Result<Self, AppError> {
        let result = Entity::update_many()
            .col_expr(
                Column::Status,
                Expr::value(RegistrationStatus::Registered.as_str()),
            )
            .col_expr(
                Column::CapacitySource,
                Expr::value(Some(capacity_source.as_str().to_string())),
            )
            .col_expr(Column::RegisteredAt, Expr::value(now))
            .col_expr(Column::UpdatedAt, Expr::value(now))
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
                "waitlisted" => counts.waitlisted = cnt,
                "pending" => counts.pending = cnt,
                "rejected" => counts.rejected = cnt,
                "cancelled" => counts.cancelled = cnt,
                _ => {}
            }
        }
        Ok(counts)
    }
}

/// Non-registered attendee participation status totals for one event (`API-36`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttendeeStatusCounts {
    pub waitlisted: i64,
    pub pending: i64,
    pub rejected: i64,
    pub cancelled: i64,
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
        assert_eq!(ACTIVE_STATUSES.len(), 5);
        assert!(ACTIVE_STATUSES.contains(&"waitlisted"));
        assert!(ACTIVE_STATUSES.contains(&"revision_requested"));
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

        for c in [CapacitySource::General, CapacitySource::TargetedExtra] {
            assert_eq!(c.as_str().parse::<CapacitySource>().unwrap(), c);
        }
        assert!("other".parse::<CapacitySource>().is_err());

        assert_eq!(
            QueueCategory::classify(None, false, false),
            QueueCategory::DirectPending
        );
        assert_eq!(
            QueueCategory::classify(None, false, true),
            QueueCategory::PromotedWaitlist
        );
        assert_eq!(
            QueueCategory::classify(None, true, true),
            QueueCategory::TargetedExtra
        );
        assert_eq!(
            QueueCategory::classify(Some("targeted_extra"), false, false),
            QueueCategory::TargetedExtra
        );
        assert_eq!(QueueCategory::parse_filter(None).unwrap(), None);
        assert_eq!(QueueCategory::parse_filter(Some("all")).unwrap(), None);
        assert_eq!(
            QueueCategory::parse_filter(Some("targeted_extra")).unwrap(),
            Some(QueueCategory::TargetedExtra)
        );
        assert!(QueueCategory::parse_filter(Some("bad")).is_err());

        assert_eq!(LifecycleFilter::parse(None).unwrap(), LifecycleFilter::All);
        assert_eq!(
            LifecycleFilter::parse(Some("all")).unwrap(),
            LifecycleFilter::All
        );
        assert_eq!(
            LifecycleFilter::parse(Some("active")).unwrap(),
            LifecycleFilter::Active
        );
        assert_eq!(
            LifecycleFilter::parse(Some("expired")).unwrap(),
            LifecycleFilter::Expired
        );
        assert!(LifecycleFilter::parse(Some("future")).is_err());
    }
}
