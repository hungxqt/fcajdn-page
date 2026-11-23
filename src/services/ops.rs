//! Operational health and reconciliation snapshot (design 10.10, 19.3). Read-only SQL; the
//! `ops_report` task and the tests share it.

use std::{sync::Arc, time::Duration};

use chrono::Utc;
use loco_rs::{config::QueueConfig, environment::Environment, prelude::*};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, EntityTrait,
    QuerySelect, Statement,
};
use serde::Serialize;

use crate::{
    models::{attendee_applications, events, outbox_events},
    services::{begin_locking_tx, outbox},
    settings::AppSettings,
};

pub const EMAIL_BOUNCES_24H_THRESHOLD: i64 = 5;
pub const EMAIL_COMPLAINTS_24H_THRESHOLD: i64 = 0;

/// Bounded 1-connection pool targeting `QUEUE_URL` (`app_queue`) so `API-101` / `ops_report`
/// reads `loco_queue.pg_loco_queue` without opening a transient TCP/SCRAM session per call
/// while preserving `app_runtime` vs `app_queue` PostgreSQL 17 role isolation (`V42`).
#[derive(Debug, Clone)]
pub struct QueueMonitorPool(DatabaseConnection);

impl QueueMonitorPool {
    /// Open a lazy 1-connection pool when `config.queue` is a PostgreSQL queue with a distinct
    /// URI from `config.database.uri`.
    ///
    /// # Errors
    /// Propagates SeaORM connection option/pool initialization errors.
    pub async fn connect_from_config(config: &loco_rs::config::Config) -> Result<Option<Self>> {
        let Some(QueueConfig::Postgres(q)) = &config.queue else {
            return Ok(None);
        };
        if q.uri == config.database.uri {
            return Ok(None);
        }
        let mut opt = ConnectOptions::new(q.uri.clone());
        opt.max_connections(1)
            .min_connections(0)
            .connect_timeout(Duration::from_secs(2))
            .acquire_timeout(Duration::from_secs(3))
            .idle_timeout(Duration::from_secs(300))
            .connect_lazy(true)
            .sqlx_logging(false);
        let conn = Database::connect(opt).await?;
        Ok(Some(Self(conn)))
    }
}

/// Snapshot of operational health metrics (design 10.10) and reconciliation invariants (19.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct OpsSnapshot {
    pub outbox_pending: i64,
    pub outbox_processing: i64,
    pub outbox_failed: i64,
    pub outbox_oldest_unfinished_age_secs: i64,
    pub email_pending: i64,
    pub email_sending: i64,
    pub email_sent_1h: i64,
    pub email_failed_1h: i64,
    pub email_bounces_24h: i64,
    pub email_complaints_24h: i64,
    pub email_pending_stale_1h: i64,
    pub expired_outbox_leases_5m: i64,
    pub expired_email_leases_5m: i64,
    pub queue_queued: i64,
    pub queue_backlog_5m: i64,
    /// Failed jobs updated within the last hour (alerting metric).
    pub queue_failed_1h: i64,
    /// All failed jobs still retained (Loco `failed_days`); informational only.
    pub queue_failed_total: i64,
    /// `pg_loco_queue` is absent where a Postgres queue is required (production). A mis-pointed
    /// `QUEUE_URL` must not read as healthy.
    pub queue_table_missing: bool,
    pub registration_counter_drift: i64,
    pub approved_speaker_count_drift: i64,
    pub published_without_outbox: i64,
    pub attendee_without_application: i64,
    pub attendee_decision_mismatch: i64,
    pub attendee_self_review: i64,
    pub active_participation_duplicates: i64,
    pub waitlisted_with_active_conflict: i64,
    pub waitlisted_without_application: i64,
    pub orphan_requested_fallbacks: i64,
    pub activated_fallback_mismatch: i64,
    pub waitlist_promotion_stall: i64,
    pub pending_application_count: i64,
    pub pending_oldest_age_secs: i64,
    pub stalled_pending_count: i64,
    pub v110_capacity_invariant_drift: i64,
    pub submission_files_stale_pending: i64,
    pub submission_files_unpurged_1h: i64,
    pub submission_files_unpurged_24h: i64,
    pub avatars_stale_pending: i64,
    pub avatars_retired_unpurged_1h: i64,
    pub avatars_retired_unpurged_24h: i64,
    pub event_banners_stale_pending: i64,
    pub event_banners_retired_unpurged_1h: i64,
    pub event_banners_retired_unpurged_24h: i64,
    pub last_backup_age_secs: Option<i64>,
    pub last_backup_completed_at_unix: Option<i64>,
    pub last_backup_size_bytes: Option<i64>,
    pub backup_stale: bool,
    pub backup_missing: bool,
}

/// Serialised `ops_report` output: the verdict, the breached threshold names and the counts.
#[derive(Debug, Clone, Serialize)]
pub struct OpsSummary<'a> {
    pub healthy: bool,
    pub breaches: Vec<&'static str>,
    pub metrics: &'a OpsSnapshot,
}

impl<'a> OpsSummary<'a> {
    #[must_use]
    pub fn new(snapshot: &'a OpsSnapshot) -> Self {
        let breaches = snapshot.breaches();
        Self {
            healthy: breaches.is_empty(),
            breaches,
            metrics: snapshot,
        }
    }
}

/// More than this many `pg_loco_queue` jobs failing within the last hour is an abnormal
/// increase (design 10.10). One or two failed auth emails after a short SMTP blip are normal.
pub const QUEUE_FAILED_1H_THRESHOLD: i64 = 3;

impl OpsSnapshot {
    /// Returns every breached threshold name per design 10.10 and 19.3.
    #[must_use]
    pub fn breaches(&self) -> Vec<&'static str> {
        let mut list = Vec::new();
        if self.outbox_oldest_unfinished_age_secs > 600 {
            list.push("outbox_oldest_unfinished_gt_600s");
        }
        if self.outbox_failed > 0 {
            list.push("outbox_failed_gt_0");
        }
        if self.email_pending_stale_1h > 0 {
            list.push("email_pending_stale_1h_gt_0");
        }
        if self.email_failed_1h > 0 && self.email_failed_1h * 20 > self.email_sent_1h.max(1) {
            list.push("email_failed_1h_gt_5pct");
        }
        if self.email_bounces_24h > EMAIL_BOUNCES_24H_THRESHOLD {
            list.push("email_bounces_24h_gt_5");
        }
        if self.email_complaints_24h > EMAIL_COMPLAINTS_24H_THRESHOLD {
            list.push("email_complaints_24h_gt_0");
        }
        if self.expired_outbox_leases_5m > 0 {
            list.push("expired_outbox_leases_gt_0");
        }
        if self.expired_email_leases_5m > 0 {
            list.push("expired_email_leases_gt_0");
        }
        if self.queue_backlog_5m > 0 {
            list.push("queue_backlog_5m_gt_0");
        }
        if self.queue_failed_1h > QUEUE_FAILED_1H_THRESHOLD {
            list.push("queue_failed_1h_gt_3");
        }
        if self.queue_table_missing {
            list.push("queue_table_missing");
        }
        if self.registration_counter_drift > 0 {
            list.push("registration_counter_drift_gt_0");
        }
        if self.approved_speaker_count_drift > 0 {
            list.push("approved_speaker_count_drift_gt_0");
        }
        if self.published_without_outbox > 0 {
            list.push("published_without_outbox_gt_0");
        }
        if self.attendee_without_application > 0 {
            list.push("attendee_without_application_gt_0");
        }
        if self.attendee_decision_mismatch > 0 {
            list.push("attendee_decision_mismatch_gt_0");
        }
        if self.attendee_self_review > 0 {
            list.push("attendee_self_review_gt_0");
        }
        if self.active_participation_duplicates > 0 {
            list.push("active_participation_duplicates_gt_0");
        }
        if self.v110_capacity_invariant_drift > 0 {
            list.push("v110_capacity_invariant_drift_gt_0");
        }
        if self.waitlisted_with_active_conflict > 0 {
            list.push("waitlisted_with_active_conflict_gt_0");
        }
        if self.waitlisted_without_application > 0 {
            list.push("waitlisted_without_application_gt_0");
        }
        if self.orphan_requested_fallbacks > 0 {
            list.push("orphan_requested_fallbacks_gt_0");
        }
        if self.activated_fallback_mismatch > 0 {
            list.push("activated_fallback_mismatch_gt_0");
        }
        if self.submission_files_stale_pending > 0 {
            list.push("submission_files_stale_pending_gt_0");
        }
        if self.submission_files_unpurged_24h > 0 {
            list.push("submission_files_unpurged_24h_gt_0");
        }
        if self.avatars_stale_pending > 0 {
            list.push("avatars_stale_pending_gt_0");
        }
        if self.avatars_retired_unpurged_24h > 0 {
            list.push("avatars_retired_unpurged_24h_gt_0");
        }
        if self.event_banners_stale_pending > 0 {
            list.push("event_banners_stale_pending_gt_0");
        }
        if self.event_banners_retired_unpurged_24h > 0 {
            list.push("event_banners_retired_unpurged_24h_gt_0");
        }
        if self.backup_stale {
            list.push("backup_stale");
        }
        if self.backup_missing {
            list.push("backup_missing");
        }
        list
    }
}

async fn query_one_row<C: ConnectionTrait>(db: &C, sql: &str) -> Result<sea_orm::QueryResult> {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await?
        .ok_or_else(|| Error::string("monitoring query returned no row"))
}

fn col_i64(row: &sea_orm::QueryResult, name: &str) -> Result<i64> {
    row.try_get::<i64>("", name).map_err(Into::into)
}

#[derive(Debug, Clone, Copy, Default)]
struct QueueMetrics {
    queued: i64,
    backlog_5m: i64,
    failed_1h: i64,
    failed_total: i64,
    table_missing: bool,
}

async fn query_queue_metrics<C: ConnectionTrait>(db: &C, required: bool) -> Result<QueueMetrics> {
    let exists_row = query_one_row(
        db,
        "SELECT to_regclass('pg_loco_queue') IS NOT NULL AS exists",
    )
    .await?;
    if !exists_row.try_get::<bool>("", "exists")? {
        return Ok(QueueMetrics {
            table_missing: required,
            ..QueueMetrics::default()
        });
    }
    let row = query_one_row(
        db,
        "SELECT
           COUNT(*) FILTER (WHERE status = 'queued') AS queue_queued,
           COUNT(*) FILTER (WHERE status = 'queued' AND run_at < now() - interval '5 minutes') AS queue_backlog_5m,
           COUNT(*) FILTER (WHERE status = 'failed' AND updated_at > now() - interval '1 hour') AS queue_failed_1h,
           COUNT(*) FILTER (WHERE status = 'failed') AS queue_failed_total
         FROM pg_loco_queue",
    )
    .await?;
    Ok(QueueMetrics {
        queued: col_i64(&row, "queue_queued")?,
        backlog_5m: col_i64(&row, "queue_backlog_5m")?,
        failed_1h: col_i64(&row, "queue_failed_1h")?,
        failed_total: col_i64(&row, "queue_failed_total")?,
        table_missing: false,
    })
}

async fn collect_queue_metrics(ctx: &AppContext) -> Result<QueueMetrics> {
    let Some(QueueConfig::Postgres(q)) = &ctx.config.queue else {
        return Ok(QueueMetrics::default());
    };
    let required = ctx.environment == Environment::Production;
    if q.uri == ctx.config.database.uri {
        return query_queue_metrics(&ctx.db, required).await;
    }
    if let Some(pool) = ctx.shared_store.get::<Arc<QueueMonitorPool>>() {
        return query_queue_metrics(&pool.0, required).await;
    }
    let mut opt = ConnectOptions::new(q.uri.clone());
    opt.max_connections(1).sqlx_logging(false);
    let qdb: DatabaseConnection = Database::connect(opt).await?;
    let res = query_queue_metrics(&qdb, required).await;
    let _ = qdb.close().await;
    res
}

#[derive(Debug, Clone, Copy, Default)]
struct WaitlistOpsMetrics {
    waitlisted_with_active_conflict: i64,
    waitlisted_without_application: i64,
    orphan_requested_fallbacks: i64,
    activated_fallback_mismatch: i64,
    waitlist_promotion_stall: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct StorageCleanupMetrics {
    submission_files_stale_pending: i64,
    submission_files_unpurged_1h: i64,
    submission_files_unpurged_24h: i64,
    avatars_stale_pending: i64,
    avatars_retired_unpurged_1h: i64,
    avatars_retired_unpurged_24h: i64,
    event_banners_stale_pending: i64,
    event_banners_retired_unpurged_1h: i64,
    event_banners_retired_unpurged_24h: i64,
}

async fn table_exists<C: ConnectionTrait>(db: &C, qualified_name: &str) -> Result<bool> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT to_regclass($1) IS NOT NULL AS exists",
            [qualified_name.into()],
        ))
        .await?
        .ok_or_else(|| Error::string("to_regclass query returned no row"))?;
    row.try_get::<bool>("", "exists").map_err(Into::into)
}

async fn collect_waitlist_ops_metrics(ctx: &AppContext) -> Result<WaitlistOpsMetrics> {
    if !table_exists(&ctx.db, "public.speaker_submission_fallbacks").await? {
        return Ok(WaitlistOpsMetrics::default());
    }
    let has_extra_slots = table_exists(&ctx.db, "public.event_extra_slot_allocations").await?;
    let has_two_ledger = table_exists(&ctx.db, "public.events").await?;
    let _ = has_two_ledger;
    let stall_sql = if has_extra_slots {
        "(SELECT COUNT(*) FROM events e
           WHERE e.status = 'published' AND e.starts_at > now()
             AND e.capacity - e.general_registered_count - (
                   SELECT COUNT(*) FROM event_participations p
                     JOIN users u ON u.id = p.user_id
                    WHERE p.event_id = e.id
                      AND p.participation_type = 'attendee'
                      AND p.status = 'pending'
                      AND u.status = 'active'
                      AND NOT EXISTS (
                        SELECT 1 FROM event_extra_slot_allocations esa
                         WHERE esa.participation_id = p.id
                           AND esa.status IN ('allocated', 'consumed')
                      )
                 ) > 0
             AND EXISTS (
                   SELECT 1 FROM event_participations p
                     JOIN users u ON u.id = p.user_id
                    WHERE p.event_id = e.id
                      AND p.participation_type = 'attendee'
                      AND p.status = 'waitlisted'
                      AND u.status = 'active'
                 ))"
    } else {
        "(SELECT COUNT(*) FROM events e
           WHERE e.status = 'published' AND e.starts_at > now()
             AND e.capacity - e.registered_count - (
                   SELECT COUNT(*) FROM event_participations p
                     JOIN users u ON u.id = p.user_id
                    WHERE p.event_id = e.id
                      AND p.participation_type = 'attendee'
                      AND p.status = 'pending'
                      AND u.status = 'active'
                 ) > 0
             AND EXISTS (
                   SELECT 1 FROM event_participations p
                     JOIN users u ON u.id = p.user_id
                    WHERE p.event_id = e.id
                      AND p.participation_type = 'attendee'
                      AND p.status = 'waitlisted'
                      AND u.status = 'active'
                 ))"
    };

    let sql = format!(
        "SELECT
           (SELECT COUNT(*) FROM event_participations p
             WHERE p.status = 'waitlisted'
               AND EXISTS (
                 SELECT 1 FROM event_participations p2
                  WHERE p2.event_id = p.event_id
                    AND p2.user_id = p.user_id
                    AND p2.id <> p.id
                    AND p2.status IN ('registered', 'pending', 'waitlisted', 'approved', 'revision_requested')
               )) AS waitlisted_with_active_conflict,
           (SELECT COUNT(*) FROM event_participations p
              LEFT JOIN attendee_applications a ON a.participation_id = p.id
             WHERE p.participation_type = 'attendee'
               AND p.status = 'waitlisted'
               AND (a.id IS NULL OR a.waitlisted_at IS NULL)) AS waitlisted_without_application,
           (SELECT COUNT(*) FROM speaker_submission_fallbacks f
              JOIN speaker_submissions s ON s.id = f.submission_id
              JOIN event_participations p ON p.id = s.participation_id
             WHERE f.intent_status = 'requested'
               AND p.status NOT IN ('pending', 'revision_requested')) AS orphan_requested_fallbacks,
           (SELECT COUNT(*) FROM speaker_submission_fallbacks f
              LEFT JOIN attendee_applications a ON a.participation_id = f.activated_participation_id
             WHERE f.intent_status = 'activated'
               AND (
                 a.id IS NULL
                 OR a.source_speaker_submission_id IS DISTINCT FROM f.submission_id
                 OR a.source_type <> 'speaker_fallback'
               )) AS activated_fallback_mismatch,
           {stall_sql} AS waitlist_promotion_stall"
    );

    let row = query_one_row(&ctx.db, &sql).await?;
    Ok(WaitlistOpsMetrics {
        waitlisted_with_active_conflict: col_i64(&row, "waitlisted_with_active_conflict")?,
        waitlisted_without_application: col_i64(&row, "waitlisted_without_application")?,
        orphan_requested_fallbacks: col_i64(&row, "orphan_requested_fallbacks")?,
        activated_fallback_mismatch: col_i64(&row, "activated_fallback_mismatch")?,
        waitlist_promotion_stall: col_i64(&row, "waitlist_promotion_stall")?,
    })
}

async fn collect_storage_cleanup_metrics(
    ctx: &AppContext,
    pending_upload_grace_seconds: u64,
) -> Result<StorageCleanupMetrics> {
    let mut out = StorageCleanupMetrics::default();
    let grace_secs = i64::try_from(pending_upload_grace_seconds).unwrap_or(3600);

    if table_exists(&ctx.db, "public.speaker_submission_files").await? {
        let row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT
                   COUNT(*) FILTER (
                     WHERE status = 'pending'
                       AND upload_expires_at + ($1::bigint * interval '1 second') < now() - interval '15 minutes'
                   ) AS submission_files_stale_pending,
                   COUNT(*) FILTER (
                     WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
                       AND object_deleted_at IS NULL
                       AND greatest(ended_at, upload_expires_at + ($1::bigint * interval '1 second')) < now() - interval '1 hour'
                   ) AS submission_files_unpurged_1h,
                   COUNT(*) FILTER (
                     WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
                       AND object_deleted_at IS NULL
                       AND greatest(ended_at, upload_expires_at + ($1::bigint * interval '1 second')) < now() - interval '24 hours'
                   ) AS submission_files_unpurged_24h
                 FROM speaker_submission_files",
                [grace_secs.into()],
            ))
            .await?
            .ok_or_else(|| Error::string("submission_files cleanup query returned no row"))?;
        out.submission_files_stale_pending = col_i64(&row, "submission_files_stale_pending")?;
        out.submission_files_unpurged_1h = col_i64(&row, "submission_files_unpurged_1h")?;
        out.submission_files_unpurged_24h = col_i64(&row, "submission_files_unpurged_24h")?;
    }

    if table_exists(&ctx.db, "public.user_avatars").await? {
        let row = query_one_row(
            &ctx.db,
            "SELECT
               COUNT(*) FILTER (
                 WHERE status = 'pending'
                   AND upload_expires_at < now() - interval '15 minutes'
               ) AS avatars_stale_pending,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND object_key IS NOT NULL
                   AND object_deleted_at IS NULL
                   AND purge_after < now() - interval '1 hour'
               ) AS avatars_retired_unpurged_1h,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND object_key IS NOT NULL
                   AND object_deleted_at IS NULL
                   AND purge_after < now() - interval '24 hours'
               ) AS avatars_retired_unpurged_24h
             FROM user_avatars",
        )
        .await?;
        out.avatars_stale_pending = col_i64(&row, "avatars_stale_pending")?;
        out.avatars_retired_unpurged_1h = col_i64(&row, "avatars_retired_unpurged_1h")?;
        out.avatars_retired_unpurged_24h = col_i64(&row, "avatars_retired_unpurged_24h")?;
    }

    if table_exists(&ctx.db, "public.event_banners").await? {
        let row = query_one_row(
            &ctx.db,
            "SELECT
               COUNT(*) FILTER (
                 WHERE status = 'pending'
                   AND upload_expires_at < now() - interval '15 minutes'
               ) AS event_banners_stale_pending,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND object_deleted_at IS NULL
                   AND purge_after < now() - interval '1 hour'
               ) AS event_banners_retired_unpurged_1h,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND object_deleted_at IS NULL
                   AND purge_after < now() - interval '24 hours'
               ) AS event_banners_retired_unpurged_24h
             FROM event_banners",
        )
        .await?;
        out.event_banners_stale_pending = col_i64(&row, "event_banners_stale_pending")?;
        out.event_banners_retired_unpurged_1h = col_i64(&row, "event_banners_retired_unpurged_1h")?;
        out.event_banners_retired_unpurged_24h =
            col_i64(&row, "event_banners_retired_unpurged_24h")?;
    }

    Ok(out)
}

#[derive(Debug, Clone, Copy, Default)]
struct BackupOpsMetrics {
    last_backup_age_secs: Option<i64>,
    last_backup_completed_at_unix: Option<i64>,
    last_backup_size_bytes: Option<i64>,
    backup_stale: bool,
    backup_missing: bool,
}

async fn collect_backup_metrics(
    ctx: &AppContext,
    max_age_secs: i64,
    freshness_required: bool,
) -> Result<BackupOpsMetrics> {
    if !table_exists(&ctx.db, "public.backup_runs").await? {
        return Ok(BackupOpsMetrics {
            backup_missing: freshness_required,
            ..BackupOpsMetrics::default()
        });
    }
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT
               GREATEST(0::bigint, EXTRACT(EPOCH FROM (now() - completed_at))::bigint) AS age_secs,
               EXTRACT(EPOCH FROM completed_at)::bigint AS completed_unix,
               size_bytes
             FROM backup_runs
            WHERE toc_verified = true
            ORDER BY completed_at DESC, id DESC
            LIMIT 1",
        ))
        .await?;
    let Some(row) = row else {
        return Ok(BackupOpsMetrics {
            backup_missing: freshness_required,
            ..BackupOpsMetrics::default()
        });
    };
    let age_secs = col_i64(&row, "age_secs")?.max(0);
    let completed_unix = col_i64(&row, "completed_unix")?;
    let size_bytes = col_i64(&row, "size_bytes")?;
    Ok(BackupOpsMetrics {
        last_backup_age_secs: Some(age_secs),
        last_backup_completed_at_unix: Some(completed_unix),
        last_backup_size_bytes: Some(size_bytes),
        backup_stale: age_secs > max_age_secs,
        backup_missing: false,
    })
}

/// Collect the operational monitoring and reconciliation snapshot (design 10.10, 19.3).
///
/// # Errors
/// Database query errors.
pub async fn collect_snapshot(ctx: &AppContext) -> Result<OpsSnapshot> {
    let outbox_row = query_one_row(
        &ctx.db,
        "SELECT
           COUNT(*) FILTER (WHERE status = 'pending') AS outbox_pending,
           COUNT(*) FILTER (WHERE status = 'processing') AS outbox_processing,
           COUNT(*) FILTER (WHERE status = 'failed') AS outbox_failed,
           COALESCE(
             EXTRACT(EPOCH FROM (now() - MIN(created_at) FILTER (WHERE status IN ('pending', 'processing'))))::bigint,
             0
           ) AS outbox_oldest_unfinished_age_secs,
           COUNT(*) FILTER (
             WHERE status = 'processing' AND lease_expires_at < now() - interval '5 minutes'
           ) AS expired_outbox_leases_5m
         FROM outbox_events",
    )
    .await?;

    let email_row = query_one_row(
        &ctx.db,
        "SELECT
           COUNT(*) FILTER (WHERE status = 'pending') AS email_pending,
           COUNT(*) FILTER (WHERE status = 'sending') AS email_sending,
           COUNT(*) FILTER (WHERE status = 'sent'   AND sent_at   > now() - interval '1 hour') AS email_sent_1h,
           COUNT(*) FILTER (WHERE status = 'failed' AND failed_at > now() - interval '1 hour') AS email_failed_1h,
           COUNT(*) FILTER (WHERE status = 'pending' AND created_at < now() - interval '1 hour') AS email_pending_stale_1h,
           COUNT(*) FILTER (
             WHERE status = 'sending' AND lease_expires_at < now() - interval '5 minutes'
           ) AS expired_email_leases_5m
         FROM email_notifications",
    )
    .await?;

    let inv_row = query_one_row(
        &ctx.db,
        "SELECT
           (SELECT COUNT(*) FROM (
              SELECT e.id
              FROM events e
              LEFT JOIN event_participations r ON r.event_id = e.id
              GROUP BY e.id
              HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.participation_type = 'attendee' AND r.status = 'registered')
            ) AS drift) AS registration_counter_drift,
           (SELECT COUNT(*) FROM (
              SELECT e.id
              FROM events e
              LEFT JOIN event_participations r ON r.event_id = e.id
              GROUP BY e.id
              HAVING e.approved_speaker_count <> COUNT(r.id) FILTER (WHERE r.participation_type = 'speaker' AND r.status = 'approved')
            ) AS speaker_drift) AS approved_speaker_count_drift,
           (SELECT COUNT(*) FROM events e
             WHERE e.status IN ('published', 'cancelled', 'completed')
               AND e.published_at > now() - interval '30 days'
               AND NOT EXISTS (
                 SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text
               )) AS published_without_outbox",
    )
    .await?;

    let settings = AppSettings::get(ctx)?;
    let queue = collect_queue_metrics(ctx).await?;
    let attendee_inv = attendee_applications::Model::reconcile_invariants(&ctx.db).await?;
    let pending_breakdown = attendee_applications::Model::pending_queue_breakdown(
        &ctx.db,
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let v110_inv = events::Model::reconcile_v110_invariants(&ctx.db).await?;
    let v110_drift = v110_inv.unified_capacity_counter_drift_events
        + v110_inv.extra_slot_counter_drift_events
        + v110_inv.inconsistent_extra_slot_binding_rows
        + v110_inv.dangling_allocated_extra_slots_on_closed_events
        + v110_inv.priority_override_audit_mismatch_rows
        + v110_inv.premature_tickets_on_unconfirmed_rows;
    let wl_metrics = collect_waitlist_ops_metrics(ctx).await?;
    let storage_metrics = collect_storage_cleanup_metrics(
        ctx,
        settings.submission_files.pending_upload_grace_seconds,
    )
    .await?;
    let backup_metrics = collect_backup_metrics(
        ctx,
        settings.metrics.backup_max_age_seconds(),
        settings.metrics.backup_freshness_required,
    )
    .await?;
    let (email_bounces_24h, email_complaints_24h) =
        crate::models::email_delivery_events::Model::count_24h_by_type(&ctx.db).await?;

    Ok(OpsSnapshot {
        outbox_pending: col_i64(&outbox_row, "outbox_pending")?,
        outbox_processing: col_i64(&outbox_row, "outbox_processing")?,
        outbox_failed: col_i64(&outbox_row, "outbox_failed")?,
        outbox_oldest_unfinished_age_secs: col_i64(
            &outbox_row,
            "outbox_oldest_unfinished_age_secs",
        )?,
        email_pending: col_i64(&email_row, "email_pending")?,
        email_sending: col_i64(&email_row, "email_sending")?,
        email_sent_1h: col_i64(&email_row, "email_sent_1h")?,
        email_failed_1h: col_i64(&email_row, "email_failed_1h")?,
        email_bounces_24h,
        email_complaints_24h,
        email_pending_stale_1h: col_i64(&email_row, "email_pending_stale_1h")?,
        expired_outbox_leases_5m: col_i64(&outbox_row, "expired_outbox_leases_5m")?,
        expired_email_leases_5m: col_i64(&email_row, "expired_email_leases_5m")?,
        queue_queued: queue.queued,
        queue_backlog_5m: queue.backlog_5m,
        queue_failed_1h: queue.failed_1h,
        queue_failed_total: queue.failed_total,
        queue_table_missing: queue.table_missing,
        registration_counter_drift: col_i64(&inv_row, "registration_counter_drift")?,
        approved_speaker_count_drift: col_i64(&inv_row, "approved_speaker_count_drift")?,
        published_without_outbox: col_i64(&inv_row, "published_without_outbox")?,
        attendee_without_application: attendee_inv.attendee_without_application,
        attendee_decision_mismatch: attendee_inv.attendee_decision_mismatch,
        attendee_self_review: attendee_inv.attendee_self_review,
        active_participation_duplicates: attendee_inv.active_participation_duplicates,
        waitlisted_with_active_conflict: wl_metrics.waitlisted_with_active_conflict,
        waitlisted_without_application: wl_metrics.waitlisted_without_application,
        orphan_requested_fallbacks: wl_metrics.orphan_requested_fallbacks,
        activated_fallback_mismatch: wl_metrics.activated_fallback_mismatch,
        waitlist_promotion_stall: wl_metrics.waitlist_promotion_stall,
        pending_application_count: pending_breakdown.pending_application_count,
        pending_oldest_age_secs: pending_breakdown.pending_oldest_age_secs,
        stalled_pending_count: pending_breakdown.stalled_pending_count,
        v110_capacity_invariant_drift: v110_drift,
        submission_files_stale_pending: storage_metrics.submission_files_stale_pending,
        submission_files_unpurged_1h: storage_metrics.submission_files_unpurged_1h,
        submission_files_unpurged_24h: storage_metrics.submission_files_unpurged_24h,
        avatars_stale_pending: storage_metrics.avatars_stale_pending,
        avatars_retired_unpurged_1h: storage_metrics.avatars_retired_unpurged_1h,
        avatars_retired_unpurged_24h: storage_metrics.avatars_retired_unpurged_24h,
        event_banners_stale_pending: storage_metrics.event_banners_stale_pending,
        event_banners_retired_unpurged_1h: storage_metrics.event_banners_retired_unpurged_1h,
        event_banners_retired_unpurged_24h: storage_metrics.event_banners_retired_unpurged_24h,
        last_backup_age_secs: backup_metrics.last_backup_age_secs,
        last_backup_completed_at_unix: backup_metrics.last_backup_completed_at_unix,
        last_backup_size_bytes: backup_metrics.last_backup_size_bytes,
        backup_stale: backup_metrics.backup_stale,
        backup_missing: backup_metrics.backup_missing,
    })
}

/// Scan upcoming `published` events (`starts_at > now()`) with stalled pending applications
/// (`age >= pending_review_threshold_hours`) and emit `admin.stalled_pending_alert` outbox rows
/// deduplicated per `(event_id, cooldown_bucket)` (`design 5.13.4`, `10.20.2`).
///
/// Returns `(events_with_stalled, alerts_emitted)`.
///
/// # Errors
/// Database or settings errors.
pub async fn emit_stalled_pending_alerts(
    ctx: &AppContext,
    dry_run: bool,
) -> Result<(usize, usize)> {
    let settings = AppSettings::get(ctx)?;
    let threshold_secs = settings.waitlist.pending_review_threshold_seconds();
    let cooldown_hours = settings.waitlist.stalled_alert_cooldown_hours;
    let batch_size = settings.waitlist.reconcile_batch_size;
    let bucket =
        outbox_events::stalled_alert_cooldown_bucket(Utc::now().timestamp(), cooldown_hours);

    let rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT e.id
  FROM events e
 WHERE e.status = 'published'
   AND e.starts_at > now()
   AND EXISTS (
     SELECT 1
       FROM event_participations ep
       JOIN users u ON u.id = ep.user_id
       LEFT JOIN attendee_applications a ON a.participation_id = ep.id
      WHERE ep.event_id = e.id
        AND ep.participation_type = 'attendee'
        AND ep.status = 'pending'
        AND u.status = 'active'
        AND EXTRACT(EPOCH FROM (now() - COALESCE(a.promoted_at, a.submitted_at, ep.registered_at)))::bigint >= $1::bigint
   )
 ORDER BY e.id ASC
 LIMIT $2::bigint",
            vec![threshold_secs.into(), batch_size.into()],
        ))
        .await?;

    let candidate_ids: Vec<i64> = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<std::result::Result<Vec<_>, _>>()?;

    if dry_run || candidate_ids.is_empty() {
        return Ok((candidate_ids.len(), 0));
    }

    let mut emitted = 0_usize;
    for event_id in &candidate_ids {
        let step: std::result::Result<Option<i64>, crate::errors::AppError> = async {
            let tx = begin_locking_tx(&ctx.db).await?;
            let Some(event) = events::Entity::find_by_id(*event_id)
                .lock_exclusive()
                .one(&tx)
                .await?
            else {
                return Ok(None);
            };
            if !event.is_live_published(Utc::now()) {
                return Ok(None);
            }
            let stats_map = attendee_applications::Model::stalled_pending_stats_by_event_ids(
                &tx,
                &[event.id],
                settings.waitlist.pending_review_threshold_hours,
            )
            .await?;
            if stats_map
                .get(&event.id)
                .map_or(0, |s| s.stalled_pending_count)
                <= 0
            {
                return Ok(None);
            }
            let ob_id =
                outbox::insert_admin_stalled_pending_alert(&tx, event.id, event.pid, bucket)
                    .await?;
            tx.commit().await?;
            Ok(ob_id)
        }
        .await;

        match step {
            Ok(Some(outbox_id)) => {
                emitted += 1;
                outbox::enqueue_after_commit(ctx, outbox_id).await;
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    event_id = *event_id,
                    error_code = err.code(),
                    "stalled pending alert emission skipped on lock/tx contention"
                );
            }
        }
    }

    Ok((candidate_ids.len(), emitted))
}
