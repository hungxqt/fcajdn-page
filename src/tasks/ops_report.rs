use loco_rs::prelude::*;

use crate::services::ops::{self, OpsSummary};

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
        let snapshot = ops::collect_snapshot(app_context).await?;
        let summary = OpsSummary::new(&snapshot);
        let healthy = summary.healthy;
        let breaches = summary.breaches.clone();
        let json = serde_json::to_string(&summary)
            .map_err(|e| Error::string(&format!("serialize ops_report: {e}")))?;
        println!("{json}");

        let dry_run = vars.cli_arg("dry_run").is_ok_and(|v| v == "true");
        let (stalled_events, stalled_alerts_emitted) =
            ops::emit_stalled_pending_alerts(app_context, dry_run).await?;

        if healthy {
            tracing::info!(
                task = "ops_report",
                healthy = true,
                outbox_pending = snapshot.outbox_pending,
                email_pending = snapshot.email_pending,
                queue_queued = snapshot.queue_queued,
                pending_application_count = snapshot.pending_application_count,
                pending_oldest_age_secs = snapshot.pending_oldest_age_secs,
                stalled_events,
                stalled_alerts_emitted,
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
            queue_failed_1h = snapshot.queue_failed_1h,
            queue_failed_total = snapshot.queue_failed_total,
            queue_table_missing = snapshot.queue_table_missing,
            registration_counter_drift = snapshot.registration_counter_drift,
            approved_speaker_count_drift = snapshot.approved_speaker_count_drift,
            published_without_outbox = snapshot.published_without_outbox,
            attendee_without_application = snapshot.attendee_without_application,
            attendee_decision_mismatch = snapshot.attendee_decision_mismatch,
            attendee_self_review = snapshot.attendee_self_review,
            active_participation_duplicates = snapshot.active_participation_duplicates,
            pending_application_count = snapshot.pending_application_count,
            pending_oldest_age_secs = snapshot.pending_oldest_age_secs,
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
