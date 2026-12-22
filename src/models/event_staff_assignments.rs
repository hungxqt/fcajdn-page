//! Per-event scoped staff role assignments (`Finding 23`, `API-118..121`).

use std::str::FromStr;

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::_entities::event_staff_assignments::{ActiveModel, Column, Entity, Model};
pub type EventStaffAssignments = Entity;

use crate::{
    authz::EventStaffRole, errors::AppError, extractors::listing::PageParams,
    models::events::EventStatus,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaffAssignmentStatus {
    Active,
    Revoked,
}

impl StaffAssignmentStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Revoked => "revoked",
        }
    }
}

impl FromStr for StaffAssignmentStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "active" => Ok(Self::Active),
            "revoked" => Ok(Self::Revoked),
            other => Err(AppError::Internal(format!(
                "unknown event_staff_assignments.status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaffListStatusFilter {
    #[default]
    All,
    Active,
    Revoked,
}

impl StaffListStatusFilter {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("active") => Ok(Self::Active),
            Some("revoked") => Ok(Self::Revoked),
            Some(_) => Err(AppError::validation(
                "status",
                "invalid_status",
                "Trạng thái lọc nhân sự phải là 'all', 'active' hoặc 'revoked'.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StaffEventCounts {
    pub active_check_in_staff: i64,
    pub active_co_organizers: i64,
    pub revoked: i64,
}

#[async_trait::async_trait]
impl sea_orm::ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> Result<Self, sea_orm::DbErr>
    where
        C: ConnectionTrait,
    {
        let now: sea_orm::prelude::DateTimeWithTimeZone = Utc::now().into();
        if insert {
            if matches!(self.pid, sea_orm::ActiveValue::NotSet) {
                self.pid = Set(Uuid::new_v4());
            }
            if matches!(self.created_at, sea_orm::ActiveValue::NotSet) {
                self.created_at = Set(now);
            }
            if matches!(self.updated_at, sea_orm::ActiveValue::NotSet) {
                self.updated_at = Set(now);
            }
        } else {
            self.updated_at = Set(now);
        }
        Ok(self)
    }
}

impl Model {
    pub fn role_enum(&self) -> Result<EventStaffRole, AppError> {
        EventStaffRole::from_str(&self.staff_role)
    }

    pub fn status_enum(&self) -> Result<StaffAssignmentStatus, AppError> {
        StaffAssignmentStatus::from_str(&self.status)
    }

    /// Lock the caller's active assignment for `(event_id, user_id)` `FOR SHARE`.
    pub async fn find_active_for_share(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
            .lock_shared()
            .one(tx)
            .await?)
    }

    /// Lock the active assignment for `(event_id, user_id)` `FOR UPDATE`.
    pub async fn find_active_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock a specific assignment on `event_id` by public `pid` `FOR UPDATE`.
    pub async fn find_by_pid_for_event_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        pid: Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Count active staff assignments on `event_id` inside a locking transaction.
    pub async fn count_active_for_event_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<usize, AppError> {
        let count = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
            .count(tx)
            .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    /// Unlocked lookup of active staff role on `(event_id, user_id)`.
    pub async fn find_active_role<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<EventStaffRole>, AppError> {
        let row = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
            .one(db)
            .await?;
        row.map(|m| m.role_enum()).transpose()
    }

    /// Returns `true` when `user_id` holds at least one active staff assignment on an existing
    /// event (`status = 'active' AND revoked_at IS NULL AND event_id IS NOT NULL`), the predicate
    /// the realtime stream uses. It defines a privileged account for Multi-account Switch
    /// (ADR-multi-account 5.1).
    pub async fn has_any_active_assignment<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<bool, AppError> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
            .filter(Column::RevokedAt.is_null())
            .filter(Column::EventId.is_not_null())
            .count(db)
            .await?
            > 0)
    }

    /// Returns `true` when `user_id` has, or had, a staff assignment for event `event_id`, in any
    /// status: a revoked staff member still owns the offline check-ins they recorded for it
    /// (ADR-multi-account 3.10.5, revision 4 A6).
    pub async fn has_any_assignment_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<bool, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .count(db)
            .await?
            > 0)
    }

    /// Returns `true` when `user_id` currently holds at least one active, non-draft staff
    /// assignment satisfying `min_role` on an active, email-verified user account.
    pub async fn has_any_active_eligible_role<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        min_role: EventStaffRole,
    ) -> Result<bool, AppError> {
        #[derive(Debug, FromQueryResult)]
        struct ExistsRow {
            found: bool,
        }

        let allowed_roles: Vec<String> = match min_role {
            EventStaffRole::CoOrganizer => vec![EventStaffRole::CoOrganizer.as_str().to_string()],
            EventStaffRole::CheckInStaff => EventStaffRole::ALL
                .iter()
                .map(|r| (*r).to_string())
                .collect(),
        };
        let row = ExistsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT EXISTS (
                SELECT 1
                  FROM event_staff_assignments esa
                  JOIN events e ON e.id = esa.event_id
                  JOIN users u ON u.id = esa.user_id
                 WHERE esa.user_id = $1::bigint
                   AND esa.status = 'active'
                   AND esa.event_id IS NOT NULL
                   AND e.status <> 'draft'
                   AND u.status = 'active'
                   AND u.email_verified_at IS NOT NULL
                   AND esa.staff_role = ANY($2::text[])
            ) AS found",
            vec![Value::from(user_id), Value::from(allowed_roles)],
        ))
        .one(db)
        .await?;
        Ok(row.is_some_and(|r| r.found))
    }

    /// Unlocked check verifying that `user_id` holds an active eligible role `>= min_role` on a
    /// non-draft `event_id`. Returns `Some(role)` if eligible, else `None`.
    pub async fn verify_active_eligible_role<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        min_role: EventStaffRole,
    ) -> Result<Option<EventStaffRole>, AppError> {
        #[derive(Debug, FromQueryResult)]
        struct RoleRow {
            staff_role: String,
        }

        let row = RoleRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT esa.staff_role
               FROM event_staff_assignments esa
               JOIN events e ON e.id = esa.event_id
               JOIN users u ON u.id = esa.user_id
              WHERE esa.event_id = $1::bigint
                AND esa.user_id = $2::bigint
                AND esa.status = 'active'
                AND e.status <> 'draft'
                AND u.status = 'active'
                AND u.email_verified_at IS NOT NULL
              LIMIT 1",
            vec![Value::from(event_id), Value::from(user_id)],
        ))
        .one(db)
        .await?;
        let Some(r) = row else {
            return Ok(None);
        };
        let parsed = EventStaffRole::from_str(&r.staff_role)?;
        if parsed >= min_role {
            Ok(Some(parsed))
        } else {
            Ok(None)
        }
    }

    /// Retire and unlink all staff assignments for `event_id` prior to hard-deleting an event
    /// (`API-33`). Preserves historical `revoked_at` / `revoked_by` on already-revoked rows via
    /// `COALESCE`, while unlinking `event_id = NULL` (`event_pid` stays intact).
    pub async fn retire_all_for_deleted_event_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        actor_id: i64,
    ) -> Result<u64, AppError> {
        let locked = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?;
        if locked.is_empty() {
            return Ok(0);
        }
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE event_staff_assignments
                    SET status = 'revoked',
                        revoked_at = COALESCE(revoked_at, now()),
                        revoked_by = COALESCE(revoked_by, $2::bigint),
                        event_id = NULL,
                        updated_at = now()
                  WHERE event_id = $1::bigint",
                vec![Value::from(event_id), Value::from(actor_id)],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Aggregate active Check-In Staff, active Co-Organizer, and revoked counts for `event_id`.
    pub async fn summary_counts_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<StaffEventCounts, AppError> {
        #[derive(Debug, FromQueryResult)]
        struct CountsRow {
            active_check_in_staff: i64,
            active_co_organizers: i64,
            revoked: i64,
        }

        let row = CountsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
                COUNT(*) FILTER (WHERE status = 'active' AND staff_role = 'check_in_staff')::bigint AS active_check_in_staff,
                COUNT(*) FILTER (WHERE status = 'active' AND staff_role = 'co_organizer')::bigint AS active_co_organizers,
                COUNT(*) FILTER (WHERE status = 'revoked')::bigint AS revoked
               FROM event_staff_assignments
              WHERE event_id = $1::bigint",
            vec![Value::from(event_id)],
        ))
        .one(db)
        .await?;
        Ok(
            row.map_or_else(StaffEventCounts::default, |r| StaffEventCounts {
                active_check_in_staff: r.active_check_in_staff,
                active_co_organizers: r.active_co_organizers,
                revoked: r.revoked,
            }),
        )
    }

    /// Fetch paginated staff assignment history for `event_id` (newest first).
    pub async fn fetch_page_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        status_filter: StaffListStatusFilter,
        page: &PageParams,
    ) -> Result<loco_rs::model::query::PageResponse<Self>, AppError> {
        let mut select = Entity::find().filter(Column::EventId.eq(event_id));
        match status_filter {
            StaffListStatusFilter::All => {}
            StaffListStatusFilter::Active => {
                select = select.filter(Column::Status.eq(StaffAssignmentStatus::Active.as_str()));
            }
            StaffListStatusFilter::Revoked => {
                select = select.filter(Column::Status.eq(StaffAssignmentStatus::Revoked.as_str()));
            }
        }
        let select = select
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id);
        let page_size = page.page_size;
        let page_num = page.page;
        let paginator = select.paginate(db, page_size);
        let total_items = paginator.num_items().await?;
        let total_pages = if total_items == 0 {
            0
        } else {
            total_items.div_ceil(page_size)
        };
        let rows = paginator.fetch_page(page_num.saturating_sub(1)).await?;
        Ok(loco_rs::model::query::PageResponse {
            page: rows,
            meta: loco_rs::controller::views::pagination::PagerMeta {
                page: page_num,
                page_size,
                total_pages,
                total_items,
            },
        })
    }
}

/// Event status filter used by `API-121` (`all | published | completed | cancelled`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaffEventStatusFilter {
    #[default]
    All,
    Published,
    Completed,
    Cancelled,
}

impl StaffEventStatusFilter {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("published") => Ok(Self::Published),
            Some("completed") => Ok(Self::Completed),
            Some("cancelled") => Ok(Self::Cancelled),
            Some(_) => Err(AppError::validation(
                "status",
                "invalid_status",
                "Trạng thái sự kiện phải là 'all', 'published', 'completed' hoặc 'cancelled'.",
            )),
        }
    }

    #[must_use]
    pub const fn as_db_status(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Published => Some(EventStatus::Published.as_str()),
            Self::Completed => Some(EventStatus::Completed.as_str()),
            Self::Cancelled => Some(EventStatus::Cancelled.as_str()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StaffEventsSort {
    StartsAtAsc,
    #[default]
    StartsAtDesc,
    CheckInPriority,
}

impl StaffEventsSort {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("-starts_at") => Ok(Self::StartsAtDesc),
            Some("starts_at") => Ok(Self::StartsAtAsc),
            Some("check_in_priority") => Ok(Self::CheckInPriority),
            Some(_) => Err(AppError::validation(
                "sort",
                "invalid_sort",
                "Tham số sort phải là 'starts_at', '-starts_at' hoặc 'check_in_priority'.",
            )),
        }
    }
}

/// Projection row returned by `list_active_events_for_user` (`API-121`).
#[derive(Debug, Clone)]
pub struct MyStaffEventRow {
    pub event: crate::models::_entities::events::Model,
    pub staff_role: EventStaffRole,
    pub assigned_at: DateTime<Utc>,
    pub pending_application_count: Option<i64>,
}
