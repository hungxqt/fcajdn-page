//! Contribution SSE notices (ADR-056, FEAT-006; design 3.8, 4.12, AC 27 and 27b, plan R3-6 and
//! R3-7): the per-member topics published by the writing process at commit, and the api
//! process's notice watcher (`community:leaderboard`, `admin:contributions`).
//!
//! `config/test.yaml` sets `notice_watch_interval_seconds: 300`, so the watcher that `boot_test`
//! spawns ticks only once, at spawn. The tests drive `tick` directly and assert "at least one"
//! notice where a background tick could add one (R3-7).

use std::{sync::Arc, time::Duration};

use event_platform::{
    app::App,
    services::{
        begin_locking_tx,
        contributions::{
            locks::EventLocks,
            notice_watcher::{self, NoticeWatcherState, TickOutcome},
            realtime::publish_changes,
            reconcile::{self, ApplyOptions, EventScope},
            ContributionChangeSet,
        },
        realtime::{
            hub::ReplayResult, types::RealtimeNotification, EventAudience, RealtimeFeatureConfig,
            RealtimeHub,
        },
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    boot::create_context,
    environment::Environment,
    testing::prelude::*,
};
use sea_orm::TransactionTrait;
use serial_test::serial;

use crate::{
    services::{
        contributions_ranking::{at, award, list},
        contributions_reconcile::{checked_in_attendee, completed_event, exec, member, scalar_i64},
    },
    support::create_admin,
};

const BOARD: &str = "community:leaderboard";
const ADMIN: &str = "admin:contributions";
const ME: &str = "me:contributions";

/// Turn realtime on globally and set the two modules the watcher reads, then reload the
/// in-process config.
async fn set_realtime(ctx: &AppContext, community: bool, admin_dashboard: bool) {
    exec(
        ctx,
        "INSERT INTO system_feature_flags (key, enabled, description)
         VALUES ('realtime.enabled', TRUE, 'Realtime'), ('realtime.community', $1, 'Community'),
                ('realtime.admin_dashboard', $2, 'Admin dashboard')
         ON CONFLICT (key) DO UPDATE SET enabled = EXCLUDED.enabled",
        vec![community.into(), admin_dashboard.into()],
    )
    .await;
    reload_realtime(ctx).await;
}

async fn reload_realtime(ctx: &AppContext) {
    ctx.shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .expect("RealtimeFeatureConfig")
        .reload_from_db(&ctx.db)
        .await
        .expect("reload realtime config");
}

fn hub(ctx: &AppContext) -> Arc<RealtimeHub> {
    ctx.shared_store
        .get::<Arc<RealtimeHub>>()
        .expect("RealtimeHub")
}

fn latest_version(ctx: &AppContext) -> u64 {
    match hub(ctx).replay_since(0) {
        ReplayResult::Events(ev) => ev.last().map_or(0, |n| n.wire.version),
        ReplayResult::ResyncRequired { latest_version } => latest_version,
    }
}

fn notices_since(ctx: &AppContext, version: u64) -> Vec<Arc<RealtimeNotification>> {
    match hub(ctx).replay_since(version) {
        ReplayResult::Events(ev) => ev,
        ReplayResult::ResyncRequired { .. } => panic!("replay buffer overflowed"),
    }
}

fn count(notices: &[Arc<RealtimeNotification>], topic: &str) -> usize {
    notices.iter().filter(|n| n.wire.topic == topic).count()
}

/// A completed event with one checked-in attendee, reconciled in one transaction the way an
/// api-process hook writes: the change set is published strictly after commit.
async fn attendance_write(ctx: &AppContext, member_id: i64) -> ContributionChangeSet {
    let admin = create_admin(ctx, &format!("notice-admin-{member_id}@example.test")).await;
    let (event_id, _) = completed_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, member_id, admin.id).await;
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let locks = EventLocks::key_share(&tx, &[event_id]).await.unwrap();
    let (changes, _) = reconcile::run_events(
        &tx,
        &locks,
        &[event_id],
        EventScope::AllMembers,
        ApplyOptions::repair(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(!changes.is_empty(), "the attendance award was written");
    publish_changes(ctx, &changes);
    changes
}

async fn public_revision(ctx: &AppContext) -> i64 {
    scalar_i64(
        ctx,
        "SELECT public_revision FROM contribution_ledger_state WHERE id = 1",
        vec![],
    )
    .await
}

#[tokio::test]
#[serial]
async fn ac27_an_eligible_members_write_publishes_member_topics_then_the_watcher_notices() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    set_realtime(ctx, true, true).await;
    let eligible = member(ctx, "notice-eligible@example.test").await;
    list(ctx, eligible.id).await;

    let mut state = NoticeWatcherState::default();
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Baseline
    );

    let v0 = latest_version(ctx);
    let changes = attendance_write(ctx, eligible.id).await;
    assert_eq!(changes.public_member_ids, vec![eligible.id]);

    // At commit: the member's public topic and their own topic, with no data.
    let at_commit = notices_since(ctx, v0);
    let member_topic = format!("member:{}:contributions", eligible.pid);
    let public = at_commit
        .iter()
        .find(|n| n.wire.topic == member_topic)
        .expect("member:{pid}:contributions");
    assert_eq!(public.audience, EventAudience::Public);
    assert_eq!(public.wire.module, "realtime.community");
    let own = at_commit
        .iter()
        .find(|n| n.wire.topic == ME)
        .expect("me:contributions");
    assert_eq!(own.audience, EventAudience::Users(vec![eligible.id]));
    assert_eq!(
        count(&at_commit, BOARD),
        0,
        "the board notice waits for the watcher"
    );

    // The watcher's next tick: the board (public) and the admin page (admins).
    let v1 = latest_version(ctx);
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Compared {
            board_published: true,
            admin_published: true
        }
    );
    let after_tick = notices_since(ctx, v1);
    assert!(count(&after_tick, BOARD) >= 1, "{after_tick:?}");
    assert!(count(&after_tick, ADMIN) >= 1, "{after_tick:?}");
    let board = after_tick.iter().find(|n| n.wire.topic == BOARD).unwrap();
    assert_eq!(board.audience, EventAudience::Public);
    let admin = after_tick.iter().find(|n| n.wire.topic == ADMIN).unwrap();
    assert_eq!(admin.audience, EventAudience::AdminOnly);
    assert_eq!(admin.wire.module, "realtime.admin_dashboard");

    // Unthrottled (R3-6): the next growth publishes again at once.
    award(ctx, eligible.id, 5, at(2026, 1, 5), None).await;
    let v2 = latest_version(ctx);
    notice_watcher::tick(ctx, &mut state).await.unwrap();
    assert!(count(&notices_since(ctx, v2), BOARD) >= 1);

    // No growth, no notice.
    let v3 = latest_version(ctx);
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Compared {
            board_published: false,
            admin_published: false
        }
    );
    assert_eq!(count(&notices_since(ctx, v3), BOARD), 0);
}

#[tokio::test]
#[serial]
async fn ac27_a_non_eligible_members_write_publishes_only_me_and_admin_topics() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    set_realtime(ctx, true, true).await;
    // Public profile without the opt-in: not publicly eligible.
    let private = member(ctx, "notice-private@example.test").await;
    exec(
        ctx,
        "UPDATE users SET public_profile_enabled = TRUE WHERE id = $1",
        vec![private.id.into()],
    )
    .await;

    let mut state = NoticeWatcherState::default();
    notice_watcher::tick(ctx, &mut state).await.unwrap();
    let public_before = public_revision(ctx).await;
    let v0 = latest_version(ctx);

    let changes = attendance_write(ctx, private.id).await;
    assert!(changes.public_member_ids.is_empty());
    assert_eq!(public_revision(ctx).await, public_before);

    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Compared {
            board_published: false,
            admin_published: true
        }
    );
    let notices = notices_since(ctx, v0);
    assert!(
        notices
            .iter()
            .all(|n| !(n.wire.topic.starts_with("member:")
                && n.wire.topic.ends_with(":contributions"))),
        "{notices:?}"
    );
    assert_eq!(count(&notices, BOARD), 0, "{notices:?}");
    assert_eq!(count(&notices, ME), 1);
    assert!(count(&notices, ADMIN) >= 1);
    let own = notices.iter().find(|n| n.wire.topic == ME).unwrap();
    assert_eq!(own.audience, EventAudience::Users(vec![private.id]));
}

#[tokio::test]
#[serial]
async fn ac27b_a_write_through_a_second_context_reaches_the_api_hub_on_a_direct_tick() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    set_realtime(ctx, true, true).await;
    let eligible = member(ctx, "notice-task@example.test").await;
    list(ctx, eligible.id).await;

    let mut state = NoticeWatcherState::default();
    notice_watcher::tick(ctx, &mut state).await.unwrap();

    // A task process: its own context, pool and hub over the same database.
    let config = App::load_config(&Environment::Test).await.unwrap();
    let task_ctx = create_context::<App>(&Environment::Test, config)
        .await
        .unwrap();
    assert!(!Arc::ptr_eq(&hub(ctx), &hub(&task_ctx)));
    let v0 = latest_version(ctx);
    attendance_write(&task_ctx, eligible.id).await;

    // The task's publishes stay in its own hub.
    let api_notices = notices_since(ctx, v0);
    assert!(api_notices.is_empty(), "{api_notices:?}");

    notice_watcher::tick(ctx, &mut state).await.unwrap();
    let api_notices = notices_since(ctx, v0);
    assert!(count(&api_notices, BOARD) >= 1, "{api_notices:?}");
    assert!(count(&api_notices, ADMIN) >= 1, "{api_notices:?}");
}

#[tokio::test]
#[serial]
async fn the_watcher_runs_no_query_while_its_modules_are_off_and_baselines_when_switched_on() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let someone = member(ctx, "notice-off@example.test").await;
    list(ctx, someone.id).await;

    // Realtime is off by default. Another connection holds an ACCESS EXCLUSIVE lock on the
    // counters: any read would block, so a prompt tick proves that no query ran.
    let blocker = ctx.db.begin().await.unwrap();
    sea_orm::ConnectionTrait::execute_unprepared(
        &blocker,
        "LOCK TABLE contribution_ledger_state IN ACCESS EXCLUSIVE MODE",
    )
    .await
    .unwrap();
    let mut state = NoticeWatcherState {
        baseline: Some((0, 0)),
        failing: false,
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(2),
        notice_watcher::tick(ctx, &mut state),
    )
    .await
    .expect("a tick while the modules are off runs no query")
    .unwrap();
    assert_eq!(outcome, TickOutcome::Inactive);
    assert_eq!(state.baseline, None);

    // Global realtime on but both modules off: still no query.
    set_realtime(ctx, false, false).await;
    let outcome = tokio::time::timeout(
        Duration::from_secs(2),
        notice_watcher::tick(ctx, &mut state),
    )
    .await
    .expect("no query while both modules are off")
    .unwrap();
    assert_eq!(outcome, TickOutcome::Inactive);
    blocker.rollback().await.unwrap();

    // A write while off is never announced: the first effective tick only takes a baseline.
    award(ctx, someone.id, 10, at(2026, 1, 5), None).await;
    set_realtime(ctx, true, false).await;
    let v0 = latest_version(ctx);
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Baseline
    );
    assert!(notices_since(ctx, v0).is_empty());

    // With only `realtime.community` on, growth publishes the board notice and no admin notice.
    award(ctx, someone.id, 10, at(2026, 1, 6), None).await;
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Compared {
            board_published: true,
            admin_published: false
        }
    );
    let notices = notices_since(ctx, v0);
    assert!(count(&notices, BOARD) >= 1);
    assert_eq!(count(&notices, ADMIN), 0);
}

#[tokio::test]
#[serial]
async fn the_watcher_rebaselines_after_a_truncate_resets_the_counters() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    set_realtime(ctx, true, true).await;
    let someone = member(ctx, "notice-truncate@example.test").await;
    list(ctx, someone.id).await;
    for day in 1..=3 {
        award(ctx, someone.id, 10, at(2026, 1, day), None).await;
    }
    let mut state = NoticeWatcherState::default();
    notice_watcher::tick(ctx, &mut state).await.unwrap();
    let (revision, public) = state.baseline.expect("baseline");
    assert!(revision >= 3 && public >= 3);

    App::truncate(ctx).await.unwrap();
    // `App::truncate` clears the flag rows too; turn realtime back on.
    set_realtime(ctx, true, true).await;
    let v0 = latest_version(ctx);
    assert_eq!(
        notice_watcher::tick(ctx, &mut state).await.unwrap(),
        TickOutcome::Baseline
    );
    assert_eq!(state.baseline, Some((0, 0)));
    assert!(notices_since(ctx, v0).is_empty());

    // Growth from the new baseline publishes again.
    let again = member(ctx, "notice-truncate-2@example.test").await;
    list(ctx, again.id).await;
    award(ctx, again.id, 10, at(2026, 2, 1), None).await;
    notice_watcher::tick(ctx, &mut state).await.unwrap();
    let notices = notices_since(ctx, v0);
    assert!(count(&notices, BOARD) >= 1);
    assert!(count(&notices, ADMIN) >= 1);
}
