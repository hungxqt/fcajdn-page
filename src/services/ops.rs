//! Operational health and reconciliation snapshot (design 10.10, 19.3). Read-only SQL; the
//! `ops_report` task and the tests share it.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use loco_rs::{config::QueueConfig, environment::Environment, prelude::*};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement,
};
use serde::Serialize;

use crate::{models::attendee_applications, settings::AppSettings};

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
    pub pending_application_count: i64,
    pub pending_oldest_age_secs: i64,
    pub submission_files_stale_pending: i64,
    pub submission_files_unpurged_1h: i64,
    pub submission_files_unpurged_24h: i64,
    pub avatars_stale_pending: i64,
    pub avatars_retired_unpurged_1h: i64,
    pub avatars_retired_unpurged_24h: i64,
    pub event_banners_stale_pending: i64,
    pub event_banners_retired_unpurged_1h: i64,
    pub event_banners_retired_unpurged_24h: i64,
    pub sponsor_logos_stale_pending: i64,
    pub sponsor_logos_retired_unpurged_1h: i64,
    pub sponsor_logos_retired_unpurged_24h: i64,
    pub last_backup_age_secs: Option<i64>,
    pub last_backup_completed_at_unix: Option<i64>,
    pub last_backup_size_bytes: Option<i64>,
    pub backup_stale: bool,
    pub backup_missing: bool,
    /// Informational HTTP rate-limit metrics (`Wave 4 — Finding 28`): never triggers an ops breach.
    pub http_rate_limited_1h: i64,
    pub http_rate_limit_active_buckets: i64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub http_rate_limit_rejected_by_scope: BTreeMap<String, u64>,
    /// Q&A upvote counter reconciliation mismatch (`Wave 5 — Finding 32`).
    pub qa_upvote_count_mismatches: i64,
    /// Organizer ChatOps webhook delivery & circuit-breaker counters (`P3-F03`).
    pub chatops_pending: i64,
    pub chatops_failed_1h: i64,
    pub chatops_expired_leases_5m: i64,
    pub chatops_auto_disabled_endpoints: i64,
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
        if self.sponsor_logos_stale_pending > 0 {
            list.push("sponsor_logos_stale_pending_gt_0");
        }
        if self.sponsor_logos_retired_unpurged_24h > 0 {
            list.push("sponsor_logos_retired_unpurged_24h_gt_0");
        }
        if self.backup_stale {
            list.push("backup_stale");
        }
        if self.backup_missing {
            list.push("backup_missing");
        }
        if self.qa_upvote_count_mismatches > 0 {
            list.push("qa_upvote_count_mismatches_gt_0");
        }
        if self.chatops_expired_leases_5m > 0 {
            list.push("chatops_expired_leases_gt_0");
        }
        if self.chatops_auto_disabled_endpoints > 0 {
            list.push("chatops_auto_disabled_endpoints_gt_0");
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
    sponsor_logos_stale_pending: i64,
    sponsor_logos_retired_unpurged_1h: i64,
    sponsor_logos_retired_unpurged_24h: i64,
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

    if table_exists(&ctx.db, "public.sponsor_logos").await? {
        let row = query_one_row(
            &ctx.db,
            "SELECT
               COUNT(*) FILTER (
                 WHERE status = 'pending'
                   AND upload_expires_at < now() - interval '15 minutes'
               ) AS sponsor_logos_stale_pending,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND purged_at IS NULL
                   AND retired_at < now() - interval '1 hour'
               ) AS sponsor_logos_retired_unpurged_1h,
               COUNT(*) FILTER (
                 WHERE status = 'retired'
                   AND purged_at IS NULL
                   AND retired_at < now() - interval '24 hours'
               ) AS sponsor_logos_retired_unpurged_24h
             FROM sponsor_logos",
        )
        .await?;
        out.sponsor_logos_stale_pending = col_i64(&row, "sponsor_logos_stale_pending")?;
        out.sponsor_logos_retired_unpurged_1h =
            col_i64(&row, "sponsor_logos_retired_unpurged_1h")?;
        out.sponsor_logos_retired_unpurged_24h =
            col_i64(&row, "sponsor_logos_retired_unpurged_24h")?;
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
    let pending_breakdown = attendee_applications::Model::pending_queue_metrics(&ctx.db).await?;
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
    let http_rl_metrics = if table_exists(&ctx.db, "public.http_rate_limits").await? {
        crate::models::http_rate_limits::Model::collect_metrics(&ctx.db).await?
    } else {
        crate::models::http_rate_limits::HttpRateLimitMetrics::default()
    };
    let qa_upvote_count_mismatches = if table_exists(&ctx.db, "public.event_questions").await? {
        crate::models::event_questions::Model::upvote_counter_mismatch_count(&ctx.db).await?
    } else {
        0
    };
    let (
        chatops_pending,
        chatops_failed_1h,
        chatops_expired_leases_5m,
        chatops_auto_disabled_endpoints,
    ) = if table_exists(&ctx.db, "public.chatops_deliveries").await?
        && table_exists(&ctx.db, "public.chatops_endpoints").await?
    {
        let row = query_one_row(
            &ctx.db,
            "SELECT
               (SELECT COUNT(*) FROM chatops_deliveries WHERE status = 'pending') AS chatops_pending,
               (SELECT COUNT(*) FROM chatops_deliveries WHERE status = 'failed' AND updated_at > now() - interval '1 hour') AS chatops_failed_1h,
               (SELECT COUNT(*) FROM chatops_deliveries WHERE status = 'delivering' AND lease_expires_at < now() - interval '5 minutes') AS chatops_expired_leases_5m,
               (SELECT COUNT(*) FROM chatops_endpoints WHERE is_enabled = false AND auto_disabled_reason = 'consecutive_permanent_failures') AS chatops_auto_disabled_endpoints",
        )
        .await?;
        (
            col_i64(&row, "chatops_pending")?,
            col_i64(&row, "chatops_failed_1h")?,
            col_i64(&row, "chatops_expired_leases_5m")?,
            col_i64(&row, "chatops_auto_disabled_endpoints")?,
        )
    } else {
        (0, 0, 0, 0)
    };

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
        pending_application_count: pending_breakdown.pending_application_count,
        pending_oldest_age_secs: pending_breakdown.pending_oldest_age_secs,
        submission_files_stale_pending: storage_metrics.submission_files_stale_pending,
        submission_files_unpurged_1h: storage_metrics.submission_files_unpurged_1h,
        submission_files_unpurged_24h: storage_metrics.submission_files_unpurged_24h,
        avatars_stale_pending: storage_metrics.avatars_stale_pending,
        avatars_retired_unpurged_1h: storage_metrics.avatars_retired_unpurged_1h,
        avatars_retired_unpurged_24h: storage_metrics.avatars_retired_unpurged_24h,
        event_banners_stale_pending: storage_metrics.event_banners_stale_pending,
        event_banners_retired_unpurged_1h: storage_metrics.event_banners_retired_unpurged_1h,
        event_banners_retired_unpurged_24h: storage_metrics.event_banners_retired_unpurged_24h,
        sponsor_logos_stale_pending: storage_metrics.sponsor_logos_stale_pending,
        sponsor_logos_retired_unpurged_1h: storage_metrics.sponsor_logos_retired_unpurged_1h,
        sponsor_logos_retired_unpurged_24h: storage_metrics.sponsor_logos_retired_unpurged_24h,
        last_backup_age_secs: backup_metrics.last_backup_age_secs,
        last_backup_completed_at_unix: backup_metrics.last_backup_completed_at_unix,
        last_backup_size_bytes: backup_metrics.last_backup_size_bytes,
        backup_stale: backup_metrics.backup_stale,
        backup_missing: backup_metrics.backup_missing,
        http_rate_limited_1h: http_rl_metrics.rejected_1h,
        http_rate_limit_active_buckets: http_rl_metrics.active_buckets,
        http_rate_limit_rejected_by_scope: http_rl_metrics.rejected_by_scope,
        qa_upvote_count_mismatches,
        chatops_pending,
        chatops_failed_1h,
        chatops_expired_leases_5m,
        chatops_auto_disabled_endpoints,
    })
}
