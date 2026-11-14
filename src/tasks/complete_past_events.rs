use loco_rs::prelude::*;

use crate::models::events;

/// Scheduler job (design 10.1): `published` events whose `ends_at` has passed become
/// `completed`. Idempotent; safe to run concurrently with itself.
pub struct CompletePastEvents;

#[async_trait]
impl Task for CompletePastEvents {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "complete_past_events".to_string(),
            detail: "Mark published events whose ends_at has passed as completed.
Usage:
cargo loco task complete_past_events"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let count = events::Model::complete_past(&app_context.db).await?;
        tracing::info!(
            task = "complete_past_events",
            completed = count,
            "complete_past_events finished"
        );
        Ok(())
    }
}
