//! Event model (design 6.6). Content rules live in the request DTOs; the database CHECK
//! constraints are the last line of defence.

use std::str::FromStr;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_clone_title_from() {
        assert_eq!(
            Model::default_clone_title_from("FCAJ Sharing #12"),
            "FCAJ Sharing #12 (Bản sao)"
        );
        // 190 chars + 10 = 200
        let long_title = "a".repeat(190);
        assert_eq!(
            Model::default_clone_title_from(&long_title),
            format!("{long_title} (Bản sao)")
        );
        // 191 chars should be truncated
        let too_long_title = "a".repeat(191);
        assert_eq!(
            Model::default_clone_title_from(&too_long_title),
            format!("{} (Bản sao)", "a".repeat(190))
        );
        // Vietnamese multi-byte
        let vietnamese = "Sự kiện đặc biệt đệ nhất";
        assert_eq!(
            Model::default_clone_title_from(vietnamese),
            format!("{vietnamese} (Bản sao)")
        );
    }
}

use chrono::{DateTime, Duration, Utc};
use loco_rs::{model::query::PageResponse, prelude::*};
use sea_orm::{
    sea_query::{Expr, NullOrdering},
    DatabaseTransaction, DbBackend, FromQueryResult, Order, QuerySelect, Statement,
    TransactionSession, TransactionTrait, Value,
};
use serde_json::json;
use uuid::Uuid;

pub use super::_entities::events::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    services::fetch_page,
};

pub const MAX_OVERLAP_DAYS: i64 = 62;
pub const CAPACITY_MIN: i32 = 1;
pub const CAPACITY_MAX: i32 = 100_000;

/// Reconciliation counts for §19.3.10 two-ledger capacity, targeted extra-slot, and approval
/// priority audit invariants (v1.10). Every count must be `0` on a healthy database.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct V110CapacityReconciliationReport {
    pub unified_capacity_counter_drift_events: i64,
    pub extra_slot_counter_drift_events: i64,
    pub inconsistent_extra_slot_binding_rows: i64,
    pub dangling_allocated_extra_slots_on_closed_events: i64,
    pub priority_override_audit_mismatch_rows: i64,
    pub premature_tickets_on_unconfirmed_rows: i64,
}

impl V110CapacityReconciliationReport {
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.unified_capacity_counter_drift_events == 0
            && self.extra_slot_counter_drift_events == 0
            && self.inconsistent_extra_slot_binding_rows == 0
            && self.dangling_allocated_extra_slots_on_closed_events == 0
            && self.priority_override_audit_mismatch_rows == 0
            && self.premature_tickets_on_unconfirmed_rows == 0
    }
}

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

#[derive(Debug, Clone)]
pub struct OrphanedSubmissionFileObject {
    pub file_pid: Uuid,
    pub object_key: String,
}

#[derive(Debug, Clone)]
pub struct CloneEventInput {
    pub title: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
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
    pub folded_pattern: Option<String>,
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

        let (q, folded_pattern) = if let Some(q) = raw.q {
            let (folded, _) = crate::extractors::listing::parse_vn_search_patterns(&q)?;
            (Some(q), Some(folded))
        } else {
            (None, None)
        };

        Ok(Self {
            status,
            date_mode,
            from,
            to,
            location_type,
            q,
            folded_pattern,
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
    pub const CLONE_TITLE_SUFFIX: &'static str = " (Bản sao)";

    pub fn default_clone_title_from(source_title: &str) -> String {
        let cleaned = crate::extractors::valid_json::clean_single_line(source_title)
            .unwrap_or_else(|_| source_title.trim().to_string());
        let suffix_chars = Self::CLONE_TITLE_SUFFIX.chars().count(); // 10
        let max_base_chars =
            (crate::controllers::events::TITLE_MAX as usize).saturating_sub(suffix_chars); // 190
        let base: String = cleaned
            .chars()
            .take(max_base_chars)
            .collect::<String>()
            .trim_end()
            .to_string();
        if base.is_empty() {
            "Bản sao sự kiện".to_string()
        } else {
            format!("{base}{}", Self::CLONE_TITLE_SUFFIX)
        }
    }

    pub fn default_clone_title(&self) -> String {
        Self::default_clone_title_from(&self.title)
    }

    pub fn build_cloned_draft(
        &self,
        actor_id: i64,
        input: CloneEventInput,
        now: DateTime<Utc>,
    ) -> Result<ActiveModel, AppError> {
        if input.starts_at <= now {
            return Err(AppError::validation(
                "starts_at",
                "starts_in_past",
                "Thời gian bắt đầu phải ở tương lai.",
            ));
        }

        let source_start = self.starts_at.to_utc();
        let source_end = self.ends_at.to_utc();
        let source_duration = source_end.signed_duration_since(source_start);
        if source_duration <= chrono::Duration::zero() {
            return Err(AppError::Internal("invalid_duration".to_string()));
        }

        let new_ends_at = if let Some(custom_ends_at) = input.ends_at {
            if custom_ends_at <= input.starts_at {
                return Err(AppError::validation(
                    "ends_at",
                    "after_starts_at",
                    "Thời gian kết thúc phải sau thời gian bắt đầu.",
                ));
            }
            custom_ends_at
        } else {
            input
                .starts_at
                .checked_add_signed(source_duration)
                .ok_or_else(|| {
                    AppError::validation("ends_at", "timestamp_overflow", "Lỗi tràn thời gian.")
                })?
        };

        let mut am = ActiveModel {
            title: Set(input.title.unwrap_or_else(|| self.default_clone_title())),
            description: Set(self.description.clone()),
            starts_at: Set(input.starts_at.into()),
            ends_at: Set(new_ends_at.into()),
            timezone: Set(self.timezone.clone()),
            location_type: Set(self.location_type.clone()),
            venue_name: Set(self.venue_name.clone()),
            venue_address: Set(self.venue_address.clone()),
            online_url: Set(self.online_url.clone()),
            capacity: Set(self.capacity),
            registered_count: Set(0),
            general_registered_count: Set(0),
            extra_registered_count: Set(0),
            allocated_extra_count: Set(0),
            speaker_applications_enabled: Set(self.speaker_applications_enabled),
            max_speakers: Set(self.max_speakers),
            approved_speaker_count: Set(0),
            schedule_revision: Set(0),
            banner_version: Set(0),
            recap_markdown: Set(None),
            recording_url: Set(None),
            created_by: Set(actor_id),
            status: Set("draft".to_string()),
            ..Default::default()
        };

        let shift_deadline = |source_dl: Option<chrono::DateTime<chrono::FixedOffset>>| -> Result<Option<DateTime<Utc>>, AppError> {
            source_dl
                .map(|source_dl| {
                    let source_dl_utc = source_dl.to_utc();
                    let offset = source_start.signed_duration_since(source_dl_utc);
                    input.starts_at.checked_sub_signed(offset).ok_or_else(|| {
                        AppError::validation(
                            "starts_at",
                            "timestamp_overflow",
                            "Lỗi tràn thời gian.",
                        )
                    })
                })
                .transpose()
        };

        if let Some(reg) = shift_deadline(self.registration_closes_at)? {
            am.registration_closes_at = Set(Some(reg.min(input.starts_at).into()));
        }
        if let Some(cancel) = shift_deadline(self.cancellation_deadline)? {
            am.cancellation_deadline = Set(Some(cancel.min(input.starts_at).into()));
        }
        if let Some(spk) = shift_deadline(self.speaker_application_closes_at)? {
            am.speaker_application_closes_at = Set(Some(spk.min(input.starts_at).into()));
        }
        if let Some(mat) = shift_deadline(self.speaker_materials_closes_at)? {
            am.speaker_materials_closes_at =
                Set(Some(mat.min(input.starts_at).min(new_ends_at).into()));
        }

        Ok(am)
    }

    /// Persist post-event knowledge hub `recap_markdown` and/or `recording_url` updates without
    /// altering `schedule_revision` (`Finding 27`, `API-128`).
    pub async fn update_recap_fields<C: ConnectionTrait>(
        self,
        db: &C,
        recap_markdown: Option<Option<String>>,
        recording_url: Option<Option<String>>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        use sea_orm::IntoActiveModel;
        let mut am = self.into_active_model();
        if let Some(val) = recap_markdown {
            am.recap_markdown = Set(val);
        }
        if let Some(val) = recording_url {
            am.recording_url = Set(val);
        }
        am.updated_at = Set(now);
        Ok(am.update(db).await?)
    }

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

    /// Increment `events.approved_speaker_count = approved_speaker_count + 1` inside a locking tx.
    ///
    /// # Errors
    /// A database error.
    pub async fn bump_approved_speaker_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        Entity::update_many()
            .col_expr(
                Column::ApprovedSpeakerCount,
                sea_orm::ExprTrait::add(Expr::col(Column::ApprovedSpeakerCount), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Decrement `events.approved_speaker_count = approved_speaker_count - 1` guarded `> 0`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` on counter underflow or a database error.
    pub async fn drop_approved_speaker_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        let result = Entity::update_many()
            .col_expr(
                Column::ApprovedSpeakerCount,
                sea_orm::ExprTrait::sub(Expr::col(Column::ApprovedSpeakerCount), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .filter(Column::ApprovedSpeakerCount.gt(0))
            .exec(db)
            .await?;
        if result.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "approved_speaker_count underflow on event id {event_id}"
            )));
        }
        Ok(())
    }

    /// Find an event by public UUID without acquiring row locks.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Increment `registered_count` along with the matching v1.10 ledger (`general_registered_count`
    /// or `extra_registered_count` while consuming one `'allocated'` slot).
    ///
    /// # Errors
    /// Returns `AppError::Internal` if `allocated_extra_count` underflows on `TargetedExtra`, or a DB error.
    pub async fn bump_registered_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        source: super::event_participations::CapacitySource,
    ) -> Result<(), AppError> {
        Self::bump_registered_count_by(db, event_id, source, 1).await
    }

    /// Increment `registered_count` and the matching v1.10 ledger (`general_registered_count` or
    /// `extra_registered_count`) by `delta`. When `source == CapacitySource::TargetedExtra`,
    /// atomically decrements `allocated_extra_count` by `delta`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if `delta < 0`, `allocated_extra_count` would underflow,
    /// or a DB error occurs.
    pub async fn bump_registered_count_by<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        source: super::event_participations::CapacitySource,
        delta: i32,
    ) -> Result<(), AppError> {
        if delta < 0 {
            return Err(AppError::Internal(format!(
                "bump_registered_count_by called with negative delta {delta} on event id {event_id}"
            )));
        }
        if delta == 0 {
            return Ok(());
        }
        match source {
            super::event_participations::CapacitySource::General => {
                Entity::update_many()
                    .col_expr(
                        Column::RegisteredCount,
                        sea_orm::ExprTrait::add(Expr::col(Column::RegisteredCount), delta),
                    )
                    .col_expr(
                        Column::GeneralRegisteredCount,
                        sea_orm::ExprTrait::add(Expr::col(Column::GeneralRegisteredCount), delta),
                    )
                    .col_expr(Column::UpdatedAt, Expr::cust("now()"))
                    .filter(Column::Id.eq(event_id))
                    .exec(db)
                    .await?;
            }
            super::event_participations::CapacitySource::TargetedExtra => {
                let result = Entity::update_many()
                    .col_expr(
                        Column::RegisteredCount,
                        sea_orm::ExprTrait::add(Expr::col(Column::RegisteredCount), delta),
                    )
                    .col_expr(
                        Column::ExtraRegisteredCount,
                        sea_orm::ExprTrait::add(Expr::col(Column::ExtraRegisteredCount), delta),
                    )
                    .col_expr(
                        Column::AllocatedExtraCount,
                        sea_orm::ExprTrait::sub(Expr::col(Column::AllocatedExtraCount), delta),
                    )
                    .col_expr(Column::UpdatedAt, Expr::cust("now()"))
                    .filter(Column::Id.eq(event_id))
                    .filter(Column::AllocatedExtraCount.gte(delta))
                    .exec(db)
                    .await?;
                if result.rows_affected == 0 {
                    return Err(AppError::Internal(format!(
                        "allocated_extra_count underflow when consuming {delta} extra slot(s) on event id {event_id}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Decrement `registered_count` and the matching v1.10 ledger (`general_registered_count` or
    /// `extra_registered_count`), guarded `> 0`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` on counter underflow or a DB error.
    pub async fn drop_registered_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        source: super::event_participations::CapacitySource,
    ) -> Result<(), AppError> {
        let (ledger_col, label) = match source {
            super::event_participations::CapacitySource::General => {
                (Column::GeneralRegisteredCount, "general_registered_count")
            }
            super::event_participations::CapacitySource::TargetedExtra => {
                (Column::ExtraRegisteredCount, "extra_registered_count")
            }
        };
        let result = Entity::update_many()
            .col_expr(
                Column::RegisteredCount,
                sea_orm::ExprTrait::sub(Expr::col(Column::RegisteredCount), 1),
            )
            .col_expr(
                ledger_col,
                sea_orm::ExprTrait::sub(Expr::col(ledger_col), 1),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .filter(Column::RegisteredCount.gt(0))
            .filter(ledger_col.gt(0))
            .exec(db)
            .await?;
        if result.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "{label} underflow on event id {event_id}"
            )));
        }
        Ok(())
    }

    /// Decrement `allocated_extra_count` guarded `> 0` when an `'allocated'` extra slot is
    /// withdrawn or rejected prior to approval (`FR-XSLOT-07`).
    ///
    /// # Errors
    /// Returns `AppError::Internal` on underflow or a DB error.
    pub async fn drop_allocated_extra_count<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(), AppError> {
        Self::drop_allocated_extra_count_by(db, event_id, 1).await
    }

    /// Decrement `allocated_extra_count` by `delta` (`>= delta` underflow guard).
    pub async fn drop_allocated_extra_count_by<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        delta: i32,
    ) -> Result<(), AppError> {
        if delta < 0 {
            return Err(AppError::Internal(format!(
                "drop_allocated_extra_count_by called with negative delta {delta} on event id {event_id}"
            )));
        }
        if delta == 0 {
            return Ok(());
        }
        let result = Entity::update_many()
            .col_expr(
                Column::AllocatedExtraCount,
                sea_orm::ExprTrait::sub(Expr::col(Column::AllocatedExtraCount), delta),
            )
            .col_expr(Column::UpdatedAt, Expr::cust("now()"))
            .filter(Column::Id.eq(event_id))
            .filter(Column::AllocatedExtraCount.gte(delta))
            .exec(db)
            .await?;
        if result.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "allocated_extra_count underflow on event id {event_id}"
            )));
        }
        Ok(())
    }

    /// Whether the event is still in its pre-start live window (`status IN ('draft', 'published')`
    /// and `now < starts_at`, design `FR-FAIR-03`).
    #[must_use]
    pub fn is_live_window(&self, now: DateTime<Utc>) -> bool {
        matches!(self.status.as_str(), "draft" | "published") && now < self.starts_at.to_utc()
    }

    /// Whether the event is `published` and has not yet reached `starts_at` (`FR-FAIR-06`).
    #[must_use]
    pub fn is_live_published(&self, now: DateTime<Utc>) -> bool {
        self.status == "published" && now < self.starts_at.to_utc()
    }

    /// Whether the event's pre-start participation window has expired or closed (`API-85`).
    #[must_use]
    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        !self.is_live_window(now)
    }

    /// Normal/base attendee capacity (`events.capacity`).
    #[must_use]
    pub const fn base_capacity(&self) -> i32 {
        self.capacity
    }

    /// Remaining public/general seats (`max(0, capacity - general_registered_count)`).
    #[must_use]
    pub fn general_seats_remaining(&self) -> i32 {
        (self.capacity - self.general_registered_count).max(0)
    }

    /// Active unconsumed targeted extra slots (`0` once `now >= starts_at` or `completed`/`cancelled`
    /// so past events never inflate `effective_capacity`, design `FR-FAIR-03`, `8.24.2`).
    #[must_use]
    pub fn active_allocated_extra_count_at(&self, now: DateTime<Utc>) -> i32 {
        if self.is_live_window(now) {
            self.allocated_extra_count
        } else {
            0
        }
    }

    /// Active targeted extra capacity (`active_allocated_extra_count + extra_registered_count`).
    #[must_use]
    pub fn active_extra_capacity_at(&self, now: DateTime<Utc>) -> i32 {
        self.active_allocated_extra_count_at(now)
            .saturating_add(self.extra_registered_count)
    }

    /// Total effective event capacity (`base_capacity + active_extra_capacity`).
    /// On started, `completed`, or `cancelled` events, equals `capacity + extra_registered_count`.
    #[must_use]
    pub fn effective_capacity_at(&self, now: DateTime<Utc>) -> i32 {
        self.capacity
            .saturating_add(self.active_extra_capacity_at(now))
    }

    /// Effective physical venue ceiling (`min(global_max, coalesce(venue_capacity_limit, global_max))`).
    #[must_use]
    pub fn effective_venue_limit(&self, global_max: i32) -> i32 {
        self.venue_capacity_limit
            .map_or(global_max, |limit| limit.min(global_max))
    }

    /// Open general review slots for `auto_fifo` and `API-68` (`0` unless `published && now < starts_at`).
    #[must_use]
    pub fn open_general_review_slots_at(
        &self,
        now: DateTime<Utc>,
        eligible_general_pending_count: i64,
    ) -> i64 {
        if self.is_live_published(now) {
            (i64::from(self.general_seats_remaining()) - eligible_general_pending_count).max(0)
        } else {
            0
        }
    }

    /// Number of general `pending` applications staged beyond remaining general seats (`FR-CAP-03`).
    #[must_use]
    pub fn over_staged_general_pending_count(&self, eligible_general_pending_count: i64) -> i64 {
        (eligible_general_pending_count - i64::from(self.general_seats_remaining())).max(0)
    }

    /// Mark every published event whose `ends_at <= now()` as `completed` and atomically expire
    /// any lingering `'allocated'` targeted extra-slot allocations in ascending `id` order
    /// (design `5.13.2`, `FR-XSLOT-07.5`).
    ///
    /// Lock order: `(1) events (id ASC FOR UPDATE SKIP LOCKED) -> (4) event_extra_slot_allocations (id ASC FOR UPDATE)`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn complete_past<C: ConnectionTrait + TransactionTrait>(db: &C) -> ModelResult<u64> {
        let tx = db.begin().await?;
        tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
            .await?;

        let rows = tx
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id FROM events
                  WHERE status = 'published' AND ends_at <= now()
                  ORDER BY id ASC
                  FOR UPDATE SKIP LOCKED",
            ))
            .await?;
        let event_ids: Vec<i64> = rows
            .iter()
            .map(|r| r.try_get::<i64>("", "id"))
            .collect::<Result<Vec<_>, DbErr>>()?;

        if event_ids.is_empty() {
            tx.commit().await?;
            return Ok(0);
        }

        super::event_extra_slot_allocations::Model::expire_allocated_for_events_in_tx(
            &tx, &event_ids,
        )
        .await?;

        let result = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE events
                    SET status = 'completed',
                        completed_at = now(),
                        allocated_extra_count = 0,
                        updated_at = now()
                  WHERE id = ANY($1::bigint[])
                    AND status = 'published'",
                vec![Value::from(event_ids)],
            ))
            .await?;

        tx.commit().await?;
        Ok(result.rows_affected())
    }

    /// Run all six §19.3.10 two-ledger capacity, extra-slot, priority-audit, and ticket gating
    /// reconciliation checks across all events (including past/`completed`/`cancelled`).
    /// Safely returns all-zeros if `m20261901` has not yet been applied.
    ///
    /// # Errors
    /// A DB error.
    pub async fn reconcile_v110_invariants<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<V110CapacityReconciliationReport> {
        #[derive(Debug, FromQueryResult)]
        struct ExistsRow {
            exists: bool,
        }
        #[derive(Debug, FromQueryResult)]
        struct V110Row {
            unified_capacity_counter_drift_events: i64,
            extra_slot_counter_drift_events: i64,
            inconsistent_extra_slot_binding_rows: i64,
            dangling_allocated_extra_slots_on_closed_events: i64,
            priority_override_audit_mismatch_rows: i64,
            premature_tickets_on_unconfirmed_rows: i64,
        }

        let exists = ExistsRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('event_extra_slot_allocations') IS NOT NULL AS exists",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.exists);

        if !exists {
            return Ok(V110CapacityReconciliationReport::default());
        }

        let row = V110Row::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               (SELECT COUNT(*) FROM (
                  SELECT e.id
                    FROM events e
                    LEFT JOIN event_participations p
                      ON p.event_id = e.id AND p.participation_type = 'attendee' AND p.status = 'registered'
                   GROUP BY e.id
                  HAVING e.general_registered_count <> COUNT(p.id) FILTER (WHERE p.capacity_source = 'general')
                      OR e.extra_registered_count <> COUNT(p.id) FILTER (WHERE p.capacity_source = 'targeted_extra')
                      OR e.registered_count <> e.general_registered_count + e.extra_registered_count
                      OR e.general_registered_count > e.capacity
               ) AS drift_unified) AS unified_capacity_counter_drift_events,
               (SELECT COUNT(*) FROM (
                  SELECT e.id
                    FROM events e
                    LEFT JOIN event_extra_slot_allocations esa ON esa.event_id = e.id
                   GROUP BY e.id
                  HAVING e.allocated_extra_count <> COUNT(esa.id) FILTER (WHERE esa.status = 'allocated')
                      OR e.extra_registered_count <> COUNT(esa.id) FILTER (WHERE esa.status = 'consumed')
               ) AS drift_extra) AS extra_slot_counter_drift_events,
               (SELECT COUNT(*)
                  FROM event_extra_slot_allocations esa
                  JOIN event_participations ep ON ep.id = esa.participation_id
                 WHERE esa.event_id <> ep.event_id
                    OR esa.beneficiary_user_id <> ep.user_id
                    OR ep.participation_type <> 'attendee'
                    OR (esa.status = 'allocated' AND ep.status <> 'pending')
                    OR (esa.status = 'consumed' AND (ep.status <> 'registered' OR ep.capacity_source <> 'targeted_extra'))
                    OR (esa.status = 'released_cancelled' AND ep.capacity_source <> 'targeted_extra')) AS inconsistent_extra_slot_binding_rows,
               (SELECT COUNT(*)
                  FROM event_extra_slot_allocations esa
                  JOIN events e ON e.id = esa.event_id
                 WHERE e.status IN ('cancelled', 'completed')
                   AND esa.status = 'allocated') AS dangling_allocated_extra_slots_on_closed_events,
               (SELECT COUNT(*)
                  FROM attendee_applications aa
                  FULL OUTER JOIN attendee_approval_priority_audits apa ON apa.selected_application_id = aa.id
                 WHERE COALESCE(aa.approval_priority_overridden, false) <> (apa.id IS NOT NULL)) AS priority_override_audit_mismatch_rows,
               (SELECT COUNT(*)
                  FROM event_tickets et
                  JOIN event_participations ep ON ep.id = et.participation_id
                 WHERE ep.status IN ('waitlisted', 'pending')) AS premature_tickets_on_unconfirmed_rows",
        ))
        .one(db)
        .await?
        .ok_or_else(|| ModelError::Message("v1.10 capacity reconciliation query returned no row".into()))?;

        Ok(V110CapacityReconciliationReport {
            unified_capacity_counter_drift_events: row.unified_capacity_counter_drift_events,
            extra_slot_counter_drift_events: row.extra_slot_counter_drift_events,
            inconsistent_extra_slot_binding_rows: row.inconsistent_extra_slot_binding_rows,
            dangling_allocated_extra_slots_on_closed_events: row
                .dangling_allocated_extra_slots_on_closed_events,
            priority_override_audit_mismatch_rows: row.priority_override_audit_mismatch_rows,
            premature_tickets_on_unconfirmed_rows: row.premature_tickets_on_unconfirmed_rows,
        })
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
        if let Some(folded_pattern) = filter.folded_pattern.as_deref() {
            select = select.filter(Expr::cust_with_values(
                r#"(
                    public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)
                    OR public.f_vn_fold(COALESCE("events"."venue_name", '')) LIKE $1 ESCAPE chr(92)
                    OR EXISTS (
                        SELECT 1
                        FROM "event_participations" ep
                        INNER JOIN "speaker_submissions" ss ON ss."participation_id" = ep."id"
                        INNER JOIN "users" u ON u."id" = ep."user_id"
                        WHERE ep."event_id" = "events"."id"
                          AND ep."participation_type" = 'speaker'
                          AND ep."status" = 'approved'
                          AND (
                              public.f_vn_fold(ss."topic_title") LIKE $1 ESCAPE chr(92)
                              OR public.f_vn_fold(u."name") LIKE $1 ESCAPE chr(92)
                              OR EXISTS (
                                  SELECT 1
                                  FROM unnest(ss."tags") AS tag
                                  WHERE public.f_vn_fold(tag) LIKE $1 ESCAPE chr(92)
                              )
                          )
                    )
                )"#,
                [folded_pattern.to_string()],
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

    /// Read-only public SEO projection for `GET /events/{event_id}` (Finding 17 §2.4).
    /// Strictly selects only public columns (`status IN ('published', 'completed', 'cancelled')`),
    /// never `online_url`, `cancellation_reason`, `speaker_id`, or `created_by`.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_public_for_seo<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> ModelResult<Option<PublicEventSeoRow>> {
        Ok(
            PublicEventSeoRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id, pid, title, description, starts_at, ends_at, timezone,
                    location_type, venue_name, venue_address, capacity, status, updated_at
               FROM events
              WHERE pid = $1
                AND status IN ('published', 'completed', 'cancelled')",
                [Value::from(pid)],
            ))
            .one(db)
            .await?,
        )
    }

    /// Read-only active cover banner lookup for `GET /events/{event_id}` (Finding 17 §2.4).
    /// Guards with `to_regclass('public.event_banners') IS NOT NULL` so environments or tests
    /// without `event_banners` return `Ok(None)` cleanly with zero SQL errors.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_banner_for_seo<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Option<ActiveBannerSeoRow>> {
        #[derive(Debug, FromQueryResult)]
        struct PresentRow {
            present: bool,
        }

        let present = PresentRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('public.event_banners') IS NOT NULL AS present",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.present);

        if !present {
            return Ok(None);
        }

        Ok(
            ActiveBannerSeoRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, width, height, content_type
               FROM event_banners
              WHERE event_id = $1
                AND status = 'active'
              LIMIT 1",
                [Value::from(event_id)],
            ))
            .one(db)
            .await?,
        )
    }

    /// Bounded, lock-free query for `GET /sitemap.xml` prioritizing `published` events first,
    /// then recent `completed`/`cancelled` events ordered by `starts_at DESC, id DESC`
    /// (Finding 17 §2.4). Strictly excludes `draft` events.
    ///
    /// # Errors
    /// A database error.
    pub async fn list_public_for_sitemap<C: ConnectionTrait>(
        db: &C,
        limit: usize,
    ) -> ModelResult<Vec<SitemapEventRow>> {
        let bounded_limit = i64::try_from(limit.clamp(1, 10_000)).unwrap_or(1_000);
        Ok(
            SitemapEventRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, updated_at
               FROM events
              WHERE status IN ('published', 'completed', 'cancelled')
              ORDER BY CASE WHEN status = 'published' THEN 0 ELSE 1 END ASC,
                       starts_at DESC,
                       id DESC
              LIMIT $1",
                [Value::from(bounded_limit)],
            ))
            .all(db)
            .await?,
        )
    }

    /// Hard-delete an event and all dependent records in a single transaction via
    /// `public.f_hard_delete_event(bigint)`. Callers must hold `events FOR UPDATE` and retire any
    /// event banners first, then best-effort purge returned submission file keys after commit.
    ///
    /// # Errors
    /// Database errors.
    pub async fn hard_delete_with_relations_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<Vec<OrphanedSubmissionFileObject>, DbErr> {
        let rows = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT file_pid, object_key FROM public.f_hard_delete_event($1::bigint)",
                [event_id.into()],
            ))
            .await?;

        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            files.push(OrphanedSubmissionFileObject {
                file_pid: row.try_get::<Uuid>("", "file_pid")?,
                object_key: row.try_get::<String>("", "object_key")?,
            });
        }
        Ok(files)
    }
}

/// Read-only public event SEO row (`GET /events/{event_id}`, Finding 17 §2.4).
/// Excludes `online_url`, `cancellation_reason`, `speaker_id`, and `created_by`.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct PublicEventSeoRow {
    pub id: i64,
    pub pid: Uuid,
    pub title: String,
    pub description: String,
    pub starts_at: DateTimeWithTimeZone,
    pub ends_at: DateTimeWithTimeZone,
    pub timezone: String,
    pub location_type: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub capacity: i32,
    pub status: String,
    pub updated_at: DateTimeWithTimeZone,
}

/// Read-only active event cover banner metadata for `OpenGraph` / `JSON-LD` (`Finding 17 §2.4`).
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct ActiveBannerSeoRow {
    pub pid: Uuid,
    pub width: i32,
    pub height: i32,
    pub content_type: String,
}

/// Read-only public event row for `GET /sitemap.xml` (`Finding 17 §2.4`).
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct SitemapEventRow {
    pub pid: Uuid,
    pub updated_at: DateTimeWithTimeZone,
}

impl ActiveModel {
    /// Transition a `draft` event to `published` (`API-35`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_published<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = ActiveValue::Set(EventStatus::Published.as_str().to_string());
        self.published_at = ActiveValue::Set(Some(now));
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Transition a `published` event to `cancelled`, zeroing `allocated_extra_count` (`API-34`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_cancelled<C: ConnectionTrait>(
        mut self,
        db: &C,
        reason: String,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = ActiveValue::Set(EventStatus::Cancelled.as_str().to_string());
        self.allocated_extra_count = ActiveValue::Set(0);
        self.cancelled_at = ActiveValue::Set(Some(now));
        self.cancellation_reason = ActiveValue::Set(Some(reason));
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }
}
