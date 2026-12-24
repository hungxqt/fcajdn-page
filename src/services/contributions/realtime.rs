//! Per-member SSE topics published by the writing process after commit (design 3.8, 4.12).
//!
//! The board and admin topics (`community:leaderboard`, `admin:contributions`) come from the api
//! process's notice watcher instead, so that writes made in task processes reach browsers too.

use std::time::Duration;

use loco_rs::app::AppContext;

use super::ContributionChangeSet;
use crate::services::realtime::{self, EventAudience, RealtimeModule};

/// SSE topic of the public board.
pub const BOARD_TOPIC: &str = "community:leaderboard";
/// SSE topic of the admin contributions page.
pub const ADMIN_TOPIC: &str = "admin:contributions";
/// Minimum gap between two eligibility-driven board notices (R3-6).
pub const ELIGIBILITY_NOTICE_INTERVAL: Duration = Duration::from_secs(5);

/// Whether a member shows on public boards: the predicate of
/// [`super::PUBLIC_ELIGIBILITY_SQL`] over already loaded values.
#[must_use]
pub const fn publicly_visible(active: bool, public_profile: bool, opted_in: bool) -> bool {
    active && public_profile && opted_in
}

/// Publish `community:leaderboard` after a member's public visibility changed (opt-in, public
/// profile, suspension or reactivation), whatever their total (R3-6). Throttled to one notice per
/// 5 s. Infallible; call strictly after `commit`, and only when `before != after`.
pub fn publish_visibility_changed(ctx: &AppContext, before: bool, after: bool) {
    if before == after {
        return;
    }
    realtime::publish_throttled(
        ctx,
        RealtimeModule::Community,
        BOARD_TOPIC,
        EventAudience::Public,
        ELIGIBILITY_NOTICE_INTERVAL,
    );
}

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
