//! Scheduled avatar cleanup and daily `avatars/` storage inventory sweep
//! (design 4.6, 5.9, 8.18.3, 8.18.6, 10.16, 13.6).

use loco_rs::prelude::*;

use crate::services::avatars;

pub struct AvatarCleanup;

#[async_trait]
impl Task for AvatarCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "avatar_cleanup".to_string(),
            detail: "Expire timed-out pending avatar uploads, purge retired avatar objects after \
                     grace, and run daily avatars/ inventory sweeps.
Usage:
cargo loco task avatar_cleanup [mode:inventory]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let inventory_mode = vars
            .cli_arg("mode")
            .is_ok_and(|v| v.eq_ignore_ascii_case("inventory"))
            || vars.cli_arg("inventory").is_ok_and(|v| v == "true");

        let cleanup = avatars::run_cleanup(app_context).await?;
        let inventory = if inventory_mode {
            Some(avatars::run_inventory_sweep(app_context).await?)
        } else {
            None
        };

        tracing::info!(
            inventory_mode,
            expired_pending = cleanup.expired_pending,
            purged_objects = cleanup.purged_objects,
            failed_purge_objects = cleanup.failed_purge_objects,
            overdue_failures = cleanup.overdue_failures,
            pending_oldest_age_secs = ?cleanup.pending_oldest_age_secs,
            retired_unpurged_count = cleanup.retired_unpurged_count,
            inventory_scanned = inventory.as_ref().map(|i| i.scanned_objects),
            inventory_re_deleted = inventory.as_ref().map(|i| i.re_deleted_retired),
            inventory_quarantined_orphans = inventory.as_ref().map(|i| i.quarantined_orphans),
            "avatar_cleanup task finished"
        );
        Ok(())
    }
}
