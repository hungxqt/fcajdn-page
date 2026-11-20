//! Attendee application model (design 6.5.1, 19.2.4, 19.3.6). Holds the mandatory
//! registration reason and admin review metadata in a 1:1 relationship with an
//! `event_participations` row of type `attendee`.

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, DatabaseTransaction, DbBackend, FromQueryResult, QueryOrder,
    QuerySelect, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::attendee_applications::{ActiveModel, Column, Entity, Model};
use super::{event_participations::RegistrationStatus, events::EventStatus};
use crate::errors::AppError;

pub const REASON_MIN_LENGTH: usize = 10;
pub const REASON_MAX_LENGTH: usize = 1000;
pub const REVIEW_NOTE_MIN_LENGTH: usize = 1;
pub const REVIEW_NOTE_MAX_LENGTH: usize = 1000;
pub const PROMOTION_OVERRIDE_REASON_MIN_LENGTH: usize = 1;
pub const PROMOTION_OVERRIDE_REASON_MAX_LENGTH: usize = 500;
pub const APPROVAL_OVERRIDE_REASON_MIN_LENGTH: usize = 1;
pub const APPROVAL_OVERRIDE_REASON_MAX_LENGTH: usize = 500;

/// `attendee_applications.source_type` (design 6.5.1, `ck_attendee_applications_source_type`).
pub const SOURCE_TYPE_DIRECT: &str = "direct";
pub const SOURCE_TYPE_SPEAKER_FALLBACK: &str = "speaker_fallback";
pub const SOURCE_TYPE_ADMIN_ADDED: &str = "admin_added";
/// Every value `ck_attendee_applications_source_type` allows.
pub const SOURCE_TYPES: [&str; 3] = [
    SOURCE_TYPE_DIRECT,
    SOURCE_TYPE_SPEAKER_FALLBACK,
    SOURCE_TYPE_ADMIN_ADDED,
];

/// Fixed `reason` stored for an application an Admin adds by hand (`T-02`); satisfies
/// `ck_attendee_applications_reason` (10 to 1000 characters). The Admin's note goes to `review_note`.
pub const MANUAL_ADD_REASON: &str = "Thêm thủ công bởi Ban tổ chức";

/// Whether the row is a rejection the applicant has not been told about yet (`INV-08`).
#[must_use]
pub fn is_masked_rejection(
    status: RegistrationStatus,
    rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> bool {
    status == RegistrationStatus::Rejected && rejection_notified_at.is_none()
}

/// The one masking helper for every applicant-facing surface: a rejection whose e-mail has not
/// been sent is reported as `pending`; every other status is returned unchanged.
#[must_use]
pub fn applicant_visible_status(
    status: RegistrationStatus,
    rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> RegistrationStatus {
    if is_masked_rejection(status, rejection_notified_at) {
        RegistrationStatus::Pending
    } else {
        status
    }
}

/// [`applicant_visible_status`] for the raw status string of a row.
#[must_use]
pub fn applicant_visible_status_str(
    status: &str,
    rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> &str {
    if status == RegistrationStatus::Rejected.as_str() && rejection_notified_at.is_none() {
        RegistrationStatus::Pending.as_str()
    } else {
        status
    }
}

/// SQL form of [`applicant_visible_status`] for a query that joins `attendee_applications`
/// (left join on the participation) to `event_participations`: rows whose applicant-visible
/// status is `status`. A `rejected` row is masked as `pending` while its application has
/// `rejection_notified_at IS NULL`.
#[must_use]
pub fn applicant_visible_status_condition(status: RegistrationStatus) -> sea_orm::Condition {
    use super::_entities::event_participations as ep;
    use sea_orm::{ColumnTrait, Condition};

    let rejected = ep::Column::Status.eq(RegistrationStatus::Rejected.as_str());
    let masked = Condition::all()
        .add(rejected.clone())
        .add(Column::Id.is_not_null())
        .add(Column::RejectionNotifiedAt.is_null());
    match status {
        RegistrationStatus::Pending => Condition::any()
            .add(ep::Column::Status.eq(RegistrationStatus::Pending.as_str()))
            .add(masked),
        RegistrationStatus::Rejected => Condition::all().add(rejected).add(
            Condition::any()
                .add(Column::Id.is_null())
                .add(Column::RejectionNotifiedAt.is_not_null()),
        ),
        other => Condition::all().add(ep::Column::Status.eq(other.as_str())),
    }
}

/// `attendee_applications.promotion_mode` (`ck_aa_promotion_mode`, v1.10).
pub const PROMOTION_MODE_AUTO_FIFO: &str = "auto_fifo";
pub const PROMOTION_MODE_ADMIN_FIFO: &str = "admin_fifo";
pub const PROMOTION_MODE_ADMIN_OVERRIDE: &str = "admin_override";
pub const PROMOTION_MODE_ADMIN_BATCH: &str = "admin_batch";
pub const PROMOTION_MODE_TARGETED_EXTRA: &str = "targeted_extra";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotionMode {
    AutoFifo,
    AdminFifo,
    AdminOverride,
    AdminBatch,
    TargetedExtra,
}

impl PromotionMode {
    pub const ALL: [Self; 5] = [
        Self::AutoFifo,
        Self::AdminFifo,
        Self::AdminOverride,
        Self::AdminBatch,
        Self::TargetedExtra,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AutoFifo => PROMOTION_MODE_AUTO_FIFO,
            Self::AdminFifo => PROMOTION_MODE_ADMIN_FIFO,
            Self::AdminOverride => PROMOTION_MODE_ADMIN_OVERRIDE,
            Self::AdminBatch => PROMOTION_MODE_ADMIN_BATCH,
            Self::TargetedExtra => PROMOTION_MODE_TARGETED_EXTRA,
        }
    }
}

impl FromStr for PromotionMode {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            PROMOTION_MODE_AUTO_FIFO => Ok(Self::AutoFifo),
            PROMOTION_MODE_ADMIN_FIFO => Ok(Self::AdminFifo),
            PROMOTION_MODE_ADMIN_OVERRIDE => Ok(Self::AdminOverride),
            PROMOTION_MODE_ADMIN_BATCH => Ok(Self::AdminBatch),
            PROMOTION_MODE_TARGETED_EXTRA => Ok(Self::TargetedExtra),
            other => Err(AppError::Internal(format!(
                "unknown attendee_applications.promotion_mode in database: {other}"
            ))),
        }
    }
}

/// Reconciliation counts for §19.3.6 attendee application invariants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttendeeReconciliationReport {
    pub attendee_without_application: i64,
    pub attendee_decision_mismatch: i64,
    pub attendee_self_review: i64,
    pub active_participation_duplicates: i64,
}

impl AttendeeReconciliationReport {
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.attendee_without_application == 0
            && self.attendee_decision_mismatch == 0
            && self.attendee_self_review == 0
            && self.active_participation_duplicates == 0
    }
}

/// Operational metrics for pending attendee applications (design 10.14, 19.3.6 (5), FR-FAIR-05).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingQueueMetrics {
    pub pending_application_count: i64,
    pub pending_oldest_age_secs: i64,
}

/// Detailed live pending queue breakdown distinguishing general vs targeted extra-slot pending
/// applications and stalled count (`FR-FAIR-03`, `FR-FAIR-05`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingQueueBreakdown {
    pub pending_application_count: i64,
    pub general_pending_count: i64,
    pub targeted_pending_count: i64,
    pub stalled_pending_count: i64,
    pub pending_oldest_age_secs: i64,
}

/// Per-event stalled pending metrics (`API-30`, `API-66`, `API-85`; always `0` / `None` on
/// started, `completed`, or `cancelled` events per `FR-FAIR-05`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventStalledPendingStats {
    pub stalled_pending_count: i64,
    pub oldest_pending_age_seconds: Option<i64>,
}

/// Compute `pending_since` (`coalesce(promoted_at, submitted_at, registered_at)`) when
/// `participation_status == "pending"`, or `None` otherwise (`FR-FAIR-05`).
#[must_use]
pub fn pending_since_for(
    participation_status: &str,
    registered_at: DateTimeWithTimeZone,
    app: Option<&Model>,
) -> Option<DateTime<Utc>> {
    if participation_status != "pending" {
        return None;
    }
    let ts = app
        .and_then(|a| a.promoted_at.or(Some(a.submitted_at)))
        .unwrap_or(registered_at);
    Some(ts.to_utc())
}

/// Compute `(pending_since, pending_age_seconds, is_stalled)` per `FR-FAIR-05`:
/// `pending_age_seconds` and `is_stalled` are strictly `None` / `false` whenever the event is not
/// `published`, has already started (`now >= event_starts_at`), the participation is not
/// `"pending"`, or the applicant is not `active`.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn pending_age_and_stalled(
    participation_status: &str,
    registered_at: DateTimeWithTimeZone,
    app: Option<&Model>,
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    applicant_active: bool,
    now: DateTime<Utc>,
    threshold_hours: i64,
) -> (Option<DateTime<Utc>>, Option<i64>, bool) {
    let Some(since) = pending_since_for(participation_status, registered_at, app) else {
        return (None, None, false);
    };
    if event_status != EventStatus::Published
        || now >= event_starts_at.to_utc()
        || !applicant_active
    {
        return (Some(since), None, false);
    }
    let age_secs = now.signed_duration_since(since).num_seconds().max(0);
    let threshold_secs = threshold_hours.max(1).saturating_mul(3600);
    let is_stalled = age_secs >= threshold_secs;
    (Some(since), Some(age_secs), is_stalled)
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
            // V3: neither Loco's schema DSL nor SeaORM maintains `updated_at` on update.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Parse `promotion_mode` into [`PromotionMode`] when present.
    ///
    /// # Errors
    /// `AppError::Internal` if unknown.
    pub fn promotion_mode_enum(&self) -> Result<Option<PromotionMode>, AppError> {
        self.promotion_mode.as_deref().map(str::parse).transpose()
    }

    /// Find attendee application by internal public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// `SELECT ... FOR UPDATE` by internal public UUID.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find attendee application by `participation_id`.
    pub async fn find_by_participation_id<C: ConnectionTrait>(
        db: &C,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by `participation_id`.
    pub async fn find_by_participation_id_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock attendee applications for multiple `participation_ids` in ascending `id` order
    /// (`5.13.2` step `(3b)`).
    pub async fn find_by_participation_ids_for_update(
        tx: &DatabaseTransaction,
        participation_ids: &[i64],
    ) -> ModelResult<Vec<Self>> {
        if participation_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::ParticipationId.is_in(participation_ids.iter().copied()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Batch load attendee applications keyed by `participation_id`.
    pub async fn find_map_by_participation_ids<C: ConnectionTrait>(
        db: &C,
        participation_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if participation_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::ParticipationId.is_in(participation_ids.iter().copied()))
            .all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|app| (app.participation_id, app))
            .collect())
    }

    /// Run §19.3.6 (1)–(4) attendee application and active participation invariant checks.
    /// Reads only, takes no locks. Safely skips `attendee_applications` checks if the table
    /// has not yet been created (e.g., M1 intermediate migration checks in `tc_mig_01`).
    pub async fn reconcile_invariants<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<AttendeeReconciliationReport> {
        #[derive(Debug, FromQueryResult)]
        struct ExistsRow {
            exists: bool,
        }
        #[derive(Debug, FromQueryResult)]
        struct DupRow {
            active_participation_duplicates: i64,
        }
        #[derive(Debug, FromQueryResult)]
        struct ReconcileRow {
            attendee_without_application: i64,
            attendee_decision_mismatch: i64,
            attendee_self_review: i64,
            active_participation_duplicates: i64,
        }

        let exists = ExistsRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT to_regclass('attendee_applications') IS NOT NULL AS exists",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.exists);

        if !exists {
            let dup = DupRow::find_by_statement(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*) AS active_participation_duplicates FROM (
                   SELECT event_id, user_id, participation_type
                     FROM event_participations
                    WHERE status IN (
                       'registered', 'pending', 'waitlisted', 'approved', 'revision_requested'
                   )
                    GROUP BY event_id, user_id, participation_type
                   HAVING count(*) > 1
                 ) AS dupes",
            ))
            .one(db)
            .await?
            .map_or(0, |r| r.active_participation_duplicates);
            return Ok(AttendeeReconciliationReport {
                active_participation_duplicates: dup,
                ..AttendeeReconciliationReport::default()
            });
        }

        let row = ReconcileRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               (SELECT COUNT(*) FROM event_participations p
                  LEFT JOIN attendee_applications a ON a.participation_id = p.id
                 WHERE p.participation_type = 'attendee' AND a.id IS NULL
                   AND p.created_at >= (SELECT to_timestamp(applied_at) FROM seaql_migrations
                                         WHERE version = 'm20261401_000001_attendee_applications')) AS attendee_without_application,
               (SELECT COUNT(*) FROM event_participations p
                  JOIN attendee_applications a ON a.participation_id = p.id
                 WHERE p.participation_type = 'attendee'
                   AND ( (p.status = 'pending'    AND (a.reviewed_at IS NOT NULL OR a.reviewed_by IS NOT NULL OR a.review_note IS NOT NULL))
                      OR (p.status = 'rejected'   AND (a.reviewed_at IS NULL OR a.review_note IS NULL))
                      OR (p.status = 'registered' AND a.reviewed_at IS NULL) )) AS attendee_decision_mismatch,
               (SELECT COUNT(*) FROM attendee_applications a
                  JOIN event_participations p ON p.id = a.participation_id
                 WHERE a.reviewed_by = p.user_id) AS attendee_self_review,
               (SELECT COUNT(*) FROM (
                  SELECT event_id, user_id, participation_type
                    FROM event_participations
                   WHERE status IN (
                       'registered', 'pending', 'waitlisted', 'approved', 'revision_requested'
                   )
                   GROUP BY event_id, user_id, participation_type
                  HAVING count(*) > 1
                ) AS dupes) AS active_participation_duplicates",
        ))
        .one(db)
        .await?
        .ok_or_else(|| ModelError::Message("attendee reconciliation query returned no row".into()))?;

        Ok(AttendeeReconciliationReport {
            attendee_without_application: row.attendee_without_application,
            attendee_decision_mismatch: row.attendee_decision_mismatch,
            attendee_self_review: row.attendee_self_review,
            active_participation_duplicates: row.active_participation_duplicates,
        })
    }

    /// Operational metrics for §19.3.6 (5) & v1.10 `FR-FAIR-05`: live pending attendee application
    /// count and oldest age in seconds across upcoming `published` events (`e.starts_at > now()`)
    /// and `active` users only, so started/past/`completed`/`cancelled` events never skew age.
    pub async fn pending_queue_metrics<C: ConnectionTrait>(
        db: &C,
    ) -> ModelResult<PendingQueueMetrics> {
        #[derive(Debug, FromQueryResult)]
        struct MetricsRow {
            pending_application_count: i64,
            pending_oldest_age_secs: i64,
        }

        let row = MetricsRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               COUNT(*) AS pending_application_count,
               GREATEST(
                 COALESCE(
                   EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.promoted_at, a.submitted_at, ep.registered_at))))::bigint,
                   0
                 ),
                 0
               ) AS pending_oldest_age_secs
             FROM event_participations ep
             JOIN events e ON e.id = ep.event_id
             JOIN users u ON u.id = ep.user_id
             LEFT JOIN attendee_applications a ON a.participation_id = ep.id
             WHERE ep.participation_type = 'attendee'
               AND ep.status = 'pending'
               AND e.status = 'published'
               AND e.starts_at > now()
               AND u.status = 'active'",
        ))
        .one(db)
        .await?
        .ok_or_else(|| ModelError::Message("pending queue metrics query returned no row".into()))?;

        Ok(PendingQueueMetrics {
            pending_application_count: row.pending_application_count,
            pending_oldest_age_secs: row.pending_oldest_age_secs,
        })
    }

    /// Live pending queue breakdown separating `general` vs `targeted_extra` pending applications
    /// and counting stalled rows (`age >= threshold_hours`) across upcoming `published` events
    /// (`e.starts_at > now()`) and `active` users (`FR-FAIR-03`, `FR-FAIR-05`).
    pub async fn pending_queue_breakdown<C: ConnectionTrait>(
        db: &C,
        threshold_hours: i64,
    ) -> ModelResult<PendingQueueBreakdown> {
        #[derive(Debug, FromQueryResult)]
        struct BreakdownRow {
            pending_application_count: i64,
            general_pending_count: i64,
            targeted_pending_count: i64,
            stalled_pending_count: i64,
            pending_oldest_age_secs: i64,
        }

        let threshold_secs = threshold_hours.max(1).saturating_mul(3600);
        let row = BreakdownRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               COUNT(*) AS pending_application_count,
               COUNT(*) FILTER (
                 WHERE NOT EXISTS (
                   SELECT 1 FROM event_extra_slot_allocations esa
                    WHERE esa.participation_id = ep.id AND esa.status = 'allocated'
                 )
               ) AS general_pending_count,
               COUNT(*) FILTER (
                 WHERE EXISTS (
                   SELECT 1 FROM event_extra_slot_allocations esa
                    WHERE esa.participation_id = ep.id AND esa.status = 'allocated'
                 )
               ) AS targeted_pending_count,
               COUNT(*) FILTER (
                 WHERE EXTRACT(EPOCH FROM (now() - COALESCE(a.promoted_at, a.submitted_at, ep.registered_at)))::bigint >= $1
               ) AS stalled_pending_count,
               GREATEST(
                 COALESCE(
                   EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.promoted_at, a.submitted_at, ep.registered_at))))::bigint,
                   0
                 ),
                 0
               ) AS pending_oldest_age_secs
             FROM event_participations ep
             JOIN events e ON e.id = ep.event_id
             JOIN users u ON u.id = ep.user_id
             LEFT JOIN attendee_applications a ON a.participation_id = ep.id
             WHERE ep.participation_type = 'attendee'
               AND ep.status = 'pending'
               AND e.status = 'published'
               AND e.starts_at > now()
               AND u.status = 'active'",
            vec![threshold_secs.into()],
        ))
        .one(db)
        .await?
        .ok_or_else(|| ModelError::Message("pending queue breakdown query returned no row".into()))?;

        Ok(PendingQueueBreakdown {
            pending_application_count: row.pending_application_count,
            general_pending_count: row.general_pending_count,
            targeted_pending_count: row.targeted_pending_count,
            stalled_pending_count: row.stalled_pending_count,
            pending_oldest_age_secs: row.pending_oldest_age_secs,
        })
    }

    /// Batch compute `(stalled_pending_count, oldest_pending_age_seconds)` keyed by `event_id`
    /// (`API-30`, `API-66`, `API-85`). Started, `completed`, and `cancelled` events are excluded
    /// by `e.status = 'published' AND e.starts_at > now()`, so they default to `(0, None)`.
    pub async fn stalled_pending_stats_by_event_ids<C: ConnectionTrait>(
        db: &C,
        event_ids: &[i64],
        threshold_hours: i64,
    ) -> ModelResult<HashMap<i64, EventStalledPendingStats>> {
        #[derive(Debug, FromQueryResult)]
        struct StatRow {
            event_id: i64,
            stalled_pending_count: i64,
            oldest_pending_age_seconds: Option<i64>,
        }

        if event_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let threshold_secs = threshold_hours.max(1).saturating_mul(3600);
        let rows = StatRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               ep.event_id,
               COUNT(*) FILTER (
                 WHERE EXTRACT(EPOCH FROM (now() - COALESCE(a.promoted_at, a.submitted_at, ep.registered_at)))::bigint >= $2
               ) AS stalled_pending_count,
               GREATEST(
                 EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.promoted_at, a.submitted_at, ep.registered_at))))::bigint,
                 0
               ) AS oldest_pending_age_seconds
             FROM event_participations ep
             JOIN events e ON e.id = ep.event_id
             JOIN users u ON u.id = ep.user_id
             LEFT JOIN attendee_applications a ON a.participation_id = ep.id
             WHERE ep.event_id = ANY($1::bigint[])
               AND ep.participation_type = 'attendee'
               AND ep.status = 'pending'
               AND e.status = 'published'
               AND e.starts_at > now()
               AND u.status = 'active'
             GROUP BY ep.event_id",
            vec![Value::from(event_ids.to_vec()), threshold_secs.into()],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.event_id,
                    EventStalledPendingStats {
                        stalled_pending_count: r.stalled_pending_count,
                        oldest_pending_age_seconds: r.oldest_pending_age_seconds,
                    },
                )
            })
            .collect())
    }

    /// Insert a new `attendee_applications` row for an existing `attendee` participation.
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_application<C: ConnectionTrait>(
        db: &C,
        row: NewAttendeeApplicationRow,
    ) -> ModelResult<Self> {
        let model = ActiveModel {
            pid: sea_orm::ActiveValue::Set(Uuid::new_v4()),
            participation_id: sea_orm::ActiveValue::Set(row.participation_id),
            participation_type: sea_orm::ActiveValue::Set("attendee".to_string()),
            reason: sea_orm::ActiveValue::Set(row.reason),
            submitted_at: sea_orm::ActiveValue::Set(row.submitted_at),
            source_type: sea_orm::ActiveValue::Set(
                row.source_type
                    .unwrap_or_else(|| SOURCE_TYPE_DIRECT.to_string()),
            ),
            source_speaker_submission_id: sea_orm::ActiveValue::Set(
                row.source_speaker_submission_id,
            ),
            waitlisted_at: sea_orm::ActiveValue::Set(row.waitlisted_at),
            reviewed_by: sea_orm::ActiveValue::Set(None),
            reviewed_at: sea_orm::ActiveValue::Set(None),
            review_note: sea_orm::ActiveValue::Set(None),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(model, db).await?)
    }
}

/// Parameters for inserting a new 1:1 `attendee_applications` row (`API-17` / speaker fallback).
#[derive(Debug, Clone)]
pub struct NewAttendeeApplicationRow {
    pub participation_id: i64,
    pub reason: String,
    pub submitted_at: DateTimeWithTimeZone,
    pub source_type: Option<String>,
    pub source_speaker_submission_id: Option<i64>,
    pub waitlisted_at: Option<DateTimeWithTimeZone>,
}

/// Priority audit metadata written when an admin approves an attendee application (`API-50`, v1.10).
#[derive(Debug, Clone)]
pub struct ApprovalPriorityFields {
    pub overridden: bool,
    pub override_reason: Option<String>,
    pub skipped_head_participation_id: Option<i64>,
    pub priority_rank_at_decision: Option<i64>,
}

impl ActiveModel {
    /// Stamp `rejection_notified_at` so no rejection e-mail is ever sent for this application
    /// (the applicant withdrew a masked rejection, or an Admin re-admitted them; `T-07`, `BR-09`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_rejection_notified<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.rejection_notified_at = sea_orm::ActiveValue::Set(Some(now));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Persist admin reviewer metadata (`reviewed_by`, `reviewed_at`, `review_note`, `updated_at`)
    /// on an `attendee_applications` row (`API-50`, `API-51`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_review<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        self.review_note = sea_orm::ActiveValue::Set(review_note);
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Persist admin approval reviewer + v1.10 priority-override audit columns together (`API-50`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_approval_review<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        priority: ApprovalPriorityFields,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.approval_priority_overridden = sea_orm::ActiveValue::Set(priority.overridden);
        self.approval_override_reason = sea_orm::ActiveValue::Set(priority.override_reason);
        self.approval_skipped_head_participation_id =
            sea_orm::ActiveValue::Set(priority.skipped_head_participation_id);
        self.approval_priority_rank_at_decision =
            sea_orm::ActiveValue::Set(priority.priority_rank_at_decision);
        self.record_review(db, reviewer_id, review_note, now).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotion_mode_round_trips_and_stalled_helper_excludes_past_events() {
        for m in PromotionMode::ALL {
            assert_eq!(m.as_str().parse::<PromotionMode>().unwrap(), m);
        }
        assert!("manual".parse::<PromotionMode>().is_err());

        let now = Utc::now();
        let reg_at: DateTimeWithTimeZone = (now - chrono::Duration::hours(60)).into();
        let future: DateTimeWithTimeZone = (now + chrono::Duration::hours(5)).into();
        let past: DateTimeWithTimeZone = (now - chrono::Duration::seconds(1)).into();

        // Live published upcoming + active user + 60h >= 48h -> stalled
        let (since, age, stalled) = pending_age_and_stalled(
            "pending",
            reg_at,
            None,
            EventStatus::Published,
            future,
            true,
            now,
            48,
        );
        assert!(since.is_some());
        assert_eq!(age, Some(60 * 3600));
        assert!(stalled);

        // Started published event -> age = None, stalled = false
        let (since_past, age_past, stalled_past) = pending_age_and_stalled(
            "pending",
            reg_at,
            None,
            EventStatus::Published,
            past,
            true,
            now,
            48,
        );
        assert!(since_past.is_some());
        assert!(age_past.is_none());
        assert!(!stalled_past);

        // Completed / cancelled / suspended / non-pending -> never stalled
        let (_, age_comp, stalled_comp) = pending_age_and_stalled(
            "pending",
            reg_at,
            None,
            EventStatus::Completed,
            past,
            true,
            now,
            48,
        );
        assert!(age_comp.is_none());
        assert!(!stalled_comp);

        let (_, age_susp, stalled_susp) = pending_age_and_stalled(
            "pending",
            reg_at,
            None,
            EventStatus::Published,
            future,
            false,
            now,
            48,
        );
        assert!(age_susp.is_none());
        assert!(!stalled_susp);

        let (since_reg, age_reg, stalled_reg) = pending_age_and_stalled(
            "registered",
            reg_at,
            None,
            EventStatus::Published,
            future,
            true,
            now,
            48,
        );
        assert!(since_reg.is_none());
        assert!(age_reg.is_none());
        assert!(!stalled_reg);
    }

    fn notified() -> Option<DateTimeWithTimeZone> {
        Some(Utc::now().into())
    }

    #[test]
    fn unnotified_rejection_is_reported_to_the_applicant_as_pending() {
        assert!(is_masked_rejection(RegistrationStatus::Rejected, None));
        assert_eq!(
            applicant_visible_status(RegistrationStatus::Rejected, None),
            RegistrationStatus::Pending
        );
        assert_eq!(applicant_visible_status_str("rejected", None), "pending");
    }

    #[test]
    fn notified_rejection_is_reported_as_rejected() {
        assert!(!is_masked_rejection(
            RegistrationStatus::Rejected,
            notified()
        ));
        assert_eq!(
            applicant_visible_status(RegistrationStatus::Rejected, notified()),
            RegistrationStatus::Rejected
        );
        assert_eq!(
            applicant_visible_status_str("rejected", notified()),
            "rejected"
        );
    }

    #[test]
    fn masking_never_touches_other_statuses() {
        for status in [
            RegistrationStatus::Pending,
            RegistrationStatus::Registered,
            RegistrationStatus::Cancelled,
            RegistrationStatus::Waitlisted,
        ] {
            for n in [None, notified()] {
                assert!(!is_masked_rejection(status, n));
                assert_eq!(applicant_visible_status(status, n), status);
                assert_eq!(
                    applicant_visible_status_str(status.as_str(), n),
                    status.as_str()
                );
            }
        }
    }

    #[test]
    fn source_type_allowlist_includes_admin_added() {
        assert_eq!(SOURCE_TYPE_ADMIN_ADDED, "admin_added");
        assert_eq!(SOURCE_TYPES, ["direct", "speaker_fallback", "admin_added"]);
    }

    #[test]
    fn manual_add_reason_satisfies_the_reason_length_rule() {
        let len = MANUAL_ADD_REASON.trim().chars().count();
        assert!(
            (REASON_MIN_LENGTH..=REASON_MAX_LENGTH).contains(&len),
            "{len}"
        );
        assert_eq!(MANUAL_ADD_REASON, "Thêm thủ công bởi Ban tổ chức");
    }
}
