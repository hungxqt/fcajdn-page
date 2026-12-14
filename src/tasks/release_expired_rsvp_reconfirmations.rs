//! Scheduled task (`release_expired_rsvp_reconfirmations`): release seats for opt-in events
//! (`rsvp_reconfirmation_auto_release_enabled = TRUE`) whose cutoff deadline has passed (`P1-F04-T05`).
//!
//! Non-responder safety: events with `rsvp_reconfirmation_auto_release_enabled = FALSE` (the default)
//! are never touched.

use async_trait::async_trait;
use loco_rs::{prelude::*, task::TaskInfo};

use crate::services::rsvp_reconfirmation;

pub struct ReleaseExpiredRsvpReconfirmations;

#[async_trait]
impl Task for ReleaseExpiredRsvpReconfirmations {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "release_expired_rsvp_reconfirmations".to_string(),
            detail: "Release expired pending RSVPs on events with opt-in auto-release enabled"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let summary = rsvp_reconfirmation::release_expired_batch(ctx).await?;
        tracing::info!(
            task = "release_expired_rsvp_reconfirmations",
            events_processed = summary.events_processed,
            released_count = summary.released_count,
            skipped_checked_in_count = summary.skipped_checked_in_count,
            "expired rsvp reconfirmation sweep complete"
        );
        Ok(())
    }
}
