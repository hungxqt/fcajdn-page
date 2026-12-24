//! Event attendance check-ins (`event_check_ins`, plan §2).
//!
//! Global lock order inside [`Model::admit`]:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail row (`attendee_applications`
//! or `speaker_submissions` `FOR UPDATE`) -> `users FOR SHARE` (participant + admin, sorted by
//! ascending `id` and deduplicated when identical) -> leaf `event_check_ins` insert.

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use sea_orm::{
    entity::prelude::*, sea_query::Expr, DatabaseTransaction, DbBackend, FromQueryResult, JoinType,
    PaginatorTrait, QueryOrder, QuerySelect, Statement,
};

pub use super::_entities::event_check_ins::{self, ActiveModel, Column, Entity, Model};
use super::{
    _entities::{event_participations, speaker_submissions},
    admin_audit_logs::{AuditPayload, Model as AuditModel},
    attendee_applications::Model as AttendeeAppModel,
    event_participations::ParticipationType,
    event_tickets::{
        self, check_in_pack_window_bounds, check_in_window_bounds, hash_ticket_code,
        normalize_ticket_id, parse_ticket_qr, Model as TicketModel, TicketBlockedReason,
        TicketEligibility, MAX_CHECK_IN_SYNC_BATCH, TICKET_CODE_LEN,
    },
    events::{self, EventStatus},
    users,
};
use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{
        parse_vn_search_patterns, reject_cursor_with_explicit_page, CursorScope, TimeIdCursor,
    },
    services::{
        begin_locking_tx, email_notifications::mask_email, fetch_cursor_page,
        participation::sorted_unique_pair,
    },
    views::common::{CursorPageMeta, ListMeta},
};

pub type EventCheckIns = Entity;

/// Default page size for `GET /api/v1/admin/events/{event_id}/check-ins` (API-72).
pub const CHECK_IN_DEFAULT_PAGE_SIZE: u64 = 20;

#[derive(FromQueryResult)]
pub struct CheckInGuestRow {
    pub id: Uuid,
    pub user_pid: Uuid,
    pub name: String,
    pub email: String,
    pub participation_type: String,
    pub status: String,
    pub checked_in_at: Option<DateTimeWithTimeZone>,
    user_id: i64,
    user_status: String,
    ticket_active: bool,
}

enum AdmissionTarget<'a> {
    TicketCode(&'a str),
    Participation(Uuid),
}

impl AdmissionTarget<'_> {
    const fn missing(&self) -> AppError {
        match self {
            Self::TicketCode(_) => AppError::TicketNotFound,
            Self::Participation(_) => AppError::NotFound,
        }
    }
}

/// Provenance recorded on an attendance row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckInMethod {
    Qr,
    Manual,
    ManualSearch,
}

impl CheckInMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Qr => "qr",
            Self::Manual => "manual",
            Self::ManualSearch => "manual_search",
        }
    }

    /// Read stored provenance without failing history or duplicate receipts for an unfamiliar method.
    #[must_use]
    pub fn from_stored(method: &str) -> Self {
        match method {
            "qr" => Self::Qr,
            "manual_search" => Self::ManualSearch,
            _ => Self::Manual,
        }
    }
}

/// Transactional outcome of [`Model::admit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckInOutcome {
    CheckedIn(Model),
    AlreadyCheckedIn(Model),
}

impl CheckInOutcome {
    #[must_use]
    pub const fn model(&self) -> &Model {
        match self {
            Self::CheckedIn(m) | Self::AlreadyCheckedIn(m) => m,
        }
    }

    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::CheckedIn(_))
    }

    #[must_use]
    pub const fn result_str(&self) -> &'static str {
        match self {
            Self::CheckedIn(_) => "checked_in",
            Self::AlreadyCheckedIn(_) => "already_checked_in",
        }
    }
}

/// Enriched receipt returned by [`Model::admit_for_view`] for API-71 DTO rendering.
#[derive(Debug, Clone)]
pub struct AdmitReceipt {
    pub outcome: CheckInOutcome,
    pub presented_ticket: event_tickets::Model,
    pub presented_participation: event_participations::Model,
    pub participant: users::Model,
    pub checked_in_by_user: users::Model,
    /// Ledger rows the contribution hook wrote (offline sync on a completed event); publish after
    /// commit.
    pub contribution_changes: crate::services::contributions::ContributionChangeSet,
}

/// One joined attendance history item for API-72 (`GET /api/v1/admin/events/{event_id}/check-ins`).
#[derive(Debug, Clone)]
pub struct CheckInHistoryRow {
    pub check_in: Model,
    pub ticket_code: String,
    pub participant_name: String,
    pub participant_pid: Uuid,
    pub participant_type: String,
    pub checked_in_by_pid: Uuid,
    pub checked_in_by_name: String,
}

/// Whole-event attendance counts independent of pagination or `type` filter (API-72 `summary`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckInSummary {
    pub checked_in_total: i64,
    pub checked_in_attendees: i64,
    pub checked_in_speakers: i64,
}

/// Gate progress within the current roster, grouped by guest and speaker roles.
#[derive(Debug, FromQueryResult)]
pub struct CheckInProgress {
    pub checked_in_attendees: i64,
    pub confirmed_attendees: i64,
    pub checked_in_speakers: i64,
    pub approved_speakers: i64,
}

/// Default page size for `GET /api/v1/admin/users/{id}/attendance` (API-77).
pub const USER_ATTENDANCE_DEFAULT_PAGE_SIZE: u64 = 20;

/// Cutover-safe & unscanned-event-safe attendance summary for one user (`API-44`, `API-50..53`,
/// `API-66`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UserAttendanceSummary {
    pub checked_in_attendee_count: i64,
    pub checked_in_speaker_count: i64,
    pub tracked_completed_registered_count: i64,
    pub no_show_count: i64,
    pub cancelled_after_approval: i64,
    pub admin_revoked: i64,
    pub last_checked_in_at: Option<DateTime<FixedOffset>>,
}

impl UserAttendanceSummary {
    #[must_use]
    pub const fn checked_in_count(&self) -> i64 {
        self.checked_in_attendee_count + self.checked_in_speaker_count
    }
}

/// Outcome of a confirmed participation in `API-77` (`checked_in` or `no_show`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserAttendanceOutcome {
    CheckedIn,
    NoShow,
}

impl UserAttendanceOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CheckedIn => "checked_in",
            Self::NoShow => "no_show",
        }
    }
}

/// Optional `outcome` query filter on `GET /api/v1/admin/users/{id}/attendance` (`API-77`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UserAttendanceOutcomeFilter {
    #[default]
    All,
    CheckedIn,
    NoShow,
}

impl UserAttendanceOutcomeFilter {
    /// Parse `all` (default), `checked_in`, or `no_show`.
    ///
    /// # Errors
    /// `validation_failed` on field `outcome` (`invalid_outcome`) for any unknown value.
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw {
            None | Some("all") => Ok(Self::All),
            Some("checked_in") => Ok(Self::CheckedIn),
            Some("no_show") => Ok(Self::NoShow),
            Some(_) => Err(AppError::validation(
                "outcome",
                "invalid_outcome",
                "The check-in result filter is invalid.",
            )),
        }
    }
}

/// One row of `GET /api/v1/admin/users/{id}/attendance` (`API-77`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAttendanceHistoryRow {
    pub participation_pid: Uuid,
    pub participation_type: String,
    pub participation_status: String,
    pub outcome: UserAttendanceOutcome,
    pub checked_in_at: Option<DateTime<FixedOffset>>,
    pub check_in_method: Option<String>,
    pub event_pid: Uuid,
    pub event_title: String,
    pub event_status: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_ends_at: DateTime<FixedOffset>,
}

#[derive(Debug, FromQueryResult)]
struct BatchUserAttendanceRow {
    user_id: i64,
    checked_in_attendee_count: i64,
    checked_in_speaker_count: i64,
    tracked_completed_registered_count: i64,
    no_show_count: i64,
    cancelled_after_approval: i64,
    admin_revoked: i64,
    last_checked_in_at: Option<DateTime<FixedOffset>>,
}

#[derive(Debug, FromQueryResult)]
struct RawUserAttendanceHistoryRow {
    participation_pid: Uuid,
    participation_type: String,
    participation_status: String,
    is_checked_in: bool,
    checked_in_at: Option<DateTime<FixedOffset>>,
    check_in_method: Option<String>,
    event_pid: Uuid,
    event_title: String,
    event_status: String,
    event_starts_at: DateTime<FixedOffset>,
    event_ends_at: DateTime<FixedOffset>,
}

/// Format optional user job title + company into a compact badge/lookup affiliation string.
#[must_use]
pub fn format_affiliation(job_title: Option<&str>, company_name: Option<&str>) -> Option<String> {
    let title = job_title.map(str::trim).filter(|s| !s.is_empty());
    let company = company_name.map(str::trim).filter(|s| !s.is_empty());
    match (title, company) {
        (Some(t), Some(c)) => Some(format!("{t} · {c}")),
        (Some(t), None) => Some(t.to_string()),
        (None, Some(c)) => Some(c.to_string()),
        (None, None) => None,
    }
}

/// PII-minimized offline verification entry built for `GET /api/v1/admin/events/{event_id}/check-in-pack` (`API-134`, `P3-F02`).
/// Intentionally omits `Debug` and any raw `ticket_code` / plaintext email fields.
#[derive(Clone)]
pub struct CheckInPackEntry {
    pub ticket_code_hash: String,
    pub participant_name: String,
    pub masked_email: String,
    pub affiliation: Option<String>,
    pub participation_type: String,
    pub checked_in_at: Option<DateTime<FixedOffset>>,
}

/// Offline verification pack returned by [`Model::build_check_in_pack_at`] (`API-134`).
pub struct CheckInPackData {
    pub event: events::Model,
    pub opens_at: DateTime<Utc>,
    pub closes_at: DateTime<Utc>,
    pub sync_closes_at: DateTime<Utc>,
    pub generated_at: DateTime<Utc>,
    pub entries: Vec<CheckInPackEntry>,
}

/// Raw offline check-in input item submitted to [`Model::sync_batch_at`] (`API-135`).
/// Intentionally omits `Debug`.
#[derive(Clone)]
pub struct SyncCheckInItemInput {
    pub ticket_id: String,
    pub method: CheckInMethod,
    pub scanned_at: String,
}

/// Outcome kind per synced entry (`API-135`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcomeKind {
    CheckedIn,
    AlreadyCheckedIn,
    Conflict,
}

/// Per-entry reconciliation result returned by [`Model::sync_batch_at`] (`API-135`).
pub struct SyncCheckInItemResult {
    pub ticket_id: String,
    pub outcome: SyncOutcomeKind,
    pub reason: Option<&'static str>,
    pub receipt: Option<AdmitReceipt>,
}

/// Aggregate result of [`Model::sync_batch_at`] (`API-135`).
pub struct SyncBatchOutcome {
    pub results: Vec<SyncCheckInItemResult>,
    pub checked_in_count: usize,
    pub already_checked_in_count: usize,
    pub conflict_count: usize,
    pub summary: CheckInSummary,
}

#[derive(FromQueryResult)]
struct RawCheckInPackRow {
    ticket_code: String,
    participant_name: String,
    email: String,
    job_title: Option<String>,
    company_name: Option<String>,
    participation_type: String,
    checked_in_at: Option<DateTime<FixedOffset>>,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if this.pid.is_not_set() {
                this.pid = sea_orm::ActiveValue::Set(Uuid::new_v4());
            }
        } else if this.updated_at.is_unchanged() {
            this.updated_at = sea_orm::ActiveValue::Set(Utc::now().into());
        }
        Ok(this)
    }
}

fn ensure_canonical_ticket_code(ticket_code: &str) -> Result<(), AppError> {
    if ticket_code.len() != TICKET_CODE_LEN
        || !ticket_code
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'))
    {
        return Err(AppError::validation(
            "ticket_id",
            "invalid_ticket_id",
            "The ticket code is invalid.",
        ));
    }
    Ok(())
}

async fn load_checked_in_by(
    tx: &DatabaseTransaction,
    checked_in_by_id: i64,
    current_admin: &users::Model,
) -> Result<users::Model, AppError> {
    if checked_in_by_id == current_admin.id {
        return Ok(current_admin.clone());
    }
    users::Entity::find_by_id(checked_in_by_id)
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("checked_in_by user missing".into()))
}

impl Model {
    /// Admit a participant into the selected event using a normalized `ticket_code` (plan §2).
    ///
    /// # Errors
    /// Returns `Unauthorized`, `AccountSuspended`, `Forbidden`, `NotFound`, `TicketNotFound`,
    /// `ParticipantSuspended`, `ParticipationIneligible`, `CheckInUnavailable`, or DB errors.
    pub async fn admit(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
    ) -> Result<CheckInOutcome, AppError> {
        Self::admit_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            Utc::now(),
        )
        .await
    }

    /// Deterministic clock variant of [`Self::admit`] for window boundary tests.
    ///
    /// # Errors
    /// Same as [`Self::admit`].
    pub async fn admit_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
        now: DateTime<Utc>,
    ) -> Result<CheckInOutcome, AppError> {
        Self::admit_with_receipt_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            now,
        )
        .await
        .map(|r| r.outcome)
    }

    /// Return `true` if `event_check_ins` contains a verified attendance record for
    /// `(event_id, user_id)` (`Finding 27`, `API-130`).
    pub async fn exists_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<bool, DbErr> {
        let found: Option<i64> = Entity::find()
            .select_only()
            .column(Column::Id)
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .limit(1)
            .into_tuple()
            .one(db)
            .await?;
        Ok(found.is_some())
    }

    /// Batch-fetch `checked_in_at` timestamps keyed by `event_id` for `user_id` (`Finding 27`,
    /// `RegistrationView.checked_in_at`).
    pub async fn find_checked_in_map_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        event_ids: &[i64],
    ) -> Result<HashMap<i64, DateTime<FixedOffset>>, DbErr> {
        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<(i64, DateTime<FixedOffset>)> = Entity::find()
            .select_only()
            .column(Column::EventId)
            .column(Column::CheckedInAt)
            .filter(Column::UserId.eq(user_id))
            .filter(Column::EventId.is_in(event_ids.iter().copied()))
            .into_tuple::<(i64, DateTime<FixedOffset>)>()
            .all(db)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// Unlocked credential & event-staff authorization pre-check (`Finding 28`, `API-71`).
    ///
    /// Runs BEFORE any `SELECT ... FOR UPDATE` on `events`:
    /// - Returns `Err(AppError::NotFound)` if `event_pid` does not exist or is a `draft` invisible to staff.
    /// - Returns `Err(AppError::Forbidden)` / `Unauthorized` / `AccountSuspended` / `AccountDeactivated`
    ///   when a non-Admin caller is not authorized on `event.id` (preserving `403` vs `404` oracle
    ///   prevention from Finding 23).
    /// - Returns `Ok(true)` if `ticket_code` exists on `event.id`, or `Ok(false)` when absent /
    ///   owned by another event (allowing caller rate-limit accounting without acquiring row locks).
    ///
    /// # Errors
    /// Propagates authorization, validation, or database errors.
    pub async fn precheck_credential_exists_unlocked(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
    ) -> Result<bool, AppError> {
        match actor.status {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        }
        ensure_canonical_ticket_code(ticket_code)?;

        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;
        if actor.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
            return Err(AppError::NotFound);
        }

        if actor.role != Role::Admin {
            let caller_row = users::Entity::find_by_id(actor.id)
                .one(db)
                .await?
                .ok_or(AppError::Unauthorized)?;
            if caller_row.token_version != actor_token_version {
                return Err(AppError::Unauthorized);
            }
            match caller_row.account_status()? {
                AccountStatus::Active => {}
                AccountStatus::Suspended => return Err(AppError::AccountSuspended),
                AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
            }
            let staff_row = crate::models::event_staff_assignments::Entity::find()
                .filter(crate::models::event_staff_assignments::Column::EventId.eq(event.id))
                .filter(crate::models::event_staff_assignments::Column::UserId.eq(actor.id))
                .filter(crate::models::event_staff_assignments::Column::RevokedAt.is_null())
                .one(db)
                .await?;
            let fresh_caller = Actor {
                id: caller_row.id,
                pid: caller_row.pid,
                role: caller_row.role()?,
                status: caller_row.account_status()?,
            };
            let staff_role = staff_row.map(|a| a.role_enum()).transpose()?;
            if !crate::authz::policies::can_access_event_as_staff(
                &fresh_caller,
                caller_row.email_verified_at.is_some(),
                staff_role,
                crate::authz::EventStaffRole::CheckInStaff,
            ) {
                return Err(AppError::Forbidden);
            }
        }

        let target_opt = event_tickets::Entity::find()
            .filter(event_tickets::Column::TicketCode.eq(ticket_code))
            .find_also_related(event_participations::Entity)
            .one(db)
            .await?
            .and_then(|(t, p)| {
                p.filter(|part| part.event_id == event.id)
                    .map(|part| (t, part))
            });
        Ok(target_opt.is_some())
    }

    /// Transactional admission returning all locked models needed to assemble API-71's response.
    ///
    /// # Errors
    /// Same as [`Self::admit`].
    pub async fn admit_for_view(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
    ) -> Result<AdmitReceipt, AppError> {
        Self::admit_with_receipt_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            Utc::now(),
        )
        .await
    }

    async fn admit_with_receipt_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
        now: DateTime<Utc>,
    ) -> Result<AdmitReceipt, AppError> {
        Self::admit_single_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            AdmissionTarget::TicketCode(ticket_code),
            method,
            now,
            None,
        )
        .await
    }

    /// Authorize the caller and check for a participation in this event without taking row locks.
    ///
    /// # Errors
    /// Propagates authorization or database errors.
    pub async fn precheck_participation_exists_unlocked(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        participation_pid: Uuid,
    ) -> Result<bool, AppError> {
        let event =
            Self::authorize_event_check_in_caller(db, actor, actor_token_version, event_pid)
                .await?;
        let participation = event_participations::Entity::find()
            .select_only()
            .column(event_participations::Column::Id)
            .filter(event_participations::Column::Pid.eq(participation_pid))
            .filter(event_participations::Column::EventId.eq(event.id))
            .into_tuple::<i64>()
            .one(db)
            .await?;
        Ok(participation.is_some())
    }

    /// Admit an event guest identified by participation PID through the same transaction as ticket check-in.
    ///
    /// # Errors
    /// Returns an authorization, eligibility, window, or database error when admission fails.
    pub async fn admit_participation_for_view(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        participation_pid: Uuid,
    ) -> Result<AdmitReceipt, AppError> {
        Self::admit_single_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            AdmissionTarget::Participation(participation_pid),
            CheckInMethod::ManualSearch,
            Utc::now(),
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn admit_single_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        target: AdmissionTarget<'_>,
        method: CheckInMethod,
        now: DateTime<Utc>,
        // `Some(batch time)` for offline sync: completed events stay admissible and the row
        // records `synced_at` (PLAN D6). `None` for online admissions.
        sync_batch_now: Option<DateTime<Utc>>,
    ) -> Result<AdmitReceipt, AppError> {
        // 1. Pre-check caller state so direct model/task callers cannot bypass HTTP authorization.
        match actor.status {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        }
        if actor.role != Role::Admin
            && !crate::models::event_staff_assignments::Model::has_any_active_eligible_role(
                db,
                actor.id,
                crate::authz::EventStaffRole::CheckInStaff,
            )
            .await?
        {
            return Err(AppError::Forbidden);
        }
        if let AdmissionTarget::TicketCode(code) = target {
            ensure_canonical_ticket_code(code)?;
        }

        // 2. Begin locking transaction (`SET LOCAL lock_timeout = '3s'`).
        let tx = begin_locking_tx(db).await?;

        // 3. Lock selected event FOR UPDATE; hide draft events from non-Admin staff.
        let event = events::Model::find_by_pid_for_update(&tx, event_pid)
            .await?
            .ok_or(AppError::NotFound)?;
        if actor.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
            return Err(AppError::NotFound);
        }

        let target_opt = match target {
            AdmissionTarget::TicketCode(code) => event_tickets::Entity::find()
                .filter(event_tickets::Column::TicketCode.eq(code))
                .find_also_related(event_participations::Entity)
                .one(&tx)
                .await?
                .and_then(|(ticket, part)| {
                    part.filter(|part| part.event_id == event.id)
                        .map(|part| (part, Some(ticket)))
                }),
            AdmissionTarget::Participation(pid) => {
                event_participations::Entity::find()
                    .filter(event_participations::Column::Pid.eq(pid))
                    .filter(event_participations::Column::EventId.eq(event.id))
                    .find_also_related(event_tickets::Entity)
                    .one(&tx)
                    .await?
            }
        };

        // 4. Canonical lock order:
        //    participation FOR UPDATE -> detail row FOR UPDATE -> event_staff_assignments FOR SHARE -> users FOR SHARE.
        //    Authorize non-Admin caller on `event.id` before returning a missing target so unassigned callers
        //    always get `403 forbidden`, eliminating cross-event ticket-existence oracle leaks.
        let Some((part_pre, ticket)) = target_opt else {
            let locked_staff = if actor.role != Role::Admin {
                crate::models::event_staff_assignments::Model::find_active_for_share(
                    &tx, event.id, actor.id,
                )
                .await?
            } else {
                None
            };
            let locked_users = users::Model::find_by_ids_for_share(&tx, &[actor.id]).await?;
            let caller_row = locked_users
                .iter()
                .find(|u| u.id == actor.id)
                .cloned()
                .ok_or(AppError::Unauthorized)?;
            if caller_row.token_version != actor_token_version {
                return Err(AppError::Unauthorized);
            }
            match caller_row.account_status()? {
                AccountStatus::Active => {}
                AccountStatus::Suspended => return Err(AppError::AccountSuspended),
                AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
            }
            let fresh_caller = Actor {
                id: caller_row.id,
                pid: caller_row.pid,
                role: caller_row.role()?,
                status: caller_row.account_status()?,
            };
            let staff_role = locked_staff.map(|a| a.role_enum()).transpose()?;
            if !crate::authz::policies::can_access_event_as_staff(
                &fresh_caller,
                caller_row.email_verified_at.is_some(),
                staff_role,
                crate::authz::EventStaffRole::CheckInStaff,
            ) {
                return Err(AppError::Forbidden);
            }
            return Err(target.missing());
        };

        let part = event_participations::Entity::find_by_id(part_pre.id)
            .lock_exclusive()
            .one(&tx)
            .await?
            .filter(|p| p.event_id == event.id)
            .ok_or_else(|| target.missing())?;

        match part.participation_type.as_str() {
            "attendee" => {
                let _ = AttendeeAppModel::find_by_participation_id_for_update(&tx, part.id).await?;
            }
            "speaker" => {
                let _ = speaker_submissions::Entity::find()
                    .filter(speaker_submissions::Column::ParticipationId.eq(part.id))
                    .lock_exclusive()
                    .one(&tx)
                    .await?;
            }
            _ => {}
        }

        let locked_staff = if actor.role != Role::Admin {
            crate::models::event_staff_assignments::Model::find_active_for_share(
                &tx, event.id, actor.id,
            )
            .await?
        } else {
            None
        };

        let user_ids = sorted_unique_pair(actor.id, part.user_id);
        let locked_users = users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
        let admin_row = locked_users
            .iter()
            .find(|u| u.id == actor.id)
            .cloned()
            .ok_or(AppError::Unauthorized)?;

        // Recheck caller token_version, status, and scoped staff privilege AFTER locking.
        if admin_row.token_version != actor_token_version {
            return Err(AppError::Unauthorized);
        }
        match admin_row.account_status()? {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        }
        let fresh_caller = Actor {
            id: admin_row.id,
            pid: admin_row.pid,
            role: admin_row.role()?,
            status: admin_row.account_status()?,
        };
        let staff_role = locked_staff.map(|a| a.role_enum()).transpose()?;
        if !crate::authz::policies::can_access_event_as_staff(
            &fresh_caller,
            admin_row.email_verified_at.is_some(),
            staff_role,
            crate::authz::EventStaffRole::CheckInStaff,
        ) {
            return Err(AppError::Forbidden);
        }
        if !crate::authz::policies::can_admit_check_in(
            &fresh_caller,
            admin_row.email_verified_at.is_some(),
            staff_role,
            part.user_id,
        ) {
            return Err(AppError::CannotCheckInOwnTicket);
        }

        let participant = locked_users
            .iter()
            .find(|u| u.id == part.user_id)
            .cloned()
            .ok_or_else(|| target.missing())?;

        let ticket = ticket.ok_or(AppError::ParticipationIneligible)?;

        // 5. Validate live participant/participation/ticket/event eligibility and `[starts_at - 2h, ends_at)` window.
        match TicketModel::evaluate_live_eligibility_with_ticket(
            &ticket,
            &part,
            &event,
            &participant,
            now,
        )? {
            TicketEligibility::Eligible => {}
            TicketEligibility::Ineligible(TicketBlockedReason::ParticipantSuspended) => {
                return Err(AppError::ParticipantSuspended);
            }
            TicketEligibility::Ineligible(TicketBlockedReason::ParticipationIneligible) => {
                return Err(AppError::ParticipationIneligible);
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventCancelled) => {
                return Err(AppError::CheckInUnavailable {
                    reason: "cancelled",
                });
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventCompleted) => {
                if sync_batch_now.is_none() {
                    return Err(AppError::CheckInUnavailable {
                        reason: "completed",
                    });
                }
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventNotPublished) => {
                return Err(AppError::CheckInUnavailable {
                    reason: "not_published",
                });
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventEnded) => {
                return Err(AppError::CheckInUnavailable { reason: "ended" });
            }
        }

        let (opens_at, closes_at) = check_in_window_bounds(&event);
        if now >= closes_at {
            return Err(AppError::CheckInUnavailable { reason: "ended" });
        }
        if now < opens_at {
            return Err(AppError::CheckInUnavailable { reason: "not_open" });
        }

        // 6. Deduplicate `(event_id, user_id)` attendance across roles and application history.
        if let Some(existing) = Entity::find()
            .filter(Column::EventId.eq(event.id))
            .filter(Column::UserId.eq(part.user_id))
            .one(&tx)
            .await?
        {
            let checked_in_by_user =
                load_checked_in_by(&tx, existing.checked_in_by, &admin_row).await?;
            tx.commit().await?;
            return Ok(AdmitReceipt {
                outcome: CheckInOutcome::AlreadyCheckedIn(existing),
                presented_ticket: ticket,
                presented_participation: part,
                participant,
                checked_in_by_user,
                contribution_changes: Default::default(),
            });
        }

        // 7. Insert one attendance row (`ON CONFLICT DO NOTHING` keeps `tx` un-aborted on race).
        let pid = Uuid::new_v4();
        let checked_in_at = now.fixed_offset();
        let inserted = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"INSERT INTO event_check_ins
                  (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method, created_at, updated_at, synced_at)
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $6, $6, $8)
                  ON CONFLICT DO NOTHING
                  RETURNING id",
                [
                    pid.into(),
                    ticket.id.into(),
                    event.id.into(),
                    part.user_id.into(),
                    admin_row.id.into(),
                    checked_in_at.into(),
                    method.as_str().into(),
                    sync_batch_now.map(|t| t.fixed_offset()).into(),
                ],
            ))
            .await?;

        if let Some(row) = inserted {
            let id: i64 = row.try_get("", "id")?;
            let created = Entity::find_by_id(id)
                .one(&tx)
                .await?
                .ok_or_else(|| AppError::Internal("inserted event_check_ins row missing".into()))?;
            if method == CheckInMethod::ManualSearch {
                AuditModel::record_in_tx(
                    &tx,
                    admin_row.id,
                    event.pid,
                    AuditPayload::CheckInRecorded {
                        check_in_id: created.pid,
                        participation_id: part.pid,
                    },
                )
                .await?;
            }
            // Offline sync admits check-ins on a completed event: points for the new check-in
            // (ADR-057). Keyed on the status of the event row locked above.
            let contribution_changes = if event.status_enum()? == EventStatus::Completed {
                crate::services::contributions::hooks::on_check_in_recorded(
                    &tx,
                    event.id,
                    part.user_id,
                )
                .await?
            } else {
                crate::services::contributions::ContributionChangeSet::default()
            };
            tx.commit().await?;
            return Ok(AdmitReceipt {
                outcome: CheckInOutcome::CheckedIn(created),
                presented_ticket: ticket,
                presented_participation: part,
                participant,
                checked_in_by_user: admin_row,
                contribution_changes,
            });
        }

        // Conflict observed: safely reread the winning `(event_id, user_id)` row and commit.
        let winning = Entity::find()
            .filter(Column::EventId.eq(event.id))
            .filter(Column::UserId.eq(part.user_id))
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::Internal("conflicting event_check_ins row missing".into()))?;
        let checked_in_by_user = load_checked_in_by(&tx, winning.checked_in_by, &admin_row).await?;
        tx.commit().await?;
        Ok(AdmitReceipt {
            outcome: CheckInOutcome::AlreadyCheckedIn(winning),
            presented_ticket: ticket,
            presented_participation: part,
            participant,
            checked_in_by_user,
            contribution_changes: Default::default(),
        })
    }

    /// Offset or keyset attendance history + whole-event summary for `API-72`.
    ///
    /// # Errors
    /// `NotFound` when `event_pid` does not exist, `ValidationFailed` on bad cursor, or DB errors.
    pub async fn list_for_event<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
        role_filter: Option<ParticipationType>,
        page: u64,
        page_size: u64,
    ) -> Result<(PageResponse<CheckInHistoryRow>, CheckInSummary), AppError> {
        let (rows, meta, _next_cursor, summary) =
            Self::list_for_event_with_cursor(db, event_pid, role_filter, page, page_size, None)
                .await?;
        let pager_meta = match meta {
            ListMeta::Page(m) => PagerMeta {
                page: m.page,
                page_size: m.page_size,
                total_pages: m.total_pages,
                total_items: m.total_items,
            },
            ListMeta::Cursor(c) => PagerMeta {
                page,
                page_size: c.page_size,
                total_pages: 0,
                total_items: 0,
            },
        };
        Ok((
            PageResponse {
                page: rows,
                meta: pager_meta,
            },
            summary,
        ))
    }

    /// Scoped attendance history (`API-72`) enforcing `Admin` or active verified
    /// `check_in_staff`/`co_organizer` on `event_pid` (hides drafts from non-Admin staff).
    pub async fn list_for_event_with_cursor_scoped<C: ConnectionTrait>(
        db: &C,
        actor: &Actor,
        event_pid: Uuid,
        role_filter: Option<ParticipationType>,
        page: u64,
        page_size: u64,
        cursor: Option<&str>,
    ) -> Result<
        (
            Vec<CheckInHistoryRow>,
            ListMeta,
            Option<String>,
            CheckInSummary,
        ),
        AppError,
    > {
        Self::find_event_for_check_in_read(db, actor, event_pid).await?;
        Self::list_for_event_with_cursor(db, event_pid, role_filter, page, page_size, cursor).await
    }

    /// Return check-in progress for an event the actor is authorized to operate.
    ///
    /// # Errors
    /// `Forbidden` for actors outside the event's check-in scope, `NotFound` for
    /// missing or hidden events, or database errors.
    pub async fn progress_for_event<C: ConnectionTrait>(
        db: &C,
        actor: &Actor,
        event_pid: Uuid,
    ) -> Result<CheckInProgress, AppError> {
        let event = Self::find_event_for_check_in_read(db, actor, event_pid).await?;
        let progress = CheckInProgress::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT
                  COUNT(ci.id) FILTER (WHERE ep.participation_type = 'attendee') AS checked_in_attendees,
                  COUNT(*) FILTER (WHERE ep.participation_type = 'attendee') AS confirmed_attendees,
                  COUNT(ci.id) FILTER (WHERE ep.participation_type IN ('speaker', 'co_speaker')) AS checked_in_speakers,
                  COUNT(*) FILTER (WHERE ep.participation_type IN ('speaker', 'co_speaker')) AS approved_speakers
                FROM event_participations ep
                LEFT JOIN event_tickets t ON t.participation_id = ep.id
                LEFT JOIN event_check_ins ci ON ci.ticket_id = t.id AND ci.event_id = ep.event_id
                WHERE ep.event_id = $1 AND (
                    (ep.participation_type = 'attendee' AND ep.status = 'registered')
                    OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
                )",
            [event.id.into()],
        ))
        .one(db)
        .await?;
        progress.ok_or_else(|| AppError::Internal("Check-in progress query returned no row".into()))
    }

    async fn find_event_for_check_in_read<C: ConnectionTrait>(
        db: &C,
        actor: &Actor,
        event_pid: Uuid,
    ) -> Result<events::Model, AppError> {
        if actor.status != AccountStatus::Active {
            return Err(AppError::Forbidden);
        }
        if actor.role != Role::Admin
            && !crate::models::event_staff_assignments::Model::has_any_active_eligible_role(
                db,
                actor.id,
                crate::authz::EventStaffRole::CheckInStaff,
            )
            .await?
        {
            return Err(AppError::Forbidden);
        }
        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;
        let event_status = event.status_enum()?;
        if actor.role != Role::Admin {
            if event_status == EventStatus::Draft {
                return Err(AppError::NotFound);
            }
            if crate::models::event_staff_assignments::Model::verify_active_eligible_role(
                db,
                event.id,
                actor.id,
                crate::authz::EventStaffRole::CheckInStaff,
            )
            .await?
            .is_none()
            {
                return Err(AppError::Forbidden);
            }
        }
        Ok(event)
    }

    /// Attendance history + whole-event summary supporting optional keyset `cursor` (`API-72`).
    /// Skips `SELECT COUNT(*)` when `cursor` is provided.
    ///
    /// # Errors
    /// `NotFound` when `event_pid` does not exist, `ValidationFailed` on invalid/conflicting cursor,
    /// or database errors.
    pub async fn list_for_event_with_cursor<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
        role_filter: Option<ParticipationType>,
        page: u64,
        page_size: u64,
        cursor: Option<&str>,
    ) -> Result<
        (
            Vec<CheckInHistoryRow>,
            ListMeta,
            Option<String>,
            CheckInSummary,
        ),
        AppError,
    > {
        let trimmed_cursor = cursor.map(str::trim).filter(|s| !s.is_empty());
        reject_cursor_with_explicit_page(trimmed_cursor, page)?;
        let decoded_cursor = match trimmed_cursor {
            Some(raw) => Some(TimeIdCursor::decode(raw, CursorScope::CheckInTime)?),
            None => None,
        };

        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;

        let sum_row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT
                    COUNT(*)::bigint AS checked_in_total,
                    COUNT(*) FILTER (WHERE ep.participation_type = 'attendee')::bigint AS checked_in_attendees,
                    COUNT(*) FILTER (WHERE ep.participation_type IN ('speaker', 'co_speaker'))::bigint AS checked_in_speakers
                  FROM event_check_ins ci
                  JOIN event_tickets et ON et.id = ci.ticket_id
                  JOIN event_participations ep ON ep.id = et.participation_id
                  WHERE ci.event_id = $1",
                [event.id.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("check-in summary query returned no row".into()))?;

        let summary = CheckInSummary {
            checked_in_total: sum_row.try_get("", "checked_in_total")?,
            checked_in_attendees: sum_row.try_get("", "checked_in_attendees")?,
            checked_in_speakers: sum_row.try_get("", "checked_in_speakers")?,
        };

        let mut select = Entity::find()
            .join(
                JoinType::InnerJoin,
                super::_entities::event_check_ins::Relation::EventTickets.def(),
            )
            .join(
                JoinType::InnerJoin,
                super::_entities::event_tickets::Relation::EventParticipations.def(),
            )
            .filter(Column::EventId.eq(event.id));

        if let Some(kind) = role_filter {
            select =
                select.filter(event_participations::Column::ParticipationType.eq(kind.as_str()));
        }
        if let Some(cur) = decoded_cursor {
            select = select.filter(Expr::cust_with_values(
                r#"("event_check_ins"."checked_in_at", "event_check_ins"."id") < ($1, $2)"#,
                [
                    sea_orm::Value::from(cur.timestamp.fixed_offset()),
                    sea_orm::Value::from(cur.id),
                ],
            ));
        }

        let ordered = select
            .order_by_desc(Column::CheckedInAt)
            .order_by_desc(Column::Id);

        let encode = |ci: &Model| {
            Some(
                TimeIdCursor {
                    scope: CursorScope::CheckInTime,
                    timestamp: ci.checked_in_at.to_utc(),
                    id: ci.id,
                }
                .encode(),
            )
        };

        let (check_ins, meta, next_cursor) = if decoded_cursor.is_some() {
            let (rows, cmeta, next_cursor) =
                fetch_cursor_page(db, ordered, page_size, encode).await?;
            let _ = CursorPageMeta { ..cmeta };
            (rows, ListMeta::Cursor(cmeta), next_cursor)
        } else {
            let paginator = ordered.paginate(db, page_size);
            let counts = paginator.num_items_and_pages().await?;
            let check_ins = paginator.fetch_page(page.saturating_sub(1)).await?;
            let seen = page
                .saturating_sub(1)
                .saturating_mul(page_size)
                .saturating_add(u64::try_from(check_ins.len()).unwrap_or(0));
            let next_cursor = if seen < counts.number_of_items {
                check_ins.last().and_then(encode)
            } else {
                None
            };
            (
                check_ins,
                ListMeta::from(PagerMeta {
                    page,
                    page_size,
                    total_pages: counts.number_of_pages,
                    total_items: counts.number_of_items,
                }),
                next_cursor,
            )
        };

        if check_ins.is_empty() {
            return Ok((Vec::new(), meta, next_cursor, summary));
        }

        let ticket_ids: Vec<i64> = check_ins.iter().map(|c| c.ticket_id).collect();
        let tickets_with_parts = event_tickets::Entity::find()
            .filter(event_tickets::Column::Id.is_in(ticket_ids))
            .find_also_related(event_participations::Entity)
            .all(db)
            .await?;

        let mut ticket_map: HashMap<i64, (event_tickets::Model, event_participations::Model)> =
            HashMap::with_capacity(tickets_with_parts.len());
        for (t, p_opt) in tickets_with_parts {
            let p = p_opt.ok_or_else(|| {
                AppError::Internal("event_tickets row missing event_participations".into())
            })?;
            ticket_map.insert(t.id, (t, p));
        }

        let mut user_ids: Vec<i64> = Vec::with_capacity(check_ins.len() * 2);
        for c in &check_ins {
            user_ids.push(c.user_id);
            user_ids.push(c.checked_in_by);
        }
        user_ids.sort_unstable();
        user_ids.dedup();

        let user_map: HashMap<i64, users::Model> = users::Entity::find()
            .filter(super::_entities::users::Column::Id.is_in(user_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect();

        let mut rows = Vec::with_capacity(check_ins.len());
        for ci in check_ins {
            let (t, p) = ticket_map
                .get(&ci.ticket_id)
                .ok_or_else(|| AppError::Internal("check_in ticket missing".into()))?;
            let person = user_map
                .get(&ci.user_id)
                .ok_or_else(|| AppError::Internal("check_in user missing".into()))?;
            let admin_user = user_map
                .get(&ci.checked_in_by)
                .ok_or_else(|| AppError::Internal("check_in admin user missing".into()))?;

            // Validate stored participation_type enum so corrupt data fails closed.
            let role: ParticipationType = p.participation_type.parse()?;
            rows.push(CheckInHistoryRow {
                ticket_code: t.ticket_code.clone(),
                participant_name: person.name.clone(),
                participant_pid: person.pid,
                participant_type: role.as_str().to_string(),
                checked_in_by_pid: admin_user.pid,
                checked_in_by_name: admin_user.name.clone(),
                check_in: ci,
            });
        }

        Ok((rows, meta, next_cursor, summary))
    }

    /// Return `true` when `participation_id` has an existing check-in record inside `tx`.
    ///
    /// # Errors
    /// A database error.
    pub async fn has_checked_in_for_participation_in_tx(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> Result<bool, AppError> {
        let count = Entity::find()
            .join(
                JoinType::InnerJoin,
                event_check_ins::Relation::EventTickets.def(),
            )
            .filter(event_tickets::Column::ParticipationId.eq(participation_id))
            .count(tx)
            .await?;
        Ok(count > 0)
    }

    /// Return the subset of `participation_ids` that already have a check-in record.
    ///
    /// # Errors
    /// A database error.
    pub async fn checked_in_participation_ids<C: ConnectionTrait>(
        db: &C,
        participation_ids: &[i64],
    ) -> Result<std::collections::HashSet<i64>, AppError> {
        if participation_ids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        let rows: Vec<i64> = Entity::find()
            .join(
                JoinType::InnerJoin,
                event_check_ins::Relation::EventTickets.def(),
            )
            .select_only()
            .column(event_tickets::Column::ParticipationId)
            .filter(event_tickets::Column::ParticipationId.is_in(participation_ids.iter().copied()))
            .into_tuple::<i64>()
            .all(db)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// Batch-compute cutover-safe and unscanned-event-safe attendance summaries for `user_ids` in a
    /// single SQL round-trip (`API-44`, `API-50..53`, `API-66`; Plan 4 §2.2).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn batch_user_attendance_summaries<C: ConnectionTrait>(
        db: &C,
        user_ids: &[i64],
    ) -> Result<HashMap<i64, UserAttendanceSummary>, AppError> {
        if user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_ids: Vec<i64> = user_ids.to_vec();
        unique_ids.sort_unstable();
        unique_ids.dedup();

        let rows = BatchUserAttendanceRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"WITH target_users AS (
  SELECT unnest($1::bigint[]) AS user_id
),
tracked_events AS (
  SELECT DISTINCT ci.event_id
    FROM event_check_ins ci
    JOIN events e ON e.id = ci.event_id
   WHERE e.status = 'completed'
),
reg_outcomes AS (
  SELECT ep.user_id,
         COUNT(*)::bigint AS tracked_completed_registered_count,
         COUNT(*) FILTER (WHERE ci.id IS NULL)::bigint AS no_show_count
    FROM event_participations ep
    JOIN tracked_events te ON te.event_id = ep.event_id
    JOIN event_tickets t ON t.participation_id = ep.id
    LEFT JOIN event_check_ins ci
           ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
   WHERE ep.user_id = ANY($1::bigint[])
     AND ((ep.participation_type = 'attendee' AND ep.status = 'registered')
       OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))
   GROUP BY ep.user_id
),
cancel_outcomes AS (
  SELECT user_id,
         COUNT(*) FILTER (WHERE
           (participation_type = 'attendee' AND (
             (status = 'cancelled' AND cancelled_from_status = 'registered' AND cancelled_by IN ('user','admin'))
             OR status = 'revoked'))
           OR (participation_type IN ('speaker', 'co_speaker') AND status = 'revoked'))::bigint AS cancelled_after_approval,
         COUNT(*) FILTER (WHERE
           (participation_type = 'attendee' AND (
             status = 'revoked'
             OR (status = 'cancelled' AND cancelled_from_status = 'registered' AND cancelled_by = 'admin')))
           OR (participation_type IN ('speaker', 'co_speaker') AND status = 'revoked'))::bigint AS admin_revoked
    FROM event_participations WHERE user_id = ANY($1::bigint[]) GROUP BY user_id
),
checkin_totals AS (
  SELECT ci.user_id,
         COUNT(*) FILTER (WHERE ep.participation_type = 'attendee')::bigint AS checked_in_attendee_count,
         COUNT(*) FILTER (WHERE ep.participation_type IN ('speaker', 'co_speaker'))::bigint  AS checked_in_speaker_count,
         MAX(ci.checked_in_at) AS last_checked_in_at
    FROM event_check_ins ci
    JOIN event_tickets t ON t.id = ci.ticket_id
    JOIN event_participations ep ON ep.id = t.participation_id
   WHERE ci.user_id = ANY($1::bigint[])
   GROUP BY ci.user_id
)
SELECT tu.user_id,
       COALESCE(ct.checked_in_attendee_count, 0)          AS checked_in_attendee_count,
       COALESCE(ct.checked_in_speaker_count, 0)           AS checked_in_speaker_count,
       COALESCE(ro.tracked_completed_registered_count, 0) AS tracked_completed_registered_count,
       COALESCE(ro.no_show_count, 0)                      AS no_show_count,
       COALESCE(co.cancelled_after_approval, 0)           AS cancelled_after_approval,
       COALESCE(co.admin_revoked, 0)                      AS admin_revoked,
       ct.last_checked_in_at                              AS last_checked_in_at
  FROM target_users tu
  LEFT JOIN checkin_totals ct ON ct.user_id = tu.user_id
  LEFT JOIN reg_outcomes ro   ON ro.user_id = tu.user_id
  LEFT JOIN cancel_outcomes co ON co.user_id = tu.user_id",
            [unique_ids.into()],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.user_id,
                    UserAttendanceSummary {
                        checked_in_attendee_count: r.checked_in_attendee_count,
                        checked_in_speaker_count: r.checked_in_speaker_count,
                        tracked_completed_registered_count: r.tracked_completed_registered_count,
                        no_show_count: r.no_show_count,
                        cancelled_after_approval: r.cancelled_after_approval,
                        admin_revoked: r.admin_revoked,
                        last_checked_in_at: r.last_checked_in_at,
                    },
                )
            })
            .collect())
    }

    /// Batch-load `event_check_ins` rows keyed by `user_id` for one event (`API-36`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn event_attendee_check_ins_map<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_ids: &[i64],
    ) -> Result<HashMap<i64, Self>, AppError> {
        if user_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_ids: Vec<i64> = user_ids.to_vec();
        unique_ids.sort_unstable();
        unique_ids.dedup();

        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.is_in(unique_ids))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|ci| (ci.user_id, ci)).collect())
    }

    /// Count `attendee` check-ins recorded on `event_id` (`API-36` `summary.checked_in`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn count_event_attendee_check_ins<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<i64, AppError> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT COUNT(*)::bigint AS cnt
                    FROM event_check_ins ci
                    JOIN event_tickets et ON et.id = ci.ticket_id
                    JOIN event_participations ep ON ep.id = et.participation_id
                   WHERE ci.event_id = $1
                     AND ep.participation_type = 'attendee'",
                [event_id.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("attendee check-in count returned no row".into()))?;
        Ok(row.try_get("", "cnt")?)
    }

    /// Paginated Admin per-user attendance & no-show history (`API-77`, Plan 4 §3.2).
    ///
    /// Returns confirmed participations (`attendee/registered` or `speaker/approved`) on non-draft
    /// events where the user either checked in (`outcome = "checked_in"`) or held a tracked
    /// completed attendee registration without checking in (`outcome = "no_show"`), ordered by
    /// `(COALESCE(ci.checked_in_at, e.starts_at) DESC, ep.id DESC)`.
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn find_user_attendance_page<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        outcome_filter: UserAttendanceOutcomeFilter,
        page: u64,
        page_size: u64,
    ) -> Result<PageResponse<UserAttendanceHistoryRow>, AppError> {
        let outcome_predicate = match outcome_filter {
            UserAttendanceOutcomeFilter::All => {
                r"(
                    ci.id IS NOT NULL
                    OR (
                      ((ep.participation_type = 'attendee' AND ep.status = 'registered')
                        OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))
                      AND e.status = 'completed'
                      AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
                      AND EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = e.id)
                    )
                  )"
            }
            UserAttendanceOutcomeFilter::CheckedIn => "ci.id IS NOT NULL",
            UserAttendanceOutcomeFilter::NoShow => {
                r"(
                    ci.id IS NULL
                    AND ((ep.participation_type = 'attendee' AND ep.status = 'registered')
                      OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))
                    AND e.status = 'completed'
                    AND EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)
                    AND EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = e.id)
                  )"
            }
        };

        let base_from_where = format!(
            r"FROM event_participations ep
              JOIN events e ON e.id = ep.event_id
              LEFT JOIN event_check_ins ci
                     ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
             WHERE ep.user_id = $1
               AND e.status <> 'draft'
               AND (
                 (ep.participation_type = 'attendee' AND ep.status = 'registered')
                 OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
               )
               AND {outcome_predicate}"
        );

        let count_row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!("SELECT COUNT(*)::bigint AS total_items {base_from_where}"),
                [user_id.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("attendance history count returned no row".into()))?;
        let total_items_i64: i64 = count_row.try_get("", "total_items")?;
        let total_items = u64::try_from(total_items_i64.max(0)).unwrap_or(0);
        let total_pages = if total_items == 0 {
            0
        } else {
            total_items.div_ceil(page_size)
        };

        if total_items == 0 {
            return Ok(PageResponse {
                page: Vec::new(),
                meta: PagerMeta {
                    page,
                    page_size,
                    total_pages,
                    total_items,
                },
            });
        }

        let limit = i64::try_from(page_size).unwrap_or(100);
        let offset =
            i64::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(i64::MAX);

        let raw_rows =
            RawUserAttendanceHistoryRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    r"SELECT ep.pid AS participation_pid,
                             ep.participation_type,
                             ep.status AS participation_status,
                             (ci.id IS NOT NULL) AS is_checked_in,
                             ci.checked_in_at,
                             ci.method AS check_in_method,
                             e.pid AS event_pid,
                             e.title AS event_title,
                             e.status AS event_status,
                             e.starts_at AS event_starts_at,
                             e.ends_at AS event_ends_at
                        {base_from_where}
                       ORDER BY COALESCE(ci.checked_in_at, e.starts_at) DESC, ep.id DESC
                       LIMIT $2 OFFSET $3"
                ),
                [user_id.into(), limit.into(), offset.into()],
            ))
            .all(db)
            .await?;

        let rows = raw_rows
            .into_iter()
            .map(|r| UserAttendanceHistoryRow {
                participation_pid: r.participation_pid,
                participation_type: r.participation_type,
                participation_status: r.participation_status,
                outcome: if r.is_checked_in {
                    UserAttendanceOutcome::CheckedIn
                } else {
                    UserAttendanceOutcome::NoShow
                },
                checked_in_at: r.checked_in_at,
                check_in_method: r.check_in_method,
                event_pid: r.event_pid,
                event_title: r.event_title,
                event_status: r.event_status,
                event_starts_at: r.event_starts_at,
                event_ends_at: r.event_ends_at,
            })
            .collect();

        Ok(PageResponse {
            page: rows,
            meta: PagerMeta {
                page,
                page_size,
                total_pages,
                total_items,
            },
        })
    }

    async fn authorize_event_check_in_caller(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
    ) -> Result<events::Model, AppError> {
        match actor.status {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        }

        let caller_row = users::Entity::find_by_id(actor.id)
            .one(db)
            .await?
            .ok_or(AppError::Unauthorized)?;
        if caller_row.token_version != actor_token_version {
            return Err(AppError::Unauthorized);
        }
        match caller_row.account_status()? {
            AccountStatus::Active => {}
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        }

        if actor.role != Role::Admin
            && !crate::models::event_staff_assignments::Model::has_any_active_eligible_role(
                db,
                actor.id,
                crate::authz::EventStaffRole::CheckInStaff,
            )
            .await?
        {
            return Err(AppError::Forbidden);
        }

        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;
        let event_status = event.status_enum()?;
        if actor.role != Role::Admin && event_status == EventStatus::Draft {
            return Err(AppError::NotFound);
        }

        let staff_role = if actor.role != Role::Admin {
            crate::models::event_staff_assignments::Model::verify_active_eligible_role(
                db,
                event.id,
                actor.id,
                crate::authz::EventStaffRole::CheckInStaff,
            )
            .await?
        } else {
            None
        };
        let fresh_caller = Actor {
            id: caller_row.id,
            pid: caller_row.pid,
            role: caller_row.role()?,
            status: caller_row.account_status()?,
        };
        if !crate::authz::policies::can_access_event_as_staff(
            &fresh_caller,
            caller_row.email_verified_at.is_some(),
            staff_role,
            crate::authz::EventStaffRole::CheckInStaff,
        ) {
            return Err(AppError::Forbidden);
        }
        Ok(event)
    }

    /// Search an assigned event for matching name or email, returning up to 20 participations.
    ///
    /// # Errors
    /// Returns an authorization, query validation, or database error when lookup fails.
    pub async fn search_guests(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        q: &str,
    ) -> Result<Vec<(CheckInGuestRow, bool)>, AppError> {
        let event =
            Self::authorize_event_check_in_caller(db, actor, actor_token_version, event_pid)
                .await?;
        let (folded, raw) = parse_vn_search_patterns(q)?;
        let is_admin = actor.role == Role::Admin;
        let rows = CheckInGuestRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT p.pid AS id, u.pid AS user_pid, u.name, u.email, p.participation_type, p.status, c.checked_in_at,
                     p.user_id, u.status AS user_status,
                     COALESCE(t.status = 'active' AND t.invalidated_at IS NULL, FALSE) AS ticket_active
              FROM event_participations p
              JOIN users u ON u.id = p.user_id
              LEFT JOIN event_tickets t ON t.participation_id = p.id
              LEFT JOIN event_check_ins c ON c.event_id = p.event_id AND c.user_id = p.user_id
              WHERE p.event_id = $1
                AND (public.f_vn_fold(u.name) LIKE $2 ESCAPE chr(92)
                     OR ($4 AND (lower(u.email) LIKE $3 ESCAPE chr(92)
                                 OR public.f_vn_fold(u.email) LIKE $2 ESCAPE chr(92)))
                     OR (NOT $4 AND lower(u.email) = lower($5)))
              ORDER BY u.name, u.id, p.id DESC
              LIMIT 20",
            [event.id.into(), folded.into(), raw.into(), is_admin.into(), q.trim().into()],
        ))
        .all(db)
        .await?;

        let now = Utc::now();
        let (opens_at, closes_at) = check_in_window_bounds(&event);
        let window_open = now >= opens_at && now < closes_at;
        rows.into_iter()
            .map(|mut row| {
                let eligible = window_open
                    && row.ticket_active
                    && row.checked_in_at.is_none()
                    && (is_admin || actor.id != row.user_id)
                    && TicketModel::evaluate_live_eligibility_parts(
                        &row.participation_type,
                        &row.status,
                        &event.status,
                        event.ends_at,
                        &row.user_status,
                        now,
                    )? == TicketEligibility::Eligible;
                if !is_admin {
                    row.email = mask_email(&row.email);
                }
                Ok((row, eligible))
            })
            .collect()
    }

    /// Build the PII-minimized offline check-in verification pack (`API-134`).
    ///
    /// # Errors
    /// `Unauthorized`, `Forbidden`, `NotFound`, `CheckInWindowClosed`, `CheckInUnavailable`, or DB errors.
    pub async fn build_check_in_pack(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
    ) -> Result<CheckInPackData, AppError> {
        Self::build_check_in_pack_at(db, actor, actor_token_version, event_pid, Utc::now()).await
    }

    /// Deterministic clock variant of [`Self::build_check_in_pack`].
    ///
    /// # Errors
    /// Same as [`Self::build_check_in_pack`].
    pub async fn build_check_in_pack_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        now: DateTime<Utc>,
    ) -> Result<CheckInPackData, AppError> {
        let event =
            Self::authorize_event_check_in_caller(db, actor, actor_token_version, event_pid)
                .await?;

        match event.status_enum()? {
            EventStatus::Published => {}
            EventStatus::Completed => return Err(AppError::CheckInWindowClosed),
            EventStatus::Draft => {
                return Err(AppError::CheckInUnavailable {
                    reason: "not_published",
                });
            }
            EventStatus::Cancelled => {
                return Err(AppError::CheckInUnavailable {
                    reason: "cancelled",
                });
            }
        }

        let (opens_at, closes_at, sync_closes_at) = check_in_pack_window_bounds(&event);
        if now >= closes_at {
            return Err(AppError::CheckInWindowClosed);
        }

        let raw_rows = RawCheckInPackRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT t.ticket_code,
                     u.name AS participant_name,
                     u.email,
                     u.job_title,
                     u.company_name,
                     ep.participation_type,
                     ci.checked_in_at
                FROM event_tickets t
                JOIN event_participations ep ON ep.id = t.participation_id
                JOIN users u ON u.id = ep.user_id
                LEFT JOIN event_check_ins ci
                       ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
               WHERE ep.event_id = $1
                 AND u.status = 'active'
                 AND t.status = 'active'
                 AND t.invalidated_at IS NULL
                 AND (
                   (ep.participation_type = 'attendee' AND ep.status = 'registered')
                   OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
                 )
               ORDER BY t.id ASC",
            [event.id.into()],
        ))
        .all(db)
        .await?;

        let mut entries = Vec::with_capacity(raw_rows.len());
        for row in raw_rows {
            let role: ParticipationType = row.participation_type.parse()?;
            entries.push(CheckInPackEntry {
                ticket_code_hash: hash_ticket_code(&row.ticket_code),
                participant_name: row.participant_name,
                masked_email: mask_email(&row.email),
                affiliation: format_affiliation(
                    row.job_title.as_deref(),
                    row.company_name.as_deref(),
                ),
                participation_type: role.as_str().to_string(),
                checked_in_at: row.checked_in_at,
            });
        }

        Ok(CheckInPackData {
            event,
            opens_at,
            closes_at,
            sync_closes_at,
            generated_at: now,
            entries,
        })
    }

    /// Reconcile a batch of offline-captured check-in scans (`API-135`).
    ///
    /// # Errors
    /// `ValidationFailed`, `Unauthorized`, `Forbidden`, `NotFound`, `CheckInWindowClosed`, or DB errors.
    pub async fn sync_batch(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        entries: Vec<SyncCheckInItemInput>,
    ) -> Result<SyncBatchOutcome, AppError> {
        Self::sync_batch_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            entries,
            Utc::now(),
        )
        .await
    }

    /// Deterministic clock variant of [`Self::sync_batch`].
    ///
    /// # Errors
    /// Same as [`Self::sync_batch`].
    pub async fn sync_batch_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        entries: Vec<SyncCheckInItemInput>,
        now: DateTime<Utc>,
    ) -> Result<SyncBatchOutcome, AppError> {
        if entries.is_empty() || entries.len() > MAX_CHECK_IN_SYNC_BATCH {
            return Err(AppError::validation(
                "entries",
                "length",
                "entries must contain between 1 and 500 items.",
            ));
        }

        let event =
            Self::authorize_event_check_in_caller(db, actor, actor_token_version, event_pid)
                .await?;
        match event.status_enum()? {
            EventStatus::Published | EventStatus::Completed => {}
            EventStatus::Draft => {
                return Err(AppError::CheckInUnavailable {
                    reason: "not_published",
                });
            }
            EventStatus::Cancelled => {
                return Err(AppError::CheckInUnavailable {
                    reason: "cancelled",
                });
            }
        }

        let (opens_at, closes_at, sync_closes_at) = check_in_pack_window_bounds(&event);
        if now >= sync_closes_at {
            return Err(AppError::CheckInWindowClosed);
        }

        // Parse inputs and order valid scans chronologically so the earliest captured scan wins on dupes.
        enum ParsedItem {
            Invalid {
                ticket_id: String,
                reason: &'static str,
            },
            Valid {
                ticket_code: String,
                method: CheckInMethod,
                scanned_at: DateTime<Utc>,
            },
        }

        let mut indexed: Vec<(usize, Option<DateTime<Utc>>, ParsedItem)> =
            Vec::with_capacity(entries.len());
        for (idx, item) in entries.into_iter().enumerate() {
            let trimmed_ticket = item.ticket_id.trim();
            let code_res = if item.method == CheckInMethod::Qr && trimmed_ticket.starts_with("EH1:")
            {
                parse_ticket_qr(trimmed_ticket)
            } else {
                normalize_ticket_id(trimmed_ticket)
            };
            let Ok(ticket_code) = code_res else {
                indexed.push((
                    idx,
                    None,
                    ParsedItem::Invalid {
                        ticket_id: trimmed_ticket.chars().take(64).collect(),
                        reason: "invalid_ticket_id",
                    },
                ));
                continue;
            };
            let Ok(parsed_ts) = DateTime::parse_from_rfc3339(item.scanned_at.trim()) else {
                indexed.push((
                    idx,
                    None,
                    ParsedItem::Invalid {
                        ticket_id: ticket_code,
                        reason: "invalid_scanned_at",
                    },
                ));
                continue;
            };
            // Clamp client-clock timestamps strictly to `<= server now`.
            let clamped = parsed_ts.with_timezone(&Utc).min(now);
            indexed.push((
                idx,
                Some(clamped),
                ParsedItem::Valid {
                    ticket_code,
                    method: item.method,
                    scanned_at: clamped,
                },
            ));
        }

        indexed.sort_by_key(|(idx, ts, _)| (ts.unwrap_or(now), *idx));

        let mut ordered_results: Vec<(usize, SyncCheckInItemResult)> =
            Vec::with_capacity(indexed.len());
        let mut checked_in_count = 0usize;
        let mut already_checked_in_count = 0usize;
        let mut conflict_count = 0usize;

        for (orig_idx, _, item) in indexed {
            let res = match item {
                ParsedItem::Invalid { ticket_id, reason } => {
                    conflict_count += 1;
                    SyncCheckInItemResult {
                        ticket_id,
                        outcome: SyncOutcomeKind::Conflict,
                        reason: Some(reason),
                        receipt: None,
                    }
                }
                ParsedItem::Valid {
                    ticket_code,
                    method,
                    scanned_at,
                } => {
                    if scanned_at < opens_at {
                        conflict_count += 1;
                        SyncCheckInItemResult {
                            ticket_id: ticket_code,
                            outcome: SyncOutcomeKind::Conflict,
                            reason: Some("not_open"),
                            receipt: None,
                        }
                    } else if scanned_at >= closes_at {
                        conflict_count += 1;
                        SyncCheckInItemResult {
                            ticket_id: ticket_code,
                            outcome: SyncOutcomeKind::Conflict,
                            reason: Some("ended"),
                            receipt: None,
                        }
                    } else {
                        match Self::admit_single_at(
                            db,
                            actor,
                            actor_token_version,
                            event_pid,
                            AdmissionTarget::TicketCode(&ticket_code),
                            method,
                            scanned_at,
                            Some(now),
                        )
                        .await
                        {
                            Ok(receipt) => match receipt.outcome {
                                CheckInOutcome::CheckedIn(_) => {
                                    checked_in_count += 1;
                                    SyncCheckInItemResult {
                                        ticket_id: ticket_code,
                                        outcome: SyncOutcomeKind::CheckedIn,
                                        reason: None,
                                        receipt: Some(receipt),
                                    }
                                }
                                CheckInOutcome::AlreadyCheckedIn(_) => {
                                    already_checked_in_count += 1;
                                    SyncCheckInItemResult {
                                        ticket_id: ticket_code,
                                        outcome: SyncOutcomeKind::AlreadyCheckedIn,
                                        reason: None,
                                        receipt: Some(receipt),
                                    }
                                }
                            },
                            Err(err) => {
                                if let Some(conflict_reason) = sync_conflict_reason(&err) {
                                    conflict_count += 1;
                                    SyncCheckInItemResult {
                                        ticket_id: ticket_code,
                                        outcome: SyncOutcomeKind::Conflict,
                                        reason: Some(conflict_reason),
                                        receipt: None,
                                    }
                                } else {
                                    return Err(err);
                                }
                            }
                        }
                    }
                }
            };
            ordered_results.push((orig_idx, res));
        }

        ordered_results.sort_by_key(|(idx, _)| *idx);
        let results: Vec<SyncCheckInItemResult> =
            ordered_results.into_iter().map(|(_, r)| r).collect();
        let (_, _, _, summary) =
            Self::list_for_event_with_cursor_scoped(db, actor, event_pid, None, 1, 1, None).await?;

        Ok(SyncBatchOutcome {
            results,
            checked_in_count,
            already_checked_in_count,
            conflict_count,
            summary,
        })
    }
}

fn sync_conflict_reason(err: &AppError) -> Option<&'static str> {
    match err {
        AppError::TicketNotFound => Some("ticket_not_found"),
        AppError::CannotCheckInOwnTicket => Some("cannot_check_in_own_ticket"),
        AppError::ParticipantSuspended => Some("participant_suspended"),
        AppError::ParticipationIneligible => Some("participation_ineligible"),
        AppError::CheckInUnavailable { reason } => Some(match *reason {
            "not_published" => "event_not_published",
            "cancelled" => "event_cancelled",
            "completed" => "event_completed",
            "not_open" => "not_open",
            "ended" => "ended",
            _ => "event_cancelled",
        }),
        _ => None,
    }
}

impl Entity {}

#[cfg(test)]
mod tests {
    use super::CheckInMethod;

    #[test]
    fn reads_known_and_unfamiliar_stored_check_in_methods() {
        assert_eq!(CheckInMethod::from_stored("qr"), CheckInMethod::Qr);
        assert_eq!(CheckInMethod::from_stored("manual"), CheckInMethod::Manual);
        assert_eq!(
            CheckInMethod::from_stored("manual_search"),
            CheckInMethod::ManualSearch
        );
        assert_eq!(
            CheckInMethod::from_stored("future_method"),
            CheckInMethod::Manual
        );
    }
}
