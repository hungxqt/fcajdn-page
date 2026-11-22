//! Non-deleted targeted extra-slot allocations (`event_extra_slot_allocations`,
//! design `6.20.4`, `FR-XSLOT-01..08`, `5.13.2`).
//!
//! Global lock order (design `5.13.2`):
//! `events -> event_participations (id ASC) -> attendee_applications (id ASC) -> event_extra_slot_allocations (id ASC) -> users (id ASC) -> leaf inserts`.

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveValue::Set, DatabaseTransaction, DbBackend,
    FromQueryResult, QueryOrder, QuerySelect, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::event_extra_slot_allocations::{
    ActiveModel, Column, Entity, Model, Relation,
};
use super::events::EventStatus;
use crate::errors::AppError;

pub const REASON_MIN_LENGTH: usize = 1;
pub const REASON_MAX_LENGTH: usize = 500;

pub const STATUS_ALLOCATED: &str = "allocated";
pub const STATUS_CONSUMED: &str = "consumed";
pub const STATUS_REVOKED: &str = "revoked";
pub const STATUS_RELEASED_WITHDRAWN: &str = "released_withdrawn";
pub const STATUS_RELEASED_REJECTED: &str = "released_rejected";
pub const STATUS_RELEASED_CANCELLED: &str = "released_cancelled";
pub const STATUS_VOIDED_EVENT_CANCELLED: &str = "voided_event_cancelled";
pub const STATUS_EXPIRED: &str = "expired";

/// Statuses occupying the `uq_extra_slot_active_participation` and
/// `uq_extra_slot_active_event_beneficiary` partial unique indexes.
pub const ACTIVE_ALLOCATION_STATUSES: [&str; 2] = [STATUS_ALLOCATED, STATUS_CONSUMED];

/// Terminal released statuses summed into `released_extra_count` (`FR-FAIR-03`).
pub const RELEASED_ALLOCATION_STATUSES: [&str; 5] = [
    STATUS_REVOKED,
    STATUS_RELEASED_WITHDRAWN,
    STATUS_RELEASED_REJECTED,
    STATUS_RELEASED_CANCELLED,
    STATUS_VOIDED_EVENT_CANCELLED,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraSlotStatus {
    Allocated,
    Consumed,
    Revoked,
    ReleasedWithdrawn,
    ReleasedRejected,
    ReleasedCancelled,
    VoidedEventCancelled,
    Expired,
}

impl ExtraSlotStatus {
    pub const ALL: [Self; 8] = [
        Self::Allocated,
        Self::Consumed,
        Self::Revoked,
        Self::ReleasedWithdrawn,
        Self::ReleasedRejected,
        Self::ReleasedCancelled,
        Self::VoidedEventCancelled,
        Self::Expired,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allocated => STATUS_ALLOCATED,
            Self::Consumed => STATUS_CONSUMED,
            Self::Revoked => STATUS_REVOKED,
            Self::ReleasedWithdrawn => STATUS_RELEASED_WITHDRAWN,
            Self::ReleasedRejected => STATUS_RELEASED_REJECTED,
            Self::ReleasedCancelled => STATUS_RELEASED_CANCELLED,
            Self::VoidedEventCancelled => STATUS_VOIDED_EVENT_CANCELLED,
            Self::Expired => STATUS_EXPIRED,
        }
    }

    #[must_use]
    pub const fn is_active_in_db(self) -> bool {
        matches!(self, Self::Allocated | Self::Consumed)
    }

    #[must_use]
    pub const fn is_released_group(self) -> bool {
        matches!(
            self,
            Self::Revoked
                | Self::ReleasedWithdrawn
                | Self::ReleasedRejected
                | Self::ReleasedCancelled
                | Self::VoidedEventCancelled
        )
    }

    /// Time-aware effective status (`FR-FAIR-06`, `8.24.4`): an unconsumed `'allocated'` row on a
    /// `published` event whose `starts_at <= now` derives `"expired"` dynamically without
    /// mutating the stored DB column (allowing `API-32` rescheduling into the future to revive it).
    #[must_use]
    pub fn effective_status(
        self,
        event_status: EventStatus,
        event_starts_at: DateTimeWithTimeZone,
        now: DateTime<Utc>,
    ) -> &'static str {
        match (self, event_status) {
            (Self::Allocated, EventStatus::Published) if now >= event_starts_at.to_utc() => {
                STATUS_EXPIRED
            }
            (Self::Allocated, EventStatus::Completed) => STATUS_EXPIRED,
            (Self::Allocated, EventStatus::Cancelled) => STATUS_VOIDED_EVENT_CANCELLED,
            _ => self.as_str(),
        }
    }
}

impl FromStr for ExtraSlotStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            STATUS_ALLOCATED => Ok(Self::Allocated),
            STATUS_CONSUMED => Ok(Self::Consumed),
            STATUS_REVOKED => Ok(Self::Revoked),
            STATUS_RELEASED_WITHDRAWN => Ok(Self::ReleasedWithdrawn),
            STATUS_RELEASED_REJECTED => Ok(Self::ReleasedRejected),
            STATUS_RELEASED_CANCELLED => Ok(Self::ReleasedCancelled),
            STATUS_VOIDED_EVENT_CANCELLED => Ok(Self::VoidedEventCancelled),
            STATUS_EXPIRED => Ok(Self::Expired),
            other => Err(AppError::Internal(format!(
                "unknown event_extra_slot_allocations.status in database: {other}"
            ))),
        }
    }
}

/// Filter selection for `API-87` (`GET /api/v1/admin/events/{event_id}/extra-slots`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtraSlotListFilter {
    #[default]
    All,
    /// `'consumed'` rows plus `'allocated'` rows when `event.status == 'published' && now < starts_at`.
    Active,
    /// `'expired'` rows plus `'allocated'` rows when `event.status == 'published' && now >= starts_at`.
    ExpiredEffective,
    /// Exact stored DB status (`'allocated'`, `'consumed'`, `'revoked'`, etc.).
    Exact(ExtraSlotStatus),
}

impl ExtraSlotListFilter {
    /// Parse `status` query parameter on `API-87` (`8.24.4`).
    ///
    /// # Errors
    /// `AppError::ValidationFailed` on `"status"` when unknown.
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("active") => Ok(Self::Active),
            Some("expired") => Ok(Self::ExpiredEffective),
            Some(other) => ExtraSlotStatus::from_str(other)
                .map(Self::Exact)
                .map_err(|_| {
                    AppError::validation(
                        "status",
                        "invalid_status",
                        "The extra-slot allocation has an invalid status.",
                    )
                }),
        }
    }
}

/// Stored counts of `event_extra_slot_allocations` grouped by lifecycle category for one event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtraSlotCounts {
    pub allocated: i64,
    pub consumed: i64,
    pub expired_stored: i64,
    pub released: i64,
}

impl ExtraSlotCounts {
    /// Effective `expired_extra_count` per `FR-FAIR-03`: stored `'expired'` rows plus stored
    /// `'allocated'` rows when a `published` event has already started (`now >= starts_at`).
    #[must_use]
    pub fn effective_expired_count(
        self,
        event_status: EventStatus,
        event_starts_at: DateTimeWithTimeZone,
        now: DateTime<Utc>,
        event_allocated_extra_count: i32,
    ) -> i64 {
        let live_expired =
            if event_status == EventStatus::Published && now >= event_starts_at.to_utc() {
                i64::from(event_allocated_extra_count.max(0))
            } else {
                0
            };
        self.expired_stored.saturating_add(live_expired)
    }
}

/// Parameters to insert a new `'allocated'` row inside an open transaction (`API-86`).
#[derive(Debug, Clone)]
pub struct NewExtraSlotAllocation<'a> {
    pub event_id: i64,
    pub participation_id: i64,
    pub application_id: i64,
    pub beneficiary_user_id: i64,
    pub granted_by: i64,
    pub grant_reason: &'a str,
    pub fifo_override: bool,
    pub fifo_override_reason: Option<&'a str>,
    pub original_fifo_position: Option<i64>,
    pub now: DateTimeWithTimeZone,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if !this.pid.is_set() {
                this.pid = Set(Uuid::new_v4());
            }
        } else if !this.updated_at.is_set() {
            this.updated_at = Set(Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Parse `status` into [`ExtraSlotStatus`].
    ///
    /// # Errors
    /// `AppError::Internal` if unknown.
    pub fn status_enum(&self) -> Result<ExtraSlotStatus, AppError> {
        self.status.parse()
    }

    /// Time-aware effective status string (`FR-FAIR-06`, `8.24.4`).
    ///
    /// # Errors
    /// `AppError::Internal` if the stored status is unknown.
    pub fn effective_status_at(
        &self,
        event_status: EventStatus,
        event_starts_at: DateTimeWithTimeZone,
        now: DateTime<Utc>,
    ) -> Result<&'static str, AppError> {
        Ok(self
            .status_enum()?
            .effective_status(event_status, event_starts_at, now))
    }

    /// Unlocked lookup by public `pid` (used in `API-88` to read immutable `event_id` before
    /// acquiring `events FOR UPDATE`, design `5.13.2`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// `SELECT ... FOR UPDATE` by internal `id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_id_for_update(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).lock_exclusive().one(tx).await?)
    }

    /// `SELECT ... FOR UPDATE` by public `pid`.
    ///
    /// # Errors
    /// A database error.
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

    /// Lock all extra-slot allocation rows for `participation_id` in ascending `id` order
    /// (`5.13.2` step `(4)`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_for_participation_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Lock any `'allocated'` row for `participation_id` (`ORDER BY id ASC FOR UPDATE`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_allocated_for_participation_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .filter(Column::Status.eq(STATUS_ALLOCATED))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock any `'consumed'` row for `participation_id` (`ORDER BY id ASC FOR UPDATE`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_consumed_for_participation_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .filter(Column::Status.eq(STATUS_CONSUMED))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock all active (`'allocated' | 'consumed'`) rows for a set of `participation_ids` in
    /// ascending `id` order (`API-86` batch guard).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_for_participations_for_update(
        tx: &DatabaseTransaction,
        participation_ids: &[i64],
    ) -> ModelResult<Vec<Self>> {
        if participation_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::ParticipationId.is_in(participation_ids.iter().copied()))
            .filter(Column::Status.is_in(ACTIVE_ALLOCATION_STATUSES))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Lock all active (`'allocated' | 'consumed'`) rows for `(event_id, beneficiary_user_id IN ...)`
    /// in ascending `id` order (`API-86` beneficiary uniqueness guard).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_for_event_beneficiaries_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        beneficiary_user_ids: &[i64],
    ) -> ModelResult<Vec<Self>> {
        if beneficiary_user_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::BeneficiaryUserId.is_in(beneficiary_user_ids.iter().copied()))
            .filter(Column::Status.is_in(ACTIVE_ALLOCATION_STATUSES))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Insert a new `'allocated'` targeted extra-slot row inside an open transaction (`API-86`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_allocated_in_tx(
        tx: &DatabaseTransaction,
        entry: NewExtraSlotAllocation<'_>,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            event_id: Set(entry.event_id),
            participation_id: Set(entry.participation_id),
            application_id: Set(entry.application_id),
            beneficiary_user_id: Set(entry.beneficiary_user_id),
            status: Set(STATUS_ALLOCATED.to_string()),
            granted_by: Set(entry.granted_by),
            grant_reason: Set(entry.grant_reason.to_string()),
            fifo_override: Set(entry.fifo_override),
            fifo_override_reason: Set(entry.fifo_override_reason.map(str::to_string)),
            original_fifo_position: Set(entry.original_fifo_position),
            created_at: Set(entry.now),
            updated_at: Set(entry.now),
            ..Default::default()
        }
        .insert(tx)
        .await?)
    }

    /// Lock and expire all lingering `'allocated'` rows across `event_ids` in ascending `id`
    /// order (`events::Model::complete_past`, design `5.13.2`, `FR-XSLOT-07.5`).
    ///
    /// # Errors
    /// A database error.
    pub async fn expire_allocated_for_events_in_tx<C: ConnectionTrait>(
        tx: &C,
        event_ids: &[i64],
    ) -> ModelResult<u64> {
        if event_ids.is_empty() {
            return Ok(0);
        }
        let locked_ids: Vec<i64> = Entity::find()
            .select_only()
            .column(Column::Id)
            .filter(Column::EventId.is_in(event_ids.iter().copied()))
            .filter(Column::Status.eq(STATUS_ALLOCATED))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .into_tuple::<i64>()
            .all(tx)
            .await?;
        if locked_ids.is_empty() {
            return Ok(0);
        }
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE event_extra_slot_allocations
                    SET status = 'expired',
                        released_at = now(),
                        updated_at = now()
                  WHERE id = ANY($1::bigint[])
                    AND status = 'allocated'",
                vec![Value::from(locked_ids)],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Lock and void all `'allocated'` rows for a cancelled event in ascending `id` order
    /// (`API-35` `events::cancel`, design `5.13.2`, `FR-XSLOT-07.4`).
    ///
    /// # Errors
    /// A database error.
    pub async fn void_allocated_for_event_cancelled_in_tx<C: ConnectionTrait>(
        tx: &C,
        event_id: i64,
    ) -> ModelResult<u64> {
        let locked_ids: Vec<i64> = Entity::find()
            .select_only()
            .column(Column::Id)
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(STATUS_ALLOCATED))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .into_tuple::<i64>()
            .all(tx)
            .await?;
        if locked_ids.is_empty() {
            return Ok(0);
        }
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE event_extra_slot_allocations
                    SET status = 'voided_event_cancelled',
                        released_at = now(),
                        updated_at = now()
                  WHERE id = ANY($1::bigint[])
                    AND status = 'allocated'",
                vec![Value::from(locked_ids)],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Batch load the most relevant extra-slot allocation per `participation_id` (preferring an
    /// active `'allocated' | 'consumed'` row, otherwise the newest row by `(created_at DESC, id DESC)`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_latest_relevant_by_participation_ids<C: ConnectionTrait>(
        db: &C,
        participation_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if participation_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::ParticipationId.is_in(participation_ids.iter().copied()))
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?;
        let mut out: HashMap<i64, Self> = HashMap::new();
        for row in rows {
            let pid = row.participation_id;
            let row_is_active = matches!(row.status.as_str(), STATUS_ALLOCATED | STATUS_CONSUMED);
            match out.get(&pid) {
                None => {
                    out.insert(pid, row);
                }
                Some(existing) => {
                    let existing_active =
                        matches!(existing.status.as_str(), STATUS_ALLOCATED | STATUS_CONSUMED);
                    if row_is_active && !existing_active {
                        out.insert(pid, row);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Aggregate stored extra-slot status counts for a single event (`API-85`, `API-36`).
    ///
    /// # Errors
    /// A database error.
    pub async fn status_counts_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<ExtraSlotCounts> {
        let map = Self::status_counts_by_event_ids(db, &[event_id]).await?;
        Ok(map.get(&event_id).copied().unwrap_or_default())
    }

    /// Batch aggregate stored extra-slot status counts keyed by `event_id`.
    ///
    /// # Errors
    /// A database error.
    pub async fn status_counts_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
    ) -> ModelResult<HashMap<i64, ExtraSlotCounts>> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            event_id: i64,
            allocated: i64,
            consumed: i64,
            expired_stored: i64,
            released: i64,
        }

        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               event_id,
               COUNT(*) FILTER (WHERE status = 'allocated') AS allocated,
               COUNT(*) FILTER (WHERE status = 'consumed') AS consumed,
               COUNT(*) FILTER (WHERE status = 'expired') AS expired_stored,
               COUNT(*) FILTER (
                 WHERE status IN (
                   'revoked',
                   'released_withdrawn',
                   'released_rejected',
                   'released_cancelled',
                   'voided_event_cancelled'
                 )
               ) AS released
             FROM event_extra_slot_allocations
             WHERE event_id = ANY($1::bigint[])
             GROUP BY event_id",
            vec![Value::from(event_ids.to_vec())],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.event_id,
                    ExtraSlotCounts {
                        allocated: r.allocated,
                        consumed: r.consumed,
                        expired_stored: r.expired_stored,
                        released: r.released,
                    },
                )
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_effective_status_round_trip() {
        for s in ExtraSlotStatus::ALL {
            assert_eq!(s.as_str().parse::<ExtraSlotStatus>().unwrap(), s);
        }
        assert!("deleted".parse::<ExtraSlotStatus>().is_err());

        let now = Utc::now();
        let future: DateTimeWithTimeZone = (now + chrono::Duration::hours(1)).into();
        let past: DateTimeWithTimeZone = (now - chrono::Duration::seconds(1)).into();
        let exact: DateTimeWithTimeZone = now.into();

        assert_eq!(
            ExtraSlotStatus::Allocated.effective_status(EventStatus::Published, future, now),
            "allocated"
        );
        assert_eq!(
            ExtraSlotStatus::Allocated.effective_status(EventStatus::Published, exact, now),
            "expired"
        );
        assert_eq!(
            ExtraSlotStatus::Allocated.effective_status(EventStatus::Published, past, now),
            "expired"
        );
        assert_eq!(
            ExtraSlotStatus::Consumed.effective_status(EventStatus::Published, past, now),
            "consumed"
        );
        assert_eq!(
            ExtraSlotStatus::Consumed.effective_status(EventStatus::Completed, past, now),
            "consumed"
        );

        let counts = ExtraSlotCounts {
            allocated: 2,
            consumed: 3,
            expired_stored: 1,
            released: 4,
        };
        assert_eq!(
            counts.effective_expired_count(EventStatus::Published, future, now, 2),
            1
        );
        assert_eq!(
            counts.effective_expired_count(EventStatus::Published, past, now, 2),
            3
        );
        assert_eq!(
            counts.effective_expired_count(EventStatus::Completed, past, now, 0),
            1
        );
    }

    #[test]
    fn list_filter_parses_virtual_and_exact_statuses() {
        assert_eq!(
            ExtraSlotListFilter::parse(None).unwrap(),
            ExtraSlotListFilter::All
        );
        assert_eq!(
            ExtraSlotListFilter::parse(Some("all")).unwrap(),
            ExtraSlotListFilter::All
        );
        assert_eq!(
            ExtraSlotListFilter::parse(Some("active")).unwrap(),
            ExtraSlotListFilter::Active
        );
        assert_eq!(
            ExtraSlotListFilter::parse(Some("expired")).unwrap(),
            ExtraSlotListFilter::ExpiredEffective
        );
        assert_eq!(
            ExtraSlotListFilter::parse(Some("consumed")).unwrap(),
            ExtraSlotListFilter::Exact(ExtraSlotStatus::Consumed)
        );
        assert_eq!(
            ExtraSlotListFilter::parse(Some("revoked")).unwrap(),
            ExtraSlotListFilter::Exact(ExtraSlotStatus::Revoked)
        );
        assert!(ExtraSlotListFilter::parse(Some("bogus")).is_err());
    }
}
