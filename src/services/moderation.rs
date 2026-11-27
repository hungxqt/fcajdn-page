//! Shared moderation validation, transition guards, and correlation-id helpers
//! for Attendee Registrations and Speaker Proposals.

use axum::Extension;
use chrono::{DateTime, Utc};
use loco_rs::controller::middleware::request_id::LocoRequestId;
use sea_orm::DatabaseTransaction;
use serde_json::json;

use crate::{
    errors::AppError,
    extractors::valid_json::clean_multi_line,
    models::{
        _entities::{event_participations, events},
        event_check_ins, event_participation_restrictions,
        event_participations::{RegistrationStatus, SpeakerParticipationStatus},
        events::EventStatus,
    },
};
use sea_orm::EntityTrait;

/// Upper bound matching database `CHECK` constraints (`ck_epr_reason`, `ck_epr_lift_reason`,
/// `ck_event_tickets_invalidation_reason`) and speaker moderation notes.
pub const MODERATION_NOTE_MAX_LENGTH: usize = 1000;

/// Admin moderation decision shared across Attendee and Speaker workflows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModerationAction {
    Reject,
    Revoke,
}

impl ModerationAction {
    /// Target [`RegistrationStatus`] stored on `event_participations`.
    #[must_use]
    pub const fn target_status(self) -> RegistrationStatus {
        match self {
            Self::Reject => RegistrationStatus::Rejected,
            Self::Revoke => RegistrationStatus::Revoked,
        }
    }

    /// Whether an attendee participation in `status` can transition under `self`.
    /// Rejects cross-terminal moves (`rejected <-> revoked`) and already-cancelled rows; callers
    /// handle `status == self.target_status()` separately as an idempotent no-op.
    #[must_use]
    pub const fn allows_attendee_source(self, status: RegistrationStatus) -> bool {
        let _ = self;
        matches!(
            status,
            RegistrationStatus::Pending | RegistrationStatus::Registered
        )
    }

    /// Whether a speaker participation in `status` can transition under `self`.
    /// Rejects cross-terminal moves (`rejected <-> revoked`) and withdrawn rows; callers handle
    /// `status == self.target_status()` separately as an idempotent no-op.
    #[must_use]
    pub const fn allows_speaker_source(self, status: SpeakerParticipationStatus) -> bool {
        let _ = self;
        matches!(
            status,
            SpeakerParticipationStatus::Pending
                | SpeakerParticipationStatus::RevisionRequested
                | SpeakerParticipationStatus::Approved
        )
    }
}

/// Domain selector for event-status and timing error mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModerationDomain {
    Attendee,
    Speaker,
}

/// Extract the request correlation identifier from Loco's middleware extension when present.
#[must_use]
pub fn extract_request_id(ext: Option<Extension<LocoRequestId>>) -> Option<String> {
    ext.map(|Extension(id)| id.get().to_string())
}

/// Clean and validate a required multi-line moderation note or lift reason (`1..=max_len` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `field` if it contains NUL, is blank after trimming, or
/// exceeds `max_len` characters.
pub fn normalize_required_note(raw: &str, max_len: usize, field: &str) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            field,
            "contains_nul",
            "The value must not contain a NUL character.",
        )
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": 1,
        "max": max_len,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field,
            "required",
            &format!("Enter a rejection reason between 1 and {max_len} characters."),
            params,
        ));
    }
    if len > max_len {
        return Err(AppError::validation_with_params(
            field,
            "length",
            &format!("The review note must be between 1 and {max_len} characters."),
            params,
        ));
    }
    Ok(cleaned)
}

/// Map closed or invisible event statuses for admin moderation actions.
///
/// # Errors
/// - `404 not_found` when the event is still `draft`.
/// - `409 event_not_open_for_registration` / `event_not_open_for_speaker_applications` when the
///   event is `cancelled` or `completed`.
pub fn ensure_event_published_for_moderation(
    event: &events::Model,
    domain: ModerationDomain,
) -> Result<(), AppError> {
    match event.status_enum()? {
        EventStatus::Draft => Err(AppError::NotFound),
        EventStatus::Cancelled => Err(closed_error(domain, "cancelled")),
        EventStatus::Completed => Err(closed_error(domain, "completed")),
        EventStatus::Published => Ok(()),
    }
}

/// Enforce event-open, pre-start, and non-checked-in guards for post-approval Reject or Revoke
/// (`attendee: registered`, `speaker: approved`).
///
/// # Errors
/// - `404 not_found` / `409 event_not_open_*` when the event is not `published`.
/// - `409 event_not_open_* { reason: "started" }` when `now_utc >= event.starts_at`.
/// - `409 attendee_already_checked_in` when the participation already has a check-in record.
pub async fn ensure_post_approval_moderation_allowed(
    tx: &DatabaseTransaction,
    event: &events::Model,
    participation_id: i64,
    now_utc: DateTime<Utc>,
    domain: ModerationDomain,
) -> Result<(), AppError> {
    ensure_event_published_for_moderation(event, domain)?;
    if now_utc >= event.starts_at {
        return Err(closed_error(domain, "started"));
    }
    if event_check_ins::Model::has_checked_in_for_participation_in_tx(tx, participation_id).await? {
        return Err(AppError::AttendeeAlreadyCheckedIn);
    }
    Ok(())
}

const fn closed_error(domain: ModerationDomain, reason: &'static str) -> AppError {
    match domain {
        ModerationDomain::Attendee => AppError::EventNotOpenForRegistration { reason },
        ModerationDomain::Speaker => AppError::EventNotOpenForSpeakerApplications { reason },
    }
}

/// Block self-service registration, speaker submission, revision editing/resubmission, and
/// co-speaker invitation acceptance when `(event_id, user_id)` has an active revocation
/// restriction (`409 registration_revoked`).
///
/// # Errors
/// - `409 registration_revoked` with the source `participation.pid` (when available) if restricted.
pub async fn ensure_no_active_restriction_for_self_service(
    tx: &DatabaseTransaction,
    event_id: i64,
    user_id: i64,
) -> Result<(), AppError> {
    if let Some(restriction) =
        event_participation_restrictions::Model::find_active_for_event_user(tx, event_id, user_id)
            .await?
    {
        let registration_id =
            event_participations::Entity::find_by_id(restriction.source_participation_id)
                .one(tx)
                .await?
                .map(|p| p.pid);
        return Err(AppError::RegistrationRevoked { registration_id });
    }
    Ok(())
}
