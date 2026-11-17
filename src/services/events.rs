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
    EventDateMode, EventFilter, EventSort, EventStatusSelection, ListScope, RawEventFilter,
};
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        events::{ActiveModel, Column as EventColumn, Entity, EventStatus, LocationType, Model},
    },
    services::{begin_locking_tx, fetch_page, outbox, waitlist},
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

/// Create a draft (FR-EVT-01). Locks `users` (`actor` and optional `speaker`) `FOR SHARE`
/// in ascending `id` order.
///
/// # Errors
/// `forbidden`, `validation_failed`, database errors.
pub async fn create(ctx: &AppContext, actor: &Actor, p: NewEvent) -> Result<Model, AppError> {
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
// update
// ---------------------------------------------------------------------------------------------

/// Patch an event (FR-EVT-04).
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, `capacity_below_registrations`,
/// `speaker_limit_below_approved`, `validation_failed`, database errors.
pub async fn update(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    patch: EventPatch,
) -> Result<Model, AppError> {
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

    if patch
        .capacity
        .is_some_and(|capacity| capacity < g.event.registered_count)
    {
        return Err(AppError::CapacityBelowRegistrations);
    }

    if let Some(Some(limit)) = patch.max_speakers {
        if limit < g.event.approved_speaker_count {
            return Err(AppError::SpeakerLimitBelowApproved {
                approved_speaker_count: g.event.approved_speaker_count,
                max_speakers: limit,
            });
        }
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
    if let Some(capacity) = patch.capacity {
        am.capacity = Set(capacity);
    }
    am.starts_at = Set(starts_at.fixed_offset());
    am.ends_at = Set(ends_at.fixed_offset());
    am.registration_closes_at = Set(registration_closes_at.map(|d| d.fixed_offset()));
    am.cancellation_deadline = Set(cancellation_deadline.map(|d| d.fixed_offset()));
    am.location_type = Set(location.kind.as_str().to_string());
    am.venue_name = Set(location.venue_name);
    am.venue_address = Set(location.venue_address);
    am.online_url = Set(location.online_url);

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

    let mut event = am.update(&tx).await?;
    // v1.7 (D1): a capacity increase can open slots for the waiting list. A no-op unless the
    // event is published and has free slots; draft events have no waiting list.
    let promoted_ids = if event.status == EventStatus::Published.as_str() {
        waitlist::promote_eligible_in_tx(&tx, &mut event).await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    for id in promoted_ids {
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
    Entity::delete_by_id(g.event.id).exec(&tx).await?;
    tx.commit().await?;
    tracing::info!(event_pid = %g.event.pid, actor_pid = %actor.pid, "event deleted");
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

/// Cancel a published event (FR-EVT-07). Cancelling a cancelled event returns it unchanged.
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
    let mut am = g.event.into_active_model();
    am.status = Set(EventStatus::Cancelled.as_str().to_string());
    am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    am.cancellation_reason = Set(Some(reason));
    let event = am.update(&tx).await?;
    tx.commit().await?;
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event cancelled");
    Ok(event)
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
/// and the v1.7 waiting-list figures.
#[derive(Debug, Clone)]
pub struct AdminEventRow {
    pub event: Model,
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
    pub waitlist_available: bool,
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

/// `GET /admin/events` (API-30 v1.4): every event with derived `pending_application_count`.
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
    let fetched = Model::find_list_page(&ctx.db, ListScope::Own, filter, page).await?;
    let event_ids: Vec<i64> = fetched.page.iter().map(|e| e.id).collect();
    let counts =
        crate::models::event_participations::Model::pending_application_counts_by_event_ids(
            &ctx.db, &event_ids,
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
// public program (Feature 14 / API-16)
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct PublicProgramRow {
    pub submission_pid: Uuid,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub speaker_pid: Uuid,
    pub speaker_name: String,
    pub speaker_bio: Option<String>,
}

/// Public event program query (API-16).
/// Returns approved speaker submissions for published, completed, or cancelled events.
/// Strips all private fields (`notes_to_admin`, `review_note`, files, emails).
pub async fn public_program(
    ctx: &AppContext,
    event_pid: &str,
    page: &PageParams,
) -> Result<(Model, PageResponse<PublicProgramRow>), AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Entity::find()
        .filter(EventColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    use crate::models::_entities::{event_participations, speaker_submissions, users};
    let select = speaker_submissions::Entity::find()
        .inner_join(event_participations::Entity)
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .filter(event_participations::Column::Status.eq("approved"))
        .order_by_with_nulls(
            speaker_submissions::Column::ReviewedAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::Id);

    let fetched = fetch_page(&ctx.db, select, page).await?;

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

    let rows = fetched
        .page
        .into_iter()
        .filter_map(|sub| {
            let part = part_map.get(&sub.participation_id)?;
            let user = users_map.get(&part.user_id)?;
            Some(PublicProgramRow {
                submission_pid: sub.pid,
                topic_title: sub.topic_title,
                topic_description: sub.topic_description,
                tags: sub.tags,
                estimated_duration_minutes: sub.estimated_duration_minutes,
                speaker_pid: user.pid,
                speaker_name: user.name.clone(),
                speaker_bio: sub.speaker_bio,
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
