//! Event write side (design 2.4, 5.6, 7.10, 9.4).
//!
//! Lock order: event `FOR UPDATE`, then `users` `FOR SHARE` ascending by id (actor, event speaker,
//! new speaker). Create locks only users. Every service checks its policy itself, on values read
//! from the locked rows, before it looks at the event's state (404/403 come before 409/400).
//!
//! Phase 5: publish gets an outbox row in the same transaction; until then `after_publish_commit`
//! is a no-op.

use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    EntityTrait, IntoActiveModel, QueryFilter,
};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor, Role},
    errors::AppError,
    models::{
        _entities::{speaker_profiles, users},
        events::{ActiveModel, Entity, EventStatus, LocationType, Model},
    },
    services::begin_locking_tx,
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
    fn normalized(mut self) -> Self {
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
    /// User pid, as sent.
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
    /// User pid (or `None` to clear on a draft); the key being present at all is admin-only.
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

fn speaker_not_eligible() -> AppError {
    AppError::validation(
        "speaker_id",
        "speaker_not_eligible",
        "Diễn giả không tồn tại hoặc không còn đủ điều kiện.",
    )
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

fn is_eligible(user: &users::Model) -> Result<bool, AppError> {
    Ok(policies::is_eligible_speaker(
        user.role()?,
        user.account_status()?,
    ))
}

/// What a request names as `speaker_id`, resolved to a user row id (unlocked read; the row is
/// locked right after and its role and status are read from the locked copy).
enum Requested {
    Unknown,
    Id(i64),
}

/// Pid to id. A malformed pid is as unknown as one nobody has (and is never echoed).
async fn resolve_speaker(tx: &DatabaseTransaction, raw: &str) -> Result<Requested, AppError> {
    let Ok(pid) = Uuid::parse_str(raw) else {
        return Ok(Requested::Unknown);
    };
    let found = users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(tx)
        .await?;
    Ok(found.map_or(Requested::Unknown, |u| Requested::Id(u.id)))
}

fn locked(rows: &[users::Model], id: i64) -> Option<&users::Model> {
    rows.iter().find(|u| u.id == id)
}

/// The event and the locked users, after the 404/403 policy step.
struct Guarded {
    event: Model,
    status: EventStatus,
    actor_role: Role,
    users: Vec<users::Model>,
}

/// Lock the event, then the actor, the event speaker and the `extra` speaker (ascending by id),
/// and decide 404 (not viewable) / 403 (viewable, not manageable) from the locked rows (E10).
///
/// Exception to "not viewable means 404": an ex-speaker (the event still names them as
/// `speaker_id`, but they no longer manage it) gets 403 rather than 404 on a draft. They already
/// know it exists, so nothing leaks, and design 8.6.6 / 7.10.1 / TC-SPK-CON-01(a) want 403 when
/// the speaker role was revoked before the write. Everyone else who cannot view it gets 404.
/// `GET` is different: there an ex-speaker is not an owner (E2) and gets 404.
async fn lock_and_guard(
    tx: &DatabaseTransaction,
    actor: &Actor,
    pid: &str,
    extra: Option<&str>,
) -> Result<(Guarded, Option<Requested>), AppError> {
    let pid = parse_pid(pid)?;
    let event = Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let requested = match extra {
        Some(raw) => Some(resolve_speaker(tx, raw).await?),
        None => None,
    };
    let mut ids = vec![actor.id];
    ids.extend(event.speaker_id);
    if let Some(Requested::Id(id)) = &requested {
        ids.push(*id);
    }
    let rows = users::Model::find_by_ids_for_share(tx, &ids).await?;
    let actor_row = locked(&rows, actor.id).ok_or(AppError::Unauthorized)?;
    let role = actor_row.role()?;
    let can_manage = policies::can_manage_event(
        actor.id,
        role,
        actor_row.account_status()?,
        event.speaker_id,
    );
    let status = event.status_enum()?;
    let knows_it = event.speaker_id == Some(actor.id);
    if !policies::can_view_event(status, can_manage) && !knows_it {
        return Err(AppError::NotFound);
    }
    if !can_manage {
        return Err(AppError::Forbidden);
    }
    Ok((
        Guarded {
            event,
            status,
            actor_role: role,
            users: rows,
        },
        requested,
    ))
}

fn transition(from: EventStatus, to: &str) -> AppError {
    AppError::InvalidStateTransition {
        from: from.as_str().to_string(),
        to: to.to_string(),
    }
}

/// The event's speaker with the profile, for `EventView`. Read after the write committed.
///
/// # Errors
/// Database errors.
pub async fn speaker_of<C: ConnectionTrait>(
    db: &C,
    event: &Model,
) -> Result<Option<(users::Model, Option<speaker_profiles::Model>)>, AppError> {
    let Some(speaker_id) = event.speaker_id else {
        return Ok(None);
    };
    let Some(user) = users::Entity::find_by_id(speaker_id).one(db).await? else {
        return Ok(None);
    };
    let profile = speaker_profiles::Model::find_by_user_id(db, user.id).await?;
    Ok(Some((user, profile)))
}

// ---------------------------------------------------------------------------------------------
// create
// ---------------------------------------------------------------------------------------------

/// Create a draft (FR-EVT-01). Locks only `users`: the actor and the requested speaker.
///
/// # Errors
/// `forbidden`, `validation_failed`, database errors.
pub async fn create(ctx: &AppContext, actor: &Actor, p: NewEvent) -> Result<Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let requested = match p.speaker_id.as_deref() {
        Some(raw) => Some(resolve_speaker(&tx, raw).await?),
        None => None,
    };
    let mut ids = vec![actor.id];
    if let Some(Requested::Id(id)) = &requested {
        ids.push(*id);
    }
    let rows = users::Model::find_by_ids_for_share(&tx, &ids).await?;
    let actor_row = locked(&rows, actor.id).ok_or(AppError::Unauthorized)?;
    let role = actor_row.role()?;
    if !policies::can_create_event(role, actor_row.account_status()?) {
        return Err(AppError::Forbidden);
    }
    let speaker_id = if policies::can_assign_speaker(role) {
        match requested {
            None => None,
            Some(Requested::Unknown) => return Err(speaker_not_eligible()),
            Some(Requested::Id(id)) => {
                let row = locked(&rows, id).ok_or_else(speaker_not_eligible)?;
                if !is_eligible(row)? {
                    return Err(speaker_not_eligible());
                }
                Some(id)
            }
        }
    } else {
        // A speaker is always the speaker of their own events; naming anyone else is 403.
        match requested {
            None => Some(actor.id),
            Some(Requested::Id(id)) if id == actor.id => Some(actor.id),
            Some(_) => return Err(AppError::Forbidden),
        }
    };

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
/// `validation_failed`, database errors.
#[allow(clippy::too_many_lines)]
pub async fn update(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    patch: EventPatch,
) -> Result<Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let new_speaker_pid = patch.speaker_id.as_ref().and_then(|s| s.as_deref());
    let (g, requested) = lock_and_guard(&tx, actor, pid, new_speaker_pid).await?;
    if patch.speaker_id.is_some() && !policies::can_assign_speaker(g.actor_role) {
        return Err(AppError::Forbidden);
    }
    if !matches!(g.status, EventStatus::Draft | EventStatus::Published) {
        return Err(transition(g.status, g.status.as_str()));
    }

    // Speaker change. `Some(None)` clears it, on a draft only.
    let mut speaker_id = g.event.speaker_id;
    if let Some(change) = &patch.speaker_id {
        if change.is_none() {
            if g.status != EventStatus::Draft {
                return Err(AppError::validation(
                    "speaker_id",
                    "speaker_required",
                    "Event đã công khai phải có diễn giả.",
                ));
            }
            speaker_id = None;
        } else {
            let Some(Requested::Id(id)) = requested else {
                return Err(speaker_not_eligible());
            };
            let row = locked(&g.users, id).ok_or_else(speaker_not_eligible)?;
            if !is_eligible(row)? {
                return Err(speaker_not_eligible());
            }
            speaker_id = Some(id);
        }
    }

    if patch
        .capacity
        .is_some_and(|capacity| capacity < g.event.registered_count)
    {
        return Err(AppError::CapacityBelowRegistrations);
    }

    // Merged values (E8).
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
    // Only a start that actually moves must be in the future: resending the stored value of a
    // running event is a no-op, not an error.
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
    am.speaker_id = Set(speaker_id);
    let event = am.update(&tx).await?;
    tx.commit().await?;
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
    let (g, _) = lock_and_guard(&tx, actor, pid, None).await?;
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
    let event = publish_in_tx(ctx, actor, pid).await?;
    after_publish_commit(ctx, &event);
    Ok(event)
}

/// After-commit work of a publish. A failure here must never change the response.
const fn after_publish_commit(_ctx: &AppContext, _event: &Model) {
    // Phase 5: enqueue OutboxDispatchWorker for the outbox row written in `publish_in_tx`.
}

/// The publish transaction. Publishing a published event returns it unchanged.
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition`, `validation_failed`
/// (`speaker_required`, `speaker_not_eligible`, `starts_in_past`, `registration_closes_in_past`),
/// database errors.
pub async fn publish_in_tx(ctx: &AppContext, actor: &Actor, pid: &str) -> Result<Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let (g, _) = lock_and_guard(&tx, actor, pid, None).await?;
    match g.status {
        EventStatus::Published => return Ok(g.event),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(transition(g.status, "published"));
        }
        EventStatus::Draft => {}
    }
    let speaker_id = g.event.speaker_id.ok_or_else(|| {
        AppError::validation(
            "speaker_id",
            "speaker_required",
            "Cần chọn diễn giả trước khi công khai event.",
        )
    })?;
    let speaker = locked(&g.users, speaker_id).ok_or_else(speaker_not_eligible)?;
    if !is_eligible(speaker)? {
        return Err(speaker_not_eligible());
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
    // Phase 5: write the `event.published` outbox row here, in the same transaction.
    tx.commit().await?;
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event published");
    Ok(event)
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
    let (g, _) = lock_and_guard(&tx, actor, pid, None).await?;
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
