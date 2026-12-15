//! Admin speaker proposal review, revocation, revision requests, and schedule/slide-sharing
//! workflows (`API-40`, `API-41`, `API-73`, `API-98`, `API-99`).

use std::sync::Arc;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect,
};

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::valid_json::clean_multi_line,
    models::{
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        attendee_applications,
        email_notifications::SpeakerReviewDecision,
        event_participation_restrictions::{self, RestrictionSourceType},
        event_participations::{self, ParticipationType, SpeakerParticipationStatus},
        event_tickets,
        events::{self, EventStatus},
        speaker_submission_files,
        speaker_submissions::{
            self, ScheduleAndSharingUpdate, MAX_DISPLAY_ORDER, REVIEW_NOTE_MAX_LENGTH,
            REVIEW_NOTE_MIN_LENGTH, SESSION_ROOM_MAX_LENGTH,
        },
        users,
    },
    services::{
        analytics::CommunityImpactCache,
        begin_locking_tx, event_staff,
        moderation::{self, ModerationAction, ModerationDomain},
        outbox,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
};

use super::parse_pid;

/// Admin schedule slot, two-party slide-sharing, and post-event resource moderation (`API-73`).
#[derive(Debug, Default)]
pub struct AdminScheduleAndSharingPatch {
    pub session_starts_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_ends_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_room: Option<Option<String>>,
    pub display_order: Option<i32>,
    pub admin_share_slides_approved: Option<bool>,
    pub admin_public_slides_approved: Option<bool>,
    pub recording_url: Option<Option<String>>,
    pub repo_url: Option<Option<String>>,
    pub resources_locked_by_admin: Option<bool>,
}

impl AdminScheduleAndSharingPatch {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.session_starts_at.is_none()
            && self.session_ends_at.is_none()
            && self.session_room.is_none()
            && self.display_order.is_none()
            && self.admin_share_slides_approved.is_none()
            && self.admin_public_slides_approved.is_none()
            && self.recording_url.is_none()
            && self.repo_url.is_none()
            && self.resources_locked_by_admin.is_none()
    }

    #[must_use]
    pub const fn has_schedule_fields(&self) -> bool {
        self.session_starts_at.is_some()
            || self.session_ends_at.is_some()
            || self.session_room.is_some()
            || self.display_order.is_some()
    }
}

struct LockedAdminSubmission {
    event: events::Model,
    part: event_participations::Model,
    sub: speaker_submissions::Model,
    applicant: users::Model,
    admin_row: users::Model,
}

fn validate_review_note(review_note: String, msg: &'static str) -> Result<String, AppError> {
    let cleaned = clean_multi_line(&review_note).map_err(|_| {
        AppError::validation(
            "review_note",
            "contains_nul",
            "The value must not contain a NUL character.",
        )
    })?;
    let note_len = cleaned.chars().count();
    if !(REVIEW_NOTE_MIN_LENGTH..=REVIEW_NOTE_MAX_LENGTH).contains(&note_len) {
        return Err(AppError::validation("review_note", "invalid_length", msg));
    }
    Ok(cleaned)
}

async fn load_admin_and_applicant(
    tx: &DatabaseTransaction,
    admin_id: i64,
    applicant_id: i64,
    staff_role: Option<EventStaffRole>,
) -> Result<(users::Model, users::Model), AppError> {
    let user_ids = if admin_id == applicant_id {
        vec![admin_id]
    } else if admin_id < applicant_id {
        vec![admin_id, applicant_id]
    } else {
        vec![applicant_id, admin_id]
    };
    let users_rows = users::Model::find_by_ids_for_share(tx, &user_ids).await?;
    let applicant = users_rows
        .iter()
        .find(|u| u.id == applicant_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = users_rows
        .iter()
        .find(|u| u.id == admin_id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    let fresh_actor = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if !policies::can_access_event_as_staff(
        &fresh_actor,
        admin_row.email_verified_at.is_some(),
        staff_role,
        EventStaffRole::CoOrganizer,
    ) {
        return Err(AppError::Forbidden);
    }

    Ok((admin_row, applicant))
}

async fn lock_submission_for_admin_action(
    tx: &DatabaseTransaction,
    admin: &Actor,
    submission_pid: &str,
) -> Result<LockedAdminSubmission, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
    let pid = parse_pid(submission_pid)?;
    let sub_pre = speaker_submissions::Model::find_by_pid(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // Strict lock order:
    // 1. events FOR UPDATE -> 2. event_participations FOR UPDATE (all rows for user) ->
    // 3. speaker_submissions FOR UPDATE -> 4. attendee_applications FOR UPDATE ->
    // 4b. event_staff_assignments FOR SHARE -> 5. users FOR SHARE (id ASC).
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let locked_rows =
        event_participations::Model::find_all_for_update(tx, event.id, part_pre.user_id).await?;
    let part = locked_rows
        .iter()
        .find(|p| p.id == part_pre.id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let sub = speaker_submissions::Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    lock_attendee_applications_for_rows(tx, &locked_rows).await?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event.status_enum()?, admin).await?;
    let (admin_row, applicant) =
        load_admin_and_applicant(tx, admin.id, part.user_id, staff_role).await?;

    // Self-review prevention MUST run before idempotency and state checks.
    if admin.id == part.user_id {
        return Err(AppError::CannotReviewOwnSubmission);
    }
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if !policies::can_review_submission_for_event(
        &fresh_admin,
        admin_row.email_verified_at.is_some(),
        staff_role,
        part.user_id,
    ) {
        return Err(AppError::Forbidden);
    }

    Ok(LockedAdminSubmission {
        event,
        part,
        sub,
        applicant,
        admin_row,
    })
}

async fn lock_attendee_applications_for_rows(
    tx: &DatabaseTransaction,
    rows: &[event_participations::Model],
) -> Result<(), AppError> {
    let ids: Vec<i64> = rows
        .iter()
        .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
        .map(|p| p.id)
        .collect();
    if !ids.is_empty() {
        attendee_applications::Entity::find()
            .filter(attendee_applications::Column::ParticipationId.is_in(ids))
            .order_by_asc(attendee_applications::Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?;
    }
    Ok(())
}

/// Update the Admin-only private note on a speaker submission (API-219).
pub async fn admin_update_private_notes(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    private_notes: Option<String>,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    let cleaned = private_notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if cleaned.as_ref().is_some_and(|s| s.chars().count() > 4000) {
        return Err(AppError::validation(
            "private_notes",
            "too_long",
            "The internal note must not exceed 4,000 characters.",
        ));
    }
    let tx = begin_locking_tx(&ctx.db).await?;
    let locked = lock_submission_for_admin_action(&tx, admin, submission_pid).await?;
    if locked.part.participation_type != ParticipationType::Speaker.as_str() {
        return Err(AppError::NotFound);
    }
    let mut active = locked.sub.clone().into_active_model();
    active.private_notes = Set(cleaned);
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active.update(&tx).await?;
    tx.commit().await?;
    realtime::notify_submission_changed(ctx, locked.event.pid, &[], false, false);
    Ok((
        updated,
        locked.part,
        locked.event,
        locked.applicant,
        Some(locked.admin_row),
    ))
}

/// Revoke an approved speaker submission (`API-98`, `Q42`).
///
/// Lock order: `events FOR UPDATE` -> `event_participations FOR UPDATE` ->
/// `speaker_submissions FOR UPDATE` -> `users FOR SHARE`.
/// Self-review check runs before idempotency (`403 cannot_review_own_submission`).
pub async fn admin_revoke(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    review_note: String,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    admin_revoke_with_request_id(ctx, admin, submission_pid, review_note, None).await
}

/// Revoke a speaker proposal (`pending`, `revision_requested`, or `approved` -> `revoked`),
/// releasing `approved_speaker_count` & invalidating tickets only if previously approved,
/// creating a per-(event, user) self-service restriction, and recording full audit metadata.
pub async fn admin_revoke_with_request_id(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    review_note: String,
    request_id: Option<String>,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    if admin.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let review_note = validate_review_note(
        review_note,
        "The revocation reason must be between 1 and 1,000 characters.",
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let LockedAdminSubmission {
        mut event,
        part,
        sub,
        applicant,
        admin_row,
    } = lock_submission_for_admin_action(&tx, admin, submission_pid).await?;

    if part.participation_type != ParticipationType::Speaker.as_str() {
        return Err(AppError::NotFound);
    }

    // Idempotent 200 if already revoked
    if part.status == "revoked" {
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        tx.commit().await?;
        return Ok((sub, part, event, applicant, reviewer));
    }

    let prev_status: SpeakerParticipationStatus = part.status.parse()?;
    if !ModerationAction::Revoke.allows_speaker_source(prev_status) {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "revoked".to_string(),
        });
    }

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();
    let was_approved = prev_status == SpeakerParticipationStatus::Approved;
    if was_approved {
        moderation::ensure_post_approval_moderation_allowed(
            &tx,
            &event,
            part.id,
            now_utc,
            ModerationDomain::Speaker,
        )
        .await?;
    } else {
        moderation::ensure_event_published_for_moderation(&event, ModerationDomain::Speaker)?;
    }

    // 1. Update participation
    let updated_part = event_participations::Model::guarded_transition_speaker(
        &tx,
        part.id,
        prev_status,
        SpeakerParticipationStatus::Revoked,
        now,
    )
    .await?;

    // 2. Release speaker capacity & invalidate tickets when revoking an approved speaker
    let primary_invalidated = if was_approved {
        events::Model::drop_approved_speaker_count(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
        event_tickets::Model::invalidate_for_participations_in_tx(
            &tx,
            &[updated_part.id],
            Some(admin.id),
            Some(&review_note),
            now,
        )
        .await?
            > 0
    } else {
        false
    };

    // 3. Update submission while preserving any prior approval fields
    let updated_sub = sub
        .into_active_model()
        .record_decision(
            &tx,
            admin.id,
            Some(review_note.clone()),
            prev_status.as_str(),
            None,
            now,
        )
        .await?;

    // 4. Close co-speaker invites & invalidate any co-speaker tickets
    let co_invalidated = super::co_speakers::revoke_co_speakers_for_closed_submission(
        &tx,
        event.id,
        updated_sub.id,
        Some(admin.id),
        Some(&review_note),
        now,
    )
    .await?;

    // 5. Create active per-(event, user) self-service restriction & audit record
    event_participation_restrictions::Model::ensure_active_in_tx(
        &tx,
        event.id,
        updated_part.user_id,
        updated_part.id,
        RestrictionSourceType::Speaker,
        &review_note,
        admin.id,
        now,
    )
    .await?;

    AuditModel::record_in_tx(
        &tx,
        admin.id,
        updated_sub.pid,
        AuditPayload::SpeakerRevoked {
            event_pid: event.pid,
            proposal_id: updated_sub.pid,
            applicant_user_id: applicant.pid,
            previous_status: prev_status.as_str(),
            reason: review_note,
            ticket_invalidated: primary_invalidated || co_invalidated > 0,
            request_id,
        },
    )
    .await?;

    let outbox_id = outbox::insert_speaker_submission_revoked(&tx, updated_sub.id).await?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if was_approved {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(applicant.id));
    }
    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[applicant.id],
        was_approved,
        was_approved,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        previous_status = prev_status.as_str(),
        "speaker submission revoked"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
}

/// Request changes on a pending speaker submission (`API-99`: `pending -> revision_requested`).
/// Attendee applications remain independent while speaker changes are requested.
pub async fn admin_request_changes(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    review_note: String,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    if admin.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let review_note = validate_review_note(
        review_note,
        "The change request must be between 1 and 1,000 characters.",
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let LockedAdminSubmission {
        event,
        part,
        sub,
        applicant,
        admin_row,
    } = lock_submission_for_admin_action(&tx, admin, submission_pid).await?;

    if part.participation_type != ParticipationType::Speaker.as_str() {
        return Err(AppError::NotFound);
    }
    if part.status != "pending" {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "revision_requested".to_string(),
        });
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
    if applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    let now = Utc::now().fixed_offset();
    let next_revision = sub
        .revision_count
        .checked_add(1)
        .ok_or_else(|| AppError::Internal("revision_count overflow".to_string()))?;

    let updated_part = part
        .into_active_model()
        .mark_speaker_revision_requested(&tx, now)
        .await?;

    let updated_sub = sub
        .into_active_model()
        .record_decision(
            &tx,
            admin.id,
            Some(review_note),
            "pending",
            Some(next_revision),
            now,
        )
        .await?;

    let outbox_id = outbox::insert_speaker_submission_revision_requested(
        &tx,
        updated_sub.id,
        updated_sub.revision_count,
    )
    .await?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::notify_submission_changed(ctx, event.pid, &[applicant.id], false, false);

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        revision_count = updated_sub.revision_count,
        "speaker submission revision requested"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
}

/// Admin approve proposal (API-40).
/// Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE
/// -> attendee_applications -> users FOR SHARE.
/// Enforces self-review prevention (`admin.id == part.user_id -> 403 forbidden`).
/// Speaker approval cancels any active attendee application for that user and event.
pub async fn admin_approve(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    note: Option<String>,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    admin_approve_with_confirmation(ctx, admin, submission_pid, note, false).await
}

pub async fn admin_approve_with_confirmation(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    note: Option<String>,
    confirm_over_limit: bool,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let pid = parse_pid(submission_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    let sub_pre = speaker_submissions::Model::find_by_pid(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // Lock order:
    // 1. events FOR UPDATE
    let mut event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    // 2. Lock all participation rows for this event/user in ascending id order.
    let locked_rows =
        event_participations::Model::find_all_for_update(&tx, event.id, part_pre.user_id).await?;
    let part = locked_rows
        .iter()
        .find(|p| p.id == part_pre.id)
        .cloned()
        .ok_or(AppError::NotFound)?;

    // 3. speaker_submissions FOR UPDATE
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    lock_attendee_applications_for_rows(&tx, &locked_rows).await?;

    // 3c. event_staff_assignments FOR SHARE
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event.status_enum()?, admin)
            .await?;

    // 4. users FOR SHARE (admin and applicant, ordered by ID)
    let (admin_row, applicant) =
        load_admin_and_applicant(&tx, admin.id, part.user_id, staff_role).await?;

    // CRITICAL: Self-review prevention check BEFORE status/idempotency checks!
    if admin.id == part.user_id {
        return Err(AppError::Forbidden);
    }

    // Idempotent 200 if already approved (ensure durable ticket exists)
    if part.status == "approved" {
        cancel_attendee_for_speaker_approval(&tx, &mut event, &locked_rows, part.user_id).await?;
        crate::models::event_tickets::Model::issue_in_tx(&tx, &part).await?;
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        tx.commit().await?;
        return Ok((sub, part, event, applicant, reviewer));
    }

    if !matches!(part.status.as_str(), "pending" | "revision_requested") {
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
    if event.starts_at <= Utc::now() {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
    }

    if applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    let attendee = locked_rows.iter().find(|p| {
        p.participation_type == ParticipationType::Attendee.as_str()
            && matches!(p.status.as_str(), "pending" | "registered")
    });
    if attendee.is_some_and(|p| p.status == "registered") {
        let checked_in = crate::models::_entities::event_check_ins::Entity::find()
            .filter(crate::models::_entities::event_check_ins::Column::EventId.eq(event.id))
            .filter(crate::models::_entities::event_check_ins::Column::UserId.eq(part.user_id))
            .one(&tx)
            .await?
            .is_some();
        if checked_in {
            return Err(AppError::AttendeeAlreadyCheckedIn);
        }
    }
    let warnings = events::capacity_warnings(
        &event.capacity_counts(),
        if attendee.is_some_and(|p| p.status == "registered") {
            -1
        } else {
            0
        },
        1,
    )
    .codes();
    if !warnings.is_empty() && !confirm_over_limit {
        return Err(AppError::ConfirmationRequired { warnings });
    }

    let attendee_application_cancelled =
        cancel_attendee_for_speaker_approval(&tx, &mut event, &locked_rows, part.user_id).await?;

    // Increment approved_speaker_count
    events::Model::bump_approved_speaker_count(&tx, event.id).await?;
    event.approved_speaker_count += 1;

    let now = Utc::now().fixed_offset();
    let prev_status = part.status.clone();
    let updated_part = part
        .into_active_model()
        .mark_speaker_approved(&tx, now)
        .await?;

    let updated_sub = sub
        .into_active_model()
        .record_approval(&tx, admin.id, note, &prev_status, now)
        .await?;

    crate::models::event_tickets::Model::issue_in_tx(&tx, &updated_part).await?;
    super::co_speakers::activate_accepted_co_speakers_on_approval(
        &tx,
        event.id,
        updated_sub.id,
        now,
    )
    .await?;

    let outbox_id = crate::models::outbox_events::insert_speaker_submission_reviewed_with_transfer(
        &tx,
        updated_sub.id,
        SpeakerReviewDecision::Approved,
        attendee_application_cancelled,
    )
    .await?;

    let topic_outbox_id = if let Some(topic_id) = updated_sub.topic_request_id {
        if let Some(topic) =
            crate::models::community_topic_requests::Model::lock_by_id_for_update(&tx, topic_id)
                .await?
        {
            if matches!(topic.status.as_str(), "open" | "accepted_for_cfp")
                && topic.merged_into_topic_id.is_none()
            {
                let from_status = topic.status.clone();
                let mut topic_am = topic.into_active_model();
                topic_am.status = Set(
                    crate::models::community_topic_requests::TopicRequestStatus::Scheduled
                        .as_str()
                        .to_string(),
                );
                topic_am.target_event_id = Set(Some(event.id));
                topic_am.updated_at = Set(now);
                let updated_topic = sea_orm::ActiveModelTrait::update(topic_am, &tx).await?;
                crate::models::outbox_events::insert_topic_request_status_changed(
                    &tx,
                    updated_topic.id,
                    updated_topic.pid,
                    &from_status,
                    updated_topic.status.as_str(),
                    updated_topic.target_event_id,
                    updated_topic.moderation_note.as_deref(),
                )
                .await?
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let has_topic_update = topic_outbox_id.is_some();
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(id) = topic_outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
        cache.invalidate().await;
    }
    realtime::notify_submission_changed(ctx, event.pid, &[applicant.id], true, false);
    realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(applicant.id));
    if attendee_application_cancelled {
        realtime::notify_registration_changed(ctx, event.pid, &[applicant.id], true, true);
    }
    if has_topic_update {
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            "public:topics",
            EventAudience::Public,
        );
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "speaker proposal approved"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
}

async fn cancel_attendee_for_speaker_approval(
    tx: &sea_orm::DatabaseTransaction,
    event: &mut events::Model,
    rows: &[event_participations::Model],
    user_id: i64,
) -> Result<bool, AppError> {
    use crate::models::event_participations::{
        CancelledBy, RegistrationStatus, CONVERTED_TO_SPEAKER_REASON,
    };
    let Some(attendee) = rows.iter().find(|p| {
        p.user_id == user_id
            && p.participation_type == ParticipationType::Attendee.as_str()
            && matches!(p.status.as_str(), "pending" | "registered")
    }) else {
        return Ok(false);
    };
    let status: RegistrationStatus = attendee.status.parse()?;
    event_participations::Model::guarded_cancel_attendee(
        tx,
        attendee.id,
        status,
        Some(status),
        CancelledBy::System,
        Some(CONVERTED_TO_SPEAKER_REASON.to_string()),
        Utc::now(),
    )
    .await?;
    if status == RegistrationStatus::Registered {
        events::Model::drop_registered_count(tx, event.id).await?;
        event.registered_count -= 1;
    }
    Ok(true)
}

/// Admin reject a speaker proposal (API-41).
///
/// Lock order: events FOR UPDATE -> all `(event, user)` participations ORDER BY id FOR UPDATE
/// (includes the speaker row) -> speaker_submissions FOR UPDATE -> attendee_applications ->
/// users FOR SHARE -> inserts -> outbox.
///
/// Repeating the call on an already rejected submission is an idempotent `200`.
pub async fn admin_reject(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    review_note: String,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    admin_reject_with_request_id(ctx, admin, submission_pid, review_note, None).await
}

/// Reject a speaker proposal (`pending`, `revision_requested`, or `approved` -> `rejected`),
/// releasing capacity & invalidating tickets only if previously approved while keeping future
/// self-service re-applications eligible.
pub async fn admin_reject_with_request_id(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    review_note: String,
    request_id: Option<String>,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let review_note = validate_review_note(
        review_note,
        "The review note must be between 1 and 1,000 characters.",
    )?;

    let pid = parse_pid(submission_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    let sub_pre = speaker_submissions::Model::find_by_pid(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // Lock order:
    // 1. events FOR UPDATE
    let mut event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    // 2. every (event, user) participation FOR UPDATE, ascending id (includes the speaker row)
    let locked_rows =
        event_participations::Model::find_all_for_update(&tx, event.id, part_pre.user_id).await?;
    let part = locked_rows
        .iter()
        .find(|p| p.id == part_pre.id)
        .cloned()
        .ok_or(AppError::NotFound)?;

    // 3. speaker_submissions FOR UPDATE
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    lock_attendee_applications_for_rows(&tx, &locked_rows).await?;

    // 3c. event_staff_assignments FOR SHARE
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event.status_enum()?, admin)
            .await?;

    // 4. users FOR SHARE
    let (admin_row, applicant) =
        load_admin_and_applicant(&tx, admin.id, part.user_id, staff_role).await?;

    // CRITICAL: Self-review prevention check BEFORE status/idempotency checks!
    if admin.id == part.user_id {
        return Err(AppError::Forbidden);
    }

    // Idempotent 200 if already rejected.
    if part.status == "rejected" {
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        tx.commit().await?;
        return Ok((sub, part, event, applicant, reviewer));
    }

    let prev_status: SpeakerParticipationStatus = part.status.parse()?;
    if !ModerationAction::Reject.allows_speaker_source(prev_status) {
        return Err(AppError::SubmissionNotPending {
            status: Some(part.status),
        });
    }

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();
    let was_approved = prev_status == SpeakerParticipationStatus::Approved;
    if was_approved {
        moderation::ensure_post_approval_moderation_allowed(
            &tx,
            &event,
            part.id,
            now_utc,
            ModerationDomain::Speaker,
        )
        .await?;
    } else {
        moderation::ensure_event_published_for_moderation(&event, ModerationDomain::Speaker)?;
    }

    let updated_part = event_participations::Model::guarded_transition_speaker(
        &tx,
        part.id,
        prev_status,
        SpeakerParticipationStatus::Rejected,
        now,
    )
    .await?;

    let primary_invalidated = if was_approved {
        events::Model::drop_approved_speaker_count(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
        event_tickets::Model::invalidate_for_participations_in_tx(
            &tx,
            &[updated_part.id],
            Some(admin.id),
            Some(&review_note),
            now,
        )
        .await?
            > 0
    } else {
        false
    };

    let updated_sub = sub
        .into_active_model()
        .record_decision(
            &tx,
            admin.id,
            Some(review_note.clone()),
            prev_status.as_str(),
            None,
            now,
        )
        .await?;

    let co_invalidated = super::co_speakers::revoke_co_speakers_for_closed_submission(
        &tx,
        event.id,
        updated_sub.id,
        Some(admin.id),
        Some(&review_note),
        now,
    )
    .await?;

    AuditModel::record_in_tx(
        &tx,
        admin.id,
        updated_sub.pid,
        AuditPayload::SpeakerRejected {
            event_pid: event.pid,
            proposal_id: updated_sub.pid,
            applicant_user_id: applicant.pid,
            previous_status: prev_status.as_str(),
            reason: review_note,
            ticket_invalidated: primary_invalidated || co_invalidated > 0,
            request_id,
        },
    )
    .await?;

    // Speaker rejection must never create an attendee application. Attendee applications are
    // submitted independently through the explicit `apply_as_attendee` option.
    let outbox_id = outbox::insert_speaker_submission_reviewed(
        &tx,
        updated_sub.id,
        SpeakerReviewDecision::Rejected,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if was_approved {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(applicant.id));
    }
    realtime::notify_submission_changed(
        ctx,
        event.pid,
        &[applicant.id],
        was_approved,
        was_approved,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "speaker proposal rejected"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
}

/// Admin update of session schedule slot and/or `admin_share_slides_approved` (`API-73`).
///
/// Lock order (`docs/SYSTEM_DESIGN.md` §5.6):
/// `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE`
/// -> `speaker_submission_files FOR UPDATE` -> `users FOR SHARE` (`id ASC`).
pub async fn admin_update_schedule_and_sharing(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
    patch: AdminScheduleAndSharingPatch,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<users::Model>,
        Option<speaker_submission_files::Model>,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    if patch.is_empty() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Provide at least one field to update.",
        ));
    }

    let pid = parse_pid(submission_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    let sub_pre = speaker_submissions::Model::find_by_pid(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part_pre = event_participations::Entity::find_by_id(sub_pre.participation_id)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 1. events FOR UPDATE
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    // 2. event_participations FOR UPDATE
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 3. speaker_submissions FOR UPDATE
    let sub = speaker_submissions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 4. speaker_submission_files FOR UPDATE
    let active_file =
        speaker_submission_files::Model::find_active_for_submission_for_update(&tx, sub.id).await?;

    // 4b. event_staff_assignments FOR SHARE
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event.status_enum()?, admin)
            .await?;

    // 5. users FOR SHARE (admin and applicant, ordered by id ASC)
    let (admin_row, applicant) =
        load_admin_and_applicant(&tx, admin.id, part.user_id, staff_role).await?;
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };

    // Two-party slide-sharing self-approval block BEFORE status/idempotency checks!
    if (patch.admin_share_slides_approved == Some(true)
        || patch.admin_public_slides_approved == Some(true))
        && !policies::can_approve_slide_sharing_for_event(
            &fresh_admin,
            admin_row.email_verified_at.is_some(),
            staff_role,
            part.user_id,
        )
    {
        return Err(AppError::Forbidden);
    }

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "cancelled",
            })
        }
        EventStatus::Completed if patch.has_schedule_fields() => {
            return Err(AppError::EventNotOpenForSpeakerApplications {
                reason: "completed",
            })
        }
        EventStatus::Published | EventStatus::Completed => {}
    }

    if part.participation_type != ParticipationType::Speaker.as_str() || part.status != "approved" {
        return Err(AppError::SubmissionNotApproved);
    }

    if (patch.admin_share_slides_approved == Some(true)
        || patch.admin_public_slides_approved == Some(true))
        && active_file.is_none()
    {
        return Err(AppError::SlideFileRequired);
    }

    let effective_admin_share = patch
        .admin_share_slides_approved
        .unwrap_or(sub.admin_share_slides_approved);
    if patch.admin_public_slides_approved == Some(true) && !effective_admin_share {
        return Err(AppError::validation(
            "admin_public_slides_approved",
            "requires_admin_share_approval",
            "Approve attendee slide sharing before allowing public post-event downloads.",
        ));
    }

    let merged_starts = match patch.session_starts_at {
        Some(v) => v,
        None => sub.session_starts_at.map(|d| d.to_utc()),
    };
    let merged_ends = match patch.session_ends_at {
        Some(v) => v,
        None => sub.session_ends_at.map(|d| d.to_utc()),
    };

    match (merged_starts, merged_ends) {
        (Some(s), Some(e)) => {
            if s >= e {
                return Err(AppError::validation(
                    "session_ends_at",
                    "end_before_start",
                    "The session end time must be after the session start time.",
                ));
            }
            if s < event.starts_at.to_utc() || e > event.ends_at.to_utc() {
                return Err(AppError::validation(
                    "session_starts_at",
                    "outside_event_window",
                    "The presentation session must fit within the event schedule.",
                ));
            }
        }
        (Some(_), None) => {
            return Err(AppError::validation(
                "session_ends_at",
                "session_time_pair_required",
                "Provide both the presentation session start and end times.",
            ));
        }
        (None, Some(_)) => {
            return Err(AppError::validation(
                "session_starts_at",
                "session_time_pair_required",
                "Provide both the presentation session start and end times.",
            ));
        }
        (None, None) => {}
    }

    if let Some(Some(ref room)) = patch.session_room {
        let len = room.chars().count();
        if len == 0 || len > SESSION_ROOM_MAX_LENGTH {
            return Err(AppError::validation(
                "session_room",
                if len == 0 { "blank" } else { "too_long" },
                "The room or track name must be between 1 and 120 characters.",
            ));
        }
    }

    if let Some(order) = patch.display_order {
        if !(0..=MAX_DISPLAY_ORDER).contains(&order) {
            return Err(AppError::validation(
                "display_order",
                "out_of_range",
                "The display order must be between 0 and 10,000.",
            ));
        }
    }

    let recording_url = crate::extractors::valid_json::normalize_https_resource_url_patch(
        "recording_url",
        patch.recording_url,
    )?;
    let repo_url = crate::extractors::valid_json::normalize_https_resource_url_patch(
        "repo_url",
        patch.repo_url,
    )?;

    let prev_public_approved = sub.admin_public_slides_approved;
    let public_flag_requested = patch.admin_public_slides_approved.is_some();

    let updated_sub = sub
        .into_active_model()
        .apply_schedule_and_sharing(
            &tx,
            ScheduleAndSharingUpdate {
                session_starts_at: merged_starts.map(|d| d.fixed_offset()),
                session_ends_at: merged_ends.map(|d| d.fixed_offset()),
                session_room: patch.session_room,
                display_order: patch.display_order,
                admin_share_slides_approved: patch.admin_share_slides_approved,
                admin_public_slides_approved: patch.admin_public_slides_approved,
                recording_url,
                repo_url,
                resources_locked_by_admin: patch.resources_locked_by_admin,
            },
            Utc::now().fixed_offset(),
        )
        .await?;

    let audit_written =
        public_flag_requested || updated_sub.admin_public_slides_approved != prev_public_approved;
    if audit_written {
        AuditModel::record_in_tx(
            &tx,
            admin.id,
            updated_sub.pid,
            AuditPayload::SlidePublicAccessUpdated {
                submission_pid: updated_sub.pid,
                event_id: event.pid,
                admin_share_slides_approved: updated_sub.admin_share_slides_approved,
                admin_public_slides_approved: updated_sub.admin_public_slides_approved,
            },
        )
        .await?;
    }

    let reviewer = if let Some(r_id) = updated_sub.reviewed_by {
        users::Entity::find_by_id(r_id).one(&tx).await?
    } else {
        None
    };
    tx.commit().await?;

    crate::services::resources::invalidate_facets_cache(ctx).await;
    realtime::notify_submission_changed(ctx, event.pid, &[applicant.id], true, true);
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:resources", event.pid),
        EventAudience::Public,
    );
    if audit_written {
        realtime::notify_audit_logged(ctx);
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        admin_share_slides_approved = updated_sub.admin_share_slides_approved,
        "speaker submission schedule/sharing updated by admin"
    );

    Ok((updated_sub, part, event, applicant, reviewer, active_file))
}
