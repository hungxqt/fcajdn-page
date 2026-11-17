//! Speaker submission fallback model (design 6.6.1, 19.2.6). Holds the 0..1 attendee fallback
//! intent of a speaker submission: it never consumes capacity and never creates an `attendee`
//! participation until the speaker submission is rejected (API-41, ADR-032).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::speaker_submission_fallbacks::{ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub const REASON_MIN_LENGTH: usize = 10;
pub const REASON_MAX_LENGTH: usize = 1000;

/// `speaker_submission_fallbacks.intent_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentStatus {
    Requested,
    Cancelled,
    SupersededApproved,
    Activated,
    Unavailable,
}

impl IntentStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Cancelled => "cancelled",
            Self::SupersededApproved => "superseded_approved",
            Self::Activated => "activated",
            Self::Unavailable => "unavailable",
        }
    }
}

impl FromStr for IntentStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "requested" => Ok(Self::Requested),
            "cancelled" => Ok(Self::Cancelled),
            "superseded_approved" => Ok(Self::SupersededApproved),
            "activated" => Ok(Self::Activated),
            "unavailable" => Ok(Self::Unavailable),
            other => Err(AppError::Internal(format!(
                "unknown fallback intent status in database: {other}"
            ))),
        }
    }
}

/// `speaker_submission_fallbacks.outcome_reason`; each reason is valid for exactly one
/// `IntentStatus` (`ck_speaker_submission_fallbacks_outcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeReason {
    UserUnchecked,
    SpeakerWithdrawn,
    SpeakerApproved,
    CreatedPending,
    CreatedWaitlisted,
    EventStarted,
    EventCancelled,
    EventCompleted,
    ApplicantNotActive,
    ApplicationLimitReached,
    ActiveConflict,
}

impl OutcomeReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserUnchecked => "user_unchecked",
            Self::SpeakerWithdrawn => "speaker_withdrawn",
            Self::SpeakerApproved => "speaker_approved",
            Self::CreatedPending => "created_pending",
            Self::CreatedWaitlisted => "created_waitlisted",
            Self::EventStarted => "event_started",
            Self::EventCancelled => "event_cancelled",
            Self::EventCompleted => "event_completed",
            Self::ApplicantNotActive => "applicant_not_active",
            Self::ApplicationLimitReached => "application_limit_reached",
            Self::ActiveConflict => "active_conflict",
        }
    }

    /// The only `intent_status` this reason may accompany.
    #[must_use]
    pub const fn intent_status(self) -> IntentStatus {
        match self {
            Self::UserUnchecked | Self::SpeakerWithdrawn => IntentStatus::Cancelled,
            Self::SpeakerApproved => IntentStatus::SupersededApproved,
            Self::CreatedPending | Self::CreatedWaitlisted => IntentStatus::Activated,
            Self::EventStarted
            | Self::EventCancelled
            | Self::EventCompleted
            | Self::ApplicantNotActive
            | Self::ApplicationLimitReached
            | Self::ActiveConflict => IntentStatus::Unavailable,
        }
    }
}

impl FromStr for OutcomeReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user_unchecked" => Ok(Self::UserUnchecked),
            "speaker_withdrawn" => Ok(Self::SpeakerWithdrawn),
            "speaker_approved" => Ok(Self::SpeakerApproved),
            "created_pending" => Ok(Self::CreatedPending),
            "created_waitlisted" => Ok(Self::CreatedWaitlisted),
            "event_started" => Ok(Self::EventStarted),
            "event_cancelled" => Ok(Self::EventCancelled),
            "event_completed" => Ok(Self::EventCompleted),
            "applicant_not_active" => Ok(Self::ApplicantNotActive),
            "application_limit_reached" => Ok(Self::ApplicationLimitReached),
            "active_conflict" => Ok(Self::ActiveConflict),
            other => Err(AppError::Internal(format!(
                "unknown fallback outcome reason in database: {other}"
            ))),
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Find the fallback intent of a speaker submission (0..1).
    pub async fn find_by_submission_id<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by `submission_id`. Lock order: after `speaker_submissions`
    /// and before `attendee_applications` (design 5.6).
    pub async fn find_by_submission_id_for_update(
        tx: &DatabaseTransaction,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Batch load fallback intents keyed by `submission_id`.
    pub async fn find_map_by_submission_ids<C: ConnectionTrait>(
        db: &C,
        submission_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if submission_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::SubmissionId.is_in(submission_ids.iter().copied()))
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.submission_id, row))
            .collect())
    }
}
