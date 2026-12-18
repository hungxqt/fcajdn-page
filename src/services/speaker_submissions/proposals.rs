//! Speaker applicant self-service proposal flows (API-21, API-24, API-25, API-74, API-100).

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect};

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        attendee_application_answers::{self, IntakeAnswerInput},
        attendee_applications::{Model as AttendeeAppModel, NewAttendeeApplicationRow},
        event_intake_questions,
        event_participations::{self, ParticipationType, RegistrationStatus, ACTIVE_STATUSES},
        events::{self, EventStatus},
        speaker_submissions::{self, NewSubmissionRow, ProposalContentPatch},
        users,
    },
    services::{
        analytics::CommunityImpactCache,
        begin_locking_tx, outbox,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
};

use super::parse_pid;

/// New proposal input payload.
#[derive(Debug, Default)]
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
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing (defaults `false`).
    pub speaker_share_slides: Option<bool>,
    /// Phase 4 Feature P4-F02: optional post-event public Resource Library opt-in (requires `speaker_share_slides`).
    pub speaker_allow_public_slides: Option<bool>,
    /// Wave 3 Finding 18: persist non-empty `speaker_bio` onto `users.default_speaker_bio`.
    pub save_as_default_bio: Option<bool>,
    /// Wave 5 Finding 37: optional community topic bank request linked to this proposal.
    pub topic_request_id: Option<uuid::Uuid>,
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
    /// Wave 1 Feature 2: `None` leaves `speaker_share_slides` unchanged.
    pub speaker_share_slides: Option<bool>,
    /// Phase 4 Feature P4-F02: `None` leaves `speaker_allow_public_slides` unchanged (unless auto-cleared).
    pub speaker_allow_public_slides: Option<bool>,
}

/// Submit a speaker proposal for a published event (API-21).
///
/// The last tuple element is `attendee_application_result`: `created`, `already_exists` or
/// `not_requested`.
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
        &'static str,
    ),
    AppError,
> {
    submit_proposal_with_attendee_answers(ctx, actor, event_pid, input, &[]).await
}

/// Submit a proposal with the answers for its optional attendee application.
pub(crate) async fn submit_proposal_with_attendee_answers(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    input: NewProposalInput,
    attendee_answers: &[IntakeAnswerInput],
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        &'static str,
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
    crate::services::moderation::ensure_no_active_restriction_for_self_service(
        &tx, event.id, actor.id,
    )
    .await?;

    let attendee_rows = || {
        locked_rows
            .iter()
            .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
    };
    let live_attendee_exists = attendee_rows().any(|p| {
        p.status == RegistrationStatus::Registered.as_str()
            || p.status == RegistrationStatus::Pending.as_str()
    });
    let attendee_data = if apply_as_attendee && !live_attendee_exists {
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
        let prior_attempts = attendee_rows()
            .filter(|p| {
                p.status == RegistrationStatus::Cancelled.as_str()
                    || p.status == RegistrationStatus::Rejected.as_str()
            })
            .count() as u64;
        let max_applications = settings.registration.max_applications_per_event;
        if prior_attempts >= max_applications {
            return Err(AppError::ApplicationLimitReached {
                limit: max_applications,
            });
        }
        let reason = crate::services::participation::normalize_reason_for_field(
            input.attendee_reason.as_deref().unwrap_or_default(),
            &settings.registration,
            "attendee_reason",
        )?;
        let active_questions =
            event_intake_questions::Model::find_active_for_event(&tx, event.id).await?;
        let answers = event_intake_questions::Model::validate_submission_answers(
            &active_questions,
            attendee_answers,
            "attendee_answers.",
        )?;
        Some((reason, answers))
    } else {
        None
    };

    // 3. Atomically insert event_participations and speaker_submissions
    let now = Utc::now().fixed_offset();
    let participation =
        event_participations::Model::insert_pending_speaker(&tx, event.id, actor.id, now).await?;

    let resolved_topic_request_id = if let Some(topic_pid) = input.topic_request_id {
        let req =
            crate::models::community_topic_requests::Model::find_by_pid_for_update(&tx, topic_pid)
                .await?
                .ok_or(AppError::TopicRequestNotFound)?;
        let req_status = req.status_enum()?;
        if !matches!(
            req_status,
            crate::models::community_topic_requests::TopicRequestStatus::Open
                | crate::models::community_topic_requests::TopicRequestStatus::AcceptedForCfp
        ) {
            return Err(AppError::TopicRequestNotEditable);
        }
        Some(req.id)
    } else {
        None
    };

    let speaker_share_slides = input.speaker_share_slides.unwrap_or(false);
    let speaker_allow_public_slides = input.speaker_allow_public_slides.unwrap_or(false);
    if speaker_allow_public_slides && !speaker_share_slides {
        return Err(AppError::validation(
            "speaker_allow_public_slides",
            "requires_slide_sharing",
            "Enable slide sharing before allowing public post-event downloads.",
        ));
    }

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
            speaker_share_slides,
            speaker_allow_public_slides,
            topic_request_id: resolved_topic_request_id,
            submitted_at: now,
        },
    )
    .await?;

    let (attendee_application_result, attendee_outbox_id) = if let Some((reason, answers)) =
        attendee_data
    {
        let attendee_part = event_participations::Model::insert_attendee(
            &tx,
            event.id,
            actor.id,
            RegistrationStatus::Pending,
            now,
        )
        .await?;
        let application = AttendeeAppModel::insert_application(
            &tx,
            NewAttendeeApplicationRow {
                participation_id: attendee_part.id,
                reason,
                submitted_at: now,
            },
        )
        .await?;
        attendee_application_answers::Model::insert_batch_in_tx(&tx, application.id, &answers)
            .await?;
        let outbox_id = outbox::insert_attendee_application_received(&tx, application.id).await?;
        ("created", outbox_id)
    } else if apply_as_attendee {
        ("already_exists", None)
    } else {
        ("not_requested", None)
    };

    if input.save_as_default_bio == Some(true) {
        if let Some(bio) = submission
            .speaker_bio
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(locked_user) =
                users::Model::find_by_id_for_no_key_update(&tx, actor.id).await?
            {
                let mut am = locked_user.into_active_model();
                am.default_speaker_bio = sea_orm::Set(Some(bio.to_string()));
                sea_orm::ActiveModelTrait::update(am, &tx).await?;
            }
        }
    }

    let outbox_id = outbox::insert_speaker_submission_received(&tx, submission.id).await?;

    tx.commit().await?;
    if let Some(id) = attendee_outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::notify_submission_changed(ctx, event.pid, &[actor.id], false, false);
    if attendee_application_result == "created" {
        realtime::notify_registration_changed(ctx, event.pid, &[actor.id], false, false);
    }
    if let Err(err) =
        crate::services::chatops::triggers::on_speaker_submission_received(ctx, &submission, &event)
            .await
    {
        tracing::warn!(
            submission_pid = %submission.pid,
            event_pid = %event.pid,
            error = %err,
            "failed to trigger ChatOps alert for speaker submission"
        );
    }

    tracing::info!(
        submission_pid = %submission.pid,
        event_pid = %event.pid,
        actor_pid = %actor.pid,
        apply_as_attendee,
        "speaker proposal submitted"
    );

    Ok((
        submission,
        participation,
        event,
        attendee_application_result,
    ))
}

/// Edit a pending proposal by its applicant (API-24).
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
    crate::services::moderation::ensure_no_active_restriction_for_self_service(
        &tx,
        event.id,
        part.user_id,
    )
    .await?;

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

    let effective_share_slides = patch
        .speaker_share_slides
        .unwrap_or(sub.speaker_share_slides);
    if patch.speaker_allow_public_slides == Some(true) && !effective_share_slides {
        return Err(AppError::validation(
            "speaker_allow_public_slides",
            "requires_slide_sharing",
            "Enable slide sharing before allowing public post-event downloads.",
        ));
    }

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
                speaker_allow_public_slides: patch.speaker_allow_public_slides,
            },
            Utc::now().fixed_offset(),
        )
        .await?;

    tx.commit().await?;

    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[actor.id],
        part.status == "approved",
        false,
    );

    tracing::info!(submission_pid = %updated_sub.pid, "speaker proposal edited");
    Ok((updated_sub, part, event))
}

/// Withdraw a proposal by its applicant (API-25). Allowed if pending or approved before event start.
/// This operation does not affect any attendee application.
pub async fn withdraw_proposal(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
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
        return Ok((sub, part, event));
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

    // A checked-in speaker cannot leave the program (BUG-03). `events FOR UPDATE` above
    // serializes this read with `event_check_ins::Model::admit`.
    if crate::models::event_check_ins::Model::exists_for_event_user(&tx, event.id, part.user_id)
        .await?
    {
        return Err(AppError::AttendeeAlreadyCheckedIn);
    }

    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let was_approved = part.status == "approved";
    if was_approved {
        events::Model::drop_approved_speaker_count(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
    }

    let now = Utc::now().fixed_offset();
    if was_approved {
        crate::models::event_tickets::Model::invalidate_for_participations_in_tx(
            &tx,
            &[part.id],
            None,
            None,
            now,
        )
        .await?;
    }
    let updated_part = part
        .into_active_model()
        .mark_speaker_withdrawn(&tx, now)
        .await?;

    super::co_speakers::revoke_co_speakers_for_closed_submission(
        &tx, event.id, sub.id, None, None, now,
    )
    .await?;

    tx.commit().await?;

    if was_approved {
        if let Some(cache) = ctx
            .shared_store
            .get::<std::sync::Arc<CommunityImpactCache>>()
        {
            cache.invalidate().await;
        }
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(actor.id));
    }
    realtime::notify_submission_changed(ctx, event.pid, &[actor.id], was_approved, was_approved);

    tracing::info!(
        submission_pid = %sub.pid,
        actor_pid = %actor.pid,
        "speaker proposal withdrawn"
    );

    Ok((sub, updated_part, event))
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
    // -> users FOR SHARE.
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
    crate::services::moderation::ensure_no_active_restriction_for_self_service(
        &tx,
        event.id,
        part.user_id,
    )
    .await?;

    if part.status == "pending" && sub.revision_count > 0 {
        tx.commit().await?;
        return Ok((sub, part, event));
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

    tx.commit().await?;

    realtime::notify_submission_changed(ctx, event.pid, &[actor.id], false, false);

    tracing::info!(
        submission_pid = %updated_sub.pid,
        actor_pid = %actor.pid,
        revision_count = updated_sub.revision_count,
        "speaker proposal resubmitted after revision"
    );

    Ok((updated_sub, updated_part, event))
}

/// Speaker owner toggle for `speaker_share_slides` (`API-74`) and `speaker_allow_public_slides` (`P4-F02`).
/// Enforces `BL-06` owner-only isolation (`404` for non-owners, including Admins!).
pub async fn update_owner_slide_sharing(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    speaker_share_slides: Option<bool>,
    speaker_allow_public_slides: Option<bool>,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
    ),
    AppError,
> {
    if speaker_share_slides.is_none() && speaker_allow_public_slides.is_none() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Provide at least one field to update.",
        ));
    }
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
    let next_share = speaker_share_slides.unwrap_or(sub.speaker_share_slides);
    if !next_share && speaker_allow_public_slides == Some(true) {
        return Err(AppError::validation(
            "speaker_allow_public_slides",
            "requires_slide_sharing",
            "Enable slide sharing before allowing public post-event downloads.",
        ));
    }

    let updated_sub = sub
        .into_active_model()
        .set_owner_slide_sharing(
            &tx,
            next_share,
            speaker_allow_public_slides,
            Utc::now().fixed_offset(),
        )
        .await?;

    tx.commit().await?;

    let is_approved = part.status == "approved";
    let affects_public_resources = updated_sub.admin_public_slides_approved;
    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[actor.id],
        is_approved,
        affects_public_resources,
    );
    if is_approved {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventResources,
            event.pid,
            format!("event:{}:resources", event.pid),
            EventAudience::Public,
        );
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        actor_pid = %actor.pid,
        speaker_share_slides = updated_sub.speaker_share_slides,
        speaker_allow_public_slides = updated_sub.speaker_allow_public_slides,
        "speaker slide sharing preference updated"
    );

    Ok((updated_sub, part, event))
}

/// Speaker owner session resources patch (`Finding 27`, `API-129`).
#[derive(Debug, Default)]
pub struct SpeakerResourcesPatch {
    pub recording_url: Option<Option<String>>,
    pub repo_url: Option<Option<String>>,
}

/// Speaker owner update of `recording_url` and/or `repo_url` (`API-129`).
/// Enforces `BL-06` owner-only isolation (`404` for non-owners, including Admins!).
pub async fn update_owner_resources(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    patch: SpeakerResourcesPatch,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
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

    if patch.recording_url.is_none() && patch.repo_url.is_none() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Cần cung cấp ít nhất một trường để cập nhật.",
        ));
    }

    let recording_url = crate::extractors::valid_json::normalize_https_resource_url_patch(
        "recording_url",
        patch.recording_url,
    )?;
    let repo_url = crate::extractors::valid_json::normalize_https_resource_url_patch(
        "repo_url",
        patch.repo_url,
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    // Lock order: events FOR SHARE -> event_participations FOR SHARE -> speaker_submissions FOR UPDATE
    // -> users FOR SHARE.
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
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let owner = users::Model::find_by_ids_for_share(&tx, &[part.user_id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::NotFound)?;
    match owner.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let event_status = event.status_enum()?;
    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            })
        }
        EventStatus::Published | EventStatus::Completed => {}
    }

    if part.participation_type != ParticipationType::Speaker.as_str() || part.status != "approved" {
        return Err(AppError::SubmissionNotApproved);
    }

    if sub.resources_locked_by_admin {
        return Err(AppError::SpeakerResourcesLocked);
    }

    if !policies::can_edit_speaker_session_resources(
        actor,
        part.user_id,
        &part.participation_type,
        &part.status,
        event_status,
        sub.resources_locked_by_admin,
    ) {
        return Err(AppError::Forbidden);
    }

    let updated_sub = sub
        .into_active_model()
        .set_owner_resources(&tx, recording_url, repo_url, Utc::now().fixed_offset())
        .await?;

    tx.commit().await?;

    realtime::notify_submission_changed(ctx, event.pid, &[actor.id], true, true);
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:resources", event.pid),
        EventAudience::Public,
    );

    tracing::info!(
        submission_pid = %updated_sub.pid,
        actor_pid = %actor.pid,
        "speaker session resources updated by owner"
    );

    Ok((updated_sub, part, event))
}
