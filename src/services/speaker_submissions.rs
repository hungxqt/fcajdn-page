//! Speaker proposal submission, author self-management, and admin review workflows
//! (design 6.6, 6.11.3, 8.8, 8.9, 9.7).
//!
//! Lock order:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE` -> `users FOR SHARE`.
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
            event_participations::{self, Relation as ParticipationRelation},
            events,
            speaker_submissions::{self, Relation as SubmissionRelation},
            users,
        },
        event_participations::{ParticipationType, SpeakerParticipationStatus},
        events::EventStatus,
        speaker_profiles,
        speaker_submissions::{MAX_TAGS_COUNT, REVIEW_NOTE_MAX_LENGTH, REVIEW_NOTE_MIN_LENGTH},
    },
    services::{
        begin_locking_tx, fetch_page,
        participation::{self, TimeFilter},
    },
};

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

/// Submit a speaker proposal for a published event (API-21).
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
    ),
    AppError,
> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let pid = parse_pid(event_pid)?;
    let tags = sanitize_tags(input.tags)?;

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
        .filter(event_participations::Column::Status.is_in(["registered", "pending", "approved"]))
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
        ..Default::default()
    };
    let submission = sub_model.insert(&tx).await?;

    tx.commit().await?;

    tracing::info!(
        submission_pid = %submission.pid,
        event_pid = %event.pid,
        actor_pid = %actor.pid,
        "speaker proposal submitted"
    );

    Ok((submission, participation, event))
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

    if part.status != "pending" {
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
    if !event.speaker_applications_enabled {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "disabled" });
    }
    let deadline = event
        .speaker_application_closes_at
        .unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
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
    am.updated_at = Set(Utc::now().fixed_offset());
    let updated_sub = am.update(&tx).await?;

    tx.commit().await?;

    tracing::info!(submission_pid = %updated_sub.pid, "speaker proposal edited");
    Ok((updated_sub, part, event))
}

/// Withdraw a proposal by its applicant (API-25). Allowed if pending or approved before event start.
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

    if part.status == "rejected" {
        return Err(AppError::SubmissionNotPending {
            status: Some("rejected".to_string()),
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

    if part.status == "approved" {
        drop_speaker_counter(&tx, event.id).await?;
        event.approved_speaker_count -= 1;
    }

    let mut part_am = part.into_active_model();
    part_am.status = Set("withdrawn".to_string());
    part_am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    part_am.updated_at = Set(Utc::now().fixed_offset());
    let updated_part = part_am.update(&tx).await?;

    tx.commit().await?;

    tracing::info!(
        submission_pid = %sub.pid,
        actor_pid = %actor.pid,
        "speaker proposal withdrawn"
    );

    Ok((sub, updated_part, event))
}

/// Admin approve proposal (API-40).
/// Lock order: events FOR UPDATE -> event_participations FOR UPDATE -> speaker_submissions FOR UPDATE -> users FOR SHARE.
/// Enforces self-review prevention (admin.id != applicant.id -> 403 cannot_review_own_submission).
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

    // Idempotent 200 if already approved
    if part.status == "approved" {
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        return Ok((sub, part, event, applicant, reviewer));
    }

    if part.status != "pending" {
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

    tx.commit().await?;

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "speaker proposal approved"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
}

/// Admin reject proposal (API-41).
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
    let note_len = review_note.trim().chars().count();
    if !(REVIEW_NOTE_MIN_LENGTH..=REVIEW_NOTE_MAX_LENGTH).contains(&note_len) {
        return Err(AppError::validation(
            "review_note",
            "invalid_length",
            "Ghi chú đánh giá phải từ 1 đến 1000 ký tự.",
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

    // Lock order:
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

    // Idempotent 200 if already rejected
    if part.status == "rejected" {
        let reviewer = if let Some(r_id) = sub.reviewed_by {
            users::Entity::find_by_id(r_id).one(&tx).await?
        } else {
            None
        };
        return Ok((sub, part, event, applicant, reviewer));
    }

    if part.status != "pending" {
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

    tx.commit().await?;

    tracing::info!(
        submission_pid = %updated_sub.pid,
        admin_pid = %admin.pid,
        "speaker proposal rejected"
    );

    Ok((updated_sub, updated_part, event, applicant, Some(admin_row)))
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
