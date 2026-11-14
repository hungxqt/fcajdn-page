use loco_rs::{config::QueueConfig, prelude::*};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement,
};
use serde::Serialize;

/// Snapshot of operational health metrics (design 10.10) and reconciliation invariants (19.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpsSnapshot {
    pub outbox_pending: i64,
    pub outbox_processing: i64,
    pub outbox_failed: i64,
    pub outbox_oldest_unfinished_age_secs: i64,
    pub email_pending: i64,
    pub email_sending: i64,
    pub email_sent_1h: i64,
    pub email_failed_1h: i64,
    pub email_pending_stale_1h: i64,
    pub expired_outbox_leases_5m: i64,
    pub expired_email_leases_5m: i64,
    pub queue_queued: i64,
    pub queue_backlog_5m: i64,
    pub queue_failed: i64,
    pub registration_counter_drift: i64,
    pub published_without_outbox: i64,
    pub speaker_without_profile: i64,
}

#[derive(Debug, Clone, Serialize)]
struct OpsSummary<'a> {
    healthy: bool,
    breaches: Vec<&'static str>,
    metrics: &'a OpsSnapshot,
}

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
        if self.expired_outbox_leases_5m > 0 {
            list.push("expired_outbox_leases_gt_0");
        }
        if self.expired_email_leases_5m > 0 {
            list.push("expired_email_leases_gt_0");
        }
        if self.queue_backlog_5m > 0 {
            list.push("queue_backlog_5m_gt_0");
        }
        if self.queue_failed > 0 {
            list.push("queue_failed_gt_0");
        }
        if self.registration_counter_drift > 0 {
            list.push("registration_counter_drift_gt_0");
        }
        if self.published_without_outbox > 0 {
            list.push("published_without_outbox_gt_0");
        }
        if self.speaker_without_profile > 0 {
            list.push("speaker_without_profile_gt_0");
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

async fn query_queue_metrics<C: ConnectionTrait>(db: &C) -> Result<(i64, i64, i64)> {
    let exists_row = query_one_row(
        db,
        "SELECT to_regclass('pg_loco_queue') IS NOT NULL AS exists",
    )
    .await?;
    if !exists_row.try_get::<bool>("", "exists")? {
        return Ok((0, 0, 0));
    }
    let row = query_one_row(
        db,
        "SELECT
           COUNT(*) FILTER (WHERE status = 'queued') AS queue_queued,
           COUNT(*) FILTER (WHERE status = 'queued' AND run_at < now() - interval '5 minutes') AS queue_backlog_5m,
           COUNT(*) FILTER (WHERE status = 'failed') AS queue_failed
         FROM pg_loco_queue",
    )
    .await?;
    Ok((
        col_i64(&row, "queue_queued")?,
        col_i64(&row, "queue_backlog_5m")?,
        col_i64(&row, "queue_failed")?,
    ))
}

async fn collect_queue_metrics(ctx: &AppContext) -> Result<(i64, i64, i64)> {
    let Some(QueueConfig::Postgres(q)) = &ctx.config.queue else {
        return Ok((0, 0, 0));
    };
    if q.uri == ctx.config.database.uri {
        return query_queue_metrics(&ctx.db).await;
    }
    let mut opt = ConnectOptions::new(q.uri.clone());
    opt.max_connections(1).sqlx_logging(false);
    let qdb: DatabaseConnection = Database::connect(opt).await?;
    let res = query_queue_metrics(&qdb).await;
    let _ = qdb.close().await;
    res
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
              LEFT JOIN event_registrations r ON r.event_id = e.id
              GROUP BY e.id
              HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
            ) AS drift) AS registration_counter_drift,
           (SELECT COUNT(*) FROM events e
             WHERE e.status IN ('published', 'cancelled', 'completed')
               AND e.published_at > now() - interval '30 days'
               AND NOT EXISTS (
                 SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text
               )) AS published_without_outbox,
           (SELECT COUNT(*) FROM users u
             WHERE u.role = 'speaker'
               AND NOT EXISTS (
                 SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id
               )) AS speaker_without_profile",
    )
    .await?;

    let (queue_queued, queue_backlog_5m, queue_failed) = collect_queue_metrics(ctx).await?;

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
        email_pending_stale_1h: col_i64(&email_row, "email_pending_stale_1h")?,
        expired_outbox_leases_5m: col_i64(&outbox_row, "expired_outbox_leases_5m")?,
        expired_email_leases_5m: col_i64(&email_row, "expired_email_leases_5m")?,
        queue_queued,
        queue_backlog_5m,
        queue_failed,
        registration_counter_drift: col_i64(&inv_row, "registration_counter_drift")?,
        published_without_outbox: col_i64(&inv_row, "published_without_outbox")?,
        speaker_without_profile: col_i64(&inv_row, "speaker_without_profile")?,
    })
}

/// On-demand operational health & reconciliation check (design 10.10, 19.3).
/// Prints a single-line JSON report to stdout and exits non-zero when any threshold is breached
/// (unless `allow_degraded:true` is passed).
pub struct OpsReport;

#[async_trait]
impl Task for OpsReport {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "ops_report".to_string(),
            detail:
                "Collect design 10.10 and 19.3 health metrics as JSON; fails on threshold breach.
Usage:
cargo loco task ops_report [allow_degraded:true]"
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let snapshot = collect_snapshot(app_context).await?;
        let breaches = snapshot.breaches();
        let healthy = breaches.is_empty();
        let summary = OpsSummary {
            healthy,
            breaches: breaches.clone(),
            metrics: &snapshot,
        };
        let json = serde_json::to_string(&summary)
            .map_err(|e| Error::string(&format!("serialize ops_report: {e}")))?;
        println!("{json}");

        if healthy {
            tracing::info!(
                task = "ops_report",
                healthy = true,
                outbox_pending = snapshot.outbox_pending,
                email_pending = snapshot.email_pending,
                queue_queued = snapshot.queue_queued,
                "ops_report finished"
            );
            return Ok(());
        }

        tracing::warn!(
            task = "ops_report",
            healthy = false,
            breaches = ?breaches,
            outbox_oldest_unfinished_age_secs = snapshot.outbox_oldest_unfinished_age_secs,
            outbox_failed = snapshot.outbox_failed,
            email_failed_1h = snapshot.email_failed_1h,
            email_sent_1h = snapshot.email_sent_1h,
            email_pending_stale_1h = snapshot.email_pending_stale_1h,
            expired_outbox_leases_5m = snapshot.expired_outbox_leases_5m,
            expired_email_leases_5m = snapshot.expired_email_leases_5m,
            queue_backlog_5m = snapshot.queue_backlog_5m,
            queue_failed = snapshot.queue_failed,
            registration_counter_drift = snapshot.registration_counter_drift,
            published_without_outbox = snapshot.published_without_outbox,
            speaker_without_profile = snapshot.speaker_without_profile,
            "ops_report threshold breach"
        );

        let allow_degraded = vars.cli_arg("allow_degraded").is_ok_and(|v| v == "true");
        if allow_degraded {
            return Ok(());
        }
        Err(Error::string(&format!(
            "ops_report threshold breach: {}",
            breaches.join(", ")
        )))
    }
}
