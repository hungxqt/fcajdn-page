//! Post-event feedback & speaker session ratings service (`API-78..83`, Plan 5).
//!
//! Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):
//! `events FOR SHARE` -> `event_participations FOR SHARE` (ascending `id`) ->
//! `speaker_submissions FOR SHARE` -> `users FOR SHARE` (`actor.id`) ->
//! `event_feedbacks` / `speaker_session_feedbacks` leaf upsert.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, FixedOffset, Utc};
use loco_rs::{
    app::AppContext, controller::views::pagination::PagerMeta, model::query::PageResponse,
};
use sea_orm::{
    sea_query::{LockType, NullOrdering},
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, Order, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole},
    errors::AppError,
    extractors::valid_json::clean_multi_line,
    models::{
        _entities::{event_participations, speaker_submissions, users},
        event_feedbacks::{self, AdminEventFeedbackRow, RatingAggregate},
        events::{self, EventStatus},
        speaker_session_feedbacks::{self, AdminSessionFeedbackRow, AnonymizedSpeakerCommentRow},
    },
    services::{begin_locking_tx, event_staff},
    settings::{AppSettings, FeedbackSettings},
};

/// Default page size for `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
pub const ADMIN_FEEDBACK_DEFAULT_PAGE_SIZE: u64 = 20;

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn validate_rating(field: &'static str, rating: i64) -> Result<i16, AppError> {
    if !(1..=5).contains(&rating) {
        return Err(AppError::validation_with_params(
            field,
            "out_of_range",
            "The rating must be between 1 and 5 stars.",
            json!({ "min": 1, "max": 5 }),
        ));
    }
    i16::try_from(rating).map_err(|_| {
        AppError::validation_with_params(
            field,
            "out_of_range",
            "The rating must be between 1 and 5 stars.",
            json!({ "min": 1, "max": 5 }),
        )
    })
}

fn normalize_optional_comment(
    raw: Option<&str>,
    max_length: usize,
) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let cleaned = clean_multi_line(text).map_err(|_| {
        AppError::validation(
            "comment",
            "contains_nul",
            "The comment must not contain a NUL character.",
        )
    })?;
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.chars().count() > max_length {
        return Err(AppError::validation_with_params(
            "comment",
            "length",
            &format!("The comment must not exceed {max_length} characters."),
            json!({ "max": max_length }),
        ));
    }
    Ok(Some(cleaned))
}

fn feedback_closes_at(
    ends_at: DateTime<FixedOffset>,
    settings: &FeedbackSettings,
) -> DateTime<FixedOffset> {
    ends_at + Duration::days(settings.window_days)
}

/// Cutover-safe & unscanned-event-safe check-in gate (`require_check_in_when_tracked`):
/// returns `true` when check-in IS required AND the attendee did NOT check in (i.e. event operated
/// ≥1 check-in, attendee's registration had a ticket issued, and `(event_id, user_id)` has no
/// `event_check_ins` row).
async fn is_blocked_by_check_in_gate<C: ConnectionTrait>(
    db: &C,
    settings: &FeedbackSettings,
    event_id: i64,
    participation_id: i64,
    user_id: i64,
) -> Result<bool, AppError> {
    if !settings.require_check_in_when_tracked {
        return Ok(false);
    }
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT (
                EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = $1)
                AND EXISTS (SELECT 1 FROM event_tickets et WHERE et.participation_id = $2)
                AND NOT EXISTS (
                    SELECT 1 FROM event_check_ins ci
                     WHERE ci.event_id = $1 AND ci.user_id = $3
                )
              ) AS blocked",
            [event_id.into(), participation_id.into(), user_id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("check-in gate query returned no row".into()))?;
    Ok(row.try_get("", "blocked")?)
}

/// Caller's feedback window & saved state for `GET /api/v1/events/{event_id}/my-feedback` (`API-78`).
#[derive(Debug, Clone)]
pub struct MyEventFeedbackState {
    pub event_pid: Uuid,
    pub can_submit: bool,
    pub unavailable_reason: Option<&'static str>,
    pub opens_at: DateTime<FixedOffset>,
    pub closes_at: DateTime<FixedOffset>,
    pub event_feedback: Option<event_feedbacks::Model>,
    pub session_feedbacks: BTreeMap<Uuid, speaker_session_feedbacks::Model>,
}

/// `GET /api/v1/events/{event_id}/my-feedback` (`API-78`).
///
/// # Errors
/// Returns `AccountSuspended`, `NotFound` (`draft` or missing event), or DB errors.
pub async fn get_my_event_feedback_state(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
) -> Result<MyEventFeedbackState, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    let settings = AppSettings::get(ctx)?;
    let event_pid = parse_pid(event_pid_str)?;

    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let opens_at = event.ends_at;
    let closes_at = feedback_closes_at(opens_at, &settings.feedback);
    let now = Utc::now();

    let attendee_part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .filter(event_participations::Column::Status.eq("registered"))
        .one(&ctx.db)
        .await?;

    let event_feedback =
        event_feedbacks::Model::find_by_event_and_user(&ctx.db, event.id, actor.id).await?;
    let session_rows =
        speaker_session_feedbacks::Model::find_by_event_and_user(&ctx.db, event.id, actor.id)
            .await?;
    let session_feedbacks: BTreeMap<Uuid, speaker_session_feedbacks::Model> =
        session_rows.into_iter().collect();

    let (can_submit, unavailable_reason) = if event_status == EventStatus::Cancelled {
        (false, Some("event_cancelled"))
    } else if now < opens_at.to_utc() {
        (false, Some("event_not_ended"))
    } else if now >= closes_at.to_utc() {
        (false, Some("window_closed"))
    } else if let Some(ref part) = attendee_part {
        if is_blocked_by_check_in_gate(&ctx.db, &settings.feedback, event.id, part.id, actor.id)
            .await?
        {
            (false, Some("attendance_required_for_feedback"))
        } else if policies::can_submit_event_feedback(
            actor,
            event_status,
            now,
            opens_at.to_utc(),
            closes_at.to_utc(),
            Some(("attendee", "registered")),
        ) {
            (true, None)
        } else {
            (false, Some("feedback_ineligible"))
        }
    } else {
        (false, Some("feedback_ineligible"))
    };

    Ok(MyEventFeedbackState {
        event_pid: event.pid,
        can_submit,
        unavailable_reason,
        opens_at,
        closes_at,
        event_feedback,
        session_feedbacks,
    })
}

/// `PUT /api/v1/events/{event_id}/my-feedback` (`API-79`).
///
/// Returns `(model, inserted)` (`inserted == true` -> `201 Created`, `false` -> `200 OK`).
///
/// # Errors
/// Returns `ValidationFailed`, `NotFound`, `FeedbackUnavailable`, `FeedbackWindowClosed`,
/// `FeedbackIneligible`, `AttendanceRequiredForFeedback`, `AccountSuspended`, or DB errors.
pub async fn upsert_event_feedback(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    overall_rating: i64,
    comment: Option<&str>,
) -> Result<(event_feedbacks::Model, bool), AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    let settings = AppSettings::get(ctx)?;
    let rating = validate_rating("overall_rating", overall_rating)?;
    let cleaned_comment =
        normalize_optional_comment(comment, settings.feedback.event_comment_max_length)?;
    let event_pid = parse_pid(event_pid_str)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. Lock `events FOR SHARE`.
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    if event_status == EventStatus::Cancelled {
        return Err(AppError::FeedbackUnavailable {
            reason: "event_cancelled",
        });
    }

    let now = Utc::now();
    let closes_at = feedback_closes_at(event.ends_at, &settings.feedback);
    if now < event.ends_at.to_utc() {
        return Err(AppError::FeedbackUnavailable {
            reason: "event_not_ended",
        });
    }
    if now >= closes_at.to_utc() {
        return Err(AppError::FeedbackWindowClosed);
    }

    // 2. Lock caller's `(event.id, actor.id)` `attendee/registered` participation `FOR SHARE`.
    let attendee_part = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .filter(event_participations::Column::Status.eq("registered"))
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::FeedbackIneligible)?;

    // 3. Lock `users (actor.id) FOR SHARE` and re-verify active account status.
    let user_row = users::Entity::find_by_id(actor.id)
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let fresh_actor = user_row.to_actor()?;
    if fresh_actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }

    if !policies::can_submit_event_feedback(
        &fresh_actor,
        event_status,
        now,
        event.ends_at.to_utc(),
        closes_at.to_utc(),
        Some((
            attendee_part.participation_type.as_str(),
            attendee_part.status.as_str(),
        )),
    ) {
        return Err(AppError::FeedbackIneligible);
    }

    // 4. Optional tracked check-in gate.
    if is_blocked_by_check_in_gate(
        &tx,
        &settings.feedback,
        event.id,
        attendee_part.id,
        actor.id,
    )
    .await?
    {
        return Err(AppError::AttendanceRequiredForFeedback);
    }

    // 5. Leaf conflict-safe upsert.
    let (saved, inserted) = event_feedbacks::Model::upsert_in_tx(
        &tx,
        event.id,
        attendee_part.id,
        actor.id,
        rating,
        cleaned_comment.as_deref(),
    )
    .await?;

    tx.commit().await?;
    Ok((saved, inserted))
}

/// `PUT /api/v1/events/{event_id}/program/{submission_id}/my-feedback` (`API-80`).
///
/// Returns `(model, submission_pid, inserted)` (`inserted == true` -> `201`, `false` -> `200`).
///
/// # Errors
/// Returns `ValidationFailed`, `NotFound`, `FeedbackUnavailable`, `FeedbackWindowClosed`,
/// `CannotRateOwnSession`, `FeedbackIneligible`, `AttendanceRequiredForFeedback`,
/// `AccountSuspended`, or DB errors.
pub async fn upsert_session_feedback(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    submission_pid_str: &str,
    rating: i64,
    comment: Option<&str>,
) -> Result<(speaker_session_feedbacks::Model, Uuid, bool), AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    let settings = AppSettings::get(ctx)?;
    let valid_rating = validate_rating("rating", rating)?;
    let cleaned_comment =
        normalize_optional_comment(comment, settings.feedback.session_comment_max_length)?;
    let event_pid = parse_pid(event_pid_str)?;
    let submission_pid = parse_pid(submission_pid_str)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. Lock `events FOR SHARE`.
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    // Pre-discover submission & caller participation IDs before taking `event_participations` locks
    // in strict ascending `id` order (§5.6).
    let sub_pre = speaker_submissions::Entity::find()
        .filter(speaker_submissions::Column::Pid.eq(submission_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let caller_part_pre = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .filter(event_participations::Column::Status.eq("registered"))
        .one(&tx)
        .await?;

    // 2. Lock `event_participations FOR SHARE` in ascending `id` order.
    let mut part_ids = vec![sub_pre.participation_id];
    if let Some(ref cp) = caller_part_pre {
        part_ids.push(cp.id);
    }
    part_ids.sort_unstable();
    part_ids.dedup();

    let locked_parts = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .order_by_asc(event_participations::Column::Id)
        .lock(LockType::Share)
        .all(&tx)
        .await?;

    // 3. Lock `speaker_submissions FOR SHARE`.
    let submission = speaker_submissions::Entity::find_by_id(sub_pre.id)
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 4. Lock `users (actor.id) FOR SHARE`.
    let user_row = users::Entity::find_by_id(actor.id)
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let fresh_actor = user_row.to_actor()?;
    if fresh_actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }

    // Validate target talk belongs to `event.id` and is `speaker/approved` (`404` otherwise).
    let speaker_part = locked_parts
        .iter()
        .find(|p| p.id == submission.participation_id)
        .ok_or(AppError::NotFound)?;
    if speaker_part.event_id != event.id
        || speaker_part.participation_type != "speaker"
        || speaker_part.status != "approved"
    {
        return Err(AppError::NotFound);
    }

    // Validate event status & open window.
    if event_status == EventStatus::Cancelled {
        return Err(AppError::FeedbackUnavailable {
            reason: "event_cancelled",
        });
    }
    let now = Utc::now();
    let closes_at = feedback_closes_at(event.ends_at, &settings.feedback);
    if now < event.ends_at.to_utc() {
        return Err(AppError::FeedbackUnavailable {
            reason: "event_not_ended",
        });
    }
    if now >= closes_at.to_utc() {
        return Err(AppError::FeedbackWindowClosed);
    }

    // Self-rating guard runs before attendee-seat check so a speaker (primary or accepted
    // co-speaker) trying to rate their own talk always receives `403 cannot_rate_own_session`.
    if speaker_part.user_id == fresh_actor.id {
        return Err(AppError::CannotRateOwnSession);
    }
    let is_co_speaker = crate::models::_entities::speaker_submission_co_speakers::Entity::find()
        .filter(
            crate::models::_entities::speaker_submission_co_speakers::Column::SubmissionId
                .eq(submission.id),
        )
        .filter(
            crate::models::_entities::speaker_submission_co_speakers::Column::UserId
                .eq(fresh_actor.id),
        )
        .filter(
            crate::models::_entities::speaker_submission_co_speakers::Column::Status.eq("accepted"),
        )
        .one(&tx)
        .await?
        .is_some();
    if is_co_speaker {
        return Err(AppError::CannotRateOwnSession);
    }

    let attendee_part = caller_part_pre
        .and_then(|cp| locked_parts.iter().find(|p| p.id == cp.id))
        .filter(|p| p.participation_type == "attendee" && p.status == "registered")
        .ok_or(AppError::FeedbackIneligible)?;

    if !policies::can_submit_session_feedback(
        &fresh_actor,
        event.id,
        event_status,
        now,
        event.ends_at.to_utc(),
        closes_at.to_utc(),
        Some((
            attendee_part.participation_type.as_str(),
            attendee_part.status.as_str(),
        )),
        speaker_part.event_id,
        speaker_part.status.as_str(),
        speaker_part.user_id,
    ) {
        return Err(AppError::FeedbackIneligible);
    }

    if is_blocked_by_check_in_gate(
        &tx,
        &settings.feedback,
        event.id,
        attendee_part.id,
        actor.id,
    )
    .await?
    {
        return Err(AppError::AttendanceRequiredForFeedback);
    }

    let (saved, inserted) = speaker_session_feedbacks::Model::upsert_in_tx(
        &tx,
        event.id,
        submission.id,
        attendee_part.id,
        actor.id,
        valid_rating,
        cleaned_comment.as_deref(),
    )
    .await?;

    tx.commit().await?;
    Ok((saved, submission.pid, inserted))
}

/// Strictly anonymized speaker feedback summary (`API-81`, `BL-06`).
#[derive(Debug, Clone)]
pub struct SpeakerOwnFeedbackSummary {
    pub submission_pid: Uuid,
    pub available: bool,
    pub aggregate: RatingAggregate,
    pub comments_visible: bool,
    pub comments: Vec<AnonymizedSpeakerCommentRow>,
}

/// `GET /api/v1/me/speaker-submissions/{id}/feedback-summary` (`API-81`, `BL-06` owner-only).
///
/// Non-owners — **including active Admins** — receive `404 NotFound`.
///
/// # Errors
/// Returns `AccountSuspended`, `NotFound`, or DB errors.
pub async fn get_speaker_own_feedback_summary(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid_str: &str,
) -> Result<SpeakerOwnFeedbackSummary, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AccountSuspended);
    }
    let settings = AppSettings::get(ctx)?;
    let submission_pid = parse_pid(submission_pid_str)?;

    let (submission, part_opt) = speaker_submissions::Entity::find()
        .filter(speaker_submissions::Column::Pid.eq(submission_pid))
        .find_also_related(event_participations::Entity)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = part_opt.ok_or(AppError::NotFound)?;

    // BL-06 strict owner-only check (`404` for non-owners including Admins!).
    if !policies::can_view_own_participation(actor.id, part.user_id)
        || part.participation_type != "speaker"
    {
        return Err(AppError::NotFound);
    }

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let now = Utc::now();
    if part.status != "approved"
        || event_status == EventStatus::Cancelled
        || now < event.ends_at.to_utc()
    {
        return Ok(SpeakerOwnFeedbackSummary {
            submission_pid: submission.pid,
            available: false,
            aggregate: RatingAggregate::default(),
            comments_visible: false,
            comments: Vec::new(),
        });
    }

    let aggregate =
        speaker_session_feedbacks::Model::aggregate_for_submission(&ctx.db, submission.id).await?;
    let threshold = settings.feedback.min_responses_for_speaker_comments;
    let comments_visible = aggregate.rating_count >= threshold;
    let comments = if comments_visible {
        speaker_session_feedbacks::Model::anonymized_comments_for_submission(&ctx.db, submission.id)
            .await?
    } else {
        Vec::new()
    };

    Ok(SpeakerOwnFeedbackSummary {
        submission_pid: submission.pid,
        available: true,
        aggregate,
        comments_visible,
        comments,
    })
}

/// Per-session breakdown item in `API-82`.
#[derive(Debug, Clone)]
pub struct AdminSessionFeedbackStats {
    pub submission_pid: Uuid,
    pub topic_title: String,
    pub speaker_name: String,
    pub rating_count: i64,
    pub average_rating: Option<f64>,
}

/// Full summary returned by `GET /api/v1/admin/events/{event_id}/feedback-summary` (`API-82`).
#[derive(Debug, Clone)]
pub struct AdminEventFeedbackSummary {
    pub event_pid: Uuid,
    pub registered_attendee_count: i32,
    pub overall: RatingAggregate,
    pub sessions: Vec<AdminSessionFeedbackStats>,
}

/// `GET /api/v1/admin/events/{event_id}/feedback-summary` (`API-82`).
///
/// # Errors
/// Returns `Forbidden`, `NotFound`, or DB errors.
pub async fn admin_event_feedback_summary(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
) -> Result<AdminEventFeedbackSummary, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let event_pid = parse_pid(event_pid_str)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let _ = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    let overall = event_feedbacks::Model::aggregate_for_event(&ctx.db, event.id).await?;

    // Load all approved speaker submissions on `event.id` in deterministic agenda order.
    let approved_subs = speaker_submissions::Entity::find()
        .inner_join(event_participations::Entity)
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .filter(event_participations::Column::Status.eq("approved"))
        .order_by_with_nulls(
            speaker_submissions::Column::SessionStartsAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::DisplayOrder)
        .order_by_with_nulls(
            speaker_submissions::Column::ReviewedAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::Id)
        .all(&ctx.db)
        .await?;

    let part_ids: Vec<i64> = approved_subs.iter().map(|s| s.participation_id).collect();
    let speaker_parts = if part_ids.is_empty() {
        Vec::new()
    } else {
        event_participations::Entity::find()
            .filter(event_participations::Column::Id.is_in(part_ids))
            .all(&ctx.db)
            .await?
    };
    let mut speaker_user_ids: Vec<i64> = speaker_parts.iter().map(|p| p.user_id).collect();
    speaker_user_ids.sort_unstable();
    speaker_user_ids.dedup();
    let speaker_users = if speaker_user_ids.is_empty() {
        Vec::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(speaker_user_ids))
            .all(&ctx.db)
            .await?
    };

    let part_to_user: std::collections::HashMap<i64, i64> = speaker_parts
        .into_iter()
        .map(|p| (p.id, p.user_id))
        .collect();
    let user_names: std::collections::HashMap<i64, String> =
        speaker_users.into_iter().map(|u| (u.id, u.name)).collect();

    let sub_ids: Vec<i64> = approved_subs.iter().map(|s| s.id).collect();
    let session_stats =
        speaker_session_feedbacks::Model::batch_stats_for_submissions(&ctx.db, &sub_ids).await?;

    let mut sessions = Vec::with_capacity(approved_subs.len());
    for sub in approved_subs {
        let speaker_name = part_to_user
            .get(&sub.participation_id)
            .and_then(|uid| user_names.get(uid))
            .cloned()
            .unwrap_or_default();
        let (rating_count, average_rating) =
            session_stats.get(&sub.id).copied().unwrap_or((0, None));
        sessions.push(AdminSessionFeedbackStats {
            submission_pid: sub.pid,
            topic_title: sub.topic_title,
            speaker_name,
            rating_count,
            average_rating,
        });
    }

    Ok(AdminEventFeedbackSummary {
        event_pid: event.pid,
        registered_attendee_count: event.registered_count,
        overall,
        sessions,
    })
}

/// `scope` filter of `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AdminFeedbackScope {
    #[default]
    Event,
    Sessions,
}

impl AdminFeedbackScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::Sessions => "sessions",
        }
    }

    /// Parse `event` (default) or `sessions`.
    ///
    /// # Errors
    /// Returns `validation_failed` on field `scope` (`invalid_scope`) for unknown values.
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw {
            None | Some("event") => Ok(Self::Event),
            Some("sessions") => Ok(Self::Sessions),
            Some(_) => Err(AppError::validation(
                "scope",
                "invalid_scope",
                "The scope value is invalid.",
            )),
        }
    }
}

/// Unified row of `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
#[derive(Debug, Clone)]
pub enum AdminFeedbackRow {
    Event(AdminEventFeedbackRow),
    Session(AdminSessionFeedbackRow),
}

fn parse_optional_rating_filter(raw: Option<&str>) -> Result<Option<i16>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let parsed = val.parse::<i16>().map_err(|_| {
        AppError::validation(
            "rating",
            "invalid_rating",
            "The rating value must be between 1 and 5.",
        )
    })?;
    if !(1..=5).contains(&parsed) {
        return Err(AppError::validation_with_params(
            "rating",
            "invalid_rating",
            "The rating value must be between 1 and 5.",
            json!({ "min": 1, "max": 5 }),
        ));
    }
    Ok(Some(parsed))
}

fn parse_optional_submission_pid(raw: Option<&str>) -> Result<Option<Uuid>, AppError> {
    raw.map(|v| {
        Uuid::parse_str(v).map_err(|_| {
            AppError::validation(
                "submission_id",
                "invalid_submission_id",
                "The submission_id value is invalid.",
            )
        })
    })
    .transpose()
}

/// Query filter & pagination input for [`admin_list_event_feedback`] (`API-83`).
#[derive(Debug, Clone, Copy)]
pub struct AdminFeedbackListParams<'a> {
    pub scope: Option<&'a str>,
    pub submission_id: Option<&'a str>,
    pub rating: Option<&'a str>,
    pub page: u64,
    pub page_size: u64,
}

/// `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
///
/// # Errors
/// Returns `Forbidden`, `NotFound`, `ValidationFailed`, or DB errors.
pub async fn admin_list_event_feedback(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    params: AdminFeedbackListParams<'_>,
) -> Result<PageResponse<AdminFeedbackRow>, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let scope = AdminFeedbackScope::parse(params.scope)?;
    let submission_pid = parse_optional_submission_pid(params.submission_id)?;
    let rating_filter = parse_optional_rating_filter(params.rating)?;
    if scope == AdminFeedbackScope::Event && submission_pid.is_some() {
        return Err(AppError::validation(
            "submission_id",
            "invalid_submission_id",
            "Filter by submission_id only when scope=sessions.",
        ));
    }

    let event_pid = parse_pid(event_pid_str)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let _ = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    match scope {
        AdminFeedbackScope::Event => {
            let res = event_feedbacks::Model::find_admin_page(
                &ctx.db,
                event.id,
                rating_filter,
                params.page,
                params.page_size,
            )
            .await?;
            Ok(PageResponse {
                page: res.page.into_iter().map(AdminFeedbackRow::Event).collect(),
                meta: res.meta,
            })
        }
        AdminFeedbackScope::Sessions => {
            let submission_id = if let Some(spid) = submission_pid {
                let sub_opt = speaker_submissions::Entity::find()
                    .inner_join(event_participations::Entity)
                    .filter(speaker_submissions::Column::Pid.eq(spid))
                    .filter(event_participations::Column::EventId.eq(event.id))
                    .one(&ctx.db)
                    .await?;
                let Some(sub) = sub_opt else {
                    return Ok(PageResponse {
                        page: Vec::new(),
                        meta: PagerMeta {
                            page: params.page,
                            page_size: params.page_size,
                            total_pages: 0,
                            total_items: 0,
                        },
                    });
                };
                Some(sub.id)
            } else {
                None
            };

            let res = speaker_session_feedbacks::Model::find_admin_page(
                &ctx.db,
                event.id,
                submission_id,
                rating_filter,
                params.page,
                params.page_size,
            )
            .await?;
            Ok(PageResponse {
                page: res
                    .page
                    .into_iter()
                    .map(AdminFeedbackRow::Session)
                    .collect(),
                meta: res.meta,
            })
        }
    }
}
