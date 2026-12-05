//! 1-minute scheduler job reclaiming expired ChatOps leases and re-enqueueing due deliveries.

use loco_rs::prelude::*;

use crate::{
    models::chatops_deliveries,
    settings::AppSettings,
    workers::chatops_dispatch::{ChatOpsDispatchArgs, ChatOpsDispatchWorker},
};

pub struct ChatopsSweep;

/// Outcome counts of a `chatops_sweep` execution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatopsSweepReport {
    pub reclaimed_leases: u64,
    pub enqueued: usize,
    pub enqueue_failures: usize,
}

/// Reclaim expired leases and re-enqueue due `chatops_deliveries`. Callable from both CLI/cron
/// task and integration tests.
///
/// # Errors
/// Returns Loco `Error` on database failure.
pub async fn run_sweep(app_context: &AppContext) -> Result<ChatopsSweepReport> {
    let settings = AppSettings::get(app_context)?;
    if !settings.chatops.enabled {
        return Ok(ChatopsSweepReport::default());
    }

    let (reclaimed_leases, due_ids) = chatops_deliveries::reclaim_and_select_due_ids(
        &app_context.db,
        settings.chatops.sweep_batch_size,
        settings.chatops.requeue_after_seconds,
    )
    .await
    .map_err(|e| Error::Message(format!("chatops_sweep DB query failed: {e}")))?;

    let mut enqueued = 0usize;
    let mut enqueue_failures = 0usize;
    for delivery_id in due_ids {
        let args = ChatOpsDispatchArgs { delivery_id };
        let key = args.unique_key();
        if let Err(err) = ChatOpsDispatchWorker::perform_later_unique(app_context, args, key).await
        {
            enqueue_failures += 1;
            tracing::warn!(
                delivery_id,
                error = %err,
                "chatops_sweep: failed to enqueue ChatOpsDispatchWorker"
            );
        } else {
            enqueued += 1;
        }
    }

    tracing::info!(
        task = "chatops_sweep",
        reclaimed_leases,
        enqueued,
        enqueue_failures,
        "chatops_sweep finished"
    );

    Ok(ChatopsSweepReport {
        reclaimed_leases,
        enqueued,
        enqueue_failures,
    })
}

#[async_trait]
impl Task for ChatopsSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "chatops_sweep".to_string(),
            detail: "Reclaim expired ChatOps worker leases and enqueue due webhook deliveries.
Usage:
cargo loco task chatops_sweep"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let _ = run_sweep(app_context).await?;
        Ok(())
    }
}
