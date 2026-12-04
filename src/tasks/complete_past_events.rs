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
        let outcome = events::Model::complete_past_with_outbox(&app_context.db).await?;
        for outbox_id in &outcome.outbox_event_ids {
            crate::services::outbox::enqueue_after_commit(app_context, *outbox_id).await;
        }
        tracing::info!(
            task = "complete_past_events",
            completed = outcome.completed_count,
            outbox_enqueued = outcome.outbox_event_ids.len(),
            "complete_past_events finished"
        );
        Ok(())
    }
}
