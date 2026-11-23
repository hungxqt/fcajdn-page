//! Attendee fallback validation, patching, snapshot loading, and rejection-time activation
//! (v1.7, design 2.6.1, 9.13.2; D4, D5, D6).

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    EntityTrait, IntoActiveModel, QueryFilter,
};
use uuid::Uuid;

use crate::{
    authz::AccountStatus,
    errors::AppError,
    models::{
        _entities::{
            attendee_applications, event_participations, events, speaker_submissions, users,
        },
        attendee_applications::SOURCE_TYPE_SPEAKER_FALLBACK,
        event_participations::{ParticipationType, RegistrationStatus, ACTIVE_STATUSES},
        events::EventStatus,
        speaker_submission_fallbacks::{IntentStatus, Model as FallbackModel, OutcomeReason},
    },
    services::{outbox, participation::normalize_reason_for_field, waitlist},
    settings::RegistrationSettings,
};

/// Error field of the attendee fallback reason (API-21/24).
const FALLBACK_REASON_FIELD: &str = "attendee_fallback_reason";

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
    db: &impl ConnectionTrait,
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

/// Build an [`AttendeeFallbackView`] including any pre-validated intake answers (`Finding 29`).
///
/// # Errors
/// A database error.
pub async fn build_fallback_view(
    db: &impl ConnectionTrait,
    snapshot: &FallbackSnapshot,
    event: &events::Model,
) -> Result<crate::views::speaker_submissions::AttendeeFallbackView, AppError> {
    let view = crate::views::speaker_submissions::AttendeeFallbackView::from_snapshot(
        snapshot, event,
    );
    match snapshot.fallback.as_ref() {
        Some(fb) => {
            let answers =
                crate::models::attendee_application_answers::Model::find_fallback_views_by_fallbacks(
                    db,
                    &[fb],
                )
                .await?
                .remove(&fb.submission_id)
                .unwrap_or_default();
            Ok(view.with_answers(answers))
        }
        None => Ok(view),
    }
}

/// Batch-load [`crate::views::intake_questions::ApplicationAnswerView`] vectors keyed by
/// `submission_id` across a loaded map of fallback rows (`0` queries when all arrays are empty).
///
/// # Errors
/// A database error.
pub async fn load_fallback_answers_map(
    db: &impl ConnectionTrait,
    fallbacks: &HashMap<i64, (FallbackModel, Option<event_participations::Model>)>,
) -> Result<HashMap<i64, Vec<crate::views::intake_questions::ApplicationAnswerView>>, AppError> {
    let refs: Vec<&FallbackModel> = fallbacks.values().map(|(fb, _)| fb).collect();
    crate::models::attendee_application_answers::Model::find_fallback_views_by_fallbacks(db, &refs)
        .await
}

pub(super) async fn snapshot_of(
    db: &impl ConnectionTrait,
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

fn fallback_answers_not_allowed() -> AppError {
    AppError::validation(
        "attendee_fallback_answers",
        "not_allowed",
        "Chỉ gửi câu trả lời dự phòng khi bật tùy chọn đăng ký tham dự dự phòng.",
    )
}

fn non_empty(raw: Option<&str>) -> Option<&str> {
    raw.filter(|r| !r.trim().is_empty())
}

/// Validate the fallback fields of API-21: `requested = true` needs a valid reason, otherwise a
/// non-empty reason or non-empty answers is a `400`. Returns the normalized reason when a fallback
/// is requested.
pub(super) fn validate_submit_fallback(
    requested: Option<bool>,
    reason: Option<&str>,
    answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
    settings: &RegistrationSettings,
) -> Result<Option<String>, AppError> {
    if requested.unwrap_or(false) {
        normalize_reason_for_field(reason.unwrap_or_default(), settings, FALLBACK_REASON_FIELD)
            .map(Some)
    } else if non_empty(reason).is_some() {
        Err(fallback_reason_not_allowed())
    } else if !answers.is_empty() {
        Err(fallback_answers_not_allowed())
    } else {
        Ok(None)
    }
}

/// What API-24 does to the fallback row.
#[derive(Debug)]
pub(super) enum FallbackPatch {
    Unchanged,
    Uncheck,
    /// Request (or keep) the fallback; `answers` is `Some` when explicitly supplied in `PATCH` (or
    /// `None` when omitted on an existing `requested` fallback so edits to `topic_title` preserve
    /// existing answers).
    Request {
        reason: Option<String>,
        answers: Option<Vec<crate::models::attendee_application_answers::IntakeAnswerInput>>,
    },
}

pub(super) fn parse_edit_fallback(
    requested: Option<bool>,
    reason: Option<&str>,
    answers: Option<Vec<crate::models::attendee_application_answers::IntakeAnswerInput>>,
    settings: &RegistrationSettings,
) -> Result<FallbackPatch, AppError> {
    match requested {
        None => {
            if non_empty(reason).is_some() {
                Err(fallback_reason_not_allowed())
            } else if answers.as_ref().is_some_and(|list| !list.is_empty()) {
                Err(fallback_answers_not_allowed())
            } else {
                Ok(FallbackPatch::Unchanged)
            }
        }
        Some(false) => {
            if non_empty(reason).is_some() {
                Err(fallback_reason_not_allowed())
            } else if answers.as_ref().is_some_and(|list| !list.is_empty()) {
                Err(fallback_answers_not_allowed())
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
            Ok(FallbackPatch::Request {
                reason: normalized,
                answers,
            })
        }
    }
}

/// `now < coalesce(registration_closes_at, starts_at)`: required to opt in to the fallback.
pub(super) fn ensure_fallback_window_open(event: &events::Model) -> Result<(), AppError> {
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::RegistrationWindowClosedForFallback);
    }
    Ok(())
}

/// Attendee rows of `(event, user)` must stay below `max_applications_per_event` (D5, D18).
pub(super) async fn ensure_fallback_quota(
    tx: &DatabaseTransaction,
    event_id: i64,
    user_id: i64,
    settings: &RegistrationSettings,
) -> Result<(), AppError> {
    let attempts = crate::models::event_participations::Model::count_attendee_for_event_user(
        tx, event_id, user_id,
    )
    .await?;
    if attempts >= settings.max_applications_per_event {
        return Err(AppError::ApplicationLimitReached {
            limit: settings.max_applications_per_event,
        });
    }
    Ok(())
}

/// Validate fallback intake answers against active questions for `event.id` and encode as JSON
/// snapshot for `speaker_submission_fallbacks.intake_answers`.
pub(super) async fn validate_fallback_answers_json(
    tx: &DatabaseTransaction,
    event_id: i64,
    answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
) -> Result<serde_json::Value, AppError> {
    let active_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(tx, event_id).await?;
    let validated = crate::models::event_intake_questions::Model::validate_submission_answers(
        &active_questions,
        answers,
        "attendee_fallback_answers.",
    )?;
    let stored: Vec<crate::models::attendee_application_answers::StoredFallbackAnswer> =
        validated.iter().map(|v| v.to_stored_fallback()).collect();
    serde_json::to_value(stored)
        .map_err(|err| AppError::Internal(format!("serialize fallback intake_answers: {err}")))
}

/// API-24 fallback rules (D5). The submission is `pending`, so the row can only be absent,
/// `requested` or `cancelled`.
pub(super) async fn apply_fallback_patch(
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
            FallbackModel::resolve_if_requested(tx, existing, OutcomeReason::UserUnchecked)
                .await
                .map_err(Into::into)
        }
        FallbackPatch::Request { reason, answers } => match existing {
            Some(row) if row.intent_status == IntentStatus::Requested.as_str() => {
                // Keep `requested_at`; editing proposal fields or omitting `attendee_fallback_answers`
                // preserves existing `intake_answers` without re-validating against new questions.
                let answers_json = match answers {
                    Some(list) => Some(validate_fallback_answers_json(tx, event.id, &list).await?),
                    None => None,
                };
                if reason.is_none() && answers_json.is_none() {
                    Ok(Some(row))
                } else {
                    Ok(Some(
                        row.into_active_model()
                            .update_reason_and_answers(tx, reason, answers_json)
                            .await?,
                    ))
                }
            }
            Some(row) if row.intent_status == IntentStatus::Cancelled.as_str() => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                let answers_json =
                    validate_fallback_answers_json(tx, event.id, &answers.unwrap_or_default())
                        .await?;
                Ok(Some(
                    row.into_active_model()
                        .reactivate_cancelled_with_answers(tx, text, answers_json)
                        .await?,
                ))
            }
            Some(other) => Ok(Some(other)),
            None => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                let answers_json =
                    validate_fallback_answers_json(tx, event.id, &answers.unwrap_or_default())
                        .await?;
                Ok(Some(
                    FallbackModel::insert_requested_with_answers(
                        tx,
                        submission_id,
                        text,
                        answers_json,
                    )
                    .await?,
                ))
            }
        },
    }
}

/// D4: resolve a `requested` fallback after the speaker row became `rejected`. Checks in the
/// exact D4 order; `registration_closes_at` is deliberately not rechecked (grandfathered, ADR-034).
/// Returns the resolved fallback and the id of the outbox row to enqueue after commit.
#[allow(clippy::too_many_arguments)]
pub(super) async fn activate_fallback(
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
        let fb = fallback
            .into_active_model()
            .resolve_with_outcome(tx, reason, None)
            .await?;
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
        RegistrationStatus::Pending
    } else {
        RegistrationStatus::Waitlisted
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

    crate::models::attendee_application_answers::Model::materialize_from_fallback(
        tx,
        application.id,
        event.pid,
        &fallback.intake_answers,
    )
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
    let fb = fallback
        .into_active_model()
        .resolve_with_outcome(tx, outcome, Some(participation.id))
        .await?;
    Ok((fb, outbox_id))
}
