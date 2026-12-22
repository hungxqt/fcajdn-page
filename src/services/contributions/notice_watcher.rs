//! `ContributionNoticeWatcher` (design 4.12, R3-6): the api process's loop that turns ledger
//! counter growth into the board and admin SSE notices.
//!
//! The hub lives inside each process, and most ledger writes (event completion, backfill,
//! repair) run in task processes whose publishes reach no browser. The watcher reads the two
//! counters of `contribution_ledger_state` once per `notice_watch_interval_seconds` and publishes:
//!
//! - `community:leaderboard` (public, unthrottled: the interval already limits it to one notice
//!   per tick) when `public_revision` grew;
//! - `admin:contributions` (admins) when `revision` grew.
//!
//! It runs no query while neither `realtime.community` nor `realtime.admin_dashboard` is
//! effective, and it never publishes for changes older than its first effective tick.

use std::{sync::Arc, time::Duration};

use loco_rs::app::AppContext;

use super::realtime::{ADMIN_TOPIC, BOARD_TOPIC};
use crate::{
    errors::AppError,
    models::contribution_ledger_state,
    services::realtime::{self, EventAudience, RealtimeFeatureConfig, RealtimeModule},
    settings::{AppSettings, ContributionsSettings},
};

/// State carried between ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoticeWatcherState {
    /// `(revision, public_revision)` seen at the last successful effective tick.
    pub baseline: Option<(i64, i64)>,
    /// Whether the last read failed; a failure streak logs one `warn`.
    pub failing: bool,
}

/// What one tick did (for tests and logs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickOutcome {
    /// Neither module is effective; no query ran and the baseline was cleared.
    Inactive,
    /// The first effective tick, or the counters went down (a test truncate): baseline only.
    Baseline,
    /// Compared with the baseline and published what grew, for the modules that are effective.
    Compared {
        board_published: bool,
        admin_published: bool,
    },
}

fn module_effective(ctx: &AppContext, module: RealtimeModule) -> bool {
    ctx.shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .is_none_or(|cfg| cfg.is_module_effective(module))
}

/// One watcher step. Tests call it directly instead of waiting for the interval.
///
/// # Errors
/// The counter read's error. The baseline is kept, so the next successful tick publishes any
/// growth this one missed.
pub async fn tick(
    ctx: &AppContext,
    state: &mut NoticeWatcherState,
) -> Result<TickOutcome, AppError> {
    let community = module_effective(ctx, RealtimeModule::Community);
    let admin = module_effective(ctx, RealtimeModule::AdminDashboard);
    if !community && !admin {
        state.baseline = None;
        return Ok(TickOutcome::Inactive);
    }
    let current = match contribution_ledger_state::Model::current(&ctx.db).await {
        Ok(current) => {
            if state.failing {
                tracing::info!("contribution notice watcher read recovered");
            }
            state.failing = false;
            current
        }
        Err(err) => {
            if !state.failing {
                tracing::warn!(
                    error_code = err.code(),
                    "contribution notice watcher could not read the ledger counters"
                );
            }
            state.failing = true;
            return Err(err);
        }
    };
    let now = (current.revision, current.public_revision);
    let Some((revision, public_revision)) = state.baseline else {
        state.baseline = Some(now);
        return Ok(TickOutcome::Baseline);
    };
    if now.0 < revision || now.1 < public_revision {
        state.baseline = Some(now);
        return Ok(TickOutcome::Baseline);
    }
    let board_published = community && now.1 > public_revision;
    if board_published {
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            BOARD_TOPIC,
            EventAudience::Public,
        );
    }
    let admin_published = admin && now.0 > revision;
    if admin_published {
        realtime::publish(
            ctx,
            RealtimeModule::AdminDashboard,
            ADMIN_TOPIC,
            EventAudience::AdminOnly,
        );
    }
    state.baseline = Some(now);
    Ok(TickOutcome::Compared {
        board_published,
        admin_published,
    })
}

/// Start the watcher loop (`tick`, then sleep `notice_watch_interval_seconds`) on the current
/// tokio runtime. Called once from `App::after_routes`, which Loco runs only in server modes, so
/// task, scheduler, worker and `db` processes never start one.
pub fn spawn(ctx: AppContext) {
    let interval = Duration::from_secs(AppSettings::get(&ctx).map_or_else(
        |_| ContributionsSettings::default().notice_watch_interval_seconds,
        |settings| settings.contributions.notice_watch_interval_seconds,
    ));
    tokio::spawn(async move {
        let mut state = NoticeWatcherState::default();
        loop {
            // Errors are logged inside `tick` (once per failure streak); the loop never ends.
            let _ = tick(&ctx, &mut state).await;
            tokio::time::sleep(interval).await;
        }
    });
}
