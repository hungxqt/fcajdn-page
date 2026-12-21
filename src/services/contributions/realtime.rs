//! Per-member SSE topics published by the writing process after commit (design 3.8, 4.12).
//!
//! The board and admin topics (`community:leaderboard`, `admin:contributions`) come from the api
//! process's notice watcher instead, so that writes made in task processes reach browsers too.

use loco_rs::app::AppContext;

use super::ContributionChangeSet;
use crate::services::realtime::{self, EventAudience, RealtimeModule};

/// Publish `member:{pid}:contributions` (public, eligible members only) and `me:contributions`
/// (the affected members). Infallible; a no-op for an empty change set, without a hub, or while
/// `realtime.community` is off. Call strictly after `commit`.
pub fn publish_changes(ctx: &AppContext, changes: &ContributionChangeSet) {
    if changes.is_empty() {
        return;
    }
    for pid in &changes.public_member_pids {
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            format!("member:{pid}:contributions"),
            EventAudience::Public,
        );
    }
    if !changes.member_ids.is_empty() {
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            "me:contributions",
            EventAudience::Users(changes.member_ids.clone()),
        );
    }
}
