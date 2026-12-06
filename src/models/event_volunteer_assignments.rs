//! Event volunteer assignment domain model & state transitions (`P4-F04`).

use std::str::FromStr;

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::ActiveModelBehavior;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::errors::AppError;

pub use super::_entities::event_volunteer_assignments::{
    self, ActiveModel, Column, Entity, Model, Relation,
};

impl ActiveModelBehavior for ActiveModel {}

pub const MOTIVATION_MAX_LEN: usize = 2000;
pub const BRIEFING_NOTE_MAX_LEN: usize = 2000;
pub const BATCH_COMPLETE_MAX_IDS: usize = 100;

/// Lifecycle status of an `event_volunteer_assignments` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VolunteerAssignmentStatus {
    Pending,
    Approved,
    Declined,
    Withdrawn,
    Completed,
    NoShow,
}

impl VolunteerAssignmentStatus {
    pub const ALL: [&'static str; 6] = [
        "pending",
        "approved",
        "declined",
        "withdrawn",
        "completed",
        "no_show",
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Declined => "declined",
            Self::Withdrawn => "withdrawn",
            Self::Completed => "completed",
            Self::NoShow => "no_show",
        }
    }

    /// True if this status holds the per-event uniqueness lock (`pending`, `approved`, `completed`).
    #[must_use]
    pub const fn is_active_slot(self) -> bool {
        matches!(self, Self::Pending | Self::Approved | Self::Completed)
    }

    /// True if reviewing (`approve` / `decline`) is valid from this status.
    #[must_use]
    pub const fn can_review(self) -> bool {
        matches!(self, Self::Pending)
    }

    /// True if an organizer may record completion / no-show from this status.
    #[must_use]
    pub const fn can_mark_completion(self) -> bool {
        matches!(self, Self::Approved)
    }

    /// Parse a filter query parameter (`status`).
    ///
    /// # Errors
    /// Returns `400 validation_failed` on field `"status"`.
    pub fn parse_filter(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "declined" => Ok(Self::Declined),
            "withdrawn" => Ok(Self::Withdrawn),
            "completed" => Ok(Self::Completed),
            "no_show" => Ok(Self::NoShow),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Invalid volunteer assignment status filter.",
            )),
        }
    }
}

impl FromStr for VolunteerAssignmentStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "approved" => Ok(Self::Approved),
            "declined" => Ok(Self::Declined),
            "withdrawn" => Ok(Self::Withdrawn),
            "completed" => Ok(Self::Completed),
            "no_show" => Ok(Self::NoShow),
            other => Err(AppError::Internal(format!(
                "unknown volunteer assignment status in database: {other}"
            ))),
        }
    }
}

/// Review decision accepted by `POST /api/v1/admin/events/{event_id}/volunteer-assignments/{assignment_id}/review`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VolunteerReviewDecision {
    Approve,
    Decline,
}

impl VolunteerReviewDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Decline => "decline",
        }
    }

    #[must_use]
    pub const fn target_status(self) -> VolunteerAssignmentStatus {
        match self {
            Self::Approve => VolunteerAssignmentStatus::Approved,
            Self::Decline => VolunteerAssignmentStatus::Declined,
        }
    }

    /// Parse decision from email dedupe keys (`approve` | `approved` | `decline` | `declined`).
    #[must_use]
    pub fn parse_token(raw: &str) -> Option<Self> {
        match raw.trim() {
            "approve" | "approved" => Some(Self::Approve),
            "decline" | "declined" => Some(Self::Decline),
            _ => None,
        }
    }
}

/// Completion outcome accepted by completion confirmation endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VolunteerCompletionOutcome {
    Completed,
    NoShow,
}

impl VolunteerCompletionOutcome {
    #[must_use]
    pub const fn target_status(self) -> VolunteerAssignmentStatus {
        match self {
            Self::Completed => VolunteerAssignmentStatus::Completed,
            Self::NoShow => VolunteerAssignmentStatus::NoShow,
        }
    }
}

/// Normalize optional applicant motivation text (`<= 2000` chars).
///
/// # Errors
/// Returns `400 validation_failed` on field `"motivation"`.
pub fn normalize_motivation(raw: Option<&str>) -> Result<String, AppError> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.chars().count() > MOTIVATION_MAX_LEN {
        return Err(AppError::validation(
            "motivation",
            "length",
            "Motivation note must not exceed 2000 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Normalize optional organizer briefing / review note (`<= 2000` chars). Empty trims to `None`.
///
/// # Errors
/// Returns `400 validation_failed` on field `"briefing_note"`.
pub fn normalize_briefing_note(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > BRIEFING_NOTE_MAX_LEN {
        return Err(AppError::validation(
            "briefing_note",
            "length",
            "Briefing note must not exceed 2000 characters.",
        ));
    }
    Ok(Some(text.to_string()))
}

/// Determine whether a volunteer can withdraw their assignment at `now`.
///
/// - `pending` assignments can be withdrawn any time before review.
/// - `approved` assignments can be withdrawn only before `event_starts_at`.
/// - Other statuses cannot be withdrawn (`409 invalid_state_transition`).
pub fn check_withdraw_allowed(
    status: VolunteerAssignmentStatus,
    event_starts_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    match status {
        VolunteerAssignmentStatus::Pending => Ok(()),
        VolunteerAssignmentStatus::Approved => {
            if now < event_starts_at {
                Ok(())
            } else {
                Err(AppError::InvalidStateTransition {
                    from: status.as_str().to_string(),
                    to: VolunteerAssignmentStatus::Withdrawn.as_str().to_string(),
                })
            }
        }
        VolunteerAssignmentStatus::Declined
        | VolunteerAssignmentStatus::Withdrawn
        | VolunteerAssignmentStatus::Completed
        | VolunteerAssignmentStatus::NoShow => Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: VolunteerAssignmentStatus::Withdrawn.as_str().to_string(),
        }),
    }
}

impl Model {
    #[must_use]
    pub fn status_enum(&self) -> Result<VolunteerAssignmentStatus, AppError> {
        VolunteerAssignmentStatus::from_str(&self.status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn assignment_status_round_trips_and_active_slots() {
        for raw in VolunteerAssignmentStatus::ALL {
            let parsed = raw.parse::<VolunteerAssignmentStatus>().unwrap();
            assert_eq!(parsed.as_str(), raw);
        }
        assert!(VolunteerAssignmentStatus::Pending.is_active_slot());
        assert!(VolunteerAssignmentStatus::Approved.is_active_slot());
        assert!(VolunteerAssignmentStatus::Completed.is_active_slot());
        assert!(!VolunteerAssignmentStatus::Declined.is_active_slot());
        assert!(!VolunteerAssignmentStatus::Withdrawn.is_active_slot());
        assert!(!VolunteerAssignmentStatus::NoShow.is_active_slot());
    }

    #[test]
    fn withdraw_window_respects_status_and_event_start() {
        let now = Utc::now();
        let future = now + Duration::hours(2);
        let past = now - Duration::minutes(5);
        assert!(check_withdraw_allowed(VolunteerAssignmentStatus::Pending, past, now).is_ok());
        assert!(check_withdraw_allowed(VolunteerAssignmentStatus::Approved, future, now).is_ok());
        assert!(check_withdraw_allowed(VolunteerAssignmentStatus::Approved, past, now).is_err());
        assert!(check_withdraw_allowed(VolunteerAssignmentStatus::Completed, future, now).is_err());
        assert!(check_withdraw_allowed(VolunteerAssignmentStatus::Declined, future, now).is_err());
    }
}
