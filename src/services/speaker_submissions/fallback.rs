//! Attendee fallback validation, patching, snapshot loading, and rejection-time activation
//! (v1.7, design 2.6.1, 9.13.2; D4, D5, D6).

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, IntoActiveModel, QueryFilter,
};

use crate::{
    errors::AppError,
    models::{
        _entities::{event_participations, events},
        speaker_submission_fallbacks::{IntentStatus, Model as FallbackModel, OutcomeReason},
    },
    services::participation::normalize_reason_for_field,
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
    /// Outcome of the optional independent attendee application on speaker submit.
    pub attendee_application_result: Option<&'static str>,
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
        attendee_application_result: None,
    })
}

fn fallback_reason_not_allowed() -> AppError {
    AppError::validation(
        FALLBACK_REASON_FIELD,
        "not_allowed",
        "Chá»‰ nháºp lÃ½ do tham dá»± dá»± phÃ²ng khi báºt tÃ¹y chá»n Ä‘Äƒng kÃ½ tham dá»± dá»± phÃ²ng.",
    )
}

fn non_empty(raw: Option<&str>) -> Option<&str> {
    raw.filter(|r| !r.trim().is_empty())
}

/// Validate the fallback fields of API-21: `requested = true` needs a valid reason, otherwise a
/// non-empty reason is a `400`. Returns the normalized reason when a fallback is requested.
pub(super) fn validate_submit_fallback(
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
pub(super) enum FallbackPatch {
    Unchanged,
    Uncheck,
    /// Request (or keep) the fallback; the reason is already normalized.
    Request(Option<String>),
}

pub(super) fn parse_edit_fallback(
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
                    "Vui lÃ²ng nháºp lÃ½ do tham dá»± dá»± phÃ²ng ({} Ä‘áº¿n {} kÃ½ tá»±).",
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
        FallbackPatch::Request(reason) => match existing {
            Some(row) if row.intent_status == IntentStatus::Requested.as_str() => {
                // Keep `requested_at`; a reason update is allowed after the window closed.
                match reason {
                    Some(text) => Ok(Some(row.into_active_model().update_reason(tx, text).await?)),
                    None => Ok(Some(row)),
                }
            }
            Some(row) if row.intent_status == IntentStatus::Cancelled.as_str() => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                Ok(Some(
                    row.into_active_model()
                        .reactivate_cancelled(tx, text)
                        .await?,
                ))
            }
            Some(other) => Ok(Some(other)),
            None => {
                let text = required_reason(reason)?;
                ensure_fallback_window_open(event)?;
                ensure_fallback_quota(tx, event.id, user_id, settings).await?;
                Ok(Some(
                    FallbackModel::insert_requested(tx, submission_id, text).await?,
                ))
            }
        },
    }
}
