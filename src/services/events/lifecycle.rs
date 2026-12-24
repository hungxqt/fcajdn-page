//! Event write-side lifecycle transitions, lock guards, capacity adjustments, cloning, and deletions.

use std::{sync::Arc, time::Duration};

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_banners,
        events::{
            validate_schedule, ActiveModel, CloneEventInput, EventSchedule, EventStatus, Model,
        },
        speaker_submissions,
    },
    services::{
        analytics::CommunityImpactCache,
        begin_locking_tx, outbox,
        realtime::{self, EventAudience, RealtimeModule},
        submission_files,
    },
    settings::AppSettings,
};

fn event_audience_for_status(event_pid: Uuid, status: EventStatus) -> EventAudience {
    if status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    }
}

async fn invalidate_community_impact(ctx: &AppContext) {
    if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
        cache.invalidate().await;
    }
}

use super::{
    parse_pid,
    validation::{
        check_location, check_times, transition, validate_capacity_adjustment_guards, EventPatch,
        FieldErrors, LocationInput, NewEvent,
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
pub(super) async fn lock_and_guard(
    tx: &DatabaseTransaction,
    actor: &Actor,
    pid: &str,
) -> Result<Guarded, AppError> {
    let (guarded, _) = lock_and_guard_with_speaker(tx, actor, pid, None).await?;
    Ok(guarded)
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
    let include_prep_checklist = input.include_prep_checklist;
    let include_sponsors = input.include_sponsors;
    let include_volunteer_roles = input.include_volunteer_roles;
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
    crate::models::lab_checklists::clone_active_for_event(&tx, guarded.event.id, cloned.id).await?;
    if include_prep_checklist {
        crate::models::event_prep_tasks::clone_for_event(
            &tx,
            &guarded.event,
            &cloned,
            actor.id,
            Utc::now(),
        )
        .await?;
    }
    if include_sponsors {
        crate::services::sponsors::clone_active_event_sponsors_in_tx(
            &tx,
            guarded.event.id,
            cloned.id,
            cloned.pid,
            actor.id,
        )
        .await?;
    }
    if include_volunteer_roles {
        crate::models::event_volunteer_roles::clone_for_event(
            &tx,
            &guarded.event,
            &cloned,
            actor.id,
            Utc::now(),
        )
        .await?;
    }
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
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
            "The start time must be in the future.",
        );
    }
    if p.venue_capacity_limit.is_some_and(|v| v < 1) {
        errs.push(
            "venue_capacity_limit",
            "range",
            "The venue capacity limit must be at least 1.",
        );
    }
    if p.selection_criteria_note
        .as_ref()
        .is_some_and(|note| note.chars().count() > 2000)
    {
        errs.push(
            "selection_criteria_note",
            "too_long",
            "Selection criteria must be no more than 2000 characters.",
        );
    }
    check_times(&mut errs, p.starts_at, p.ends_at, p.registration_closes_at);
    validate_schedule(&EventSchedule {
        registration_opens_at: p.registration_opens_at,
        registration_closes_at: p.registration_closes_at,
        starts_at: p.starts_at,
        speaker_applications_enabled: true,
        speaker_application_closes_at: None,
    })?;
    let location = p.location.normalized();
    check_location(&mut errs, &location);
    errs.finish()?;

    let global_max = settings.participation.max_venue_capacity;
    if let Some(v) = p.venue_capacity_limit {
        if v > global_max {
            return Err(AppError::CapacityExceedsVenueLimit {
                requested_capacity: Some(p.capacity),
                venue_capacity_limit: Some(v),
                global_max_venue_capacity: Some(global_max),
            });
        }
    }
    let effective_venue_limit = settings
        .participation
        .effective_venue_limit(p.venue_capacity_limit);
    if p.capacity > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(p.capacity),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }

    let rsvp_reconfirmation_enabled = p.rsvp_reconfirmation_enabled.unwrap_or(true);
    let rsvp_reconfirmation_lead_hours = p
        .rsvp_reconfirmation_lead_hours
        .unwrap_or(crate::services::rsvp_reconfirmation::DEFAULT_LEAD_HOURS);
    let rsvp_reconfirmation_auto_release_enabled =
        p.rsvp_reconfirmation_auto_release_enabled.unwrap_or(false);
    let rsvp_reconfirmation_deadline_hours = p.rsvp_reconfirmation_deadline_hours;
    crate::services::rsvp_reconfirmation::validate_reconfirmation_policy(
        rsvp_reconfirmation_lead_hours,
        rsvp_reconfirmation_auto_release_enabled,
        rsvp_reconfirmation_deadline_hours,
    )?;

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
        // NOT NULL since the curated registration migration: no explicit limit means the global maximum.
        venue_capacity_limit: Set(p.venue_capacity_limit.unwrap_or(global_max)),
        selection_criteria_note: Set(p.selection_criteria_note),
        registered_count: Set(0),
        registration_opens_at: Set(p.registration_opens_at.map(|d| d.fixed_offset())),
        registration_closes_at: Set(p.registration_closes_at.map(|d| d.fixed_offset())),
        speaker_applications_enabled: Set(true),
        speaker_application_closes_at: Set(None),
        speaker_materials_closes_at: Set(None),
        max_speakers: Set(None),
        approved_speaker_count: Set(0),
        rsvp_reconfirmation_enabled: Set(rsvp_reconfirmation_enabled),
        rsvp_reconfirmation_lead_hours: Set(rsvp_reconfirmation_lead_hours),
        rsvp_reconfirmation_auto_release_enabled: Set(rsvp_reconfirmation_auto_release_enabled),
        rsvp_reconfirmation_deadline_hours: Set(rsvp_reconfirmation_deadline_hours),
        speaker_id: Set(speaker_id),
        created_by: Set(actor.id),
        status: Set(EventStatus::Draft.as_str().to_string()),
        ..Default::default()
    }
    .insert(&tx)
    .await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event created");
    Ok(event)
}

/// Patch an event (FR-EVT-04). `capacity` and `venue_capacity_limit` are advisory targets.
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
    let valid_speaker_pid = patch
        .speaker_id
        .as_ref()
        .and_then(|opt| opt.as_deref())
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let tx = begin_locking_tx(&ctx.db).await?;
    let (g, speaker_row) = lock_and_guard_with_speaker(&tx, actor, pid, valid_speaker_pid).await?;
    let resolved_series_id: Option<Option<i64>> = match patch.series_id {
        Some(Some(raw)) => {
            let s_pid = Uuid::parse_str(raw.trim()).map_err(|_| AppError::EventSeriesNotFound)?;
            let found = crate::models::event_series::Model::find_by_pid_for_share(&tx, s_pid)
                .await?
                .ok_or(AppError::EventSeriesNotFound)?;
            Some(Some(found.id))
        }
        Some(None) => Some(None),
        None => None,
    };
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
    let registration_opens_at = patch
        .registration_opens_at
        .unwrap_or_else(|| g.event.registration_opens_at.map(|d| d.to_utc()));
    let speaker_application_closes_at = patch
        .speaker_application_closes_at
        .unwrap_or_else(|| g.event.speaker_application_closes_at.map(|d| d.to_utc()));
    let speaker_materials_closes_at = patch
        .speaker_materials_closes_at
        .unwrap_or_else(|| g.event.speaker_materials_closes_at.map(|d| d.to_utc()));

    let previous_capacity = g.event.capacity;
    let previous_venue_limit = Some(g.event.venue_capacity_limit);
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
    if patch
        .selection_criteria_note
        .as_ref()
        .and_then(Option::as_ref)
        .is_some_and(|note| note.chars().count() > 2000)
    {
        errs.push(
            "selection_criteria_note",
            "too_long",
            "Selection criteria must be no more than 2000 characters.",
        );
    }
    let stored_start = g.event.starts_at.to_utc();
    if patch
        .starts_at
        .is_some_and(|s| s != stored_start && s <= Utc::now())
    {
        errs.push(
            "starts_at",
            "starts_in_past",
            "The start time must be in the future.",
        );
    }
    check_times(&mut errs, starts_at, ends_at, registration_closes_at);
    if speaker_application_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "speaker_application_closes_at",
            "deadline_after_start",
            "The proposal closing time must not be after the event start time.",
        );
    }
    if speaker_materials_closes_at.is_some_and(|d| d > starts_at) {
        errs.push(
            "speaker_materials_closes_at",
            "deadline_after_start",
            "The materials deadline must not be after the event start time.",
        );
    }
    if let Some(Some(max)) = patch.max_speakers {
        if !(1..=1000).contains(&max) {
            errs.push(
                "max_speakers",
                "out_of_range",
                "The speaker limit must be between 1 and 1,000.",
            );
        }
    }
    check_location(&mut errs, &location);
    errs.finish()?;
    validate_schedule(&EventSchedule {
        registration_opens_at,
        registration_closes_at,
        starts_at,
        speaker_applications_enabled: patch
            .speaker_applications_enabled
            .unwrap_or(g.event.speaker_applications_enabled),
        speaker_application_closes_at,
    })?;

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

    let effective_timezone = patch.timezone.as_deref().unwrap_or(&old_timezone);
    let material_logistics_changed = starts_at != old_starts_at
        || ends_at != old_ends_at
        || effective_timezone != old_timezone
        || location.kind.as_str() != old_location_type
        || location.venue_name != old_venue_name
        || location.venue_address != old_venue_address;
    let old_reconf_enabled = g.event.rsvp_reconfirmation_enabled;
    let old_reconf_lead_hours = g.event.rsvp_reconfirmation_lead_hours;
    let old_reconf_auto_release = g.event.rsvp_reconfirmation_auto_release_enabled;
    let old_reconf_deadline_hours = g.event.rsvp_reconfirmation_deadline_hours;

    let new_reconf_enabled = patch
        .rsvp_reconfirmation_enabled
        .unwrap_or(old_reconf_enabled);
    let new_reconf_lead_hours = patch
        .rsvp_reconfirmation_lead_hours
        .unwrap_or(old_reconf_lead_hours);
    let new_reconf_auto_release = patch
        .rsvp_reconfirmation_auto_release_enabled
        .unwrap_or(old_reconf_auto_release);
    let new_reconf_deadline_hours = match patch.rsvp_reconfirmation_deadline_hours {
        Some(v) => v,
        None if !new_reconf_auto_release => None,
        None => old_reconf_deadline_hours,
    };

    crate::services::rsvp_reconfirmation::validate_reconfirmation_policy(
        new_reconf_lead_hours,
        new_reconf_auto_release,
        new_reconf_deadline_hours,
    )?;

    let notify_schedule_change =
        was_published && Utc::now() < starts_at && material_logistics_changed;

    crate::services::rsvp_reconfirmation::ensure_policy_change_unlocked(
        &tx,
        &g.event,
        new_reconf_auto_release,
        new_reconf_deadline_hours,
        notify_schedule_change,
    )
    .await?;

    let reconf_policy_changed = new_reconf_enabled != old_reconf_enabled
        || new_reconf_lead_hours != old_reconf_lead_hours
        || new_reconf_auto_release != old_reconf_auto_release
        || new_reconf_deadline_hours != old_reconf_deadline_hours;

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
    am.venue_capacity_limit =
        Set(new_venue_limit.unwrap_or(settings.participation.max_venue_capacity));
    am.starts_at = Set(starts_at.fixed_offset());
    am.ends_at = Set(ends_at.fixed_offset());
    am.registration_closes_at = Set(registration_closes_at.map(|d| d.fixed_offset()));
    am.registration_opens_at = Set(registration_opens_at.map(|d| d.fixed_offset()));
    if let Some(note) = patch.selection_criteria_note {
        am.selection_criteria_note = Set(note);
    }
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
    if let Some(series_val) = resolved_series_id {
        am.series_id = Set(series_val);
    }
    if let Some(tags) = patch.topic_tags {
        let cleaned = crate::models::events::sanitize_event_topic_tags(tags)?;
        am.topic_tags = Set(cleaned);
    }
    if let Some(qa_enabled) = patch.qa_enabled {
        am.qa_enabled = Set(qa_enabled);
    }
    if let Some(qa_require_check_in) = patch.qa_require_check_in {
        am.qa_require_check_in = Set(qa_require_check_in);
    }
    if let Some(networking_directory_enabled) = patch.networking_directory_enabled {
        am.networking_directory_enabled = Set(networking_directory_enabled);
    }
    if let Some(live_engagement_enabled) = patch.live_engagement_enabled {
        am.live_engagement_enabled = Set(live_engagement_enabled);
    }
    am.rsvp_reconfirmation_enabled = Set(new_reconf_enabled);
    am.rsvp_reconfirmation_lead_hours = Set(new_reconf_lead_hours);
    am.rsvp_reconfirmation_auto_release_enabled = Set(new_reconf_auto_release);
    am.rsvp_reconfirmation_deadline_hours = Set(new_reconf_deadline_hours);

    // Capacity and the room limit are advisory targets; changing them writes nothing else.
    let event = am.update(&tx).await?;

    if was_published && reconf_policy_changed {
        crate::models::admin_audit_logs::Model::record_in_tx(
            &tx,
            actor.id,
            event.pid,
            crate::models::admin_audit_logs::AuditPayload::EventRsvpReconfirmationPolicyUpdated {
                enabled: new_reconf_enabled,
                lead_hours: new_reconf_lead_hours,
                auto_release_enabled: new_reconf_auto_release,
                deadline_hours: new_reconf_deadline_hours,
            },
        )
        .await?;
    }

    let schedule_changed_outbox_id = if notify_schedule_change {
        crate::services::rsvp_reconfirmation::reset_active_reconfirmations_on_schedule_change(
            &tx, event.id,
        )
        .await?;
        outbox::insert_event_schedule_changed(&tx, event.id, event.pid, event.schedule_revision)
            .await?
    } else {
        None
    };
    tx.commit().await?;
    if let Some(id) = schedule_changed_outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    let updated_status = event.status_enum().unwrap_or(EventStatus::Draft);
    let audience = event_audience_for_status(event.pid, updated_status);
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:detail", event.pid),
        audience.clone(),
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:schedule", event.pid),
        audience,
    );
    if updated_status != EventStatus::Draft {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
    }
    if was_published && reconf_policy_changed {
        realtime::notify_audit_logged(ctx);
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
    let orphaned_photo_keys =
        crate::models::event_photos::Model::collect_unpurged_object_keys_for_event(&tx, event_id)
            .await?;
    crate::models::event_intake_questions::Model::archive_for_draft_delete(&tx, event_id).await?;
    crate::models::event_staff_assignments::Model::retire_all_for_deleted_event_in_tx(
        &tx, event_id, actor.id,
    )
    .await?;
    let orphaned_files = Model::hard_delete_with_relations_in_tx(&tx, event_id).await?;
    // Reverse the event's sourced contribution awards (ADR-057). No savepoint: a lock timeout
    // fails the deletion with 503 and nothing is deleted.
    let contribution_changes =
        crate::services::contributions::hooks::on_event_deleted(&tx, event_pid).await?;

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

    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    crate::services::contributions::realtime::publish_changes(ctx, &contribution_changes);
    if previous_status != EventStatus::Draft {
        invalidate_community_impact(ctx).await;
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventDetails,
            event_pid,
            format!("event:{event_pid}:detail"),
            EventAudience::Public,
        );
        realtime::publish_throttled(
            ctx,
            RealtimeModule::Community,
            "community:impact",
            EventAudience::Public,
            Duration::from_secs(5),
        );
    }

    submission_files::purge_deleted_event_objects(ctx, &orphaned_files).await;
    crate::services::event_photos::purge_deleted_event_photo_objects(ctx, &orphaned_photo_keys)
        .await;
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
            "The start time must be in the future.",
        );
    }
    if g.event
        .registration_closes_at
        .is_some_and(|d| d.to_utc() <= now)
    {
        errs.push(
            "registration_closes_at",
            "registration_closes_in_past",
            "The registration deadline has passed.",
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
    invalidate_community_impact(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:events",
        EventAudience::Public,
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:detail", event.pid),
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
    realtime::publish_throttled(
        ctx,
        RealtimeModule::Community,
        "community:impact",
        EventAudience::Public,
        Duration::from_secs(5),
    );
    realtime::notify_audit_logged(ctx);
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event published");
    Ok((event, outbox_id))
}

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
    crate::models::chatops_endpoints::deactivate_for_event(&tx, event.id, "event_cancelled")
        .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    invalidate_community_impact(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:events",
        EventAudience::Public,
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:detail", event.pid),
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:events",
        EventAudience::AdminOnly,
    );
    realtime::publish_throttled(
        ctx,
        RealtimeModule::Community,
        "community:impact",
        EventAudience::Public,
        Duration::from_secs(5),
    );
    realtime::notify_audit_logged(ctx);
    tracing::info!(event_pid = %event.pid, actor_pid = %actor.pid, "event cancelled");
    Ok(event)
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
    let actor_row = actor_rows
        .into_iter()
        .next()
        .ok_or(AppError::Unauthorized)?;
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

    let recap_status = updated.status_enum().unwrap_or(EventStatus::Completed);
    let audience = event_audience_for_status(updated.pid, recap_status);
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        updated.pid,
        format!("event:{}:detail", updated.pid),
        audience.clone(),
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        updated.pid,
        format!("event:{}:resources", updated.pid),
        audience,
    );
    if recap_status != EventStatus::Draft {
        realtime::publish(
            ctx,
            RealtimeModule::EventResources,
            "public:resources",
            EventAudience::Public,
        );
    }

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
    let (active, archived) =
        crate::models::event_intake_questions::Model::replace_for_event_in_tx(&tx, &g.event, items)
            .await?;
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        g.event.pid,
        format!("event:{}:detail", g.event.pid),
        event_audience_for_status(g.event.pid, g.status),
    );

    tracing::info!(
        event_pid = %g.event.pid,
        actor_pid = %actor.pid,
        active_count = active.len(),
        archived_count = archived.len(),
        "event intake questions updated"
    );
    Ok((g.event.pid, active, archived))
}
