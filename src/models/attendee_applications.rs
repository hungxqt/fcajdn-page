//! Attendee application model (design 6.5.1, 19.2.4, 19.3.6). Holds the mandatory
//! registration reason and admin review metadata in a 1:1 relationship with an
//! `event_participations` row of type `attendee`.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, DatabaseTransaction, DbBackend, FromQueryResult, QueryOrder,
    QuerySelect, Statement,
};
use uuid::Uuid;

pub use super::_entities::attendee_applications::{ActiveModel, Column, Entity, Model};
use super::{event_participations::RegistrationStatus, events::EventStatus};

pub const REASON_MIN_LENGTH: usize = 10;
pub const REASON_MAX_LENGTH: usize = 1000;
pub const REVIEW_NOTE_MIN_LENGTH: usize = 1;
pub const REVIEW_NOTE_MAX_LENGTH: usize = 1000;
/// Fixed `reason` stored for an application an Admin adds by hand (`T-02`); satisfies
/// `ck_attendee_applications_reason` (10 to 1000 characters). The Admin's note goes to `review_note`.
pub const MANUAL_ADD_REASON: &str = "Manually added by an organizer";

/// Deferred rejection masking was retired in favor of immediate visible rejection + re-apply.
/// Kept as an identity/false shim so call sites stay simple while removing masking.
#[must_use]
pub fn is_masked_rejection(
    _status: RegistrationStatus,
    _rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> bool {
    false
}

/// Applicant-visible status for an attendee participation row.
#[must_use]
pub fn applicant_visible_status(
    status: RegistrationStatus,
    _rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> RegistrationStatus {
    status
}

/// [`applicant_visible_status`] for the raw status string of a row.
#[must_use]
pub fn applicant_visible_status_str(
    status: &str,
    _rejection_notified_at: Option<DateTimeWithTimeZone>,
) -> &str {
    status
}

/// SQL filter matching an attendee participation row's status directly.
#[must_use]
pub fn applicant_visible_status_condition(status: RegistrationStatus) -> sea_orm::Condition {
    use super::_entities::event_participations as ep;
    use sea_orm::{ColumnTrait, Condition};

    Condition::all().add(ep::Column::Status.eq(status.as_str()))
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

/// Compute `pending_since` from the application submission time for pending attendees.
#[must_use]
pub fn pending_since_for(
    participation_status: &str,
    registered_at: DateTimeWithTimeZone,
    app: Option<&Model>,
) -> Option<DateTime<Utc>> {
    if participation_status != "pending" {
        return None;
    }
    let ts = app.map_or(registered_at, |a| a.submitted_at);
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

    /// Batch lock attendee applications in ascending `id` order and return a map keyed by
    /// `participation_id`.
    pub async fn find_map_by_participation_ids_for_update(
        tx: &DatabaseTransaction,
        participation_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        let rows = Self::find_by_participation_ids_for_update(tx, participation_ids).await?;
        Ok(rows
            .into_iter()
            .map(|app| (app.participation_id, app))
            .collect())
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
                       'registered', 'pending', 'approved', 'revision_requested'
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

        let has_approved_by = ExistsRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
              WHERE table_schema = current_schema() AND table_name = 'attendee_applications' AND column_name = 'approved_by') AS exists",
        ))
        .one(db)
        .await?
        .is_some_and(|r| r.exists);
        let self_review_pred = if has_approved_by {
            "a.reviewed_by = p.user_id OR a.approved_by = p.user_id"
        } else {
            "a.reviewed_by = p.user_id"
        };

        let row = ReconcileRow::find_by_statement(Statement::from_string(
            DbBackend::Postgres,
            format!(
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
                      OR (p.status IN ('rejected', 'revoked') AND (a.reviewed_at IS NULL OR a.review_note IS NULL))
                      OR (p.status = 'registered' AND a.reviewed_at IS NULL) )) AS attendee_decision_mismatch,
               (SELECT COUNT(*) FROM attendee_applications a
                  JOIN event_participations p ON p.id = a.participation_id
                 WHERE {self_review_pred}) AS attendee_self_review,
               (SELECT COUNT(*) FROM (
                  SELECT event_id, user_id, participation_type
                    FROM event_participations
                   WHERE status IN (
                       'registered', 'pending', 'approved', 'revision_requested'
                   )
                   GROUP BY event_id, user_id, participation_type
                  HAVING count(*) > 1
                ) AS dupes) AS active_participation_duplicates"
            ),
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
                   EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.submitted_at, ep.registered_at))))::bigint,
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
            reviewed_by: sea_orm::ActiveValue::Set(None),
            reviewed_at: sea_orm::ActiveValue::Set(None),
            review_note: sea_orm::ActiveValue::Set(None),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(model, db).await?)
    }
}

/// Parameters for inserting a new 1:1 `attendee_applications` row (`API-17`, manual add, speaker proposal).
#[derive(Debug, Clone)]
pub struct NewAttendeeApplicationRow {
    pub participation_id: i64,
    pub reason: String,
    pub submitted_at: DateTimeWithTimeZone,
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

    /// Persist admin approval metadata (`reviewed_*`, preserved `approved_*`, `reviewed_from_status`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_approval<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        from_status: &str,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        self.review_note = sea_orm::ActiveValue::Set(review_note.clone());
        self.approved_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.approved_at = sea_orm::ActiveValue::Set(Some(now));
        self.approval_note = sea_orm::ActiveValue::Set(review_note);
        self.reviewed_from_status = sea_orm::ActiveValue::Set(Some(from_status.to_string()));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Persist admin rejection/revocation metadata (`reviewed_*`, `reviewed_from_status`, `updated_at`)
    /// while leaving any previously recorded `approved_by`/`approved_at`/`approval_note` intact.
    ///
    /// # Errors
    /// A database error.
    pub async fn record_decision<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        from_status: &str,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        self.review_note = sea_orm::ActiveValue::Set(review_note);
        self.reviewed_from_status = sea_orm::ActiveValue::Set(Some(from_status.to_string()));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Compatibility wrapper persisting reviewer metadata (`API-50`, `API-51`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_review<C: ConnectionTrait>(
        self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.record_decision(db, reviewer_id, review_note, "pending", now)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalled_helper_excludes_past_events() {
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
    fn unnotified_rejection_is_immediately_visible_as_rejected() {
        assert!(!is_masked_rejection(RegistrationStatus::Rejected, None));
        assert_eq!(
            applicant_visible_status(RegistrationStatus::Rejected, None),
            RegistrationStatus::Rejected
        );
        assert_eq!(applicant_visible_status_str("rejected", None), "rejected");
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
            RegistrationStatus::Revoked,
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
    fn manual_add_reason_satisfies_the_reason_length_rule() {
        let len = MANUAL_ADD_REASON.trim().chars().count();
        assert!(
            (REASON_MIN_LENGTH..=REASON_MAX_LENGTH).contains(&len),
            "{len}"
        );
        assert_eq!(MANUAL_ADD_REASON, "Manually added by an organizer");
    }
}
