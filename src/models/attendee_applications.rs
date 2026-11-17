//! Attendee application model (design 6.5.1, 19.2.4, 19.3.6). Holds the mandatory
//! registration reason and admin review metadata in a 1:1 relationship with an
//! `event_participations` row of type `attendee`.

use std::collections::HashMap;

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, DbBackend, FromQueryResult, QuerySelect, Statement};
use uuid::Uuid;

pub use super::_entities::attendee_applications::{ActiveModel, Column, Entity, Model};

pub const REASON_MIN_LENGTH: usize = 10;
pub const REASON_MAX_LENGTH: usize = 1000;
pub const REVIEW_NOTE_MIN_LENGTH: usize = 1;
pub const REVIEW_NOTE_MAX_LENGTH: usize = 1000;
pub const PROMOTION_OVERRIDE_REASON_MIN_LENGTH: usize = 1;
pub const PROMOTION_OVERRIDE_REASON_MAX_LENGTH: usize = 500;

/// `attendee_applications.source_type` (design 6.5.1, `ck_attendee_applications_source_type`).
pub const SOURCE_TYPE_DIRECT: &str = "direct";
pub const SOURCE_TYPE_SPEAKER_FALLBACK: &str = "speaker_fallback";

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

/// Operational metrics for pending attendee applications (design 10.14, 19.3.6 (5)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingQueueMetrics {
    pub pending_application_count: i64,
    pub pending_oldest_age_secs: i64,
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
                   SELECT event_id, user_id
                     FROM event_participations
                    WHERE status IN ('registered', 'pending', 'waitlisted', 'approved')
                    GROUP BY event_id, user_id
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
                  SELECT event_id, user_id
                    FROM event_participations
                   WHERE status IN ('registered', 'pending', 'waitlisted', 'approved')
                   GROUP BY event_id, user_id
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

    /// Operational metrics for §19.3.6 (5): pending attendee application count and oldest age in seconds.
    /// A row promoted off the waiting list ages from `promoted_at` (v1.7), others from `registered_at`.
    /// The review queue (API-52) stays ordered by `registered_at, id`.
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
               COALESCE(
                 EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.promoted_at, ep.registered_at))))::bigint,
                 0
               ) AS pending_oldest_age_secs
             FROM event_participations ep
             LEFT JOIN attendee_applications a ON a.participation_id = ep.id
             WHERE ep.participation_type = 'attendee' AND ep.status = 'pending'",
        ))
        .one(db)
        .await?
        .ok_or_else(|| ModelError::Message("pending queue metrics query returned no row".into()))?;

        Ok(PendingQueueMetrics {
            pending_application_count: row.pending_application_count,
            pending_oldest_age_secs: row.pending_oldest_age_secs,
        })
    }
}
