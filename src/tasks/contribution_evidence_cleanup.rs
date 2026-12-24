//! Scheduled contribution evidence cleanup and daily `contribution-evidence/` inventory sweep
//! (ADR-057; design 4.9; plan R3-2, R3-5).

use loco_rs::prelude::*;

use crate::services::contributions::evidence;

pub struct ContributionEvidenceCleanup;

#[async_trait]
impl Task for ContributionEvidenceCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "contribution_evidence_cleanup".to_string(),
            detail: "Expire pending contribution evidence past its deadline and delete its \
                     objects; with mode:inventory, also list contribution-evidence/, delete the \
                     objects of expired rows and log objects without a row (never deleted).
Usage:
cargo loco task contribution_evidence_cleanup [mode:inventory]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let inventory_mode = vars
            .cli_arg("mode")
            .is_ok_and(|v| v.eq_ignore_ascii_case("inventory"));

        let pending = evidence::run_pending_cleanup(app_context).await?;
        let inventory = if inventory_mode {
            Some(evidence::run_inventory(app_context).await?)
        } else {
            None
        };

        tracing::info!(
            inventory_mode,
            expired_rows = pending.expired_rows,
            deleted_objects = pending.deleted_objects,
            inventory_scanned = inventory.as_ref().map(|i| i.scanned_objects),
            inventory_deleted_expired = inventory.as_ref().map(|i| i.deleted_expired),
            inventory_quarantined_orphans = inventory.as_ref().map(|i| i.quarantined_orphans),
            "contribution_evidence_cleanup task finished"
        );
        Ok(())
    }
}
