//! 5-minute scheduler job evaluating pending/stalled queue thresholds and email delivery spikes.

use loco_rs::prelude::*;

use crate::services::chatops::triggers;

pub struct ChatopsThresholdSweep;

#[async_trait]
impl Task for ChatopsThresholdSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "chatops_threshold_sweep".to_string(),
            detail:
                "Evaluate pending application/CFP thresholds, stalled reviews, and email failure spikes for ChatOps alerts.
Usage:
cargo loco task chatops_threshold_sweep"
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let report = triggers::evaluate_threshold_sweeps(app_context)
            .await
            .map_err(|e| Error::Message(format!("chatops_threshold_sweep failed: {e}")))?;
        tracing::info!(
            task = "chatops_threshold_sweep",
            queued = report.queued,
            deduplicated = report.deduplicated,
            "chatops_threshold_sweep finished"
        );
        Ok(())
    }
}
