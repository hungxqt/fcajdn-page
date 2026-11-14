//! Event writes under concurrency (design 5.6, 7.10.1, 9.4, TC-SPK-CON-01 (a) and (c),
//! TC-PUB-CON-01 event part) and the `lock_timeout` path of publish (3 s, `503`).
//!
//! Two kinds of test:
//!
//! * **Deterministic.** A test transaction on its own connection holds a row `FOR UPDATE`; the
//!   service call under test is proven blocked (`pg_blocking_pids` lists it as a waiter), the
//!   holder then changes the row the way a competing request would and commits, and the call must
//!   act on the committed row. These fail if the lock under test is missing: without the event
//!   `FOR UPDATE` or the `users` `FOR SHARE`, the call would not wait and would decide on the
//!   stale row it read before the holder committed.
//! * **Randomised.** Two or more service calls are released together by a `Barrier`, each on its
//!   own task and pool connection (`database.max_connections: 25` in `config/test.yaml`), for many
//!   rounds. Every round must end in one of the serialisable outcomes, with no 5xx (a `40P01`
//!   deadlock or a lock timeout would surface as one), and the split is printed.
//!
//! The services are called directly with an `Actor`, so a revoked speaker's stale token (the
//! `token_version` check) cannot intervene before the locks are reached.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::Utc;
use event_platform::{
    app::App,
    authz::Actor,
    errors::AppError,
    models::{
        _entities::users,
        events::{LocationType, Model as EventModel},
    },
    services::{
        admin_users,
        events::{self, EventPatch, LocationInput, NewEvent},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{
    create_admin, create_speaker, insert_event, login, reload, row, TEST_PASSWORD,
};

/// Every job reports `Ok(Some(event))`, `Ok(None)` (no event to report) or the service error.
pub(crate) type Out = Result<Option<EventModel>, AppError>;
pub(crate) type Job = Pin<Box<dyn Future<Output = Out> + Send>>;

pub(crate) fn ev(fut: impl Future<Output = Result<EventModel, AppError>> + Send + 'static) -> Job {
    Box::pin(async move { fut.await.map(Some) })
}

pub(crate) fn unit<T: Send + 'static>(
    fut: impl Future<Output = Result<T, AppError>> + Send + 'static,
) -> Job {
    Box::pin(async move { fut.await.map(|_| None) })
}

pub(crate) fn status(out: &Out) -> u16 {
    match out {
        Ok(_) => 200,
        Err(e) => e.status().as_u16(),
    }
}

pub(crate) fn code(out: &Out) -> &'static str {
    match out {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

pub(crate) fn summary(outs: &[Out]) -> Vec<(u16, &'static str)> {
    outs.iter().map(|o| (status(o), code(o))).collect()
}

pub(crate) fn assert_no_server_errors(outs: &[Out]) {
    for out in outs {
        if let Err(e) = out {
            assert!(e.status().as_u16() < 500, "5xx under concurrency: {e:?}");
        }
    }
}

/// Run the jobs at the same moment, each on its own task, with no offset.
pub(crate) async fn together(jobs: Vec<Job>) -> Vec<Out> {
    let barrier = Arc::new(Barrier::new(jobs.len()));
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                job.await
            })
        })
        .collect();
    let mut outs = Vec::new();
    for handle in handles {
        outs.push(handle.await.expect("job task"));
    }
    outs
}

/// Busy-wait without blocking the runtime. `tokio::time::sleep` has about 1 ms granularity (more
/// on Windows), far coarser than the roughly 1 ms a request takes, so the offsets between the two
/// sides are spun instead.
pub(crate) async fn spin(delay: Duration) {
    let until = Instant::now() + delay;
    while Instant::now() < until {
        tokio::task::yield_now().await;
    }
}

/// Start offsets of the two sides in round `round`. Even rounds delay the second side, odd rounds
/// the first, by 0 to about 2.9 ms in 120 us steps, so the order is decided by contention and
/// neither side always starts first. `false` means both start at the barrier.
fn stagger(round: u64, enabled: bool) -> [Duration; 2] {
    if !enabled {
        return [Duration::ZERO; 2];
    }
    let delay = Duration::from_micros(round / 2 % 25 * 120);
    if round.is_multiple_of(2) {
        [Duration::ZERO, delay]
    } else {
        [delay, Duration::ZERO]
    }
}

/// Release two jobs from one `Barrier`, each on its own task and pool connection, optionally
/// offset by [`stagger`]. Returns their results and whether their request intervals (from the
/// moment each job starts to the moment it answers) overlapped in time.
pub(crate) async fn race(round: u64, a: Job, b: Job, staggered: bool) -> (Vec<Out>, bool) {
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [a, b]
        .into_iter()
        .zip(stagger(round, staggered))
        .map(|(job, delay)| {
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                spin(delay).await;
                let started = Instant::now();
                let out = job.await;
                (out, started, Instant::now())
            })
        })
        .collect();
    let mut outs = Vec::new();
    let (mut latest_start, mut earliest_end) = (None::<Instant>, None::<Instant>);
    for handle in handles {
        let (out, started, ended) = handle.await.expect("job task");
        latest_start = Some(latest_start.map_or(started, |t| t.max(started)));
        earliest_end = Some(earliest_end.map_or(ended, |t| t.min(ended)));
        outs.push(out);
    }
    (outs, latest_start.unwrap() < earliest_end.unwrap())
}

/// Counts the rounds whose two requests really overlapped. The floor keeps a randomised race
/// from drifting back into a sequential one; the outcome split is only logged, never asserted
/// (both branches occurring is likely but not guaranteed).
#[derive(Default)]
pub(crate) struct Overlap(u32);

/// Share of rounds that must overlap, in percent.
const MIN_OVERLAP_PERCENT: u32 = 40;

impl Overlap {
    pub(crate) fn record(&mut self, overlapped: bool) {
        self.0 += u32::from(overlapped);
    }

    pub(crate) fn finish(&self, name: &str, rounds: u32, split: &str) {
        eprintln!(
            "{name} ({rounds} rounds): {split}; overlapping rounds {}",
            self.0
        );
        assert!(
            self.0 * 100 >= rounds * MIN_OVERLAP_PERCENT,
            "{name}: only {} of {rounds} rounds overlapped, the race is not concurrent",
            self.0
        );
    }
}

pub(crate) fn actor_of(user: &users::Model) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role: user.role().unwrap(),
        status: user.account_status().unwrap(),
    }
}

pub(crate) fn revoke(ctx: &AppContext, admin: &Actor, speaker: &users::Model) -> Job {
    let (ctx, admin, pid) = (ctx.clone(), admin.clone(), speaker.pid.to_string());
    unit(async move { admin_users::revoke_speaker(&ctx, &admin, &pid, "Code of conduct.").await })
}

pub(crate) fn publish(ctx: &AppContext, actor: &Actor, pid: &str) -> Job {
    let (ctx, actor, pid) = (ctx.clone(), actor.clone(), pid.to_string());
    ev(async move { events::publish(&ctx, &actor, &pid).await })
}

fn cancel(ctx: &AppContext, actor: &Actor, pid: &str) -> Job {
    let (ctx, actor, pid) = (ctx.clone(), actor.clone(), pid.to_string());
    ev(async move { events::cancel(&ctx, &actor, &pid, "Venue closed.".to_string()).await })
}

fn update(ctx: &AppContext, actor: &Actor, pid: &str, patch: EventPatch) -> Job {
    let (ctx, actor, pid) = (ctx.clone(), actor.clone(), pid.to_string());
    ev(async move { events::update(&ctx, &actor, &pid, patch).await })
}

fn new_event(speaker_pid: Option<String>) -> NewEvent {
    let starts_at = Utc::now() + chrono::Duration::days(7);
    NewEvent {
        title: "Created under race".to_string(),
        description: "Description".to_string(),
        starts_at,
        ends_at: starts_at + chrono::Duration::hours(2),
        timezone: None,
        location: LocationInput {
            kind: LocationType::InPerson,
            venue_name: Some("Room 1".to_string()),
            venue_address: None,
            online_url: None,
        },
        capacity: 10,
        registration_closes_at: None,
        cancellation_deadline: None,
        speaker_id: speaker_pid,
    }
}

fn create(ctx: &AppContext, actor: &Actor, speaker_pid: Option<String>) -> Job {
    let (ctx, actor) = (ctx.clone(), actor.clone());
    ev(async move { events::create(&ctx, &actor, new_event(speaker_pid)).await })
}

fn title_patch(title: &str) -> EventPatch {
    EventPatch {
        title: Some(title.to_string()),
        ..EventPatch::default()
    }
}

fn capacity_patch(capacity: i32) -> EventPatch {
    EventPatch {
        capacity: Some(capacity),
        ..EventPatch::default()
    }
}

async fn exec(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap()
}

/// Back to a live speaker (rounds reuse one speaker; `token_version` is irrelevant to services).
pub(crate) async fn reinstate(ctx: &AppContext, user_id: i64) {
    exec(
        ctx,
        &format!("UPDATE users SET role = 'speaker' WHERE id = {user_id}"),
    )
    .await;
}

/// What a revoke does to the row, as one statement for the holder transaction.
pub(crate) fn revoke_sql(user_id: i64) -> String {
    format!(
        "UPDATE users SET role = 'user', token_version = token_version + 1 WHERE id = {user_id}"
    )
}

/// Hold `table.id` `FOR UPDATE` on a separate connection, start `job`, prove that it is blocked
/// on the holder (not just slow), apply `mutation` in the holder, commit, and return what the job
/// answered. The job must wait for the commit, then decide on the committed row.
pub(crate) async fn blocked_then(
    ctx: &AppContext,
    table: &str,
    id: i64,
    mutation: &str,
    job: Job,
) -> Out {
    let holder = ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT id FROM {table} WHERE id = {id} FOR UPDATE"),
        ))
        .await
        .unwrap()
        .expect("row to hold exists");
    let holder_pid: i32 = holder
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT pg_backend_pid() AS pid",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap();

    let handle = tokio::spawn(job);
    let mut blocked = 0_i64;
    for _ in 0..60 {
        blocked = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT count(*)::bigint AS n FROM pg_stat_activity \
                 WHERE wait_event_type = 'Lock' AND $1 = ANY(pg_blocking_pids(pid))",
                [holder_pid.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        if blocked > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(blocked > 0, "the call never waited on the {table} lock");
    assert!(
        !handle.is_finished(),
        "the call finished although the {table} row is locked"
    );

    holder.execute_unprepared(mutation).await.unwrap();
    holder.commit().await.unwrap();
    handle.await.expect("job task")
}

pub(crate) struct World {
    pub(crate) ctx: AppContext,
    pub(crate) admin: users::Model,
    pub(crate) speaker: users::Model,
}

pub(crate) async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "boss@example.test").await;
    let speaker = create_speaker(&ctx, "talker@example.test").await;
    World {
        ctx,
        admin,
        speaker,
    }
}

impl World {
    pub(crate) async fn draft(&self) -> String {
        insert_event(
            &self.ctx,
            self.admin.id,
            Some(self.speaker.id),
            "draft",
            &[],
        )
        .await
    }

    async fn published(&self, extra: &[(&str, &str)]) -> String {
        insert_event(
            &self.ctx,
            self.admin.id,
            Some(self.speaker.id),
            "published",
            extra,
        )
        .await
    }
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-CON-01 (a)
// ---------------------------------------------------------------------------------------------

/// The speaker's row is held `FOR UPDATE`; publish waits for it (proven), the holder revokes and
/// commits, publish answers 403 and the event is still a draft.
///
/// Without `FOR SHARE` on the speaker's row, publish would not wait: it would read the
/// still-committed `role = speaker`, find the speaker eligible and answer 200.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn publish_waits_for_the_speaker_row_and_is_refused_after_the_revoke() {
    let w = world().await;
    let pid = w.draft().await;
    let speaker = actor_of(&w.speaker);

    let out = blocked_then(
        &w.ctx,
        "users",
        w.speaker.id,
        &revoke_sql(w.speaker.id),
        publish(&w.ctx, &speaker, &pid),
    )
    .await;

    assert_eq!((status(&out), code(&out)), (403, "forbidden"), "{out:?}");
    let event = row(&w.ctx, &pid).await;
    assert_eq!(event.status, "draft");
    assert!(event.published_at.is_none());
    let user = reload(&w.ctx, w.speaker.id).await;
    assert_eq!(user.role, "user");
    assert_eq!(user.token_version, w.speaker.token_version + 1);
}

/// Same shape for the other writes of a speaker on their own event: each must wait for the users
/// row and then be refused (update, cancel) or see the new state (create).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn update_and_cancel_wait_for_the_speaker_row_and_are_refused_after_the_revoke() {
    let w = world().await;
    let speaker = actor_of(&w.speaker);

    // update: refused, the title is unchanged.
    let pid = w.published(&[]).await;
    let before = row(&w.ctx, &pid).await;
    let out = blocked_then(
        &w.ctx,
        "users",
        w.speaker.id,
        &revoke_sql(w.speaker.id),
        update(&w.ctx, &speaker, &pid, title_patch("Edited after revoke")),
    )
    .await;
    assert_eq!((status(&out), code(&out)), (403, "forbidden"), "{out:?}");
    assert_eq!(row(&w.ctx, &pid).await, before, "nothing was written");

    // cancel: refused, the event is still published.
    reinstate(&w.ctx, w.speaker.id).await;
    let out = blocked_then(
        &w.ctx,
        "users",
        w.speaker.id,
        &revoke_sql(w.speaker.id),
        cancel(&w.ctx, &speaker, &pid),
    )
    .await;
    assert_eq!((status(&out), code(&out)), (403, "forbidden"), "{out:?}");
    assert_eq!(row(&w.ctx, &pid).await, before, "nothing was written");
}

/// Create takes `FOR SHARE` on the actor: a speaker creating while their row is held and then
/// revoked gets 403 and no event exists. An admin assigning a speaker who is revoked meanwhile
/// gets 400 `speaker_not_eligible` (the requested speaker's row is share-locked too).
///
/// Without the share lock, both calls would read the old `role = speaker` and answer 201.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn create_waits_for_the_users_rows_and_sees_the_revoke() {
    let w = world().await;

    let speaker = actor_of(&w.speaker);
    let out = blocked_then(
        &w.ctx,
        "users",
        w.speaker.id,
        &revoke_sql(w.speaker.id),
        create(&w.ctx, &speaker, None),
    )
    .await;
    assert_eq!((status(&out), code(&out)), (403, "forbidden"), "{out:?}");
    assert_eq!(scalar(&w.ctx, "SELECT count(*) AS n FROM events").await, 0);

    reinstate(&w.ctx, w.speaker.id).await;
    let admin = actor_of(&w.admin);
    let out = blocked_then(
        &w.ctx,
        "users",
        w.speaker.id,
        &revoke_sql(w.speaker.id),
        create(&w.ctx, &admin, Some(w.speaker.pid.to_string())),
    )
    .await;
    assert_eq!((status(&out), code(&out)), (400, "validation_failed"));
    let Err(AppError::ValidationFailed(errors)) = &out else {
        panic!("{out:?}");
    };
    assert_eq!(errors["speaker_id"][0]["code"], "speaker_not_eligible");
    assert_eq!(scalar(&w.ctx, "SELECT count(*) AS n FROM events").await, 0);
}

/// Admin reassigns a draft to speaker B while B's row is held and then revoked: 400
/// `speaker_not_eligible`, the event still names the old speaker.
///
/// Without `FOR SHARE` on the new speaker's row the PATCH would answer 200 and assign an ex-speaker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn reassign_waits_for_the_new_speaker_row_and_sees_the_revoke() {
    let w = world().await;
    let other = create_speaker(&w.ctx, "other@example.test").await;
    let pid = w.draft().await;
    let admin = actor_of(&w.admin);
    let patch = EventPatch {
        speaker_id: Some(Some(other.pid.to_string())),
        ..EventPatch::default()
    };

    let out = blocked_then(
        &w.ctx,
        "users",
        other.id,
        &revoke_sql(other.id),
        update(&w.ctx, &admin, &pid, patch),
    )
    .await;

    assert_eq!((status(&out), code(&out)), (400, "validation_failed"));
    let Err(AppError::ValidationFailed(errors)) = &out else {
        panic!("{out:?}");
    };
    assert_eq!(errors["speaker_id"][0]["code"], "speaker_not_eligible");
    assert_eq!(row(&w.ctx, &pid).await.speaker_id, Some(w.speaker.id));
}

// ---------------------------------------------------------------------------------------------
// the event row lock
// ---------------------------------------------------------------------------------------------

/// Cancel waits for the event row. The holder publishes the draft meanwhile; cancel must then see
/// a published event and cancel it (200). Without the event `FOR UPDATE`, cancel would not wait,
/// would read the draft and answer 409 `invalid_state_transition`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_waits_for_the_event_row_and_sees_the_publish() {
    let w = world().await;
    let pid = w.draft().await;
    let event = row(&w.ctx, &pid).await;
    let admin = actor_of(&w.admin);

    let out = blocked_then(
        &w.ctx,
        "events",
        event.id,
        &format!(
            "UPDATE events SET status = 'published', published_at = now() WHERE id = {}",
            event.id
        ),
        cancel(&w.ctx, &admin, &pid),
    )
    .await;

    assert_eq!(status(&out), 200, "{out:?}");
    let after = row(&w.ctx, &pid).await;
    assert_eq!(after.status, "cancelled");
    assert!(after.published_at.is_some() && after.cancelled_at.is_some());
}

/// A capacity change waits for the event row; the holder meanwhile raises `registered_count` to 9
/// (capacity 10). Patching the capacity to 8 must be judged against 9: 409
/// `capacity_below_registrations`, nothing written. Without the event lock the check would use
/// the stale 5, pass, and the UPDATE would then die on `ck_events_registered_count_range`
/// (a 5xx or a wrong error), or the stale value would win.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn capacity_change_is_judged_against_the_registrations_committed_while_it_waited() {
    let w = world().await;
    let pid = w
        .published(&[("capacity", "10"), ("registered_count", "5")])
        .await;
    let event = row(&w.ctx, &pid).await;
    let admin = actor_of(&w.admin);

    let out = blocked_then(
        &w.ctx,
        "events",
        event.id,
        &format!(
            "UPDATE events SET registered_count = 9 WHERE id = {}",
            event.id
        ),
        update(&w.ctx, &admin, &pid, capacity_patch(8)),
    )
    .await;

    assert_eq!(
        (status(&out), code(&out)),
        (409, "capacity_below_registrations"),
        "{out:?}"
    );
    let after = row(&w.ctx, &pid).await;
    assert_eq!((after.capacity, after.registered_count), (10, 9));
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-CON-01 (c): publish vs revoke, 50 rounds
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn publish_vs_revoke_ends_in_a_serialisable_state_every_round() {
    let w = world().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));
    let (mut published, mut refused) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..50_u64 {
        reinstate(&w.ctx, w.speaker.id).await;
        let pid = w.draft().await;
        let (outs, overlapped) = race(
            round,
            publish(&w.ctx, &speaker, &pid),
            revoke(&w.ctx, &admin, &w.speaker),
            true,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        assert_eq!(
            status(&outs[1]),
            200,
            "round {round}: revoke always succeeds: {s:?}"
        );
        let event = row(&w.ctx, &pid).await;
        assert_eq!(
            reload(&w.ctx, w.speaker.id).await.role,
            "user",
            "round {round}"
        );
        match status(&outs[0]) {
            200 => {
                published += 1;
                assert_eq!(event.status, "published", "round {round}: {s:?}");
                assert!(event.published_at.is_some(), "round {round}");
            }
            403 => {
                refused += 1;
                assert_eq!(code(&outs[0]), "forbidden", "round {round}");
                assert_eq!(event.status, "draft", "round {round}: {s:?}");
                assert!(event.published_at.is_none(), "round {round}");
            }
            other => panic!("round {round}: publish answered {other}: {s:?}"),
        }
    }
    overlap.finish(
        "publish vs revoke",
        50,
        &format!("{published} published first, {refused} refused"),
    );
}

// ---------------------------------------------------------------------------------------------
// TC-PUB-CON-01 (event part)
// ---------------------------------------------------------------------------------------------

/// End-state invariants of ten simultaneous publishes. It would also pass without the event
/// `FOR UPDATE` (publish is idempotent per row); the lock is proven by the `blocked_then` tests.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_publishes_all_succeed_with_one_published_at() {
    let w = world().await;
    let pid = w.draft().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));

    // Five by the speaker and five by an admin, all at once.
    let jobs = (0..10)
        .map(|n| {
            let actor = if n % 2 == 0 { &speaker } else { &admin };
            publish(&w.ctx, actor, &pid)
        })
        .collect();
    let outs = together(jobs).await;

    assert_no_server_errors(&outs);
    assert!(
        outs.iter().all(|o| status(o) == 200),
        "all publishes succeed: {:?}",
        summary(&outs)
    );
    let stored = row(&w.ctx, &pid).await;
    assert_eq!(stored.status, "published");
    let stored_at = stored.published_at.expect("published_at");
    for out in &outs {
        let event = out.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(event.published_at, Some(stored_at), "one published_at");
        assert_eq!(event.status, "published");
    }
}

// ---------------------------------------------------------------------------------------------
// randomised races
// ---------------------------------------------------------------------------------------------

/// Update vs revoke. Either the update committed first (200, new title) or the revoke did (403,
/// title unchanged); the role is `user` in both. A lost update or a 5xx fails the round.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn update_vs_revoke_ends_in_a_serialisable_state_every_round() {
    let w = world().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));
    let (mut updated, mut refused) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..50_u64 {
        reinstate(&w.ctx, w.speaker.id).await;
        let pid = w.published(&[]).await;
        let before = row(&w.ctx, &pid).await;
        let (outs, overlapped) = race(
            round,
            update(&w.ctx, &speaker, &pid, title_patch("Edited")),
            revoke(&w.ctx, &admin, &w.speaker),
            true,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        let after = row(&w.ctx, &pid).await;
        assert_eq!(reload(&w.ctx, w.speaker.id).await.role, "user");
        match status(&outs[0]) {
            200 => {
                updated += 1;
                assert_eq!(after.title, "Edited", "round {round}: {s:?}");
            }
            403 => {
                refused += 1;
                assert_eq!(after, before, "round {round}: refused means unchanged");
            }
            other => panic!("round {round}: update answered {other}: {s:?}"),
        }
    }
    overlap.finish(
        "update vs revoke",
        50,
        &format!("{updated} updated first, {refused} refused"),
    );
}

/// Create vs revoke, for a speaker creating their own event. Either 201 and exactly one event
/// owned by them, or 403 and none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn create_vs_revoke_ends_in_a_serialisable_state_every_round() {
    let w = world().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));
    let (mut created, mut refused) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..20_u64 {
        reinstate(&w.ctx, w.speaker.id).await;
        exec(&w.ctx, "DELETE FROM events").await;
        let (outs, overlapped) = race(
            round,
            create(&w.ctx, &speaker, None),
            revoke(&w.ctx, &admin, &w.speaker),
            false,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        let stored = scalar(&w.ctx, "SELECT count(*) AS n FROM events").await;
        assert_eq!(reload(&w.ctx, w.speaker.id).await.role, "user");
        match status(&outs[0]) {
            200 => {
                created += 1;
                assert_eq!(stored, 1, "round {round}: {s:?}");
            }
            403 => {
                refused += 1;
                assert_eq!(stored, 0, "round {round}: refused means no event: {s:?}");
            }
            other => panic!("round {round}: create answered {other}: {s:?}"),
        }
    }
    overlap.finish(
        "create vs revoke",
        20,
        &format!("{created} created first, {refused} refused"),
    );
}

/// Cancel vs publish of a draft. Publish always succeeds. Either publish ran first and the cancel
/// then cancelled the published event (200), or the cancel ran first and was refused because a
/// draft cannot be cancelled (409) and the event ends published. A mixed state (cancelled with no
/// `published_at`, published with a `cancelled_at`) would break a CHECK or this assertion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_vs_publish_ends_in_a_serialisable_state_every_round() {
    let w = world().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));
    let (mut publish_first, mut cancel_first) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..20_u64 {
        let pid = w.draft().await;
        let (outs, overlapped) = race(
            round,
            publish(&w.ctx, &speaker, &pid),
            cancel(&w.ctx, &admin, &pid),
            false,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        assert_eq!(status(&outs[0]), 200, "round {round}: publish: {s:?}");
        let after = row(&w.ctx, &pid).await;
        match status(&outs[1]) {
            200 => {
                publish_first += 1;
                assert_eq!(after.status, "cancelled", "round {round}: {s:?}");
                assert!(after.published_at.is_some() && after.cancelled_at.is_some());
            }
            409 => {
                cancel_first += 1;
                assert_eq!(code(&outs[1]), "invalid_state_transition");
                assert_eq!(after.status, "published", "round {round}: {s:?}");
                assert!(after.published_at.is_some() && after.cancelled_at.is_none());
            }
            other => panic!("round {round}: cancel answered {other}: {s:?}"),
        }
    }
    overlap.finish(
        "cancel vs publish",
        20,
        &format!("{publish_first} publish first, {cancel_first} cancel first"),
    );
}

/// Two capacity updates at once, registered_count 5, capacity 10. Even rounds send 20 and 8 (both
/// are valid, so both 200 whatever the order, and the last commit wins: the final capacity is one
/// of the two). Odd rounds send 20 and 3 (3 is below the 5 registrations): the 3 is always 409
/// `capacity_below_registrations`, the 20 is 200 and the final capacity is 20. The CHECK
/// `registered_count <= capacity` is never what refuses a request.
///
/// This checks end-state invariants only. It passes even without the event `FOR UPDATE`; the
/// lock itself is proven by `capacity_change_is_judged_against_the_registrations_committed_...`
/// (`blocked_then`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn concurrent_capacity_updates_keep_the_capacity_invariant() {
    let w = world().await;
    let (speaker, admin) = (actor_of(&w.speaker), actor_of(&w.admin));
    let (mut wins_20, mut wins_8) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..20_u64 {
        let low = if round % 2 == 0 { 8 } else { 3 };
        let pid = w
            .published(&[("capacity", "10"), ("registered_count", "5")])
            .await;
        let (outs, overlapped) = race(
            round,
            update(&w.ctx, &speaker, &pid, capacity_patch(20)),
            update(&w.ctx, &admin, &pid, capacity_patch(low)),
            false,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        let after = row(&w.ctx, &pid).await;
        assert_eq!(after.registered_count, 5, "round {round}");
        assert!(after.registered_count <= after.capacity, "round {round}");
        assert_eq!(status(&outs[0]), 200, "round {round}: {s:?}");
        if low == 8 {
            assert_eq!(status(&outs[1]), 200, "round {round}: {s:?}");
            assert!(
                after.capacity == 20 || after.capacity == 8,
                "round {round}: {s:?}"
            );
            if after.capacity == 20 {
                wins_20 += 1;
            } else {
                wins_8 += 1;
            }
        } else {
            assert_eq!(
                (status(&outs[1]), code(&outs[1])),
                (409, "capacity_below_registrations"),
                "round {round}: {s:?}"
            );
            assert_eq!(after.capacity, 20, "round {round}: {s:?}");
        }
    }
    overlap.finish(
        "capacity updates",
        20,
        &format!("valid pair: 20 won {wins_20}, 8 won {wins_8}"),
    );
}

/// Admin reassigns a draft to B while another admin revokes B. Either the PATCH committed first
/// (200, the event names B, who is then revoked) or the revoke did (400 `speaker_not_eligible`,
/// the event still names the old speaker). Never an event naming B after a 400.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn reassign_vs_revoke_of_the_new_speaker_ends_in_a_serialisable_state_every_round() {
    let w = world().await;
    let other = create_speaker(&w.ctx, "other@example.test").await;
    let admin = actor_of(&w.admin);
    let (mut assigned, mut refused) = (0, 0);
    let mut overlap = Overlap::default();

    for round in 0..50_u64 {
        reinstate(&w.ctx, other.id).await;
        let pid = w.draft().await;
        let patch = EventPatch {
            speaker_id: Some(Some(other.pid.to_string())),
            ..EventPatch::default()
        };
        let (outs, overlapped) = race(
            round,
            update(&w.ctx, &admin, &pid, patch),
            revoke(&w.ctx, &admin, &other),
            true,
        )
        .await;
        overlap.record(overlapped);

        assert_no_server_errors(&outs);
        let s = summary(&outs);
        assert_eq!(reload(&w.ctx, other.id).await.role, "user");
        let after = row(&w.ctx, &pid).await;
        match status(&outs[0]) {
            200 => {
                assigned += 1;
                assert_eq!(after.speaker_id, Some(other.id), "round {round}: {s:?}");
            }
            400 => {
                refused += 1;
                assert_eq!(after.speaker_id, Some(w.speaker.id), "round {round}: {s:?}");
            }
            other => panic!("round {round}: reassign answered {other}: {s:?}"),
        }
    }
    overlap.finish(
        "reassign vs revoke",
        50,
        &format!("{assigned} assigned first, {refused} refused"),
    );
}

// ---------------------------------------------------------------------------------------------
// lock_timeout (3 s) -> 503 + Retry-After: 1
// ---------------------------------------------------------------------------------------------

/// A 503 body is the app's `ErrorDetail` and says nothing about the database.
fn assert_service_unavailable_body(text: &str) {
    let body: Value = serde_json::from_str(text).expect("JSON body");
    assert_eq!(body["error"], "service_unavailable", "{text}");
    assert!(body["description"].is_string(), "{text}");
    for key in body.as_object().expect("object").keys() {
        assert!(
            ["error", "description", "errors"].contains(&key.as_str()),
            "unexpected key {key}: {text}"
        );
    }
    let lower = text.to_lowercase();
    for leak in [
        "55p03",
        "sqlstate",
        "lock_timeout",
        "lock timeout",
        "canceling",
        "postgres",
        "sqlx",
        "select ",
        "events",
        "users",
    ] {
        assert!(!lower.contains(leak), "`{leak}` leaked: {text}");
    }
}

#[tokio::test]
#[serial]
async fn publish_on_a_locked_event_is_503_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "boss@example.test").await;
        let speaker = create_speaker(&ctx, "talker@example.test").await;
        let token = login(&request, "talker@example.test", TEST_PASSWORD).await;
        let pid = insert_event(&ctx, admin.id, Some(speaker.id), "draft", &[]).await;
        let event = row(&ctx, &pid).await;
        let path = format!("/api/v1/events/{pid}/publish");

        let holder = ctx.db.begin().await.unwrap();
        holder
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM events WHERE id = $1 FOR UPDATE",
                [event.id.into()],
            ))
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let response = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        let waited = started.elapsed();
        assert_eq!(response.status_code(), 503, "{}", response.text());
        assert_service_unavailable_body(&response.text());
        assert_eq!(
            response
                .maybe_header("retry-after")
                .map(|v| v.to_str().unwrap().to_string()),
            Some("1".to_string())
        );
        assert!(waited >= Duration::from_millis(2500), "waited {waited:?}");

        // Nothing changed.
        assert_eq!(row(&ctx, &pid).await, event);
        assert_eq!(reload(&ctx, speaker.id).await.role, "speaker");

        // Once the lock is gone the same call succeeds.
        holder.rollback().await.unwrap();
        let retry = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        assert_eq!(retry.status_code(), 200, "{}", retry.text());
        assert!(retry.maybe_header("retry-after").is_none());
        let after = row(&ctx, &pid).await;
        assert_eq!(after.status, "published");
        assert!(after.published_at.is_some());
    })
    .await;
}
