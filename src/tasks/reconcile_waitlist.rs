//! Legacy no-op task retained until Phase 2 removes waitlist reconciliation.
//!
//! The curated registration model has no waiting list and no automatic promotion (`INV-06`), so
//! the former FIFO reconciliation phase is gone. What remains is the deduplicated
//! `admin.stalled_pending_alert` emission (`24h` cooldown, 0 PII) for live `published` events with
//! pending applications older than `pending_review_threshold_hours`. The task keeps its name
//! until Task 8 moves the alert into its own task and Phase 2 deletes this file.

use loco_rs::prelude::*;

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
        let _ = (app_context, vars);
        tracing::info!(
            task = "reconcile_waitlist",
            "no waitlist reconciliation is performed"
        );
        Ok(())
    }
}
