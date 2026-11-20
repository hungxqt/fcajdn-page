//! Stalled-pending admin alert task (`reconcile_waitlist`, design `5.13.4`, `9.14`, `10.20.2`).
//!
//! The curated registration model has no waiting list and no automatic promotion (`INV-06`), so
//! the former FIFO reconciliation phase is gone. What remains is the deduplicated
//! `admin.stalled_pending_alert` emission (`24h` cooldown, 0 PII) for live `published` events with
//! pending applications older than `pending_review_threshold_hours`. The task keeps its name
//! until Task 8 moves the alert into its own task and Phase 2 deletes this file.

use loco_rs::prelude::*;

use crate::services::ops;

pub struct ReconcileWaitlist;

#[async_trait]
impl Task for ReconcileWaitlist {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "reconcile_waitlist".to_string(),
            detail: "Emit deduplicated admin stalled-pending alerts (nobody is auto-promoted).
Usage:
cargo loco task reconcile_waitlist [dry_run:true]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let dry_run = vars.cli_arg("dry_run").is_ok_and(|v| v == "true");

        let (stalled_events, alerts_emitted) =
            ops::emit_stalled_pending_alerts(app_context, dry_run).await?;

        tracing::info!(
            task = "reconcile_waitlist",
            dry_run,
            stalled_events,
            alerts_emitted,
            "reconcile_waitlist finished"
        );
        Ok(())
    }
}
