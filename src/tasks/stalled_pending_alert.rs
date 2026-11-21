//! Emit deduplicated alerts for events with old pending attendee applications.

use loco_rs::prelude::*;

use crate::services::ops;

pub struct StalledPendingAlert;

#[async_trait]
impl Task for StalledPendingAlert {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "stalled_pending_alert".to_string(),
            detail: "Emit deduplicated alerts for stalled pending applications.\nUsage:\ncargo loco task stalled_pending_alert [dry_run:true]".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let dry_run = vars.cli_arg("dry_run").is_ok_and(|v| v == "true");
        let (stalled_events, alerts_emitted) =
            ops::emit_stalled_pending_alerts(ctx, dry_run).await?;
        tracing::info!(
            task = "stalled_pending_alert",
            dry_run,
            stalled_events,
            alerts_emitted,
            "stalled-pending alert task finished"
        );
        Ok(())
    }
}
