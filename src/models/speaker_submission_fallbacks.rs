//! Speaker submission fallback model (design 6.6.1, 19.2.6). Holds the 0..1 attendee fallback
//! intent of a speaker submission: it never consumes capacity and never creates an `attendee`
//! participation until the speaker submission is rejected (API-41, ADR-032).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, DbBackend, FromQueryResult, QuerySelect, Statement};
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

    /// Insert a new `requested` attendee fallback row inside a transaction (`API-21` / `API-24`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_requested<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
        attendee_reason: String,
    ) -> ModelResult<Self> {
        Self::insert_requested_with_answers(
            db,
            submission_id,
            attendee_reason,
            serde_json::Value::Array(Vec::new()),
        )
        .await
    }

    /// Insert a new `requested` attendee fallback row with pre-validated intake answers.
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_requested_with_answers<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
        attendee_reason: String,
        intake_answers: serde_json::Value,
    ) -> ModelResult<Self> {
        let model = ActiveModel {
            pid: sea_orm::ActiveValue::Set(Uuid::new_v4()),
            submission_id: sea_orm::ActiveValue::Set(submission_id),
            attendee_reason: sea_orm::ActiveValue::Set(attendee_reason),
            intent_status: sea_orm::ActiveValue::Set(IntentStatus::Requested.as_str().to_string()),
            outcome_reason: sea_orm::ActiveValue::Set(None),
            activated_participation_id: sea_orm::ActiveValue::Set(None),
            requested_at: sea_orm::ActiveValue::Set(chrono::Utc::now().fixed_offset()),
            resolved_at: sea_orm::ActiveValue::Set(None),
            intake_answers: sea_orm::ActiveValue::Set(intake_answers),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(model, db).await?)
    }

    /// Resolve a locked fallback row if it is still `requested`; any other state or `None` is left untouched.
    ///
    /// # Errors
    /// A database error.
    pub async fn resolve_if_requested<C: ConnectionTrait>(
        db: &C,
        fallback: Option<Self>,
        outcome: OutcomeReason,
    ) -> ModelResult<Option<Self>> {
        match fallback {
            Some(f) if f.intent_status == IntentStatus::Requested.as_str() => Ok(Some(
                sea_orm::IntoActiveModel::into_active_model(f)
                    .resolve_with_outcome(db, outcome, None)
                    .await?,
            )),
            other => Ok(other),
        }
    }
}

impl ActiveModel {
    /// Leave `requested` by setting `intent_status`, `outcome_reason`, `resolved_at`, and
    /// `activated_participation_id` together (`D4`, `API-24`, `API-25`, `API-40`, `API-41`).
    ///
    /// # Errors
    /// A database error.
    pub async fn resolve_with_outcome<C: ConnectionTrait>(
        mut self,
        db: &C,
        outcome: OutcomeReason,
        activated_participation_id: Option<i64>,
    ) -> ModelResult<Model> {
        let now = chrono::Utc::now().fixed_offset();
        self.intent_status =
            sea_orm::ActiveValue::Set(outcome.intent_status().as_str().to_string());
        self.outcome_reason = sea_orm::ActiveValue::Set(Some(outcome.as_str().to_string()));
        self.activated_participation_id = sea_orm::ActiveValue::Set(activated_participation_id);
        self.resolved_at = sea_orm::ActiveValue::Set(Some(now));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Update `attendee_reason` on a `requested` fallback while preserving `requested_at` (`API-24`).
    ///
    /// # Errors
    /// A database error.
    pub async fn update_reason<C: ConnectionTrait>(
        mut self,
        db: &C,
        attendee_reason: String,
    ) -> ModelResult<Model> {
        self.attendee_reason = sea_orm::ActiveValue::Set(attendee_reason);
        self.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().fixed_offset());
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Update `attendee_reason` and/or `intake_answers` on a `requested` fallback (`API-24`).
    ///
    /// # Errors
    /// A database error.
    pub async fn update_reason_and_answers<C: ConnectionTrait>(
        mut self,
        db: &C,
        attendee_reason: Option<String>,
        intake_answers: Option<serde_json::Value>,
    ) -> ModelResult<Model> {
        if let Some(reason) = attendee_reason {
            self.attendee_reason = sea_orm::ActiveValue::Set(reason);
        }
        if let Some(answers) = intake_answers {
            self.intake_answers = sea_orm::ActiveValue::Set(answers);
        }
        self.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().fixed_offset());
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Re-activate a previously `cancelled` fallback row back into `requested` (`API-24`).
    ///
    /// # Errors
    /// A database error.
    pub async fn reactivate_cancelled<C: ConnectionTrait>(
        self,
        db: &C,
        attendee_reason: String,
    ) -> ModelResult<Model> {
        self.reactivate_cancelled_with_answers(
            db,
            attendee_reason,
            serde_json::Value::Array(Vec::new()),
        )
        .await
    }

    /// Re-activate a previously `cancelled` fallback row with pre-validated `intake_answers`.
    ///
    /// # Errors
    /// A database error.
    pub async fn reactivate_cancelled_with_answers<C: ConnectionTrait>(
        mut self,
        db: &C,
        attendee_reason: String,
        intake_answers: serde_json::Value,
    ) -> ModelResult<Model> {
        let now = chrono::Utc::now().fixed_offset();
        self.intent_status =
            sea_orm::ActiveValue::Set(IntentStatus::Requested.as_str().to_string());
        self.attendee_reason = sea_orm::ActiveValue::Set(attendee_reason);
        self.intake_answers = sea_orm::ActiveValue::Set(intake_answers);
        self.requested_at = sea_orm::ActiveValue::Set(now);
        self.resolved_at = sea_orm::ActiveValue::Set(None);
        self.outcome_reason = sea_orm::ActiveValue::Set(None);
        self.activated_participation_id = sea_orm::ActiveValue::Set(None);
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }
}

/// v1.7 waiting list & fallback reconciliation (design 19.3.7, PLAN D15). Reads only, no locks.
/// `promotion_stall` is advisory (a missed trigger, fixed by API-68); the other counts are
/// integrity violations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WaitlistReconciliationReport {
    /// Published future events with an open review slot while an active user still waits.
    pub promotion_stall: i64,
    /// Intents still `requested` whose speaker row is already `rejected` (activation lost).
    pub fallback_stuck: i64,
    /// `activated` intents whose application does not point back to the same submission.
    pub fallback_link_mismatch: i64,
    /// `waitlisted` attendee rows without an application carrying `waitlisted_at`.
    pub waitlisted_without_application: i64,
}

impl WaitlistReconciliationReport {
    /// No integrity violation (`promotion_stall` is advisory and ignored here).
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.fallback_stuck == 0
            && self.fallback_link_mismatch == 0
            && self.waitlisted_without_application == 0
    }
}

impl Model {
    /// Run the 19.3.7 checks; a schema before `m20261701` reports all zeros.
    ///
    /// # Errors
    /// A database error.
    pub async fn reconcile_waitlist<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<WaitlistReconciliationReport> {
        #[derive(Debug, FromQueryResult)]
        struct ExistsRow {
            exists: bool,
        }
        #[derive(Debug, FromQueryResult)]
        struct Row {
            promotion_stall: i64,
            fallback_stuck: i64,
            fallback_link_mismatch: i64,
            waitlisted_without_application: i64,
        }
        let exists = ExistsRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('speaker_submission_fallbacks') IS NOT NULL AS exists",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.exists);
        if !exists {
            return Ok(WaitlistReconciliationReport::default());
        }
        let row = Row::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               (SELECT COUNT(*) FROM events e
                 WHERE e.status = 'published' AND e.starts_at > now()
                   AND e.capacity - e.registered_count - (
                         SELECT COUNT(*) FROM event_participations p JOIN users u ON u.id = p.user_id
                          WHERE p.event_id = e.id AND p.participation_type = 'attendee'
                            AND p.status = 'pending' AND u.status = 'active') > 0
                   AND EXISTS (
                         SELECT 1 FROM event_participations p JOIN users u ON u.id = p.user_id
                          WHERE p.event_id = e.id AND p.participation_type = 'attendee'
                            AND p.status = 'waitlisted' AND u.status = 'active')) AS promotion_stall,
               (SELECT COUNT(*) FROM speaker_submission_fallbacks f
                  JOIN speaker_submissions s ON s.id = f.submission_id
                  JOIN event_participations p ON p.id = s.participation_id
                 WHERE f.intent_status = 'requested' AND p.status IN ('rejected', 'withdrawn', 'revoked')) AS fallback_stuck,
               (SELECT COUNT(*) FROM speaker_submission_fallbacks f
                  LEFT JOIN attendee_applications a ON a.participation_id = f.activated_participation_id
                 WHERE f.intent_status = 'activated'
                   AND (a.id IS NULL OR a.source_speaker_submission_id IS DISTINCT FROM f.submission_id)) AS fallback_link_mismatch,
               (SELECT COUNT(*) FROM event_participations p
                  LEFT JOIN attendee_applications a ON a.participation_id = p.id
                 WHERE p.participation_type = 'attendee' AND p.status = 'waitlisted'
                   AND (a.id IS NULL OR a.waitlisted_at IS NULL)) AS waitlisted_without_application",
        ))
        .one(db)
        .await?;
        Ok(row.map_or_else(WaitlistReconciliationReport::default, |r| {
            WaitlistReconciliationReport {
                promotion_stall: r.promotion_stall,
                fallback_stuck: r.fallback_stuck,
                fallback_link_mismatch: r.fallback_link_mismatch,
                waitlisted_without_application: r.waitlisted_without_application,
            }
        }))
    }
}
