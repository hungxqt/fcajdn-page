//! Admin speaker proposal review, revocation, revision requests, and schedule/slide-sharing
//! workflows (`API-40`, `API-41`, `API-73`, `API-98`, `API-99`).

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{DatabaseTransaction, EntityTrait, IntoActiveModel, QuerySelect};

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        email_notifications::SpeakerReviewDecision,
        event_participations::{self, ParticipationType},
        events::{self, EventStatus},
        speaker_submission_fallbacks::{IntentStatus, Model as FallbackModel, OutcomeReason},
        speaker_submission_files,
        speaker_submissions::{
            self, ScheduleAndSharingUpdate, MAX_DISPLAY_ORDER, REVIEW_NOTE_MAX_LENGTH,
            REVIEW_NOTE_MIN_LENGTH, SESSION_ROOM_MAX_LENGTH,
        },
        users,
    },
    services::{begin_locking_tx, event_staff, outbox},
    settings::AppSettings,
};

use super::{
    fallback::{activate_fallback, snapshot_of, FallbackSnapshot},
    parse_pid,
};

/// Admin schedule slot, two-party slide-sharing, and post-event resource moderation (`API-73`).
#[derive(Debug, Default)]
pub struct AdminScheduleAndSharingPatch {
    pub session_starts_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_ends_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_room: Option<Option<String>>,
    pub display_order: Option<i32>,
    pub admin_share_slides_approved: Option<bool>,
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
    fallback: Option<FallbackModel>,
    applicant: users::Model,
    admin_row: users::Model,
}

fn validate_review_note(review_note: String, msg: &'static str) -> Result<String, AppError> {
    let trimmed = review_note.trim();
    let note_len = trimmed.chars().count();
    if !(REVIEW_NOTE_MIN_LENGTH..=REVIEW_NOTE_MAX_LENGTH).contains(&note_len) {
        return Err(AppError::validation("review_note", "invalid_length", msg));
    }
    Ok(trimmed.to_string())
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
    // 1. events FOR UPDATE -> 2. event_participations FOR UPDATE -> 3. speaker_submissions FOR UPDATE
    // -> 4. speaker_submission_fallbacks FOR UPDATE -> 4b. event_staff_assignments FOR SHARE -> 5. users FOR SHARE (id ASC).
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let sub = speaker_submissions::Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let fallback = FallbackModel::find_by_submission_id_for_update(tx, sub.id).await?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event.status_enum()?, admin)
            .await?;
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
        fallback,
        applicant,
        admin_row,
    })
}

/// Revoke an approved speaker submission (`API-98`, `Q42`).
///
/// Lock order: `events FOR UPDATE` -> `event_participations FOR UPDATE` ->
/// `speaker_submissions FOR UPDATE` -> `speaker_submission_fallbacks FOR UPDATE` -> `users FOR SHARE`.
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
        FallbackSnapshot,
    ),
    AppError,
> {
    if admin.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let review_note = validate_review_note(review_note, "Lý do thu hồi phải từ 1 đến 1000 ký tự.")?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let LockedAdminSubmission {
        mut event,
        part,
        sub,
        fallback,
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
        let snapshot = snapshot_of(&tx, fallback).await?;
        tx.commit().await?;
        return Ok((sub, part, event, applicant, reviewer, snapshot));
    }

    if part.status != "approved" {
        return Err(AppError::InvalidStateTransition {
            from: part.status,
            to: "revoked".to_string(),
        });
    }

    match event.status_enum()? {
        EventStatus::Draft => {
            return Err(AppError::InvalidStateTransition {
                from: part.status,
                to: "revoked".to_string(),
            });
        }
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

    // 1. Update participation
    let now = Utc::now().fixed_offset();
    let updated_part = part
        .into_active_model()
        .mark_speaker_revoked(&tx, now)
        .await?;

    // 2. Update submission
    let updated_sub = sub
        .into_active_model()
        .record_review(&tx, admin.id, Some(review_note), None, now)
        .await?;

    // 3. Decrement speaker counter, clear any legacy requested fallback, and enqueue outbox row
    events::Model::drop_approved_speaker_count(&tx, event.id).await?;
    event.approved_speaker_count -= 1;

    let fallback =
        FallbackModel::resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerApproved).await?;
    let snapshot = snapshot_of(&tx, fallback).await?;
    let outbox_id = outbox::insert_speaker_submission_revoked(&tx, updated_sub.id).await?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "approved speaker submission revoked"
    );

    Ok((
        updated_sub,
        updated_part,
        event,
        applicant,
        Some(admin_row),
        snapshot,
    ))
}

/// Request changes on a pending speaker submission (`API-99`: `pending -> revision_requested`).
/// Keeps any `requested` attendee fallback row untouched so multi-round revisions continue seamlessly.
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
        FallbackSnapshot,
    ),
    AppError,
> {
    if admin.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let review_note = validate_review_note(
        review_note,
        "Nội dung yêu cầu chỉnh sửa phải từ 1 đến 1000 ký tự.",
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let LockedAdminSubmission {
        event,
        part,
        sub,
        fallback,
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
        .record_review(&tx, admin.id, Some(review_note), Some(next_revision), now)
        .await?;

    let snapshot = snapshot_of(&tx, fallback).await?;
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

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        revision_count = updated_sub.revision_count,
        "speaker submission revision requested"
    );

    Ok((
        updated_sub,
        updated_part,
        event,
        applicant,
        Some(admin_row),
        snapshot,
    ))
}

/// Admin approve proposal (API-40).
/// Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE
/// -> speaker_submission_fallbacks FOR UPDATE -> users FOR SHARE.
/// Enforces self-review prevention (`admin.id == part.user_id -> 403 forbidden`).
/// A requested attendee fallback becomes `superseded_approved` (no attendee row is ever created).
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
        FallbackSnapshot,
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

    // 3b. speaker_submission_fallbacks FOR UPDATE
    let fallback = FallbackModel::find_by_submission_id_for_update(&tx, sub.id).await?;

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
        crate::models::event_tickets::Model::issue_in_tx(&tx, &part).await?;
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        let snapshot = snapshot_of(&tx, fallback).await?;
        tx.commit().await?;
        return Ok((sub, part, event, applicant, reviewer, snapshot));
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

    // Speaker quota check
    if let Some(max) = event.max_speakers {
        if event.approved_speaker_count >= max {
            return Err(AppError::SpeakerQuotaExceeded);
        }
    }

    // Increment approved_speaker_count
    events::Model::bump_approved_speaker_count(&tx, event.id).await?;
    event.approved_speaker_count += 1;

    let now = Utc::now().fixed_offset();
    let updated_part = part
        .into_active_model()
        .mark_speaker_approved(&tx, now)
        .await?;

    let updated_sub = sub
        .into_active_model()
        .record_review(&tx, admin.id, note, None, now)
        .await?;

    // A speaker slot supersedes the attendee fallback.
    let fallback =
        FallbackModel::resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerApproved).await?;
    let snapshot = snapshot_of(&tx, fallback).await?;

    crate::models::event_tickets::Model::issue_in_tx(&tx, &updated_part).await?;

    let outbox_id = outbox::insert_speaker_submission_reviewed(
        &tx,
        updated_sub.id,
        SpeakerReviewDecision::Approved,
    )
    .await?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "speaker proposal approved"
    );

    Ok((
        updated_sub,
        updated_part,
        event,
        applicant,
        Some(admin_row),
        snapshot,
    ))
}

/// Admin reject proposal (API-41) and attendee fallback activation (D4, design 9.13.2).
///
/// Lock order: events FOR UPDATE -> all `(event, user)` participations ORDER BY id FOR UPDATE
/// (includes the speaker row) -> speaker_submissions FOR UPDATE -> speaker_submission_fallbacks
/// FOR UPDATE -> users FOR SHARE -> inserts -> outbox.
///
/// A `requested` fallback is resolved in the same transaction (`unavailable`, Case A `pending`
/// or Case B `waitlisted`); the rejection always commits. Repeating the call on an already
/// rejected submission is a `200` without any fallback work.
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
        FallbackSnapshot,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let note_len = review_note.trim().chars().count();
    if !(REVIEW_NOTE_MIN_LENGTH..=REVIEW_NOTE_MAX_LENGTH).contains(&note_len) {
        return Err(AppError::validation(
            "review_note",
            "invalid_length",
            "Ghi chú đánh giá phải từ 1 đến 1000 ký tự.",
        ));
    }

    let pid = parse_pid(submission_pid)?;
    let settings = AppSettings::get(ctx)?;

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
    let event = events::Entity::find_by_id(part_pre.event_id)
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

    // 3b. speaker_submission_fallbacks FOR UPDATE
    let fallback = FallbackModel::find_by_submission_id_for_update(&tx, sub.id).await?;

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

    // Idempotent 200 if already rejected: no fallback work (it was resolved by the first call).
    if part.status == "rejected" {
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        let snapshot = snapshot_of(&tx, fallback).await?;
        return Ok((sub, part, event, applicant, reviewer, snapshot));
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

    let now = Utc::now().fixed_offset();
    let updated_part = part
        .into_active_model()
        .mark_speaker_rejected(&tx, now)
        .await?;

    let updated_sub = sub
        .into_active_model()
        .record_review(&tx, admin.id, Some(review_note), None, now)
        .await?;

    let (fallback, outbox_id) = match fallback {
        Some(fb) if fb.intent_status == IntentStatus::Requested.as_str() => {
            let (fb, id) = activate_fallback(
                &tx,
                &settings.registration,
                &event,
                &applicant,
                &locked_rows,
                &updated_part,
                &updated_sub,
                fb,
            )
            .await?;
            (Some(fb), id)
        }
        other => {
            let id = outbox::insert_speaker_submission_reviewed(
                &tx,
                updated_sub.id,
                SpeakerReviewDecision::Rejected,
            )
            .await?;
            (other, id)
        }
    };
    let snapshot = snapshot_of(&tx, fallback).await?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        fallback_outcome = snapshot
            .fallback
            .as_ref()
            .and_then(|f| f.outcome_reason.as_deref())
            .unwrap_or("none"),
        "speaker proposal rejected"
    );

    Ok((
        updated_sub,
        updated_part,
        event,
        applicant,
        Some(admin_row),
        snapshot,
    ))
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
        FallbackSnapshot,
        Option<speaker_submission_files::Model>,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    if patch.is_empty() {
        return Err(AppError::validation(
            "body",
            "at_least_one_field_required",
            "Cần cung cấp ít nhất một trường để cập nhật.",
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
    if patch.admin_share_slides_approved == Some(true)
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

    if patch.admin_share_slides_approved == Some(true) && active_file.is_none() {
        return Err(AppError::SlideFileRequired);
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
                    "Thời gian kết thúc phiên phải sau thời gian bắt đầu phiên.",
                ));
            }
            if s < event.starts_at.to_utc() || e > event.ends_at.to_utc() {
                return Err(AppError::validation(
                    "session_starts_at",
                    "outside_event_window",
                    "Khung giờ phiên trình bày phải nằm trong thời gian diễn ra sự kiện.",
                ));
            }
        }
        (Some(_), None) => {
            return Err(AppError::validation(
                "session_ends_at",
                "session_time_pair_required",
                "Cần nhập cả thời gian bắt đầu và kết thúc phiên trình bày.",
            ));
        }
        (None, Some(_)) => {
            return Err(AppError::validation(
                "session_starts_at",
                "session_time_pair_required",
                "Cần nhập cả thời gian bắt đầu và kết thúc phiên trình bày.",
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
                "Tên phòng/khung chương trình phải từ 1 đến 120 ký tự.",
            ));
        }
    }

    if let Some(order) = patch.display_order {
        if !(0..=MAX_DISPLAY_ORDER).contains(&order) {
            return Err(AppError::validation(
                "display_order",
                "out_of_range",
                "Thứ tự hiển thị phải từ 0 đến 10000.",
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
                recording_url,
                repo_url,
                resources_locked_by_admin: patch.resources_locked_by_admin,
            },
            Utc::now().fixed_offset(),
        )
        .await?;

    let reviewer = if let Some(r_id) = updated_sub.reviewed_by {
        users::Entity::find_by_id(r_id).one(&tx).await?
    } else {
        None
    };
    let fallback = FallbackModel::find_by_submission_id(&tx, updated_sub.id).await?;
    let snapshot = snapshot_of(&tx, fallback).await?;

    tx.commit().await?;

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        admin_share_slides_approved = updated_sub.admin_share_slides_approved,
        "speaker submission schedule/sharing updated by admin"
    );

    Ok((
        updated_sub,
        part,
        event,
        applicant,
        reviewer,
        snapshot,
        active_file,
    ))
}
