//! Speaker applicant self-service proposal flows (API-21, API-24, API-25, API-74, API-100).

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect};

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        attendee_applications::{Model as AttendeeAppModel, NewAttendeeApplicationRow},
        event_participations::{self, ParticipationType, ACTIVE_STATUSES},
        events::{self, EventStatus},
        speaker_submission_fallbacks::{Model as FallbackModel, OutcomeReason},
        speaker_submissions::{self, NewSubmissionRow, ProposalContentPatch},
        users,
    },
    services::{begin_locking_tx, outbox},
    settings::AppSettings,
};

use super::{
    fallback::{
        apply_fallback_patch, ensure_fallback_quota, ensure_fallback_window_open,
        parse_edit_fallback, snapshot_of, validate_submit_fallback, FallbackSnapshot,
    },
    parse_pid,
};

/// New proposal input payload.
#[derive(Debug)]
pub struct NewProposalInput {
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
    /// Also submit an independent attendee application (curated-registration Task 6).
    pub apply_as_attendee: Option<bool>,
    pub attendee_reason: Option<String>,
    /// Opt in to an attendee fallback application if this proposal is rejected (v1.7, D5).
    pub attendee_fallback_requested: Option<bool>,
    pub attendee_fallback_reason: Option<String>,
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing (defaults `false`).
    pub speaker_share_slides: Option<bool>,
}

/// Patch proposal input payload.
#[derive(Debug, Default)]
pub struct UpdateProposalInput {
    pub topic_title: Option<String>,
    pub topic_description: Option<Option<String>>,
    pub speaker_bio: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
    pub estimated_duration_minutes: Option<Option<i32>>,
    pub notes_to_admin: Option<Option<String>>,
    /// `None` leaves the fallback unchanged, `Some(false)` cancels it, `Some(true)` requests or
    /// keeps it (v1.7, D5).
    pub attendee_fallback_requested: Option<bool>,
    pub attendee_fallback_reason: Option<String>,
    /// Wave 1 Feature 2: `None` leaves `speaker_share_slides` unchanged.
    pub speaker_share_slides: Option<bool>,
}

/// Submit a speaker proposal for a published event (API-21), optionally opting in to an attendee
/// fallback (v1.7). Returns the submission, its participation, the event and the fallback state.
pub async fn submit_proposal(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    input: NewProposalInput,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        FallbackSnapshot,
    ),
    AppError,
> {
    if actor.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let pid = parse_pid(event_pid)?;
    let tags = speaker_submissions::sanitize_tags(input.tags)?;
    let settings = AppSettings::get(ctx)?;
    let apply_as_attendee = input.apply_as_attendee.unwrap_or(false);
    let attendee_reason = input.attendee_reason.as_deref();
    let fallback_reason = validate_submit_fallback(
        input.attendee_fallback_requested,
        input.attendee_fallback_reason.as_deref(),
        &settings.registration,
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. Lock event row
    let event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    if status == EventStatus::Cancelled {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "cancelled",
        });
    }
    if status == EventStatus::Completed {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "completed",
        });
    }
    if !event.speaker_applications_enabled {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "disabled" });
    }
    if event.finalized_at.is_some() {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
    }
    let deadline = event
        .speaker_application_closes_at
        .unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
    }

    // 1b. Profile gate (plan 2.8): a complete applicant profile is required before any row exists.
    let applicant = users::Entity::find_by_id(actor.id)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    applicant.ensure_profile_complete()?;

    // Lock every participation for this event/user in the global lock order. A pending attendee
    // application is independent of a speaker proposal; an active speaker proposal remains unique.
    let locked_rows =
        event_participations::Model::find_all_for_update(&tx, event.id, actor.id).await?;
    if let Some(active) = locked_rows.iter().find(|p| {
        p.participation_type == ParticipationType::Speaker.as_str()
            && ACTIVE_STATUSES.contains(&p.status.as_str())
    }) {
        let sub = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::ParticipationId.eq(active.id))
            .one(&tx)
            .await?;
        return Err(AppError::ParticipationConflict {
            participation_type: Some("speaker"),
            registration_id: None,
            submission_id: sub.map(|s| s.pid),
        });
    }

    let attendee_existing = locked_rows
        .iter()
        .any(|p| p.participation_type == ParticipationType::Attendee.as_str());
    let attendee_reason = if apply_as_attendee && !attendee_existing {
        let now = Utc::now();
        let opens = event.registration_opens_at.map(|v| v.to_utc());
        let closes = event
            .registration_closes_at
            .unwrap_or(event.starts_at)
            .to_utc();
        if event.finalized_at.is_some()
            || event.status_enum()? != EventStatus::Published
            || opens.is_some_and(|v| now < v)
            || now >= closes
        {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "registration_closed",
            });
        }
        Some(crate::services::participation::normalize_reason_for_field(
            attendee_reason
                .filter(|reason| !reason.trim().is_empty())
                .unwrap_or("Speaker proposal attendee application"),
            &settings.registration,
            "attendee_reason",
        )?)
    } else {
        None
    };

    // 2b. Opt-in checks of the attendee fallback (no event_full check: it never holds a seat).
    if fallback_reason.is_some() {
        ensure_fallback_window_open(&event)?;
        ensure_fallback_quota(&tx, event.id, actor.id, &settings.registration).await?;
    }

    // 3. Atomically insert event_participations and speaker_submissions
    let now = Utc::now().fixed_offset();
    let participation =
        event_participations::Model::insert_pending_speaker(&tx, event.id, actor.id, now).await?;

    let submission = speaker_submissions::Model::insert_proposal(
        &tx,
        NewSubmissionRow {
            participation_id: participation.id,
            topic_title: input.topic_title,
            topic_description: input.topic_description,
            speaker_bio: input.speaker_bio,
            tags,
            estimated_duration_minutes: input.estimated_duration_minutes,
            notes_to_admin: input.notes_to_admin,
            speaker_share_slides: input.speaker_share_slides.unwrap_or(false),
            submitted_at: now,
        },
    )
    .await?;

    let fallback = match fallback_reason {
        Some(reason) => Some(FallbackModel::insert_requested(&tx, submission.id, reason).await?),
        None => None,
    };

    let mut attendee_outbox_id = None;
    let attendee_application_result = if apply_as_attendee {
        if attendee_existing {
            "already_exists"
        } else {
            let attendee_part = event_participations::Model::insert_attendee(
                &tx,
                event.id,
                actor.id,
                crate::models::event_participations::RegistrationStatus::Pending,
                now,
            )
            .await?;
            let application = AttendeeAppModel::insert_application(
                &tx,
                NewAttendeeApplicationRow {
                    participation_id: attendee_part.id,
                    reason: attendee_reason.expect("validated when requested"),
                    submitted_at: now,
                    source_type: None,
                    source_speaker_submission_id: None,
                    waitlisted_at: None,
                },
            )
            .await?;
            if let Some(id) =
                outbox::insert_attendee_application_received(&tx, application.id).await?
            {
                // Enqueued after commit alongside the speaker-received event below.
                attendee_outbox_id = Some(id);
            }
            "created"
        }
    } else {
        "not_requested"
    };

    let outbox_id = outbox::insert_speaker_submission_received(&tx, submission.id).await?;

    tx.commit().await?;
    if let Some(id) = attendee_outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        submission_pid = %submission.pid,
        event_pid = %event.pid,
        actor_pid = %actor.pid,
        fallback_requested = fallback.is_some(),
        "speaker proposal submitted"
    );

    Ok((
        submission,
        participation,
        event,
        FallbackSnapshot {
            fallback,
            activated_participation: None,
            attendee_application_result: Some(attendee_application_result),
        },
    ))
}

/// Edit a pending proposal by its applicant (API-24), including the attendee fallback intent.
pub async fn edit_pending_proposal(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    patch: UpdateProposalInput,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        FallbackSnapshot,
    ),
    AppError,
> {
    if actor.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let pid = parse_pid(submission_pid)?;
    let settings = AppSettings::get(ctx)?;
    let fallback_patch = parse_edit_fallback(
        patch.attendee_fallback_requested,
        patch.attendee_fallback_reason.as_deref(),
        &settings.registration,
    )?;

    // 1. Initial lookup to verify existence & ownership
    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    // 2. Lock order: events FOR SHARE -> event_participations FOR SHARE -> speaker_submissions FOR UPDATE
    let event = events::Entity::find_by_id(part.event_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(part.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let is_revision = match part.status.as_str() {
        "pending" => false,
        "revision_requested" => true,
        _ => {
            return Err(AppError::SubmissionNotPending {
                status: Some(part.status),
            });
        }
    };

    let event_status = event.status_enum()?;
    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            });
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "completed",
            });
        }
        EventStatus::Published => {}
    }
    if is_revision {
        if Utc::now() >= event.starts_at {
            return Err(AppError::EventNotOpenForSpeakerApplications { reason: "started" });
        }
    } else {
        if !event.speaker_applications_enabled {
            return Err(AppError::EventNotOpenForSpeakerApplications { reason: "disabled" });
        }
        if event.finalized_at.is_some() {
            return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
        }
        let deadline = event
            .speaker_application_closes_at
            .unwrap_or(event.starts_at);
        if Utc::now() >= deadline {
            return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
        }
    }

    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let updated_sub = sub
        .into_active_model()
        .apply_content_patch(
            &tx,
            ProposalContentPatch {
                topic_title: patch.topic_title,
                topic_description: patch.topic_description,
                speaker_bio: patch.speaker_bio,
                tags: patch.tags,
                estimated_duration_minutes: patch.estimated_duration_minutes,
                notes_to_admin: patch.notes_to_admin,
                speaker_share_slides: patch.speaker_share_slides,
            },
            Utc::now().fixed_offset(),
        )
        .await?;

    // speaker_submissions FOR UPDATE -> speaker_submission_fallbacks FOR UPDATE.
    let existing = FallbackModel::find_by_submission_id_for_update(&tx, updated_sub.id).await?;
    let fallback = apply_fallback_patch(
        &tx,
        &event,
        part.user_id,
        &settings.registration,
        updated_sub.id,
        existing,
        fallback_patch,
    )
    .await?;

    tx.commit().await?;

    tracing::info!(submission_pid = %updated_sub.pid, "speaker proposal edited");
    Ok((
        updated_sub,
        part,
        event,
        FallbackSnapshot {
            fallback,
            activated_participation: None,
            attendee_application_result: None,
        },
    ))
}

/// Withdraw a proposal by its applicant (API-25). Allowed if pending or approved before event start.
/// Withdrawing a `pending` proposal cancels a requested fallback (`speaker_withdrawn`); it never
/// activates it.
pub async fn withdraw_proposal(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        FallbackSnapshot,
    ),
    AppError,
> {
    if actor.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }

    let pid = parse_pid(submission_pid)?;

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    // Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE
    let mut event = events::Entity::find_by_id(part.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(part.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // Idempotent 200 if already withdrawn
    if part.status == "withdrawn" {
        let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
            .await?
            .ok_or(AppError::NotFound)?;
        let fallback = FallbackModel::find_by_submission_id_for_update(&tx, sub.id).await?;
        let snapshot = snapshot_of(&tx, fallback).await?;
        return Ok((sub, part, event, snapshot));
    }

    if matches!(part.status.as_str(), "rejected" | "revoked") {
        return Err(AppError::SubmissionNotPending {
            status: Some(part.status),
        });
    }

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Cancelled {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "cancelled",
        });
    }
    if event_status == EventStatus::Completed {
        return Err(AppError::EventNotOpenForSpeakerApplications {
            reason: "completed",
        });
    }

    if Utc::now() >= event.starts_at {
        return Err(AppError::WithdrawalWindowClosed);
    }

    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // speaker_submissions FOR UPDATE -> speaker_submission_fallbacks FOR UPDATE.
    let fallback = FallbackModel::find_by_submission_id_for_update(&tx, sub.id).await?;

    let was_pending = matches!(part.status.as_str(), "pending" | "revision_requested");
    if part.status == "approved" {
        events::Model::drop_approved_speaker_count(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
    }

    let now = Utc::now().fixed_offset();
    let updated_part = part
        .into_active_model()
        .mark_speaker_withdrawn(&tx, now)
        .await?;

    let fallback = if was_pending {
        FallbackModel::resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerWithdrawn).await?
    } else {
        fallback
    };
    let snapshot = snapshot_of(&tx, fallback).await?;

    tx.commit().await?;

    tracing::info!(
        submission_pid = %sub.pid,
        actor_pid = %actor.pid,
        "speaker proposal withdrawn"
    );

    Ok((sub, updated_part, event, snapshot))
}

/// Resubmit a `revision_requested` speaker proposal (`API-100`: `revision_requested -> pending`).
/// Allowed right up to `event.starts_at` (even after `speaker_application_closes_at` has closed);
/// repeating on an already-`pending` revised proposal before `event.starts_at` is an idempotent 200.
pub async fn resubmit_proposal(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        FallbackSnapshot,
    ),
    AppError,
> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let pid = parse_pid(submission_pid)?;
    let sub_pre = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_view_own_participation(actor.id, part_pre.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    // Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE
    // -> speaker_submission_fallbacks FOR UPDATE -> users FOR SHARE.
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_view_own_participation(actor.id, part.user_id)
        || part.participation_type != ParticipationType::Speaker.as_str()
    {
        return Err(AppError::NotFound);
    }
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let fallback = FallbackModel::find_by_submission_id_for_update(&tx, sub.id).await?;
    let user_rows = users::Model::find_by_ids_for_share(&tx, &[part.user_id]).await?;
    let owner = user_rows.into_iter().next().ok_or(AppError::NotFound)?;
    match owner.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            });
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "completed",
            });
        }
        EventStatus::Published => {}
    }
    if Utc::now() >= event.starts_at {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "started" });
    }

    if part.status == "pending" && sub.revision_count > 0 {
        let snapshot = snapshot_of(&tx, fallback).await?;
        tx.commit().await?;
        return Ok((sub, part, event, snapshot));
    }
    if part.status != "revision_requested" {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "pending".to_string(),
        });
    }

    let now = Utc::now().fixed_offset();
    let updated_part = part
        .into_active_model()
        .mark_speaker_pending(&tx, now)
        .await?;
    let updated_sub = sub.into_active_model().touch_updated_at(&tx, now).await?;

    let snapshot = snapshot_of(&tx, fallback).await?;
    tx.commit().await?;

    tracing::info!(
        submission_pid = %updated_sub.pid,
        actor_pid = %actor.pid,
        revision_count = updated_sub.revision_count,
        "speaker proposal resubmitted after revision"
    );

    Ok((updated_sub, updated_part, event, snapshot))
}

/// Speaker owner toggle for `speaker_share_slides` (`API-74`).
/// Enforces `BL-06` owner-only isolation (`404` for non-owners, including Admins!).
pub async fn update_owner_slide_sharing(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    speaker_share_slides: bool,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        FallbackSnapshot,
    ),
    AppError,
> {
    if actor.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let pid = parse_pid(submission_pid)?;

    let sub_pre = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_view_own_participation(actor.id, part_pre.user_id) {
        return Err(AppError::NotFound);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            })
        }
        EventStatus::Published | EventStatus::Completed => {}
    }

    if !matches!(
        part.status.as_str(),
        "pending" | "revision_requested" | "approved"
    ) {
        return Err(AppError::SubmissionNotEligibleForSharing);
    }

    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let updated_sub = sub
        .into_active_model()
        .set_owner_slide_sharing(&tx, speaker_share_slides, Utc::now().fixed_offset())
        .await?;

    let fallback = FallbackModel::find_by_submission_id(&tx, updated_sub.id).await?;
    let snapshot = snapshot_of(&tx, fallback).await?;

    tx.commit().await?;

    tracing::info!(
        submission_pid = %updated_sub.pid,
        actor_pid = %actor.pid,
        speaker_share_slides,
        "speaker slide sharing preference updated"
    );

    Ok((updated_sub, part, event, snapshot))
}
