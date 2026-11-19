//! Speaker proposal submission, author self-management, and admin review workflows
//! (design 6.6, 6.11.3, 8.8, 8.9, 9.7).
//!
//! Lock order:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE`
//! -> `speaker_submission_fallbacks FOR UPDATE` -> `attendee_applications` -> `users FOR SHARE`.
//! The v1.7 attendee fallback (design 2.6.1, 9.13.2) lives in `speaker_submission_fallbacks`: it
//! never consumes capacity and only becomes an attendee row when the speaker submission is
//! rejected (API-41, D4).
//! Self-review prevention: An admin who submitted a proposal cannot approve or reject it (returns 403 `cannot_review_own_submission`).

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction,
    EntityTrait, ExprTrait, IntoActiveModel, JoinType, QueryFilter, QueryOrder, QuerySelect,
    RelationTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::{
        _entities::{
            attendee_applications,
            event_participations::{self, Relation as ParticipationRelation},
            events, speaker_submission_fallbacks, speaker_submission_files,
            speaker_submissions::{self, Relation as SubmissionRelation},
            users,
        },
        attendee_applications::SOURCE_TYPE_SPEAKER_FALLBACK,
        email_notifications::SpeakerReviewDecision,
        event_participations::{ParticipationType, SpeakerParticipationStatus, ACTIVE_STATUSES},
        events::EventStatus,
        speaker_profiles,
        speaker_submission_fallbacks::{IntentStatus, Model as FallbackModel, OutcomeReason},
        speaker_submissions::{
            MAX_DISPLAY_ORDER, MAX_TAGS_COUNT, REVIEW_NOTE_MAX_LENGTH, REVIEW_NOTE_MIN_LENGTH,
            SESSION_ROOM_MAX_LENGTH,
        },
    },
    services::{
        begin_locking_tx, fetch_page, outbox,
        participation::{self, normalize_reason_for_field, TimeFilter},
        waitlist,
    },
    settings::{AppSettings, RegistrationSettings},
};

/// Error field of the attendee fallback reason (API-21/24).
const FALLBACK_REASON_FIELD: &str = "attendee_fallback_reason";

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn sanitize_tags(input: Vec<String>) -> Result<Vec<String>, AppError> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for tag in input {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        let len = trimmed.chars().count();
        if !(2..=50).contains(&len) {
            return Err(AppError::validation(
                "tags",
                "invalid_tag_length",
                "Mỗi thẻ phải có độ dài từ 2 đến 50 ký tự.",
            ));
        }
        if seen.insert(trimmed.to_lowercase()) {
            unique.push(trimmed.to_string());
        }
    }
    if unique.len() > MAX_TAGS_COUNT {
        return Err(AppError::validation(
            "tags",
            "too_many_items",
            "Tối đa 10 thẻ.",
        ));
    }
    Ok(unique)
}

/// New proposal input payload.
#[derive(Debug)]
pub struct NewProposalInput {
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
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

/// Admin schedule & two-party slide-sharing patch payload (`API-73`).
#[derive(Debug, Default)]
pub struct AdminScheduleAndSharingPatch {
    pub session_starts_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_ends_at: Option<Option<chrono::DateTime<Utc>>>,
    pub session_room: Option<Option<String>>,
    pub display_order: Option<i32>,
    pub admin_share_slides_approved: Option<bool>,
}

impl AdminScheduleAndSharingPatch {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.session_starts_at.is_none()
            && self.session_ends_at.is_none()
            && self.session_room.is_none()
            && self.display_order.is_none()
            && self.admin_share_slides_approved.is_none()
    }

    #[must_use]
    pub const fn has_schedule_fields(&self) -> bool {
        self.session_starts_at.is_some()
            || self.session_ends_at.is_some()
            || self.session_room.is_some()
            || self.display_order.is_some()
    }
}

/// Attendee fallback state of a submission after a service call, for the `attendee_fallback`
/// block of the owner/admin views (D6).
#[derive(Debug, Clone, Default)]
pub struct FallbackSnapshot {
    pub fallback: Option<FallbackModel>,
    /// The attendee participation a fallback activation created (`activated` fallbacks only).
    pub activated_participation: Option<event_participations::Model>,
}

/// Fallback rows of `submission_ids` with their activated participation, keyed by submission id,
/// for list/detail rendering of `attendee_fallback` (D6).
///
/// # Errors
/// A database error.
pub async fn load_fallback_view_data(
    db: &impl sea_orm::ConnectionTrait,
    submission_ids: &[i64],
) -> Result<HashMap<i64, (FallbackModel, Option<event_participations::Model>)>, AppError> {
    let fallbacks = FallbackModel::find_map_by_submission_ids(db, submission_ids).await?;
    let participation_ids: Vec<i64> = fallbacks
        .values()
        .filter_map(|f| f.activated_participation_id)
        .collect();
    let activated: HashMap<i64, event_participations::Model> = if participation_ids.is_empty() {
        HashMap::new()
    } else {
        event_participations::Entity::find()
            .filter(event_participations::Column::Id.is_in(participation_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect()
    };
    Ok(fallbacks
        .into_iter()
        .map(|(submission_id, fb)| {
            let part = fb
                .activated_participation_id
                .and_then(|id| activated.get(&id).cloned());
            (submission_id, (fb, part))
        })
        .collect())
}

async fn snapshot_of(
    db: &impl sea_orm::ConnectionTrait,
    fallback: Option<FallbackModel>,
) -> Result<FallbackSnapshot, AppError> {
    let activated_participation = match fallback.as_ref().and_then(|f| f.activated_participation_id)
    {
        Some(id) => event_participations::Entity::find_by_id(id).one(db).await?,
        None => None,
    };
    Ok(FallbackSnapshot {
        fallback,
        activated_participation,
    })
}

fn fallback_reason_not_allowed() -> AppError {
    AppError::validation(
        FALLBACK_REASON_FIELD,
        "not_allowed",
        "Chỉ nhập lý do tham dự dự phòng khi bật tùy chọn đăng ký tham dự dự phòng.",
    )
}

fn non_empty(raw: Option<&str>) -> Option<&str> {
    raw.filter(|r| !r.trim().is_empty())
}

/// Validate the fallback fields of API-21: `requested = true` needs a valid reason, otherwise a
/// non-empty reason is a `400`. Returns the normalized reason when a fallback is requested.
fn validate_submit_fallback(
    requested: Option<bool>,
    reason: Option<&str>,
    settings: &RegistrationSettings,
) -> Result<Option<String>, AppError> {
    if requested.unwrap_or(false) {
        normalize_reason_for_field(reason.unwrap_or_default(), settings, FALLBACK_REASON_FIELD)
            .map(Some)
    } else if non_empty(reason).is_some() {
        Err(fallback_reason_not_allowed())
    } else {
        Ok(None)
    }
}

/// What API-24 does to the fallback row.
#[derive(Debug)]
enum FallbackPatch {
    Unchanged,
    Uncheck,
    /// Request (or keep) the fallback; the reason is already normalized.
    Request(Option<String>),
}

fn parse_edit_fallback(
    requested: Option<bool>,
    reason: Option<&str>,
    settings: &RegistrationSettings,
) -> Result<FallbackPatch, AppError> {
    match requested {
        None => {
            if non_empty(reason).is_some() {
                Err(fallback_reason_not_allowed())
            } else {
                Ok(FallbackPatch::Unchanged)
            }
        }
        Some(false) => {
            if non_empty(reason).is_some() {
                Err(fallback_reason_not_allowed())
            } else {
                Ok(FallbackPatch::Uncheck)
            }
        }
        Some(true) => {
            // A blank reason means "keep" on a row that is already `requested` (D5); the apply
            // step rejects it with 400 when the row is absent or cancelled.
            let normalized = non_empty(reason)
                .map(|r| normalize_reason_for_field(r, settings, FALLBACK_REASON_FIELD))
                .transpose()?;
            Ok(FallbackPatch::Request(normalized))
        }
    }
}

/// `now < coalesce(registration_closes_at, starts_at)`: required to opt in to the fallback.
fn ensure_fallback_window_open(event: &events::Model) -> Result<(), AppError> {
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::RegistrationWindowClosedForFallback);
    }
    Ok(())
}

/// Attendee rows of `(event, user)` must stay below `max_applications_per_event` (D5, D18).
async fn ensure_fallback_quota(
    tx: &DatabaseTransaction,
    event_id: i64,
    user_id: i64,
    settings: &RegistrationSettings,
) -> Result<(), AppError> {
    let attempts =
        event_participations::Model::count_attendee_for_event_user(tx, event_id, user_id).await?;
    if attempts >= settings.max_applications_per_event {
        return Err(AppError::ApplicationLimitReached {
            limit: settings.max_applications_per_event,
        });
    }
    Ok(())
}

async fn insert_fallback(
    tx: &DatabaseTransaction,
    submission_id: i64,
    reason: String,
) -> Result<FallbackModel, AppError> {
    Ok(speaker_submission_fallbacks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        submission_id: Set(submission_id),
        attendee_reason: Set(reason),
        intent_status: Set(IntentStatus::Requested.as_str().to_string()),
        outcome_reason: Set(None),
        activated_participation_id: Set(None),
        requested_at: Set(Utc::now().fixed_offset()),
        resolved_at: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?)
}

/// Leave `requested`: set the intent status, outcome and `resolved_at` together (the CHECKs
/// require the pair), and the activated participation for `activated`.
async fn resolve_fallback(
    tx: &DatabaseTransaction,
    fallback: FallbackModel,
    outcome: OutcomeReason,
    activated_participation_id: Option<i64>,
) -> Result<FallbackModel, AppError> {
    let now = Utc::now().fixed_offset();
    let mut am = fallback.into_active_model();
    am.intent_status = Set(outcome.intent_status().as_str().to_string());
    am.outcome_reason = Set(Some(outcome.as_str().to_string()));
    am.activated_participation_id = Set(activated_participation_id);
    am.resolved_at = Set(Some(now));
    am.updated_at = Set(now);
    Ok(am.update(tx).await?)
}

/// `requested -> <outcome>` for a locked fallback; any other state is left untouched.
async fn resolve_if_requested(
    tx: &DatabaseTransaction,
    fallback: Option<FallbackModel>,
    outcome: OutcomeReason,
) -> Result<Option<FallbackModel>, AppError> {
    match fallback {
        Some(f) if f.intent_status == IntentStatus::Requested.as_str() => {
            Ok(Some(resolve_fallback(tx, f, outcome, None).await?))
        }
        other => Ok(other),
    }
}

/// Increment `events.approved_speaker_count = approved_speaker_count + 1`.
async fn bump_speaker_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    events::Entity::update_many()
        .col_expr(
            events::Column::ApprovedSpeakerCount,
            Expr::col(events::Column::ApprovedSpeakerCount).add(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .exec(tx)
        .await?;
    Ok(())
}

/// Decrement `events.approved_speaker_count = approved_speaker_count - 1` guarded > 0.
async fn drop_speaker_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::ApprovedSpeakerCount,
            Expr::col(events::Column::ApprovedSpeakerCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::ApprovedSpeakerCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "approved_speaker_count underflow on event id {event_id}"
        )));
    }
    Ok(())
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
    let tags = sanitize_tags(input.tags)?;
    let settings = AppSettings::get(ctx)?;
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
    let deadline = event
        .speaker_application_closes_at
        .unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
    }

    // 2. Check active participation under event row lock
    let active_part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(event_participations::Column::Status.is_in(ACTIVE_STATUSES))
        .lock_exclusive()
        .one(&tx)
        .await?;

    if let Some(active) = active_part {
        if active.participation_type == ParticipationType::Attendee.as_str() {
            return Err(AppError::ParticipationConflict {
                participation_type: Some("attendee"),
                registration_id: Some(active.pid),
                submission_id: None,
            });
        }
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

    // 2b. Opt-in checks of the attendee fallback (no event_full check: it never holds a seat).
    if fallback_reason.is_some() {
        ensure_fallback_window_open(&event)?;
        ensure_fallback_quota(&tx, event.id, actor.id, &settings.registration).await?;
    }

    // 3. Atomically insert event_participations and speaker_submissions
    let now = Utc::now().fixed_offset();
    let part_model = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(actor.id),
        participation_type: Set(ParticipationType::Speaker.as_str().to_string()),
        status: Set("pending".to_string()),
        registered_at: Set(now),
        cancelled_at: Set(None),
        ..Default::default()
    };
    let participation = part_model.insert(&tx).await?;

    let sub_model = speaker_submissions::ActiveModel {
        pid: Set(Uuid::new_v4()),
        participation_id: Set(participation.id),
        participation_type: Set(ParticipationType::Speaker.as_str().to_string()),
        topic_title: Set(input.topic_title),
        topic_description: Set(input.topic_description),
        speaker_bio: Set(input.speaker_bio),
        tags: Set(tags),
        estimated_duration_minutes: Set(input.estimated_duration_minutes),
        notes_to_admin: Set(input.notes_to_admin),
        submitted_at: Set(now),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        review_note: Set(None),
        speaker_share_slides: Set(input.speaker_share_slides.unwrap_or(false)),
        ..Default::default()
    };
    let submission = sub_model.insert(&tx).await?;

    let fallback = match fallback_reason {
        Some(reason) => Some(insert_fallback(&tx, submission.id, reason).await?),
        None => None,
    };

    let outbox_id = outbox::insert_speaker_submission_received(&tx, submission.id).await?;

    tx.commit().await?;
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

    let mut am = sub.into_active_model();
    if let Some(title) = patch.topic_title {
        am.topic_title = Set(title);
    }
    if let Some(desc) = patch.topic_description {
        am.topic_description = Set(desc);
    }
    if let Some(bio) = patch.speaker_bio {
        am.speaker_bio = Set(bio);
    }
    if let Some(tags) = patch.tags {
        let cleaned = sanitize_tags(tags)?;
        am.tags = Set(cleaned);
    }
    if let Some(dur) = patch.estimated_duration_minutes {
        am.estimated_duration_minutes = Set(dur);
    }
    if let Some(notes) = patch.notes_to_admin {
        am.notes_to_admin = Set(notes);
    }
    if let Some(share) = patch.speaker_share_slides {
        am.speaker_share_slides = Set(share);
    }
    am.updated_at = Set(Utc::now().fixed_offset());
    let updated_sub = am.update(&tx).await?;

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
        },
    ))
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

async fn lock_submission_for_admin_action(
    tx: &DatabaseTransaction,
    admin: &Actor,
    submission_pid: &str,
) -> Result<LockedAdminSubmission, AppError> {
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
    // -> 4. speaker_submission_fallbacks FOR UPDATE -> 5. users FOR SHARE (id ASC).
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let sub = speaker_submissions::Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let fallback = FallbackModel::find_by_submission_id_for_update(tx, sub.id).await?;

    let user_ids = if admin.id == part.user_id {
        vec![admin.id]
    } else if admin.id < part.user_id {
        vec![admin.id, part.user_id]
    } else {
        vec![part.user_id, admin.id]
    };
    let users_rows = users::Model::find_by_ids_for_share(tx, &user_ids).await?;
    let applicant = users_rows
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = users_rows
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    if admin_row.role()? != crate::authz::Role::Admin
        || admin_row.account_status()? != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }

    // Self-review prevention MUST run before idempotency and state checks.
    if admin.id == part.user_id {
        return Err(AppError::CannotReviewOwnSubmission);
    }
    if !policies::can_review_submission(admin, part.user_id) {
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

/// Revoke an approved speaker submission (`API-93`, `Q42`).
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
    if !policies::can_review_submissions(admin.role) || admin.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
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
    let mut part_am = part.into_active_model();
    part_am.status = Set("revoked".to_string());
    part_am.updated_at = Set(now);
    let updated_part = part_am.update(&tx).await?;

    // 2. Update submission
    let mut sub_am = sub.into_active_model();
    sub_am.reviewed_by = Set(Some(admin.id));
    sub_am.reviewed_at = Set(Some(now));
    sub_am.review_note = Set(Some(review_note));
    sub_am.updated_at = Set(now);
    let updated_sub = sub_am.update(&tx).await?;

    // 3. Decrement speaker counter, clear any legacy requested fallback, and enqueue outbox row
    drop_speaker_counter(&tx, event.id).await?;
    event.approved_speaker_count -= 1;

    let fallback = resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerApproved).await?;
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

/// Request changes on a pending speaker submission (`API-94`: `pending -> revision_requested`).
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
    if !policies::can_review_submissions(admin.role) || admin.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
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

    let mut part_am = part.into_active_model();
    part_am.status = Set("revision_requested".to_string());
    part_am.updated_at = Set(now);
    let updated_part = part_am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    sub_am.reviewed_by = Set(Some(admin.id));
    sub_am.reviewed_at = Set(Some(now));
    sub_am.review_note = Set(Some(review_note));
    sub_am.revision_count = Set(next_revision);
    sub_am.updated_at = Set(now);
    let updated_sub = sub_am.update(&tx).await?;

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

/// API-24 fallback rules (D5). The submission is `pending`, so the row can only be absent,
/// `requested` or `cancelled`.
async fn apply_fallback_patch(
    tx: &DatabaseTransaction,
    event: &events::Model,
    user_id: i64,
    settings: &RegistrationSettings,
    submission_id: i64,
    existing: Option<FallbackModel>,
    patch: FallbackPatch,
) -> Result<Option<FallbackModel>, AppError> {
    let required_reason = |reason: Option<String>| {
        reason.ok_or_else(|| {
            AppError::validation_with_params(
                FALLBACK_REASON_FIELD,
                "required",
                &format!(
                    "Vui lòng nhập lý do tham dự dự phòng ({} đến {} ký tự).",
                    settings.reason_min_length, settings.reason_max_length
                ),
                serde_json::json!({
                    "min": settings.reason_min_length,
                    "max": settings.reason_max_length,
                }),
            )
        })
    };
    match patch {
        FallbackPatch::Unchanged => Ok(existing),
        FallbackPatch::Uncheck => {
            resolve_if_requested(tx, existing, OutcomeReason::UserUnchecked).await
        }
        FallbackPatch::Request(reason) => match existing {
            Some(row) if row.intent_status == IntentStatus::Requested.as_str() => {
                // Keep `requested_at`; a reason update is allowed after the window closed.
                match reason {
                    Some(text) => {
                        let mut am = row.into_active_model();
                        am.attendee_reason = Set(text);
                        am.updated_at = Set(Utc::now().fixed_offset());
                        Ok(Some(am.update(tx).await?))
                    }
                    None => Ok(Some(row)),
                }
            }
            Some(row) if row.intent_status == IntentStatus::Cancelled.as_str() => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                let now = Utc::now().fixed_offset();
                let mut am = row.into_active_model();
                am.intent_status = Set(IntentStatus::Requested.as_str().to_string());
                am.attendee_reason = Set(text);
                am.requested_at = Set(now);
                am.resolved_at = Set(None);
                am.outcome_reason = Set(None);
                am.activated_participation_id = Set(None);
                am.updated_at = Set(now);
                Ok(Some(am.update(tx).await?))
            }
            Some(other) => Ok(Some(other)),
            None => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                Ok(Some(insert_fallback(tx, submission_id, text).await?))
            }
        },
    }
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
        drop_speaker_counter(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
    }

    let mut part_am = part.into_active_model();
    part_am.status = Set("withdrawn".to_string());
    part_am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    part_am.updated_at = Set(Utc::now().fixed_offset());
    let updated_part = part_am.update(&tx).await?;

    let fallback = if was_pending {
        resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerWithdrawn).await?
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

/// Resubmit a `revision_requested` speaker proposal (`API-95`: `revision_requested -> pending`).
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
    let mut part_am = part.into_active_model();
    part_am.status = Set("pending".to_string());
    part_am.updated_at = Set(now);
    let updated_part = part_am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    sub_am.updated_at = Set(now);
    let updated_sub = sub_am.update(&tx).await?;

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

/// Admin approve proposal (API-40).
/// Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE
/// -> speaker_submission_fallbacks FOR UPDATE -> users FOR SHARE.
/// Enforces self-review prevention (admin.id != applicant.id -> 403 cannot_review_own_submission).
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

    // 4. users FOR SHARE (admin and applicant, ordered by ID)
    let user_ids = if admin.id == part.user_id {
        vec![admin.id]
    } else if admin.id < part.user_id {
        vec![admin.id, part.user_id]
    } else {
        vec![part.user_id, admin.id]
    };
    let users_rows = users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let applicant = users_rows
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = users_rows
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    // Invariant check on active admin
    if admin_row.role()? != crate::authz::Role::Admin
        || admin_row.account_status()? != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }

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
    bump_speaker_counter(&tx, event.id).await?;
    event.approved_speaker_count += 1;

    let now = Utc::now().fixed_offset();
    let mut part_am = part.into_active_model();
    part_am.status = Set("approved".to_string());
    part_am.updated_at = Set(now);
    let updated_part = part_am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    sub_am.reviewed_by = Set(Some(admin.id));
    sub_am.reviewed_at = Set(Some(now));
    if let Some(n) = note {
        sub_am.review_note = Set(Some(n));
    }
    sub_am.updated_at = Set(now);
    let updated_sub = sub_am.update(&tx).await?;

    // A speaker slot supersedes the attendee fallback.
    let fallback = resolve_if_requested(&tx, fallback, OutcomeReason::SpeakerApproved).await?;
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

    // 4. users FOR SHARE
    let user_ids = if admin.id == part.user_id {
        vec![admin.id]
    } else if admin.id < part.user_id {
        vec![admin.id, part.user_id]
    } else {
        vec![part.user_id, admin.id]
    };
    let users_rows = users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let applicant = users_rows
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = users_rows
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    if admin_row.role()? != crate::authz::Role::Admin
        || admin_row.account_status()? != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }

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
    let mut part_am = part.into_active_model();
    part_am.status = Set("rejected".to_string());
    part_am.updated_at = Set(now);
    let updated_part = part_am.update(&tx).await?;

    let mut sub_am = sub.into_active_model();
    sub_am.reviewed_by = Set(Some(admin.id));
    sub_am.reviewed_at = Set(Some(now));
    sub_am.review_note = Set(Some(review_note));
    sub_am.updated_at = Set(now);
    let updated_sub = sub_am.update(&tx).await?;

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

/// D4: resolve a `requested` fallback after the speaker row became `rejected`. Checks in the
/// exact D4 order; `registration_closes_at` is deliberately not rechecked (grandfathered, ADR-034).
/// Returns the resolved fallback and the id of the outbox row to enqueue after commit.
#[allow(clippy::too_many_arguments)]
async fn activate_fallback(
    tx: &DatabaseTransaction,
    settings: &RegistrationSettings,
    event: &events::Model,
    applicant: &users::Model,
    locked_rows: &[event_participations::Model],
    rejected_speaker: &event_participations::Model,
    submission: &speaker_submissions::Model,
    fallback: FallbackModel,
) -> Result<(FallbackModel, Option<i64>), AppError> {
    let unavailable_reason = match event.status_enum()? {
        EventStatus::Cancelled | EventStatus::Draft => Some(OutcomeReason::EventCancelled),
        EventStatus::Completed => Some(OutcomeReason::EventCompleted),
        EventStatus::Published => {
            if Utc::now() >= event.starts_at {
                Some(OutcomeReason::EventStarted)
            } else if applicant.account_status()? != AccountStatus::Active {
                Some(OutcomeReason::ApplicantNotActive)
            } else if locked_rows.iter().any(|p| {
                p.id != rejected_speaker.id && ACTIVE_STATUSES.contains(&p.status.as_str())
            }) {
                Some(OutcomeReason::ActiveConflict)
            } else {
                let attendee_rows = locked_rows
                    .iter()
                    .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
                    .count();
                if u64::try_from(attendee_rows).unwrap_or(u64::MAX)
                    >= settings.max_applications_per_event
                {
                    Some(OutcomeReason::ApplicationLimitReached)
                } else {
                    None
                }
            }
        }
    };

    if let Some(reason) = unavailable_reason {
        let fb = resolve_fallback(tx, fallback, reason, None).await?;
        let outbox_id =
            outbox::insert_speaker_fallback_unavailable(tx, fb.id, reason.as_str()).await?;
        return Ok((fb, outbox_id));
    }

    // Case A: a free general seat and nobody ahead on the waiting list -> `pending`.
    // Case B: general capacity full, or the waiting list is not empty -> `waitlisted` (no overtaking).
    let case_a = event.general_registered_count < event.capacity
        && waitlist::eligible_waitlist_count(tx, event.id).await? == 0;
    let now = Utc::now().fixed_offset();
    let status = if case_a {
        crate::models::event_participations::RegistrationStatus::Pending
    } else {
        crate::models::event_participations::RegistrationStatus::Waitlisted
    };
    let participation = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(applicant.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        status: Set(status.as_str().to_string()),
        registered_at: Set(now),
        cancelled_at: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;
    let application = attendee_applications::ActiveModel {
        pid: Set(Uuid::new_v4()),
        participation_id: Set(participation.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        reason: Set(fallback.attendee_reason.clone()),
        submitted_at: Set(now),
        source_type: Set(SOURCE_TYPE_SPEAKER_FALLBACK.to_string()),
        source_speaker_submission_id: Set(Some(submission.id)),
        waitlisted_at: Set(if case_a { None } else { Some(now) }),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        review_note: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;

    let (outcome, outbox_id) = if case_a {
        (
            OutcomeReason::CreatedPending,
            outbox::insert_attendee_application_received(tx, application.id).await?,
        )
    } else {
        (
            OutcomeReason::CreatedWaitlisted,
            outbox::insert_waitlist_joined(tx, application.id, SOURCE_TYPE_SPEAKER_FALLBACK)
                .await?,
        )
    };
    let fb = resolve_fallback(tx, fallback, outcome, Some(participation.id)).await?;
    Ok((fb, outbox_id))
}

/// Fetch applicant's own proposal by PID (API-23).
pub async fn get_mine(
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

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    Ok((sub, part, event))
}

/// `sort` of `GET /me/speaker-submissions` (API-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MySubmissionsSort {
    SubmittedAtAsc,
    #[default]
    SubmittedAtDesc,
    EventStartsAtAsc,
    EventStartsAtDesc,
}

impl MySubmissionsSort {
    /// `submitted_at`, `-submitted_at` (default), `event_starts_at`, or `-event_starts_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` (`invalid_sort`) for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("-submitted_at") => Ok(Self::SubmittedAtDesc),
            Some("submitted_at") => Ok(Self::SubmittedAtAsc),
            Some("event_starts_at") => Ok(Self::EventStartsAtAsc),
            Some("-event_starts_at") => Ok(Self::EventStartsAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Query filter for author's proposal list (API-22).
#[derive(Debug, Default)]
pub struct MySubmissionsFilter {
    pub status: Option<SpeakerParticipationStatus>,
    pub time: TimeFilter,
    pub event_id: Option<Uuid>,
    pub sort: MySubmissionsSort,
}

impl MySubmissionsFilter {
    /// Parse and validate API-22 filters before executing SQL pagination.
    ///
    /// # Errors
    /// `validation_failed` on `status` (`invalid_status`), `time` (`invalid_time`),
    /// `event_id` (`invalid_event_id`), or `sort` (`invalid_sort`).
    pub fn parse(
        status: Option<&str>,
        time: Option<&str>,
        event_id: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = status
            .map(|raw| {
                SpeakerParticipationStatus::from_str(raw).map_err(|_| {
                    AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
                })
            })
            .transpose()?;
        let time = participation::parse_time_filter(time)?;
        let event_id = event_id
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|_| {
                    AppError::validation(
                        "event_id",
                        "invalid_event_id",
                        "Giá trị event_id không hợp lệ.",
                    )
                })
            })
            .transpose()?;
        let sort = MySubmissionsSort::parse(sort)?;
        Ok(Self {
            status,
            time,
            event_id,
            sort,
        })
    }
}

/// List applicant's own proposals (API-22).
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
    filter: MySubmissionsFilter,
    page: &PageParams,
) -> Result<
    PageResponse<(
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
    )>,
    AppError,
> {
    let mut select = speaker_submissions::Entity::find()
        .join(
            JoinType::InnerJoin,
            SubmissionRelation::EventParticipations.def(),
        )
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .filter(
            event_participations::Column::ParticipationType.eq(ParticipationType::Speaker.as_str()),
        )
        .filter(event_participations::Column::UserId.eq(actor.id));

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status.as_str()));
    }
    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }
    let select = participation::apply_event_time_filter(select, filter.time);
    let select = match filter.sort {
        MySubmissionsSort::SubmittedAtAsc => select
            .order_by_asc(speaker_submissions::Column::SubmittedAt)
            .order_by_asc(speaker_submissions::Column::Id),
        MySubmissionsSort::SubmittedAtDesc => select
            .order_by_desc(speaker_submissions::Column::SubmittedAt)
            .order_by_desc(speaker_submissions::Column::Id),
        MySubmissionsSort::EventStartsAtAsc => select
            .order_by_asc(events::Column::StartsAt)
            .order_by_asc(speaker_submissions::Column::Id),
        MySubmissionsSort::EventStartsAtDesc => select
            .order_by_desc(events::Column::StartsAt)
            .order_by_desc(speaker_submissions::Column::Id),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;
    if fetched.page.is_empty() {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: fetched.meta,
        });
    }

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let event_ids: Vec<i64> = participations.iter().map(|p| p.event_id).collect();
    let events_map: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    let parts_map: HashMap<i64, event_participations::Model> =
        participations.into_iter().map(|p| (p.id, p)).collect();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for sub in fetched.page {
        let part = parts_map
            .get(&sub.participation_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("submission without participation".into()))?;
        let event = events_map
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without event".into()))?;
        rows.push((sub, part, event));
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Admin filter for proposal list (API-38).
#[derive(Debug, Default)]
pub struct AdminSubmissionsFilter {
    pub event_id: Option<String>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub q: Option<String>,
}

/// Admin list proposals (API-38).
pub async fn admin_list(
    ctx: &AppContext,
    admin: &Actor,
    filter: AdminSubmissionsFilter,
    page: &PageParams,
) -> Result<
    PageResponse<(
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<speaker_profiles::Model>,
    )>,
    AppError,
> {
    if !admin.is_admin() {
        return Err(AppError::Forbidden);
    }

    let mut select = speaker_submissions::Entity::find().join(
        JoinType::InnerJoin,
        SubmissionRelation::EventParticipations.def(),
    );

    if let Some(q) = filter.q.as_deref() {
        let search_cond = crate::models::speaker_submissions::Model::vn_search_condition(q)?;
        select = select
            .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
            .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
            .filter(search_cond);
    }

    if let Some(event_pid_str) = filter.event_id {
        let event_pid = parse_pid(&event_pid_str)?;
        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(&ctx.db)
            .await?
            .ok_or(AppError::NotFound)?;
        select = select.filter(event_participations::Column::EventId.eq(event.id));
    }

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status));
    }

    let select = match filter.sort.as_deref() {
        None | Some("submitted_at") => select
            .order_by_asc(speaker_submissions::Column::SubmittedAt)
            .order_by_asc(speaker_submissions::Column::Id),
        Some("-submitted_at") => select
            .order_by_desc(speaker_submissions::Column::SubmittedAt)
            .order_by_desc(speaker_submissions::Column::Id),
        Some(_) => return Err(invalid_sort()),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let event_ids: Vec<i64> = participations.iter().map(|p| p.event_id).collect();
    let user_ids: Vec<i64> = participations.iter().map(|p| p.user_id).collect();

    let events_map: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();

    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids.clone()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let profiles_map: HashMap<i64, speaker_profiles::Model> = speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|p| (p.user_id, p))
        .collect();

    let parts_map: HashMap<i64, event_participations::Model> =
        participations.into_iter().map(|p| (p.id, p)).collect();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for sub in fetched.page {
        let part = parts_map
            .get(&sub.participation_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("submission without participation".into()))?;
        let event = events_map
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without event".into()))?;
        let user = users_map
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without user".into()))?;
        let profile = profiles_map.get(&user.id).cloned();
        rows.push((sub, part, event, user, profile));
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Admin get proposal detail (API-39).
pub async fn admin_get(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<speaker_profiles::Model>,
        Option<users::Model>,
    ),
    AppError,
> {
    if !admin.is_admin() {
        return Err(AppError::Forbidden);
    }

    let pid = parse_pid(submission_pid)?;

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let applicant = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let profile = speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;

    let reviewer = if let Some(r_id) = sub.reviewed_by {
        users::Entity::find_by_id(r_id).one(&ctx.db).await?
    } else {
        None
    };

    Ok((sub, part, event, applicant, profile, reviewer))
}

/// Load the current `active` presentation file for a submission, if any.
pub async fn load_active_file(
    ctx: &AppContext,
    submission_id: i64,
) -> Result<Option<crate::models::_entities::speaker_submission_files::Model>, AppError> {
    Ok(
        crate::models::speaker_submission_files::Model::find_active_for_submission(
            &ctx.db,
            submission_id,
        )
        .await?,
    )
}

/// Batch load `active` presentation files keyed by `submission_id`.
pub async fn load_active_files_map(
    ctx: &AppContext,
    submission_ids: &[i64],
) -> Result<HashMap<i64, crate::models::_entities::speaker_submission_files::Model>, AppError> {
    Ok(
        crate::models::speaker_submission_files::Model::find_active_map_for_submissions(
            &ctx.db,
            submission_ids,
        )
        .await?,
    )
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
    let mut am = sub.into_active_model();
    am.speaker_share_slides = Set(speaker_share_slides);
    am.updated_at = Set(Utc::now().fixed_offset());
    let updated_sub = am.update(&tx).await?;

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
        crate::models::speaker_submission_files::Model::find_active_for_submission_for_update(
            &tx, sub.id,
        )
        .await?;

    // 5. users FOR SHARE (admin and applicant, ordered by id ASC)
    let user_ids = if admin.id == part.user_id {
        vec![admin.id]
    } else if admin.id < part.user_id {
        vec![admin.id, part.user_id]
    } else {
        vec![part.user_id, admin.id]
    };
    let users_rows = users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let applicant = users_rows
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = users_rows
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    if admin_row.role()? != crate::authz::Role::Admin
        || admin_row.account_status()? != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }

    // Two-party slide-sharing self-approval block BEFORE status/idempotency checks!
    if patch.admin_share_slides_approved == Some(true)
        && !policies::can_approve_slide_sharing(admin, part.user_id)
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

    let mut am = sub.into_active_model();
    am.session_starts_at = Set(merged_starts.map(|d| d.fixed_offset()));
    am.session_ends_at = Set(merged_ends.map(|d| d.fixed_offset()));
    if let Some(room_opt) = patch.session_room {
        am.session_room = Set(room_opt);
    }
    if let Some(order) = patch.display_order {
        am.display_order = Set(order);
    }
    if let Some(approved) = patch.admin_share_slides_approved {
        am.admin_share_slides_approved = Set(approved);
    }
    am.updated_at = Set(Utc::now().fixed_offset());
    let updated_sub = am.update(&tx).await?;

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
