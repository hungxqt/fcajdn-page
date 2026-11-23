//! Event write-side lifecycle transitions, lock guards, capacity adjustments, cloning, and deletions.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_banners,
        event_capacity_audits::{
            CapacityAuditSource, Model as CapacityAuditModel, NewCapacityAudit,
            DEFAULT_EVENT_UPDATE_REASON,
        },
        event_extra_slot_allocations::Model as ExtraSlotModel,
        events::{ActiveModel, CloneEventInput, EventStatus, Model},
        speaker_submissions,
    },
    services::{begin_locking_tx, outbox, submission_files, waitlist},
    settings::AppSettings,
};

use super::{
    parse_pid,
    queries::{build_capacity_breakdown, EventCapacityBreakdown},
    validation::{
        check_location, check_times, normalize_capacity_reason, transition,
        validate_capacity_adjustment_guards, EventPatch, FieldErrors, LocationInput, NewEvent,
    },
};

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
/// `draft` (`API-96`, Finding 9).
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
    crate::models::event_intake_questions::Model::clone_active_for_event(
        &tx,
        guarded.event.id,
        cloned.id,
        cloned.pid,
    )
    .await?;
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
            speaker_submissions::Model::count_out_of_bounds_approved_sessions(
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

/// Hard-delete an event in any lifecycle status and all dependent records (admin event removal).
///
/// # Errors
/// `not_found`, `forbidden`, database errors.
pub async fn delete(ctx: &AppContext, actor: &Actor, pid: &str) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, pid).await?;
    let event_id = g.event.id;
    let event_pid = g.event.pid;
    let event_title = g.event.title.clone();
    let previous_status = g.status;

    event_banners::Model::retire_for_deleted_event_in_tx(&tx, event_id).await?;
    crate::models::event_intake_questions::Model::archive_for_draft_delete(&tx, event_id).await?;
    crate::models::event_staff_assignments::Model::retire_all_for_deleted_event_in_tx(
        &tx, event_id, actor.id,
    )
    .await?;
    let orphaned_files = Model::hard_delete_with_relations_in_tx(&tx, event_id).await?;

    let audit_payload = if previous_status == EventStatus::Draft {
        AuditPayload::EventDraftDeleted { title: event_title }
    } else {
        AuditPayload::EventDeleted {
            title: event_title,
            previous_status: previous_status.as_str(),
        }
    };
    AdminAuditModel::record_in_tx(&tx, actor.id, event_pid, audit_payload).await?;
    tx.commit().await?;

    submission_files::purge_deleted_event_objects(ctx, &orphaned_files).await;
    tracing::info!(
        event_pid = %event_pid,
        previous_status = previous_status.as_str(),
        actor_pid = %actor.pid,
        "event deleted"
    );
    Ok(())
}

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

    let event = g
        .event
        .into_active_model()
        .mark_published(&tx, now.fixed_offset())
        .await?;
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
    let event = g
        .event
        .into_active_model()
        .mark_cancelled(&tx, reason, Utc::now().fixed_offset())
        .await?;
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

/// Knowledge Hub recap & event-level recording patch (`Finding 27`, `API-128`).
#[derive(Debug, Default)]
pub struct EventRecapPatch {
    pub recap_markdown: Option<Option<String>>,
    pub recording_url: Option<Option<String>>,
}

impl EventRecapPatch {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.recap_markdown.is_none() && self.recording_url.is_none()
    }
}

/// Update `recap_markdown` and/or `recording_url` on a `published` or `completed` event
/// (`API-128`, `StaffOrAdmin`: global Admin or active email-verified `co_organizer`). Does not
/// mutate `schedule_revision` or enqueue notifications.
pub async fn update_recap(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    patch: EventRecapPatch,
) -> Result<Model, AppError> {
    crate::services::event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    if patch.is_empty() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Cần cung cấp ít nhất một trường để cập nhật.",
        ));
    }

    let pid = parse_pid(event_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    if actor.role != Role::Admin && status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let staff_role =
        crate::services::event_staff::lock_event_staff_role_in_tx(&tx, event.id, status, actor)
            .await?;
    let actor_rows = users::Model::find_by_ids_for_share(&tx, &[actor.id]).await?;
    let actor_row = actor_rows.into_iter().next().ok_or(AppError::Unauthorized)?;
    let fresh_actor = Actor {
        id: actor_row.id,
        pid: actor_row.pid,
        role: actor_row.role()?,
        status: actor_row.account_status()?,
    };
    if !policies::can_manage_event_recap(
        &fresh_actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
    ) {
        return Err(AppError::Forbidden);
    }

    if !matches!(status, EventStatus::Published | EventStatus::Completed) {
        return Err(transition(status, status.as_str()));
    }

    let recap_markdown =
        crate::extractors::valid_json::validate_recap_markdown_patch(patch.recap_markdown)?;
    let recording_url = crate::extractors::valid_json::normalize_https_resource_url_patch(
        "recording_url",
        patch.recording_url,
    )?;

    let updated = event
        .update_recap_fields(
            &tx,
            recap_markdown,
            recording_url,
            Utc::now().fixed_offset(),
        )
        .await?;
    tx.commit().await?;

    tracing::info!(
        event_pid = %updated.pid,
        actor_pid = %actor.pid,
        "event recap/recording updated"
    );
    Ok(updated)
}

/// Read active and archived custom intake questions for an event's builder (`API-132`,
/// `StaffOrAdmin`: global active `Admin` or active email-verified `co_organizer`).
///
/// # Errors
/// `forbidden`, `not_found`, database errors.
pub async fn get_intake_questions(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<
    (
        Uuid,
        Vec<crate::models::event_intake_questions::AdminIntakeQuestionRow>,
        Vec<crate::models::event_intake_questions::AdminIntakeQuestionRow>,
    ),
    AppError,
> {
    crate::services::event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    if actor.role != Role::Admin && status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let staff_role = crate::services::event_staff::require_event_access(
        &ctx.db,
        event.id,
        status,
        actor,
        crate::authz::EventStaffRole::CoOrganizer,
    )
    .await?;
    let actor_email_verified = actor.role == Role::Admin || staff_role.is_some();
    if !policies::can_view_event_intake_questions(actor, actor_email_verified, staff_role) {
        return Err(AppError::Forbidden);
    }

    let (active, archived) =
        crate::models::event_intake_questions::Model::list_for_admin_builder(&ctx.db, event.id)
            .await?;
    Ok((event.pid, active, archived))
}

/// Declaratively replace active custom intake questions for a `draft` or `published` event
/// (`API-133`, `RequireAdmin`).
///
/// # Errors
/// `forbidden`, `not_found`, `invalid_state_transition`, `validation_failed`,
/// `invalid_intake_questions`, database errors.
pub async fn put_intake_questions(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    items: &[crate::models::event_intake_questions::UpsertIntakeQuestionInput],
) -> Result<
    (
        Uuid,
        Vec<crate::models::event_intake_questions::AdminIntakeQuestionRow>,
        Vec<crate::models::event_intake_questions::AdminIntakeQuestionRow>,
    ),
    AppError,
> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let g = lock_and_guard(&tx, actor, event_pid).await?;
    let (active, archived) = crate::models::event_intake_questions::Model::replace_for_event_in_tx(
        &tx, &g.event, items,
    )
    .await?;
    tx.commit().await?;

    tracing::info!(
        event_pid = %g.event.pid,
        actor_pid = %actor.pid,
        active_count = active.len(),
        archived_count = archived.len(),
        "event intake questions updated"
    );
    Ok((g.event.pid, active, archived))
}
