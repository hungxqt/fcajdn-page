//! Event write side (design 2.4, 5.6, 7.10, 9.4).
//!
//! Lock order: event `FOR UPDATE`, then `users` `FOR SHARE` ascending by id (actor and optional speaker).
//! Create locks `actor` (and optional `speaker`) in `users FOR SHARE` ascending by id. Every service checks its policy itself, on values
//! read from the locked rows, before it looks at the event's state (404/403 come before 409/400).
//!
//! Publish writes the `event.published` outbox row in the same transaction (design 10.4.4) and
//! enqueues the dispatch job after the commit.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::NullOrdering, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition,
    ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, Order,
    QueryFilter, QueryOrder, QuerySelect, Statement,
};
use serde_json::{json, Map, Value};
use uuid::Uuid;

pub use crate::models::events::{
    CloneEventInput, EventDateMode, EventFilter, EventSort, EventStatusSelection, ListScope,
    RawEventFilter,
};
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        attendee_applications::Model as AttendeeAppModel,
        event_capacity_audits::{
            self, CapacityAuditSource, CapacityAuditWithActor, Model as CapacityAuditModel,
            NewCapacityAudit, DEFAULT_EVENT_UPDATE_REASON,
        },
        event_extra_slot_allocations::Model as ExtraSlotModel,
        events::{ActiveModel, Column as EventColumn, Entity, EventStatus, LocationType, Model},
    },
    services::{begin_locking_tx, fetch_page, outbox, waitlist},
    settings::AppSettings,
    views::events::ViewerParticipationView,
};

/// `location` of a request after validation. Fields that do not apply to `kind` are dropped by
/// [`LocationInput::normalized`] (design 8.6.3).
#[derive(Debug, Clone)]
pub struct LocationInput {
    pub kind: LocationType,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
    pub online_url: Option<String>,
}

impl LocationInput {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        match self.kind {
            LocationType::InPerson => self.online_url = None,
            LocationType::Online => {
                self.venue_name = None;
                self.venue_address = None;
            }
            LocationType::Hybrid => {}
        }
        self
    }
}

/// Validated, trimmed content of a new event.
#[derive(Debug)]
pub struct NewEvent {
    pub title: String,
    pub description: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// `None` means the default, `UTC`.
    pub timezone: Option<String>,
    pub location: LocationInput,
    pub capacity: i32,
    pub venue_capacity_limit: Option<i32>,
    pub registration_closes_at: Option<DateTime<Utc>>,
    pub cancellation_deadline: Option<DateTime<Utc>>,
    pub speaker_id: Option<String>,
}

/// A PATCH body. `None` = key absent (unchanged); for the double options `Some(None)` = explicit
/// `null` (clear).
#[derive(Debug, Default)]
pub struct EventPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub timezone: Option<String>,
    pub location: Option<LocationInput>,
    pub capacity: Option<i32>,
    pub venue_capacity_limit: Option<Option<i32>>,
    pub capacity_change_reason: Option<String>,
    pub registration_closes_at: Option<Option<DateTime<Utc>>>,
    pub cancellation_deadline: Option<Option<DateTime<Utc>>>,
    pub speaker_applications_enabled: Option<bool>,
    pub speaker_application_closes_at: Option<Option<DateTime<Utc>>>,
    pub speaker_materials_closes_at: Option<Option<DateTime<Utc>>>,
    pub max_speakers: Option<Option<i32>>,
    pub speaker_id: Option<Option<String>>,
}

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// Collects field errors so one response can report several broken rules.
#[derive(Default)]
struct FieldErrors(Map<String, Value>);

impl FieldErrors {
    fn push(&mut self, field: &str, code: &str, message: &str) {
        let entry = self
            .0
            .entry(field.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(items) = entry {
            items.push(json!({ "code": code, "message": message }));
        }
    }

    fn finish(self) -> Result<(), AppError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(AppError::ValidationFailed(Value::Object(self.0)))
        }
    }
}

fn check_times(
    errs: &mut FieldErrors,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    registration_closes_at: Option<DateTime<Utc>>,
    cancellation_deadline: Option<DateTime<Utc>>,
) {
    if ends_at <= starts_at {
        errs.push(
            "ends_at",
            "after_starts_at",
            "Thời gian kết thúc phải sau thời gian bắt đầu.",
        );
    }
    if registration_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "registration_closes_at",
            "deadline_after_start",
            "Mốc đóng đăng ký không được sau thời gian bắt đầu.",
        );
    }
    if cancellation_deadline.is_some_and(|d| d > starts_at) {
        errs.push(
            "cancellation_deadline",
            "deadline_after_start",
            "Hạn hủy đăng ký không được sau thời gian bắt đầu.",
        );
    }
}

fn check_location(errs: &mut FieldErrors, location: &LocationInput) {
    let needs_venue = matches!(location.kind, LocationType::InPerson | LocationType::Hybrid);
    let needs_url = matches!(location.kind, LocationType::Online | LocationType::Hybrid);
    if needs_venue && location.venue_name.is_none() {
        errs.push(
            "venue_name",
            "required_for_location_type",
            "Địa điểm này cần có tên địa điểm.",
        );
    }
    if needs_url && location.online_url.is_none() {
        errs.push(
            "online_url",
            "required_for_location_type",
            "Địa điểm này cần có đường dẫn trực tuyến.",
        );
    }
}

/// The event and its status after locking and verifying management permission.
pub struct Guarded {
    pub event: Model,
    pub status: EventStatus,
}

/// Lock `actor.id` and optional `speaker_pid` in one ascending-`id` `users FOR SHARE` query so
/// row lock order matches `admin_users` and `speaker_submissions` (preventing 40P01 deadlocks).
async fn lock_actor_and_optional_speaker_for_share(
    tx: &DatabaseTransaction,
    actor_id: i64,
    speaker_pid: Option<Uuid>,
) -> Result<(users::Model, Option<users::Model>), AppError> {
    let mut cond = Condition::any().add(users::Column::Id.eq(actor_id));
    if let Some(pid) = speaker_pid {
        cond = cond.add(users::Column::Pid.eq(pid));
    }
    let rows = users::Entity::find()
        .filter(cond)
        .order_by_asc(users::Column::Id)
        .lock_shared()
        .all(tx)
        .await?;
    let actor_row = rows
        .iter()
        .find(|u| u.id == actor_id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    let speaker_row = speaker_pid.and_then(|pid| rows.iter().find(|u| u.pid == pid).cloned());
    Ok((actor_row, speaker_row))
}

async fn lock_and_guard_with_speaker(
    tx: &DatabaseTransaction,
    actor: &Actor,
    pid: &str,
    speaker_pid: Option<Uuid>,
) -> Result<(Guarded, Option<users::Model>), AppError> {
    let pid = parse_pid(pid)?;
    let event = Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let (actor_row, speaker_row) =
        lock_actor_and_optional_speaker_for_share(tx, actor.id, speaker_pid).await?;
    let role = actor_row.role()?;
    let status = actor_row.account_status()?;
    if !policies::can_manage_events(role, status) {
        return Err(AppError::Forbidden);
    }
    let status = event.status_enum()?;
    Ok((Guarded { event, status }, speaker_row))
}

/// Invariant I1: Lock the event `FOR UPDATE`, then actor `users FOR SHARE`.
/// Verify actor is active admin via `policies::can_manage_events`.
async fn lock_and_guard(
    tx: &DatabaseTransaction,
    actor: &Actor,
    pid: &str,
) -> Result<Guarded, AppError> {
    let (guarded, _) = lock_and_guard_with_speaker(tx, actor, pid, None).await?;
    Ok(guarded)
}

fn transition(from: EventStatus, to: &str) -> AppError {
    AppError::InvalidStateTransition {
        from: from.as_str().to_string(),
        to: to.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// create
// ---------------------------------------------------------------------------------------------

/// Increase capacity for an event (FR-EVT-04, `API-ADMIN-84`).
pub async fn admin_increase_capacity(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    new_capacity: i32,
    new_venue_limit: Option<i32>,
    reason: &str,
) -> Result<Model, AppError> {
    let settings = AppSettings::get(ctx)?;
    let cleaned_reason = normalize_capacity_reason("reason", reason)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let guarded = lock_and_guard(&tx, actor, event_pid).await?;
    let (event, _, _) = apply_capacity_adjustment_in_tx(
        &tx,
        &settings,
        guarded.event,
        guarded.status,
        actor.id,
        CapacityAuditSource::AdminIncreaseCapacity,
        new_capacity,
        new_venue_limit,
        &cleaned_reason,
    )
    .await?;
    tx.commit().await?;
    Ok(event)
}

/// Clone any existing event (`draft`, `published`, `completed`, or `cancelled`) into a fresh
/// `draft` (`API-91`, Finding 9).
pub async fn clone_event(
    ctx: &AppContext,
    actor: &Actor,
    source_pid: &str,
    input: CloneEventInput,
) -> Result<Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let guarded = lock_and_guard(&tx, actor, source_pid).await?;
    let active_model = guarded
        .event
        .build_cloned_draft(actor.id, input, Utc::now())?;
    let cloned = active_model.insert(&tx).await?;
    tx.commit().await?;
    tracing::info!(
        source_event_pid = %guarded.event.pid,
        cloned_event_pid = %cloned.pid,
        actor_pid = %actor.pid,
        "event cloned"
    );
    Ok(cloned)
}

/// Create a draft (FR-EVT-01, v1.10 `FR-CAP-02`). Locks `users` (`actor` and optional `speaker`)
/// `FOR SHARE` in ascending `id` order.
///
/// # Errors
/// `forbidden`, `validation_failed`, `capacity_exceeds_venue_limit`, database errors.
pub async fn create(ctx: &AppContext, actor: &Actor, p: NewEvent) -> Result<Model, AppError> {
    let settings = AppSettings::get(ctx)?;
    let valid_speaker_pid = p
        .speaker_id
        .as_deref()
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let tx = begin_locking_tx(&ctx.db).await?;
    let (actor_row, speaker_row) =
        lock_actor_and_optional_speaker_for_share(&tx, actor.id, valid_speaker_pid).await?;
    let role = actor_row.role()?;
    let status = actor_row.account_status()?;
    if !policies::can_manage_events(role, status) {
        return Err(AppError::Forbidden);
    }

    let mut errs = FieldErrors::default();
    if p.starts_at <= Utc::now() {
        errs.push(
            "starts_at",
            "starts_in_past",
            "Thời gian bắt đầu phải ở tương lai.",
        );
    }
    if p.venue_capacity_limit.is_some_and(|v| v < 1) {
        errs.push(
            "venue_capacity_limit",
            "range",
            "Trần sức chứa địa điểm phải từ 1 trở lên.",
        );
    }
    check_times(
        &mut errs,
        p.starts_at,
        p.ends_at,
        p.registration_closes_at,
        p.cancellation_deadline,
    );
    let location = p.location.normalized();
    check_location(&mut errs, &location);
    errs.finish()?;

    let global_max = settings.waitlist.max_venue_capacity;
    if let Some(v) = p.venue_capacity_limit {
        if v > global_max {
            return Err(AppError::CapacityExceedsVenueLimit {
                requested_capacity: Some(p.capacity),
                active_extra_capacity: Some(0),
                effective_capacity: Some(p.capacity),
                venue_capacity_limit: Some(v),
                global_max_venue_capacity: Some(global_max),
            });
        }
    }
    let effective_venue_limit = settings
        .waitlist
        .effective_venue_limit(p.venue_capacity_limit);
    if p.capacity > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(p.capacity),
            active_extra_capacity: Some(0),
            effective_capacity: Some(p.capacity),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }

    let speaker_id = if let Some(spk_pid_str) = p.speaker_id {
        let _ = parse_pid(&spk_pid_str)?;
        speaker_row.map(|u| u.id)
    } else {
        None
    };

    let event = ActiveModel {
        title: Set(p.title),
        description: Set(p.description),
        starts_at: Set(p.starts_at.fixed_offset()),
        ends_at: Set(p.ends_at.fixed_offset()),
        timezone: Set(p.timezone.unwrap_or_else(|| "UTC".to_string())),
        location_type: Set(location.kind.as_str().to_string()),
        venue_name: Set(location.venue_name),
        venue_address: Set(location.venue_address),
        online_url: Set(location.online_url),
        capacity: Set(p.capacity),
        venue_capacity_limit: Set(p.venue_capacity_limit),
        registered_count: Set(0),
        general_registered_count: Set(0),
        extra_registered_count: Set(0),
        allocated_extra_count: Set(0),
        registration_closes_at: Set(p.registration_closes_at.map(|d| d.fixed_offset())),
        cancellation_deadline: Set(p.cancellation_deadline.map(|d| d.fixed_offset())),
        speaker_applications_enabled: Set(true),
        speaker_application_closes_at: Set(None),
        speaker_materials_closes_at: Set(None),
        max_speakers: Set(None),
        approved_speaker_count: Set(0),
        speaker_id: Set(speaker_id),
        created_by: Set(actor.id),
        status: Set(EventStatus::Draft.as_str().to_string()),
        ..Default::default()
    }
    .insert(&tx)
    .await?;
    tx.commit().await?;
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event created");
    Ok(event)
}

// ---------------------------------------------------------------------------------------------
// shared normal capacity adjustment (`5.13.1` #3, `API-84` & `API-32`)
// ---------------------------------------------------------------------------------------------

fn normalize_capacity_reason(field: &str, raw: &str) -> Result<String, AppError> {
    let cleaned = crate::extractors::valid_json::clean_multi_line(raw).map_err(|_| {
        AppError::validation(field, "contains_nul", "Giá trị không được chứa ký tự NUL.")
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": event_capacity_audits::REASON_MIN_LENGTH,
        "max": event_capacity_audits::REASON_MAX_LENGTH,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field,
            "required",
            "Vui lòng nhập lý do điều chỉnh sức chứa (1 đến 500 ký tự).",
            params,
        ));
    }
    if len > event_capacity_audits::REASON_MAX_LENGTH {
        return Err(AppError::validation_with_params(
            field,
            "length",
            "Lý do điều chỉnh sức chứa phải từ 1 đến 500 ký tự.",
            params,
        ));
    }
    Ok(cleaned)
}

#[allow(clippy::too_many_arguments)]
fn validate_capacity_adjustment_guards(
    event: &Model,
    status: EventStatus,
    settings: &AppSettings,
    new_capacity: i32,
    new_venue_limit: Option<i32>,
    effective_starts_at: DateTime<Utc>,
    enforce_started_gate: bool,
) -> Result<(), AppError> {
    if !matches!(status, EventStatus::Draft | EventStatus::Published) {
        return Err(transition(status, status.as_str()));
    }
    if enforce_started_gate && status == EventStatus::Published && effective_starts_at <= Utc::now()
    {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }
    let mut errs = FieldErrors::default();
    if new_capacity < crate::models::events::CAPACITY_MIN {
        errs.push("capacity", "range", "Sức chứa phải từ 1 trở lên.");
    }
    if new_venue_limit.is_some_and(|v| v < 1) {
        errs.push(
            "venue_capacity_limit",
            "range",
            "Trần sức chứa địa điểm phải từ 1 trở lên.",
        );
    }
    errs.finish()?;

    let global_max = settings.waitlist.max_venue_capacity;
    let active_extra = event
        .allocated_extra_count
        .saturating_add(event.extra_registered_count);
    let effective_cap = new_capacity.saturating_add(active_extra);
    if let Some(v) = new_venue_limit {
        if v > global_max {
            return Err(AppError::CapacityExceedsVenueLimit {
                requested_capacity: Some(new_capacity),
                active_extra_capacity: Some(active_extra),
                effective_capacity: Some(effective_cap),
                venue_capacity_limit: Some(v),
                global_max_venue_capacity: Some(global_max),
            });
        }
    }
    let effective_venue_limit = settings.waitlist.effective_venue_limit(new_venue_limit);
    if effective_cap > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(new_capacity),
            active_extra_capacity: Some(active_extra),
            effective_capacity: Some(effective_cap),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }
    if new_capacity < event.general_registered_count {
        return Err(AppError::CapacityBelowRegistrationsDetail {
            requested_capacity: new_capacity,
            general_registered_count: event.general_registered_count,
            total_registered_count: event.registered_count,
        });
    }
    Ok(())
}

/// Shared transactional primitive for normal capacity & venue-ceiling adjustments (`5.13.1` #3,
/// `FR-CAP-01..05`). Used directly by `API-84` ([`adjust_capacity`]) and composed with full event
/// updates in `API-32` ([`update`]).
///
/// Caller holds `events FOR UPDATE` and `users (actor) FOR SHARE`.
///
/// # Errors
/// `invalid_state_transition`, `event_not_open_for_registration`, `validation_failed`,
/// `capacity_exceeds_venue_limit`, `capacity_below_registrations`, database errors.
#[allow(clippy::too_many_arguments)]
pub async fn apply_capacity_adjustment_in_tx(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    event: Model,
    status: EventStatus,
    actor_id: i64,
    source: CapacityAuditSource,
    new_capacity: i32,
    new_venue_limit: Option<i32>,
    reason: &str,
) -> Result<(Model, i32, Vec<i64>), AppError> {
    let starts_at = event.starts_at.to_utc();
    validate_capacity_adjustment_guards(
        &event,
        status,
        settings,
        new_capacity,
        new_venue_limit,
        starts_at,
        true,
    )?;

    let previous_capacity = event.capacity;
    let previous_venue_limit = event.venue_capacity_limit;
    if new_capacity == previous_capacity && new_venue_limit == previous_venue_limit {
        return Ok((event, 0, Vec::new()));
    }

    let general_snapshot = event.general_registered_count;
    let extra_snapshot = event.extra_registered_count;
    let allocated_snapshot = event.allocated_extra_count;

    let mut am = event.into_active_model();
    am.capacity = Set(new_capacity);
    am.venue_capacity_limit = Set(new_venue_limit);
    let updated_event = am.update(tx).await?;

    let promoted_ids = if updated_event.is_live_published(Utc::now()) {
        waitlist::auto_promote_fifo_in_tx(tx, &updated_event).await?
    } else {
        Vec::new()
    };
    let auto_promoted_count = i32::try_from(promoted_ids.len()).unwrap_or(i32::MAX);

    CapacityAuditModel::record_in_tx(
        tx,
        NewCapacityAudit {
            event_id: updated_event.id,
            event_pid: updated_event.pid,
            actor_id,
            source_endpoint: source,
            previous_capacity,
            new_capacity,
            previous_venue_limit,
            new_venue_limit,
            general_registered_count_snapshot: general_snapshot,
            extra_registered_count_snapshot: extra_snapshot,
            allocated_extra_count_snapshot: allocated_snapshot,
            auto_promoted_count,
            reason,
        },
    )
    .await?;

    Ok((updated_event, auto_promoted_count, promoted_ids))
}

// ---------------------------------------------------------------------------------------------
// update
// ---------------------------------------------------------------------------------------------

/// Patch an event (FR-EVT-04, v1.10 `FR-CAP-01..05`, `FR-FAIR-06.4`).
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, `event_not_open_for_registration`,
/// `capacity_exceeds_venue_limit`, `capacity_below_registrations`,
/// `speaker_limit_below_approved`, `validation_failed`, database errors.
pub async fn update(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    patch: EventPatch,
) -> Result<Model, AppError> {
    let settings = AppSettings::get(ctx)?;
    let cleaned_cap_reason = patch
        .capacity_change_reason
        .as_deref()
        .map(|r| normalize_capacity_reason("capacity_change_reason", r))
        .transpose()?;

    let valid_speaker_pid = patch
        .speaker_id
        .as_ref()
        .and_then(|opt| opt.as_deref())
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let tx = begin_locking_tx(&ctx.db).await?;
    let (g, speaker_row) = lock_and_guard_with_speaker(&tx, actor, pid, valid_speaker_pid).await?;
    if !matches!(g.status, EventStatus::Draft | EventStatus::Published) {
        return Err(transition(g.status, g.status.as_str()));
    }

    // Merged values.
    let starts_at = patch
        .starts_at
        .unwrap_or_else(|| g.event.starts_at.to_utc());
    let ends_at = patch.ends_at.unwrap_or_else(|| g.event.ends_at.to_utc());
    let registration_closes_at = patch
        .registration_closes_at
        .unwrap_or_else(|| g.event.registration_closes_at.map(|d| d.to_utc()));
    let cancellation_deadline = patch
        .cancellation_deadline
        .unwrap_or_else(|| g.event.cancellation_deadline.map(|d| d.to_utc()));
    let speaker_application_closes_at = patch
        .speaker_application_closes_at
        .unwrap_or_else(|| g.event.speaker_application_closes_at.map(|d| d.to_utc()));
    let speaker_materials_closes_at = patch
        .speaker_materials_closes_at
        .unwrap_or_else(|| g.event.speaker_materials_closes_at.map(|d| d.to_utc()));

    let previous_capacity = g.event.capacity;
    let previous_venue_limit = g.event.venue_capacity_limit;
    let new_capacity = patch.capacity.unwrap_or(previous_capacity);
    let new_venue_limit = patch.venue_capacity_limit.unwrap_or(previous_venue_limit);
    let capacity_or_venue_changed =
        new_capacity != previous_capacity || new_venue_limit != previous_venue_limit;

    validate_capacity_adjustment_guards(
        &g.event,
        g.status,
        &settings,
        new_capacity,
        new_venue_limit,
        starts_at,
        capacity_or_venue_changed,
    )?;

    if let Some(Some(limit)) = patch.max_speakers {
        if limit < g.event.approved_speaker_count {
            return Err(AppError::SpeakerLimitBelowApproved {
                approved_speaker_count: g.event.approved_speaker_count,
                max_speakers: limit,
            });
        }
    }

    let location = match patch.location {
        Some(l) => l.normalized(),
        None => LocationInput {
            kind: g.event.location_type_enum()?,
            venue_name: g.event.venue_name.clone(),
            venue_address: g.event.venue_address.clone(),
            online_url: g.event.online_url.clone(),
        },
    };
    let mut errs = FieldErrors::default();
    let stored_start = g.event.starts_at.to_utc();
    if patch
        .starts_at
        .is_some_and(|s| s != stored_start && s <= Utc::now())
    {
        errs.push(
            "starts_at",
            "starts_in_past",
            "Thời gian bắt đầu phải ở tương lai.",
        );
    }
    check_times(
        &mut errs,
        starts_at,
        ends_at,
        registration_closes_at,
        cancellation_deadline,
    );
    if speaker_application_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "speaker_application_closes_at",
            "deadline_after_start",
            "Mốc đóng nhận đề xuất không được sau thời gian bắt đầu.",
        );
    }
    if speaker_materials_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "speaker_materials_closes_at",
            "deadline_after_start",
            "Mốc đóng nộp tài liệu không được sau thời gian bắt đầu.",
        );
    }
    if let Some(Some(max)) = patch.max_speakers {
        if !(1..=1000).contains(&max) {
            errs.push(
                "max_speakers",
                "out_of_range",
                "Giới hạn số diễn giả phải từ 1 đến 1000.",
            );
        }
    }
    check_location(&mut errs, &location);
    errs.finish()?;

    // Wave 1 Feature 2: guard existing approved speaker session windows when event bounds change.
    let old_starts_at = g.event.starts_at.to_utc();
    let old_ends_at = g.event.ends_at.to_utc();
    if starts_at != old_starts_at || ends_at != old_ends_at {
        let out_of_bounds_count =
            crate::models::speaker_submissions::Model::count_out_of_bounds_approved_sessions(
                &tx, g.event.id, starts_at, ends_at,
            )
            .await?;
        if out_of_bounds_count > 0 {
            return Err(AppError::SessionScheduleOutOfBounds {
                out_of_bounds_count,
            });
        }
    }

    // Wave 1 Feature 1: detect material logistics changes on a live future published event.
    let was_published = g.status == EventStatus::Published;
    let old_timezone = g.event.timezone.clone();
    let old_location_type = g.event.location_type.clone();
    let old_venue_name = g.event.venue_name.clone();
    let old_venue_address = g.event.venue_address.clone();
    let old_schedule_revision = g.event.schedule_revision;
    let general_snapshot = g.event.general_registered_count;
    let extra_snapshot = g.event.extra_registered_count;
    let allocated_snapshot = g.event.allocated_extra_count;

    let effective_timezone = patch.timezone.as_deref().unwrap_or(&old_timezone);
    let material_logistics_changed = starts_at != old_starts_at
        || ends_at != old_ends_at
        || effective_timezone != old_timezone
        || location.kind.as_str() != old_location_type
        || location.venue_name != old_venue_name
        || location.venue_address != old_venue_address;
    let notify_schedule_change =
        was_published && Utc::now() < starts_at && material_logistics_changed;

    let mut am = g.event.into_active_model();
    if let Some(title) = patch.title {
        am.title = Set(title);
    }
    if let Some(description) = patch.description {
        am.description = Set(description);
    }
    if let Some(timezone) = patch.timezone {
        am.timezone = Set(timezone);
    }
    am.capacity = Set(new_capacity);
    am.venue_capacity_limit = Set(new_venue_limit);
    am.starts_at = Set(starts_at.fixed_offset());
    am.ends_at = Set(ends_at.fixed_offset());
    am.registration_closes_at = Set(registration_closes_at.map(|d| d.fixed_offset()));
    am.cancellation_deadline = Set(cancellation_deadline.map(|d| d.fixed_offset()));
    am.location_type = Set(location.kind.as_str().to_string());
    am.venue_name = Set(location.venue_name);
    am.venue_address = Set(location.venue_address);
    am.online_url = Set(location.online_url);
    if notify_schedule_change {
        am.schedule_revision = Set(old_schedule_revision.saturating_add(1));
    }

    if let Some(enabled) = patch.speaker_applications_enabled {
        am.speaker_applications_enabled = Set(enabled);
    }
    if let Some(closes_at) = patch.speaker_application_closes_at {
        am.speaker_application_closes_at = Set(closes_at.map(|d| d.fixed_offset()));
    }
    if let Some(materials_at) = patch.speaker_materials_closes_at {
        am.speaker_materials_closes_at = Set(materials_at.map(|d| d.fixed_offset()));
    }
    if let Some(max_spk) = patch.max_speakers {
        am.max_speakers = Set(max_spk);
    }
    if let Some(spk_opt) = patch.speaker_id {
        if let Some(spk_pid_str) = spk_opt {
            let _ = parse_pid(&spk_pid_str)?;
            am.speaker_id = Set(speaker_row.map(|u| u.id));
        } else {
            am.speaker_id = Set(None);
        }
    }

    let event = am.update(&tx).await?;
    // v1.10 (`FR-CAP-05`, `FR-FAIR-06.4`): run `auto_fifo` whenever the updated event is live
    // `published` (`now < starts_at`), covering both normal capacity increases and rescheduling
    // `starts_at` into the future.
    let promoted_ids = if event.is_live_published(Utc::now()) {
        waitlist::auto_promote_fifo_in_tx(&tx, &event).await?
    } else {
        Vec::new()
    };
    let auto_promoted_count = i32::try_from(promoted_ids.len()).unwrap_or(i32::MAX);

    if capacity_or_venue_changed {
        let audit_reason = cleaned_cap_reason
            .as_deref()
            .unwrap_or(DEFAULT_EVENT_UPDATE_REASON);
        CapacityAuditModel::record_in_tx(
            &tx,
            NewCapacityAudit {
                event_id: event.id,
                event_pid: event.pid,
                actor_id: actor.id,
                source_endpoint: CapacityAuditSource::EventUpdate,
                previous_capacity,
                new_capacity,
                previous_venue_limit,
                new_venue_limit,
                general_registered_count_snapshot: general_snapshot,
                extra_registered_count_snapshot: extra_snapshot,
                allocated_extra_count_snapshot: allocated_snapshot,
                auto_promoted_count,
                reason: audit_reason,
            },
        )
        .await?;
    }

    let schedule_changed_outbox_id = if notify_schedule_change {
        outbox::insert_event_schedule_changed(&tx, event.id, event.pid, event.schedule_revision)
            .await?
    } else {
        None
    };
    tx.commit().await?;
    for id in promoted_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(id) = schedule_changed_outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event updated");
    Ok(event)
}

// ---------------------------------------------------------------------------------------------
// delete
// ---------------------------------------------------------------------------------------------

/// Hard-delete a draft (FR-EVT-05).
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, database errors.
pub async fn delete(ctx: &AppContext, actor: &Actor, pid: &str) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, pid).await?;
    if g.status != EventStatus::Draft {
        return Err(transition(g.status, "deleted"));
    }
    let event_pid = g.event.pid;
    let event_title = g.event.title.clone();
    crate::models::event_banners::Model::retire_for_deleted_event_in_tx(&tx, g.event.id).await?;
    Entity::delete_by_id(g.event.id).exec(&tx).await?;
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event_pid,
        AuditPayload::EventDraftDeleted { title: event_title },
    )
    .await?;
    tx.commit().await?;
    tracing::info!(event_pid = %event_pid, actor_pid = %actor.pid, "event deleted");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// publish
// ---------------------------------------------------------------------------------------------

/// Publish a draft (FR-EVT-06): the transaction, then the after-commit hook.
///
/// # Errors
/// See [`publish_in_tx`].
pub async fn publish(ctx: &AppContext, actor: &Actor, pid: &str) -> Result<Model, AppError> {
    let (event, outbox_id) = publish_tx(ctx, actor, pid).await?;
    if let Some(outbox_id) = outbox_id {
        after_publish_commit(ctx, outbox_id).await;
    }
    Ok(event)
}

/// After-commit work of a publish (design 10.2): enqueue `OutboxDispatchWorker` for the outbox
/// row written by the transaction. A failure here must never change the response: the row stays
/// `pending` and `outbox_sweep` picks it up.
async fn after_publish_commit(ctx: &AppContext, outbox_id: i64) {
    if let Err(err) = outbox::enqueue(ctx, outbox_id).await {
        tracing::warn!(
            outbox_event_id = outbox_id,
            error = %err,
            "enqueue of the outbox job failed after publish; outbox_sweep will pick it up"
        );
    }
}

/// The publish transaction. Publishing a published event returns it unchanged.
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, `validation_failed`
/// (`starts_in_past`, `registration_closes_in_past`), database errors.
pub async fn publish_in_tx(ctx: &AppContext, actor: &Actor, pid: &str) -> Result<Model, AppError> {
    publish_tx(ctx, actor, pid).await.map(|(event, _)| event)
}

/// [`publish_in_tx`] plus the id of the outbox row it wrote: `None` when nothing was written
/// (the event was already published).
async fn publish_tx(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<(Model, Option<i64>), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, pid).await?;
    match g.status {
        EventStatus::Published => return Ok((g.event, None)),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(transition(g.status, "published"));
        }
        EventStatus::Draft => {}
    }
    let now = Utc::now();
    let mut errs = FieldErrors::default();
    if g.event.starts_at.to_utc() <= now {
        errs.push(
            "starts_at",
            "starts_in_past",
            "Thời gian bắt đầu phải ở tương lai.",
        );
    }
    if g.event
        .registration_closes_at
        .is_some_and(|d| d.to_utc() <= now)
    {
        errs.push(
            "registration_closes_at",
            "registration_closes_in_past",
            "Mốc đóng đăng ký đã qua.",
        );
    }
    errs.finish()?;

    let mut am = g.event.into_active_model();
    am.status = Set(EventStatus::Published.as_str().to_string());
    am.published_at = Set(Some(now.fixed_offset()));
    let event = am.update(&tx).await?;
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPublished {
            title: event.title.clone(),
        },
    )
    .await?;

    let outbox_id = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"INSERT INTO outbox_events
       (event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound)
VALUES ('event.published', 'event', $1::bigint, 'event.published:' || $1::bigint::text,
        jsonb_build_object('event_pid', $2::text),
        (SELECT COALESCE(max(id), 0) FROM users))
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
            [event.id.into(), event.pid.to_string().into()],
        ))
        .await?
        .map(|row| row.try_get::<i64>("", "id"))
        .transpose()?;
    tx.commit().await?;
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event published");
    Ok((event, outbox_id))
}

// ---------------------------------------------------------------------------------------------
// cancel
// ---------------------------------------------------------------------------------------------

/// Cancel a published event (FR-EVT-07, v1.10 `FR-XSLOT-07.4`). Cancelling a cancelled event
/// returns it unchanged.
///
/// Atomically voids any lingering `'allocated'` targeted extra slots (`voided_event_cancelled`)
/// and zeroes `events.allocated_extra_count` while keeping `'consumed'` rows intact.
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, database errors.
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    reason: String,
) -> Result<Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, pid).await?;
    match g.status {
        EventStatus::Cancelled => return Ok(g.event),
        EventStatus::Draft | EventStatus::Completed => {
            return Err(transition(g.status, "cancelled"));
        }
        EventStatus::Published => {}
    }
    ExtraSlotModel::void_allocated_for_event_cancelled_in_tx(&tx, g.event.id).await?;
    let audit_reason = reason.clone();
    let mut am = g.event.into_active_model();
    am.status = Set(EventStatus::Cancelled.as_str().to_string());
    am.allocated_extra_count = Set(0);
    am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    am.cancellation_reason = Set(Some(reason));
    let event = am.update(&tx).await?;
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventCancelled {
            title: event.title.clone(),
            reason: audit_reason,
        },
    )
    .await?;
    let outbox_id = outbox::insert_event_cancelled(&tx, event.id, event.pid).await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event cancelled");
    Ok(event)
}

// ---------------------------------------------------------------------------------------------
// API-84 & API-85: dedicated capacity adjustment & full two-ledger breakdown
// ---------------------------------------------------------------------------------------------

pub const RECENT_CAPACITY_AUDITS_LIMIT: u64 = 10;

/// Full two-ledger capacity breakdown for `AdminEventCapacityView` (`API-84`, `API-85`, `API-86`).
#[derive(Debug, Clone)]
pub struct EventCapacityBreakdown {
    pub event: Model,
    pub is_expired: bool,
    pub effective_venue_limit: i32,
    pub eligible_general_pending_count: i64,
    pub open_general_review_slots: i64,
    pub over_staged_general_pending_count: i64,
    pub targeted_pending_count: i64,
    pub active_allocated_extra_count: i32,
    pub consumed_extra_count: i64,
    pub expired_extra_count: i64,
    pub released_extra_count: i64,
    pub active_extra_capacity: i32,
    pub effective_capacity: i32,
    pub eligible_waitlist_count: i64,
    pub stalled_pending_count: i64,
    pub oldest_pending_age_seconds: Option<i64>,
    pub pending_review_threshold_hours: i64,
    pub auto_promoted_count: i32,
    pub recent_audits: Vec<CapacityAuditWithActor>,
}

/// Assemble [`EventCapacityBreakdown`] for any existing event (`draft`, `published`, `completed`,
/// `cancelled`; design `FR-FAIR-03`, `FR-XSLOT-08`, `8.24.2`).
///
/// # Errors
/// A database error.
pub async fn build_capacity_breakdown<C: ConnectionTrait>(
    db: &C,
    settings: &AppSettings,
    event: &Model,
    auto_promoted_count: i32,
) -> Result<EventCapacityBreakdown, AppError> {
    let event_status = event.status_enum()?;
    let now = Utc::now();
    let is_expired = event.is_expired_at(now);
    let effective_venue_limit = settings
        .waitlist
        .effective_venue_limit(event.venue_capacity_limit);
    let eligible_general_pending_count =
        crate::models::event_participations::Model::eligible_general_pending_count_for_event(
            db, event.id,
        )
        .await?;
    let open_general_review_slots =
        event.open_general_review_slots_at(now, eligible_general_pending_count);
    let over_staged_general_pending_count =
        event.over_staged_general_pending_count(eligible_general_pending_count);
    let targeted_pending_count =
        crate::models::event_participations::Model::targeted_pending_count_for_event(db, event.id)
            .await?;
    let slot_counts = ExtraSlotModel::status_counts_for_event(db, event.id).await?;
    let active_allocated_extra_count = event.active_allocated_extra_count_at(now);
    let expired_extra_count = slot_counts.effective_expired_count(
        event_status,
        event.starts_at,
        now,
        event.allocated_extra_count,
    );
    let active_extra_capacity = event.active_extra_capacity_at(now);
    let effective_capacity = event.effective_capacity_at(now);
    let eligible_waitlist_count = if event.is_live_published(now) {
        waitlist::eligible_waitlist_count(db, event.id).await?
    } else {
        0
    };
    let stalled_map = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        db,
        &[event.id],
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stalled = stalled_map.get(&event.id).copied().unwrap_or_default();
    let recent_audits = CapacityAuditModel::find_recent_with_actors_for_event(
        db,
        event.id,
        RECENT_CAPACITY_AUDITS_LIMIT,
    )
    .await?;

    Ok(EventCapacityBreakdown {
        event: event.clone(),
        is_expired,
        effective_venue_limit,
        eligible_general_pending_count,
        open_general_review_slots,
        over_staged_general_pending_count,
        targeted_pending_count,
        active_allocated_extra_count,
        consumed_extra_count: slot_counts.consumed,
        expired_extra_count,
        released_extra_count: slot_counts.released,
        active_extra_capacity,
        effective_capacity,
        eligible_waitlist_count,
        stalled_pending_count: stalled.stalled_pending_count,
        oldest_pending_age_seconds: stalled.oldest_pending_age_seconds,
        pending_review_threshold_hours: settings.waitlist.pending_review_threshold_hours,
        auto_promoted_count,
        recent_audits,
    })
}

/// Adjust normal event capacity (`PATCH /api/v1/admin/events/{event_id}/capacity`, `API-84`,
/// design `FR-CAP-01..05`, `8.24.2`).
///
/// `venue_capacity_limit`: `None` = keep unchanged; `Some(None)` = clear per-event limit;
/// `Some(Some(v))` = set per-event limit.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`reason`, `capacity`, `venue_capacity_limit`),
/// `invalid_state_transition`, `event_not_open_for_registration`, `capacity_exceeds_venue_limit`,
/// `capacity_below_registrations`.
pub async fn adjust_capacity(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    capacity: i32,
    venue_capacity_limit: Option<Option<i32>>,
    reason: &str,
) -> Result<EventCapacityBreakdown, AppError> {
    if !policies::can_adjust_event_capacity(actor) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let cleaned_reason = normalize_capacity_reason("reason", reason)?;
    let _ = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, event_pid).await?;
    let merged_venue_limit = venue_capacity_limit.unwrap_or(g.event.venue_capacity_limit);
    let (updated_event, auto_promoted_count, promoted_ids) = apply_capacity_adjustment_in_tx(
        &tx,
        &settings,
        g.event,
        g.status,
        actor.id,
        CapacityAuditSource::CapacityPatch,
        capacity,
        merged_venue_limit,
        &cleaned_reason,
    )
    .await?;
    tx.commit().await?;
    for id in promoted_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %updated_event.pid,
        actor_pid = %actor.pid,
        new_capacity = updated_event.capacity,
        auto_promoted_count,
        "event capacity adjusted"
    );

    build_capacity_breakdown(&ctx.db, &settings, &updated_event, auto_promoted_count).await
}

/// Read full two-ledger capacity breakdown (`GET /api/v1/admin/events/{event_id}/capacity`,
/// `API-85`, design `FR-XSLOT-08`, `8.24.2`). Returns `200 OK` on ALL existing events (`draft`,
/// `published`, `completed`, `cancelled`; `404` only if event does not exist).
///
/// # Errors
/// `forbidden`, `not_found`, database errors.
pub async fn get_capacity_breakdown(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<EventCapacityBreakdown, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let pid = parse_pid(event_pid)?;
    let event = Entity::find()
        .filter(EventColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    build_capacity_breakdown(&ctx.db, &settings, &event, 0).await
}

// ---------------------------------------------------------------------------------------------
// read side (design 8.6.1, 8.6.2): no locks, no writes
// ---------------------------------------------------------------------------------------------

/// An event with what `EventView` needs besides the row.
#[derive(Debug)]
pub struct EventWithContext {
    pub event: Model,
    pub viewer_is_admin: bool,
    pub viewer_participation: Option<ViewerParticipationView>,
    pub is_guest: bool,
    pub pending_application_count: Option<i64>,
    /// `registration_window.waitlist_available` (v1.7, D9).
    pub waitlist_available: bool,
    /// `viewer.can_join_waitlist` (v1.7, D9): `waitlist_available`, no active participation and an
    /// `active` viewer.
    pub can_join_waitlist: bool,
}

/// Admin event list item including derived pending attendee application count (API-30, FR-EVT-11)
/// and the v1.7 + v1.10 waiting-list & two-ledger figures.
#[derive(Debug, Clone)]
pub struct AdminEventRow {
    pub event: Model,
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
    pub waitlist_available: bool,
    pub eligible_general_pending_count: i64,
    pub stalled_pending_count: i64,
}

/// Admin-only aggregate counts for a single event (`AdminEventView`, `8.24.2`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AdminEventCounts {
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
    pub waitlist_available: bool,
    pub eligible_general_pending_count: i64,
    pub stalled_pending_count: i64,
}

/// Load [`AdminEventCounts`] for a single event (used by `API-31`, `API-32`, `API-34`, `API-35`).
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn load_admin_event_counts(
    ctx: &AppContext,
    actor: &Actor,
    event: &Model,
) -> Result<AdminEventCounts, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let pending_application_count =
        crate::models::event_participations::Model::pending_application_count_for_event(
            &ctx.db, event.id,
        )
        .await?;
    let (waitlisted_count, waitlist_available) =
        waitlist_figures_for_admin(ctx, actor, event).await?;
    let eligible_general_pending_count =
        crate::models::event_participations::Model::eligible_general_pending_count_for_event(
            &ctx.db, event.id,
        )
        .await?;
    let stalled_map = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &[event.id],
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stalled_pending_count = stalled_map
        .get(&event.id)
        .map_or(0, |s| s.stalled_pending_count);
    Ok(AdminEventCounts {
        pending_application_count,
        waitlisted_count,
        waitlist_available,
        eligible_general_pending_count,
        stalled_pending_count,
    })
}

/// `GET /events` (#24). Drafts never appear.
///
/// # Errors
/// `validation_failed` when the filter asks for drafts or violates scope/range rules, database
/// errors.
pub async fn list_public(
    ctx: &AppContext,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<Model>, AppError> {
    Model::find_list_page(&ctx.db, ListScope::Public, filter, page).await
}

/// `GET /admin/events` (#42): every event.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list_admin(
    ctx: &AppContext,
    actor: &Actor,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<Model>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    Model::find_list_page(&ctx.db, ListScope::Own, filter, page).await
}

/// `GET /admin/events` (API-30 v1.4 + v1.10): every event with derived pending, waitlist, and
/// stalled figures.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list_admin_with_pending_counts(
    ctx: &AppContext,
    actor: &Actor,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminEventRow>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let fetched = Model::find_list_page(&ctx.db, ListScope::Own, filter, page).await?;
    let event_ids: Vec<i64> = fetched.page.iter().map(|e| e.id).collect();
    let counts =
        crate::models::event_participations::Model::pending_application_counts_by_event_ids(
            &ctx.db, &event_ids,
        )
        .await?;
    let eligible_general =
        crate::models::event_participations::Model::eligible_general_pending_counts_by_event_ids(
            &ctx.db, &event_ids,
        )
        .await?;
    let stalled = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &event_ids,
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let waitlisted = waitlist::waitlisted_counts_for_events(&ctx.db, &event_ids).await?;
    let event_refs: Vec<&Model> = fetched.page.iter().collect();
    let available = waitlist::waitlist_available_for_events(&ctx.db, &event_refs).await?;
    let rows = fetched
        .page
        .into_iter()
        .map(|event| {
            let pending_application_count = counts.get(&event.id).copied().unwrap_or(0);
            AdminEventRow {
                pending_application_count,
                waitlisted_count: waitlisted.get(&event.id).copied().unwrap_or(0),
                waitlist_available: available.get(&event.id).copied().unwrap_or(false),
                eligible_general_pending_count: eligible_general
                    .get(&event.id)
                    .copied()
                    .unwrap_or(0),
                stalled_pending_count: stalled
                    .get(&event.id)
                    .map_or(0, |s| s.stalled_pending_count),
                event,
            }
        })
        .collect();
    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Derive `pending_application_count` for one event (admin-only helper for R3 admin handlers).
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn pending_application_count_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    event_id: i64,
) -> Result<i64, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    Ok(
        crate::models::event_participations::Model::pending_application_count_for_event(
            &ctx.db, event_id,
        )
        .await?,
    )
}

/// Admin-only waiting-list figures of one event for `AdminEventView`: `(waitlisted_count,
/// waitlist_available)`.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn waitlist_figures_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    event: &Model,
) -> Result<(i64, bool), AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let waitlisted = waitlist::waitlisted_counts_for_events(&ctx.db, &[event.id])
        .await?
        .get(&event.id)
        .copied()
        .unwrap_or(0);
    let available = waitlist::waitlist_available(&ctx.db, event).await?;
    Ok((waitlisted, available))
}

/// `GET /events/{id}` (#25). A draft the viewer cannot manage is `404`.
///
/// # Errors
/// `not_found`, database errors.
pub async fn get_for_viewer(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    pid: &str,
) -> Result<EventWithContext, AppError> {
    let pid = parse_pid(pid)?;
    let event = Entity::find()
        .filter(EventColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let is_guest = viewer.is_none();
    let viewer_is_admin = viewer.is_some_and(|a| policies::can_manage_events(a.role, a.status));

    if !policies::can_view_event(event.status_enum()?, viewer_is_admin) {
        return Err(AppError::NotFound);
    }

    let viewer_participation = if let Some(actor) = viewer {
        use crate::models::_entities::{event_participations, speaker_submissions};
        let p_opt = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(
                event_participations::Column::Status
                    .is_in(crate::models::event_participations::ACTIVE_STATUSES),
            )
            .one(&ctx.db)
            .await?;

        if let Some(p) = p_opt {
            let effective_status =
                crate::models::event_participations::effective_status_for_participation_at(
                    &p.participation_type,
                    &p.status,
                    event.status_enum()?,
                    event.starts_at,
                    chrono::Utc::now(),
                )
                .to_string();
            if p.participation_type == "attendee" {
                let waitlist_position = if actor.status == AccountStatus::Active {
                    waitlist::waitlist_position_for_event(&ctx.db, &p, &event).await?
                } else {
                    None
                };
                Some(ViewerParticipationView {
                    kind: "attendee".to_string(),
                    status: p.status,
                    effective_status,
                    registration_id: Some(p.pid),
                    submission_id: None,
                    waitlist_position,
                })
            } else if p.participation_type == "speaker" {
                let sub = speaker_submissions::Entity::find()
                    .filter(speaker_submissions::Column::ParticipationId.eq(p.id))
                    .one(&ctx.db)
                    .await?;
                Some(ViewerParticipationView {
                    kind: "speaker".to_string(),
                    status: p.status,
                    effective_status,
                    registration_id: None,
                    submission_id: sub.map(|s| s.pid),
                    waitlist_position: None,
                })
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let pending_application_count = if viewer_is_admin {
        Some(
            crate::models::event_participations::Model::pending_application_count_for_event(
                &ctx.db, event.id,
            )
            .await?,
        )
    } else {
        None
    };

    let waitlist_available = waitlist::waitlist_available(&ctx.db, &event).await?;
    let can_join_waitlist = waitlist_available
        && viewer_participation.is_none()
        && viewer.is_some_and(|a| policies::can_join_waitlist(a.status));

    Ok(EventWithContext {
        event,
        viewer_is_admin,
        viewer_participation,
        is_guest,
        pending_application_count,
        waitlist_available,
        can_join_waitlist,
    })
}

// ---------------------------------------------------------------------------------------------
// public program (Feature 14 / API-16 + Wave 1 Feature 2 agenda & slide sharing)
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct PublicProgramSharedSlide {
    pub original_filename: String,
    pub file_kind: String,
    pub size_bytes: i64,
    pub can_download: bool,
}

#[derive(Debug)]
pub struct PublicProgramRow {
    pub submission_pid: Uuid,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub session_starts_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    pub session_ends_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    pub session_room: Option<String>,
    pub display_order: i32,
    pub speaker_pid: Uuid,
    pub speaker_name: String,
    pub speaker_bio: Option<String>,
    pub shared_slide: Option<PublicProgramSharedSlide>,
}

/// Public event program query (API-16).
/// Returns approved speaker submissions for published, completed, or cancelled events in
/// deterministic agenda order (`session_starts_at ASC NULLS LAST, display_order ASC,
/// reviewed_at ASC NULLS LAST, id ASC`).
/// Strips all private fields (`notes_to_admin`, `review_note`, `object_key`, presigned URLs, emails).
pub async fn public_program(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
    page: &PageParams,
) -> Result<(Model, PageResponse<PublicProgramRow>), AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Entity::find()
        .filter(EventColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    use crate::models::_entities::{event_participations, speaker_submissions, users};
    let select = speaker_submissions::Entity::find()
        .inner_join(event_participations::Entity)
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .filter(event_participations::Column::Status.eq("approved"))
        .order_by_with_nulls(
            speaker_submissions::Column::SessionStartsAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::DisplayOrder)
        .order_by_with_nulls(
            speaker_submissions::Column::ReviewedAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::Id);

    let fetched = fetch_page(&ctx.db, select, page).await?;

    let sub_ids: Vec<i64> = fetched.page.iter().map(|s| s.id).collect();
    let active_files =
        crate::models::speaker_submission_files::Model::find_active_map_for_submissions(
            &ctx.db, &sub_ids,
        )
        .await?;

    let viewer_part = if let Some(actor) = viewer {
        event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(
                event_participations::Column::Status
                    .is_in(crate::models::event_participations::ACTIVE_STATUSES),
            )
            .one(&ctx.db)
            .await?
    } else {
        None
    };
    let viewer_part_pair = viewer_part
        .as_ref()
        .map(|p| (p.participation_type.as_str(), p.status.as_str()));

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let user_ids: Vec<i64> = participations.iter().map(|p| p.user_id).collect();
    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let part_map: HashMap<i64, &event_participations::Model> =
        participations.iter().map(|p| (p.id, p)).collect();

    let now = Utc::now();
    let event_starts_utc = event.starts_at.to_utc();

    let rows = fetched
        .page
        .into_iter()
        .filter_map(|sub| {
            let part = part_map.get(&sub.participation_id)?;
            let user = users_map.get(&part.user_id)?;
            let active_file = active_files.get(&sub.id);
            let shared_slide = if policies::is_slide_shared_on_program(
                event_status,
                now,
                event_starts_utc,
                "approved",
                sub.speaker_share_slides,
                sub.admin_share_slides_approved,
                active_file.map(|f| f.status.as_str()),
            ) {
                active_file.map(|file| {
                    let can_download = viewer.is_some_and(|actor| {
                        policies::can_download_shared_program_slide(
                            actor,
                            event_status,
                            now,
                            event_starts_utc,
                            viewer_part_pair,
                            "approved",
                            sub.speaker_share_slides,
                            sub.admin_share_slides_approved,
                            Some(file.status.as_str()),
                        )
                    });
                    PublicProgramSharedSlide {
                        original_filename: file.original_filename.clone(),
                        file_kind: file.file_kind.clone(),
                        size_bytes: file.size_bytes.unwrap_or(file.declared_size_bytes),
                        can_download,
                    }
                })
            } else {
                None
            };

            Some(PublicProgramRow {
                submission_pid: sub.pid,
                topic_title: sub.topic_title,
                topic_description: sub.topic_description,
                tags: sub.tags,
                estimated_duration_minutes: sub.estimated_duration_minutes,
                session_starts_at: sub.session_starts_at,
                session_ends_at: sub.session_ends_at,
                session_room: sub.session_room,
                display_order: sub.display_order,
                speaker_pid: user.pid,
                speaker_name: user.name.clone(),
                speaker_bio: sub.speaker_bio,
                shared_slide,
            })
        })
        .collect();

    Ok((
        event,
        PageResponse {
            meta: fetched.meta,
            page: rows,
        },
    ))
}

/// Export an RFC 5545 `.ics` document for a non-draft event (`API-76`), gating `online_url` via
/// `policies::can_view_online_url` on the optional authenticated viewer.
pub async fn export_calendar_ics(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
) -> Result<(Uuid, String), AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Entity::find()
        .filter(EventColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let include_online_url = if let Some(actor) = viewer {
        if actor.status != AccountStatus::Active {
            false
        } else {
            let is_admin = policies::can_manage_events(actor.role, actor.status);
            let viewer_part = if is_admin {
                None
            } else {
                use crate::models::_entities::event_participations;
                event_participations::Entity::find()
                    .filter(event_participations::Column::EventId.eq(event.id))
                    .filter(event_participations::Column::UserId.eq(actor.id))
                    .filter(
                        event_participations::Column::Status
                            .is_in(crate::models::event_participations::ACTIVE_STATUSES),
                    )
                    .one(&ctx.db)
                    .await?
            };
            policies::can_view_online_url(
                is_admin,
                viewer_part
                    .as_ref()
                    .map(|p| (p.participation_type.as_str(), p.status.as_str())),
            )
        }
    } else {
        false
    };

    let settings = crate::settings::AppSettings::get(ctx)?;
    let ics =
        crate::services::icalendar::build_event_ics(&crate::services::icalendar::EventIcsInput {
            event: &event,
            frontend_url: &settings.frontend_url,
            mail_domain: &settings.mail.domain,
            now: Utc::now(),
            include_online_url,
        })?;
    Ok((event.pid, ics))
}
