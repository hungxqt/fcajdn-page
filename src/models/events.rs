//! Event model (design 6.6). Content rules live in the request DTOs; the database CHECK
//! constraints are the last line of defence.

use std::str::FromStr;

use chrono::{DateTime, Duration, Utc};
use loco_rs::{model::query::PageResponse, prelude::*};
use sea_orm::{
    sea_query::{Expr, NullOrdering},
    DatabaseTransaction, Order, QuerySelect,
};
use serde_json::json;
use uuid::Uuid;

pub use super::_entities::events::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    extractors::listing::{ilike_pattern, invalid_sort, PageParams},
    services::fetch_page,
};

pub const MAX_OVERLAP_DAYS: i64 = 62;

const PUBLIC_STATUSES: [&str; 3] = [
    EventStatus::Published.as_str(),
    EventStatus::Completed.as_str(),
    EventStatus::Cancelled.as_str(),
];

/// Which list a filter is for (E11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScope {
    /// `GET /events`: no drafts, defaults to upcoming published events.
    Public,
    /// `GET /admin/events`: every status, no defaults.
    Own,
}

/// Requested status selection on an event listing query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventStatusSelection {
    #[default]
    AnyInternal,
    Exact(EventStatus),
    AllPublic,
}

/// How `from` and `to` filter event timestamps on a listing query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventDateMode {
    #[default]
    Starts,
    Overlap,
}

impl EventDateMode {
    /// `starts` (default) or `overlap`.
    ///
    /// # Errors
    /// `validation_failed` on `date_mode` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("starts") => Ok(Self::Starts),
            Some("overlap") => Ok(Self::Overlap),
            Some(_) => Err(AppError::validation(
                "date_mode",
                "invalid_date_mode",
                "Giá trị date_mode không hợp lệ.",
            )),
        }
    }
}

/// `sort` of the event lists. `id` is always the tiebreak, in the same direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventSort {
    #[default]
    StartsAtAsc,
    StartsAtDesc,
    PublishedAtAsc,
    PublishedAtDesc,
}

impl EventSort {
    /// `starts_at` (default), `-starts_at`, `published_at` or `-published_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("starts_at") => Ok(Self::StartsAtAsc),
            Some("-starts_at") => Ok(Self::StartsAtDesc),
            Some("published_at") => Ok(Self::PublishedAtAsc),
            Some("-published_at") => Ok(Self::PublishedAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Query parameters as received (strings), before parsing.
#[derive(Debug, Default)]
pub struct RawEventFilter {
    pub status: Option<String>,
    pub date_mode: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub location_type: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
}

/// Parsed filters of an event list.
#[derive(Debug, Default)]
pub struct EventFilter {
    pub status: EventStatusSelection,
    pub date_mode: EventDateMode,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub location_type: Option<LocationType>,
    /// Raw search text (2-100 chars); escaped when the query is built.
    pub q: Option<String>,
    pub sort: EventSort,
}

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
}

fn parse_time(field: &str, raw: Option<&str>) -> Result<Option<DateTime<Utc>>, AppError> {
    raw.map(|v| {
        DateTime::parse_from_rfc3339(v)
            .map(|t| t.to_utc())
            .map_err(|_| {
                AppError::validation(
                    field,
                    "invalid_datetime",
                    "Giá trị phải theo định dạng RFC 3339.",
                )
            })
    })
    .transpose()
}

fn validate_overlap_bounds(
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Result<(DateTime<Utc>, DateTime<Utc>), AppError> {
    let (from, to) = match (from, to) {
        (None, None) => {
            return Err(AppError::ValidationFailed(json!({
                "from": [{ "code": "required", "message": "Tham số from là bắt buộc khi date_mode=overlap." }],
                "to": [{ "code": "required", "message": "Tham số to là bắt buộc khi date_mode=overlap." }],
            })));
        }
        (None, Some(_)) => {
            return Err(AppError::validation(
                "from",
                "required",
                "Tham số from là bắt buộc khi date_mode=overlap.",
            ));
        }
        (Some(_), None) => {
            return Err(AppError::validation(
                "to",
                "required",
                "Tham số to là bắt buộc khi date_mode=overlap.",
            ));
        }
        (Some(from), Some(to)) => (from, to),
    };
    if to <= from {
        return Err(AppError::validation(
            "to",
            "invalid_date_range",
            "Giá trị to phải sau from.",
        ));
    }
    if to.signed_duration_since(from) > Duration::days(MAX_OVERLAP_DAYS) {
        return Err(AppError::validation(
            "to",
            "range_too_large",
            "Khoảng thời gian overlap không được vượt quá 62 ngày.",
        ));
    }
    Ok((from, to))
}

impl EventFilter {
    /// Parse and apply the listing rules for `scope`.
    ///
    /// # Errors
    /// `validation_failed` on `status` (unknown, `draft` on the public list, or `all` on the
    /// admin list), `date_mode`, `from`, `to`, `location_type`, or `sort`.
    pub fn parse(scope: ListScope, raw: RawEventFilter) -> Result<Self, AppError> {
        let status = match (scope, raw.status.as_deref()) {
            (ListScope::Public, None) => EventStatusSelection::Exact(EventStatus::Published),
            (ListScope::Public, Some("all")) => EventStatusSelection::AllPublic,
            (ListScope::Public, Some("draft")) => return Err(invalid_status()),
            (ListScope::Public, Some(v)) => {
                EventStatusSelection::Exact(EventStatus::from_str(v).map_err(|_| invalid_status())?)
            }
            (ListScope::Own, None) => EventStatusSelection::AnyInternal,
            (ListScope::Own, Some("all")) => return Err(invalid_status()),
            (ListScope::Own, Some(v)) => {
                EventStatusSelection::Exact(EventStatus::from_str(v).map_err(|_| invalid_status())?)
            }
        };
        let date_mode = EventDateMode::parse(raw.date_mode.as_deref())?;
        let mut from = parse_time("from", raw.from.as_deref())?;
        let mut to = parse_time("to", raw.to.as_deref())?;
        match date_mode {
            EventDateMode::Starts => {
                if scope == ListScope::Public
                    && from.is_none()
                    && status == EventStatusSelection::Exact(EventStatus::Published)
                {
                    from = Some(Utc::now());
                }
            }
            EventDateMode::Overlap => {
                let (valid_from, valid_to) = validate_overlap_bounds(from, to)?;
                from = Some(valid_from);
                to = Some(valid_to);
            }
        }
        let location_type = raw
            .location_type
            .as_deref()
            .map(|v| {
                LocationType::from_str(v).map_err(|_| {
                    AppError::validation(
                        "location_type",
                        "invalid_location_type",
                        "Giá trị location_type không hợp lệ.",
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            status,
            date_mode,
            from,
            to,
            location_type,
            q: raw.q,
            sort: EventSort::parse(raw.sort.as_deref())?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventStatus {
    Draft,
    Published,
    Cancelled,
    Completed,
}

impl EventStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
        }
    }
}

impl FromStr for EventStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "published" => Ok(Self::Published),
            "cancelled" => Ok(Self::Cancelled),
            "completed" => Ok(Self::Completed),
            other => Err(AppError::Internal(format!(
                "unknown event status in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationType {
    InPerson,
    Online,
    Hybrid,
}

impl LocationType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InPerson => "in_person",
            Self::Online => "online",
            Self::Hybrid => "hybrid",
        }
    }
}

impl FromStr for LocationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in_person" => Ok(Self::InPerson),
            "online" => Ok(Self::Online),
            "hybrid" => Ok(Self::Hybrid),
            other => Err(AppError::Internal(format!(
                "unknown location type in database: {other}"
            ))),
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
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// The event's status as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored status is unknown.
    pub fn status_enum(&self) -> Result<EventStatus, AppError> {
        self.status.parse()
    }

    /// The event's location type as an enum.
    ///
    /// # Errors
    ///
    /// `AppError::Internal` when the stored location type is unknown.
    pub fn location_type_enum(&self) -> Result<LocationType, AppError> {
        self.location_type.parse()
    }

    /// `SELECT ... FOR UPDATE` by public id. `None` when no such event exists.
    ///
    /// Lock order (design 5.6): `events` -> `users` (ascending id). Take this lock before any
    /// `users` row lock.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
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

    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` rows. Returns `(event pid, registered_count, actual)`; an empty
    /// result means the invariant holds. Reads only, no locks.
    /// Counter reconciliation (design 19.3): events whose `registered_count` differs from the
    /// number of `registered` attendee rows. Returns `(event pid, registered_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn registration_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.registered_count, \
                        COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations r ON r.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "registered_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Counter reconciliation (design 19.3): events whose `approved_speaker_count` differs from the
    /// number of `approved` speaker rows. Returns `(event pid, approved_speaker_count, actual)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn speaker_counter_mismatches<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<Vec<(Uuid, i32, i64)>> {
        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                db.get_database_backend(),
                "SELECT e.pid, e.approved_speaker_count, \
                        COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') AS actual \
                 FROM events e \
                 LEFT JOIN event_participations p ON p.event_id = e.id \
                 GROUP BY e.id \
                 HAVING e.approved_speaker_count <> COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') \
                 ORDER BY e.id",
            ))
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get::<Uuid>("", "pid")?,
                    row.try_get::<i32>("", "approved_speaker_count")?,
                    row.try_get::<i64>("", "actual")?,
                ))
            })
            .collect::<Result<Vec<_>, DbErr>>()
            .map_err(Into::into)
    }

    /// Mark every published event that has ended as completed (design 10.1). One statement,
    /// idempotent; returns the number of events completed.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn complete_past<C: ConnectionTrait>(db: &C) -> ModelResult<u64> {
        let result = db
            .execute_unprepared(
                "UPDATE events SET status = 'completed', completed_at = now(), updated_at = now()                  WHERE status = 'published' AND ends_at < now()",
            )
            .await?;
        Ok(result.rows_affected())
    }

    /// Fetch one page of events matching `scope` and `filter`.
    ///
    /// Under `ListScope::Public`, rejects `AnyInternal` and `Exact(Draft)` and enforces the
    /// public status allowlist independently at the query boundary. Overlap bounds are validated
    /// before executing any query.
    ///
    /// # Errors
    /// `validation_failed` when `filter` violates `scope` or overlap range rules, or database
    /// errors.
    pub async fn find_list_page<C: ConnectionTrait>(
        db: &C,
        scope: ListScope,
        filter: EventFilter,
        page: &PageParams,
    ) -> Result<PageResponse<Self>, AppError> {
        let mut select = Entity::find();
        match scope {
            ListScope::Public => {
                match filter.status {
                    EventStatusSelection::AnyInternal
                    | EventStatusSelection::Exact(EventStatus::Draft) => {
                        return Err(invalid_status());
                    }
                    EventStatusSelection::AllPublic => {}
                    EventStatusSelection::Exact(status) => {
                        select = select.filter(Column::Status.eq(status.as_str()));
                    }
                }
                // Always enforce the public allowlist at the model query boundary.
                select = select.filter(Column::Status.is_in(PUBLIC_STATUSES));
            }
            ListScope::Own => match filter.status {
                EventStatusSelection::AnyInternal => {}
                EventStatusSelection::AllPublic => return Err(invalid_status()),
                EventStatusSelection::Exact(status) => {
                    select = select.filter(Column::Status.eq(status.as_str()));
                }
            },
        }
        match filter.date_mode {
            EventDateMode::Starts => {
                if let Some(from) = filter.from {
                    select = select.filter(Column::StartsAt.gte(from.fixed_offset()));
                }
                if let Some(to) = filter.to {
                    select = select.filter(Column::StartsAt.lt(to.fixed_offset()));
                }
            }
            EventDateMode::Overlap => {
                let (from, to) = validate_overlap_bounds(filter.from, filter.to)?;
                select = select
                    .filter(Column::StartsAt.lt(to.fixed_offset()))
                    .filter(Column::EndsAt.gt(from.fixed_offset()));
            }
        }
        if let Some(kind) = filter.location_type {
            select = select.filter(Column::LocationType.eq(kind.as_str()));
        }
        if let Some(q) = filter.q.as_deref() {
            select = select.filter(Expr::cust_with_values(
                r#""events"."title" ILIKE $1 ESCAPE chr(92)"#,
                [ilike_pattern(q)],
            ));
        }
        let select = match filter.sort {
            EventSort::StartsAtAsc => select
                .order_by_asc(Column::StartsAt)
                .order_by_asc(Column::Id),
            EventSort::StartsAtDesc => select
                .order_by_desc(Column::StartsAt)
                .order_by_desc(Column::Id),
            EventSort::PublishedAtAsc => select
                .order_by_with_nulls(Column::PublishedAt, Order::Asc, NullOrdering::Last)
                .order_by_asc(Column::Id),
            EventSort::PublishedAtDesc => select
                .order_by_with_nulls(Column::PublishedAt, Order::Desc, NullOrdering::Last)
                .order_by_desc(Column::Id),
        };
        fetch_page(db, select, page).await
    }
}
