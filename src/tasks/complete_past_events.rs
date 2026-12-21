use std::{sync::Arc, time::Duration};

use loco_rs::prelude::*;

use crate::{
    models::events,
    services::{
        analytics::CommunityImpactCache,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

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
        crate::services::contributions::realtime::publish_changes(
            app_context,
            &outcome.contribution_changes,
        );
        if !outcome.completed_event_pids.is_empty() {
            if let Some(cache) = app_context.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
            realtime::publish(
                app_context,
                RealtimeModule::PublicEvents,
                "public:events",
                EventAudience::Public,
            );
            realtime::publish(
                app_context,
                RealtimeModule::AdminDashboard,
                "admin:events",
                EventAudience::AdminOnly,
            );
            realtime::publish_throttled(
                app_context,
                RealtimeModule::Community,
                "community:impact",
                EventAudience::Public,
                Duration::from_secs(5),
            );
            for &event_pid in &outcome.completed_event_pids {
                realtime::publish_event_scoped(
                    app_context,
                    RealtimeModule::EventDetails,
                    event_pid,
                    format!("event:{event_pid}:detail"),
                    EventAudience::Public,
                );
            }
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
