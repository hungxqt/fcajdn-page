//! Registration under concurrency (design 5.6, 6.11, 9.6, 9.7; TC-CON-01..05) and its races with
//! event cancel, capacity PATCH and `complete_past_events`.
//!
//! Two kinds of test, as in `event_concurrency`:
//!
//! * **Deterministic.** A test transaction on its own connection holds a row `FOR UPDATE`; the
//!   service call under test is proven blocked (`pg_blocking_pids`), the holder changes the row the
//!   way a competing request would and commits, and the call must act on the committed row.
//! * **Randomised.** The calls are released together by one `Barrier`, each on its own task and
//!   pool connection (`max_connections: 25`, `acquire_timeout` 10 s, `lock_timeout` 3 s). The end
//!   state must be one of the serialisable ones; the split is printed, never asserted. Rounds
//!   measure whether the calls really overlapped and assert a floor.
//!
//! `40P01` (deadlock), `40001` and `55P03` all surface as `503 service_unavailable`, so asserting
//! "no 503" is also the no-deadlock assertion. Only TC-CON-01/02 tolerate 503 (a waiter queued
//! behind 50 or 300 others) and they count them.
//!
//! The 19.3 invariant (`registered_count` equals the registered rows) is checked after every
//! scenario.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::{_entities::users, events::Model as EventModel},
    services::{
        events::{self, EventPatch},
        registrations,
    },
};
use loco_rs::{app::AppContext, hash, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::{Barrier, Semaphore};

use crate::support::{
    create_admin, create_speaker, create_user, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

/// `Ok(Some(registration pid))` for a registration, `Ok(None)` for other successes.
type Out = Result<Option<String>, AppError>;
type Job = Pin<Box<dyn Future<Output = Out> + Send>>;

fn code(out: &Out) -> &'static str {
    match out {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

fn reason(out: &Out) -> Option<&'static str> {
    match out {
        Err(AppError::EventNotOpenForRegistration { reason }) => Some(reason),
        _ => None,
    }
}

fn count_code(outs: &[Out], wanted: &str) -> usize {
    outs.iter().filter(|o| code(o) == wanted).count()
}

/// Every outcome carries one of the `allowed` codes (`"ok"` for a success).
fn assert_codes_in(outs: &[Out], allowed: &[&str], what: &str) {
    for out in outs {
        assert!(
            allowed.contains(&code(out)),
            "{what}: unexpected outcome {out:?} (allowed {allowed:?})"
        );
    }
}

/// Concurrency summary of one batch: the highest number of calls in flight at the same moment.
struct Run {
    outs: Vec<Out>,
    peak: usize,
}

/// Release every job from one `Barrier`, each on its own task. With `limit`, a semaphore bounds
/// the number of jobs in flight (the permit is taken after the barrier and held until the job
/// answers), which keeps a 300-job batch from queueing for pool connections.
async fn many(jobs: Vec<Job>, limit: Option<usize>) -> Run {
    let barrier = Arc::new(Barrier::new(jobs.len()));
    let sem = limit.map(|n| Arc::new(Semaphore::new(n)));
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let (barrier, sem) = (barrier.clone(), sem.clone());
            tokio::spawn(async move {
                barrier.wait().await;
                let _permit = match &sem {
                    Some(sem) => Some(sem.acquire().await.expect("semaphore")),
                    None => None,
                };
                let started = Instant::now();
                let out = job.await;
                (out, started, Instant::now())
            })
        })
        .collect();
    let mut outs = Vec::new();
    let mut edges = Vec::new();
    for handle in handles {
        let (out, started, ended) = handle.await.expect("job task");
        outs.push(out);
        edges.push((started, 1_i32));
        edges.push((ended, -1_i32));
    }
    // Ends sort before starts at the same instant.
    edges.sort_by_key(|&(at, delta)| (at, delta));
    let (mut live, mut peak) = (0_i32, 0_i32);
    for (_, delta) in edges {
        live += delta;
        peak = peak.max(live);
    }
    Run {
        outs,
        peak: usize::try_from(peak).unwrap(),
    }
}

/// Busy-wait without blocking the runtime (`tokio::time::sleep` is far coarser than a request).
async fn spin(delay: Duration) {
    let until = Instant::now() + delay;
    while Instant::now() < until {
        tokio::task::yield_now().await;
    }
}

/// Start offsets of the two sides in round `round`: even rounds delay the second side, odd rounds
/// the first, by 0 to about 2.9 ms in 120 us steps.
fn stagger(round: u64) -> [Duration; 2] {
    let delay = Duration::from_micros(round / 2 % 25 * 120);
    if round.is_multiple_of(2) {
        [Duration::ZERO, delay]
    } else {
        [delay, Duration::ZERO]
    }
}

/// Two jobs from one `Barrier`, offset by [`stagger`]. Returns the results and whether the two
/// request intervals overlapped.
async fn race(round: u64, a: Job, b: Job) -> (Vec<Out>, bool) {
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [a, b]
        .into_iter()
        .zip(stagger(round))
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

/// Counts the rounds whose calls really overlapped; the floor keeps a randomised race from
/// drifting into a sequential one.
#[derive(Default)]
struct Overlap(u32);

const MIN_OVERLAP_PERCENT: u32 = 40;

impl Overlap {
    fn record(&mut self, overlapped: bool) {
        self.0 += u32::from(overlapped);
    }

    fn finish(&self, name: &str, rounds: u32, split: &str) {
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

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

struct World {
    ctx: AppContext,
    admin: users::Model,
    speaker: users::Model,
    /// One Argon2 hash shared by every bulk user (hashing per user would dominate the run).
    password_hash: String,
}

async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "boss@example.test").await;
    let speaker = create_speaker(&ctx, "talker@example.test").await;
    World {
        ctx,
        admin,
        speaker,
        password_hash: hash::hash_password(TEST_PASSWORD).expect("hash"),
    }
}

fn actor_of(user: &users::Model) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role: user.role().unwrap(),
        status: user.account_status().unwrap(),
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

impl World {
    /// `n` verified active users in one statement, sharing the precomputed password hash.
    async fn users(&self, tag: &str, n: usize) -> Vec<Actor> {
        let rows = self
            .ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO users (pid, email, password, name, role, status, email_verified_at, api_key) \
                 SELECT gen_random_uuid(), $1 || g || '@example.test', $2, 'Bulk User', 'user', \
                        'active', now(), 'bulk-' || gen_random_uuid() \
                 FROM generate_series(1, $3) AS g RETURNING id, pid",
                [
                    tag.into(),
                    self.password_hash.clone().into(),
                    i32::try_from(n).unwrap().into(),
                ],
            ))
            .await
            .unwrap();
        rows.iter()
            .map(|r| Actor {
                id: r.try_get("", "id").unwrap(),
                pid: r.try_get("", "pid").unwrap(),
                role: Role::User,
                status: AccountStatus::Active,
            })
            .collect()
    }

    /// A published event with `capacity`; `registered` of the `holders` get a real registered row
    /// and the counter is set to match, so the 19.3 invariant holds from the start.
    async fn event(
        &self,
        capacity: i32,
        holders: &[Actor],
        extra: &[(&str, &str)],
    ) -> (String, i64) {
        let capacity_literal = capacity.to_string();
        let count_literal = holders.len().to_string();
        let mut overrides: Vec<(&str, &str)> = vec![
            ("capacity", capacity_literal.as_str()),
            ("registered_count", count_literal.as_str()),
        ];
        overrides.extend_from_slice(extra);
        let pid = insert_event(
            &self.ctx,
            self.admin.id,
            Some(self.speaker.id),
            "published",
            &overrides,
        )
        .await;
        let id = row(&self.ctx, &pid).await.id;
        for holder in holders {
            exec(&self.ctx, &registration_insert_sql(id, holder.id, &[])).await;
        }
        (pid, id)
    }

    async fn registration_pid(&self, event_id: i64, user_id: i64) -> String {
        self.ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid::text AS pid FROM event_registrations WHERE event_id = $1 AND user_id = $2",
                [event_id.into(), user_id.into()],
            ))
            .await
            .unwrap()
            .expect("registration exists")
            .try_get("", "pid")
            .unwrap()
    }

    /// `(registered_count, registered rows, all rows)` of an event.
    async fn counts(&self, event_id: i64) -> (i64, i64, i64) {
        let counter = scalar(
            &self.ctx,
            &format!("SELECT registered_count::bigint AS n FROM events WHERE id = {event_id}"),
        )
        .await;
        let registered = scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_registrations \
                 WHERE event_id = {event_id} AND status = 'registered'"
            ),
        )
        .await;
        let all = scalar(
            &self.ctx,
            &format!("SELECT count(*) AS n FROM event_registrations WHERE event_id = {event_id}"),
        )
        .await;
        (counter, registered, all)
    }

    /// The 19.3 invariant over the whole database.
    async fn assert_invariant(&self) {
        let mismatches = EventModel::registration_counter_mismatches(&self.ctx.db)
            .await
            .unwrap();
        assert!(
            mismatches.is_empty(),
            "registered_count drifted from the registrations: {mismatches:?}"
        );
    }

    fn register(&self, actor: &Actor, event_pid: &str) -> Job {
        let (ctx, actor, pid) = (self.ctx.clone(), actor.clone(), event_pid.to_string());
        Box::pin(async move {
            registrations::register(&ctx, &actor, &pid)
                .await
                .map(|(reg, _)| Some(reg.pid.to_string()))
        })
    }

    fn cancel_registration(&self, actor: &Actor, registration_pid: &str) -> Job {
        let (ctx, actor, pid) = (
            self.ctx.clone(),
            actor.clone(),
            registration_pid.to_string(),
        );
        Box::pin(async move {
            registrations::cancel(&ctx, &actor, &pid)
                .await
                .map(|(reg, _)| Some(reg.pid.to_string()))
        })
    }

    fn cancel_event(&self, event_pid: &str) -> Job {
        let (ctx, admin, pid) = (
            self.ctx.clone(),
            actor_of(&self.admin),
            event_pid.to_string(),
        );
        Box::pin(async move {
            // The `registered_count` the cancel saw under its event lock rides in the output.
            events::cancel(&ctx, &admin, &pid, "Venue closed.".to_string())
                .await
                .map(|event| Some(event.registered_count.to_string()))
        })
    }

    fn set_capacity(&self, event_pid: &str, capacity: i32) -> Job {
        let (ctx, admin, pid) = (
            self.ctx.clone(),
            actor_of(&self.admin),
            event_pid.to_string(),
        );
        Box::pin(async move {
            let patch = EventPatch {
                capacity: Some(capacity),
                ..EventPatch::default()
            };
            events::update(&ctx, &admin, &pid, patch)
                .await
                .map(|_| None)
        })
    }

    fn complete_past(&self) -> Job {
        let ctx = self.ctx.clone();
        Box::pin(async move {
            EventModel::complete_past(&ctx.db)
                .await
                .map(|_| None)
                .map_err(|e| AppError::Internal(e.to_string()))
        })
    }
}

// ---------------------------------------------------------------------------------------------
// TC-CON-01 .. 05
// ---------------------------------------------------------------------------------------------

/// TC-CON-01: capacity 10 with 9 registered, 50 users register at once. Exactly one gets the
/// last seat; the others are `event_full` (or `service_unavailable` if a lock wait timed out).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_01_one_seat_left_fifty_users() {
    let w = world().await;
    let holders = w.users("holder-", 9).await;
    let contenders = w.users("contender-", 50).await;
    let (pid, id) = w.event(10, &holders, &[]).await;
    assert_eq!(w.counts(id).await, (9, 9, 9));

    let jobs = contenders.iter().map(|u| w.register(u, &pid)).collect();
    let run = many(jobs, None).await;

    assert_codes_in(
        &run.outs,
        &["ok", "event_full", "service_unavailable"],
        "TC-CON-01",
    );
    let ok = count_code(&run.outs, "ok");
    let full = count_code(&run.outs, "event_full");
    let unavailable = count_code(&run.outs, "service_unavailable");
    eprintln!(
        "TC-CON-01: {ok} ok, {full} event_full, {unavailable} service_unavailable, peak in flight {}",
        run.peak
    );
    assert_eq!(ok, 1, "exactly one user takes the last seat");
    assert!(run.peak >= 2, "the calls did not overlap");
    assert_eq!(w.counts(id).await, (10, 10, 10));
    w.assert_invariant().await;
}

/// How many register calls TC-CON-02 keeps in flight. 300 unbounded tasks queue for the 25 pool
/// connections and each waits for the one event lock behind dozens of others; a bound below the
/// pool size keeps real contention on the event lock (20 callers competing for it) without
/// letting `acquire_timeout` or `lock_timeout` decide the outcome. See the ws-D notes.
const CON_02_IN_FLIGHT: Option<usize> = Some(20);

/// TC-CON-02: capacity 100, 300 users. Exactly 100 get a seat and the other 200 get `event_full`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_02_capacity_hundred_three_hundred_users() {
    let w = world().await;
    let contenders = w.users("contender-", 300).await;
    let (pid, id) = w.event(100, &[], &[]).await;

    let jobs = contenders.iter().map(|u| w.register(u, &pid)).collect();
    let started = Instant::now();
    let run = many(jobs, CON_02_IN_FLIGHT).await;
    let elapsed = started.elapsed();

    let ok = count_code(&run.outs, "ok");
    let full = count_code(&run.outs, "event_full");
    eprintln!(
        "TC-CON-02: {ok} ok, {full} event_full, {} other, peak in flight {}, {elapsed:?}",
        run.outs.len() - ok - full,
        run.peak
    );
    assert_eq!(ok, 100, "exactly the capacity gets in");
    assert_eq!(full, 200, "everybody else is told the event is full");
    assert!(run.peak >= 2, "the calls did not overlap");
    assert_eq!(w.counts(id).await, (100, 100, 100));
    w.assert_invariant().await;
}

/// TC-CON-03: one user registers 20 times at once. One success, 19 `already_registered`, one row,
/// counter +1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_03_same_user_twenty_registrations() {
    let w = world().await;
    let user = w.users("twin-", 1).await.remove(0);
    let (pid, id) = w.event(10, &[], &[]).await;

    let jobs = (0..20).map(|_| w.register(&user, &pid)).collect();
    let run = many(jobs, None).await;

    assert_codes_in(&run.outs, &["ok", "already_registered"], "TC-CON-03");
    assert_eq!(count_code(&run.outs, "ok"), 1, "{:?}", run.outs);
    assert_eq!(count_code(&run.outs, "already_registered"), 19);
    // Every loser names the winner's registration (step 3 under the event lock). Without that
    // lock they would reach the step-5 fallback, which cannot know it.
    let winner = run
        .outs
        .iter()
        .find_map(|o| o.as_ref().ok().cloned().flatten())
        .expect("one winner with a registration pid");
    for out in &run.outs {
        if let Err(e) = out {
            assert!(
                matches!(e, AppError::AlreadyRegistered { registration_id: Some(p) }
                    if p.to_string() == winner),
                "loser must carry the winner's registration id: {e:?}"
            );
        }
    }
    assert!(run.peak >= 2, "the calls did not overlap");
    assert_eq!(w.counts(id).await, (1, 1, 1));
    w.assert_invariant().await;
}

/// TC-CON-04: registrations (new users), cancellations (holders) and re-registrations (holders
/// who also cancel, so a registration may reactivate their own row) interleave on one event, for
/// several rounds. No deadlock or timeout (both would be 503), the counter equals the registered
/// rows, never above capacity.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_04_registers_interleaved_with_cancels() {
    const ROUNDS: u32 = 10;
    const HOLDERS: usize = 10;
    const REGISTRANTS: usize = 15;
    const CAPACITY: i32 = 20;
    let w = world().await;
    let holders = w.users("holder-", HOLDERS).await;
    let registrants = w.users("new-", REGISTRANTS).await;
    let mut overlap = Overlap::default();
    let (mut full, mut already, mut ok_registers) = (0, 0, 0);

    for _ in 0..ROUNDS {
        let (pid, id) = w.event(CAPACITY, &holders, &[]).await;
        let mut jobs: Vec<Job> = Vec::new();
        for u in &registrants {
            jobs.push(w.register(u, &pid));
        }
        for h in &holders {
            let reg = w.registration_pid(id, h.id).await;
            jobs.push(w.cancel_registration(h, &reg));
        }
        // The first five holders also try to register again at the same moment.
        for h in holders.iter().take(5) {
            jobs.push(w.register(h, &pid));
        }
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        let (registers, rest) = run.outs.split_at(REGISTRANTS);
        let (cancels, re_registers) = rest.split_at(HOLDERS);
        assert_codes_in(registers, &["ok", "event_full"], "register");
        assert_codes_in(cancels, &["ok"], "cancel");
        assert_codes_in(
            re_registers,
            &["ok", "event_full", "already_registered"],
            "re-register",
        );
        full += count_code(&run.outs, "event_full");
        already += count_code(&run.outs, "already_registered");
        ok_registers += count_code(registers, "ok") + count_code(re_registers, "ok");

        let (counter, registered, _) = w.counts(id).await;
        assert_eq!(counter, registered, "counter equals the registered rows");
        assert!(counter <= i64::from(CAPACITY), "never above capacity");
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-CON-04",
        ROUNDS,
        &format!(
            "{ok_registers} registrations ok, {full} event_full, {already} already_registered"
        ),
    );
}

/// TC-CON-05: capacity 10 with 8 registered; a PATCH capacity -> 8 races five registrations.
/// Either the PATCH ran first (capacity 8, every registration `event_full`, counter 8) or a
/// registration got in first (the PATCH is `capacity_below_registrations`, capacity stays 10 and
/// exactly the two free seats are taken). A CHECK violation never surfaces as a 500.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_05_capacity_patch_races_registrations() {
    const ROUNDS: u32 = 15;
    let w = world().await;
    let holders = w.users("holder-", 8).await;
    let registrants = w.users("new-", 5).await;
    let mut overlap = Overlap::default();
    let (mut lowered, mut refused) = (0, 0);

    for _ in 0..ROUNDS {
        let (pid, id) = w.event(10, &holders, &[]).await;
        let mut jobs = vec![w.set_capacity(&pid, 8)];
        jobs.extend(registrants.iter().map(|u| w.register(u, &pid)));
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        let (patch, registers) = run.outs.split_at(1);
        assert_codes_in(registers, &["ok", "event_full"], "register");
        let event = row(&w.ctx, &pid).await;
        let (counter, registered, _) = w.counts(id).await;
        let ok = i64::try_from(count_code(registers, "ok")).unwrap();
        match code(&patch[0]) {
            "ok" => {
                lowered += 1;
                assert_eq!(event.capacity, 8);
                assert_eq!(ok, 0, "after the PATCH every registration is refused");
                assert_eq!((counter, registered), (8, 8));
            }
            "capacity_below_registrations" => {
                refused += 1;
                assert_eq!(event.capacity, 10);
                assert_eq!(ok, 2, "capacity stays 10: the two free seats are taken");
                assert_eq!((counter, registered), (10, 10));
            }
            other => panic!("PATCH answered {other}: {:?}", patch[0]),
        }
        assert!(counter <= i64::from(event.capacity));
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-CON-05",
        ROUNDS,
        &format!("PATCH applied {lowered}, refused {refused}"),
    );
}

// ---------------------------------------------------------------------------------------------
// Other races
// ---------------------------------------------------------------------------------------------

/// A registration races the cancellation of the event. Either the registration got in first (a
/// registered row on a cancelled event, counter 1) or it is refused with reason `cancelled`
/// (no row, counter 0). The event cancel always succeeds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn register_races_event_cancel() {
    const ROUNDS: u32 = 40;
    let w = world().await;
    let user = w.users("racer-", 1).await.remove(0);
    let mut overlap = Overlap::default();
    let (mut registered_first, mut refused) = (0, 0);

    for round in 0..u64::from(ROUNDS) {
        let (pid, id) = w.event(10, &[], &[]).await;
        let (outs, overlapped) = race(round, w.register(&user, &pid), w.cancel_event(&pid)).await;
        overlap.record(overlapped);

        assert_eq!(code(&outs[1]), "ok", "event cancel: {:?}", outs[1]);
        assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
        // What the cancel saw under the event lock tells the two serialisable orders apart.
        let seen_by_cancel = outs[1].as_ref().unwrap().clone().unwrap();
        match (&outs[0], w.counts(id).await) {
            (Ok(_), counts) => {
                registered_first += 1;
                assert_eq!(
                    seen_by_cancel, "1",
                    "registered, so the cancel must have seen it"
                );
                assert_eq!(counts, (1, 1, 1));
            }
            (Err(_), counts) => {
                refused += 1;
                assert_eq!(
                    seen_by_cancel, "0",
                    "refused, so the cancel saw no registration"
                );
                assert_eq!(code(&outs[0]), "event_not_open_for_registration");
                assert_eq!(reason(&outs[0]), Some("cancelled"));
                assert_eq!(counts, (0, 0, 0));
            }
        }
        w.assert_invariant().await;
    }
    overlap.finish(
        "register vs event cancel",
        ROUNDS,
        &format!("registered first {registered_first}, refused {refused}"),
    );
}

/// A registration holder cancels their registration while the event is cancelled. Either the
/// registration cancel won (row cancelled, counter 0) or the event cancel did (the registration
/// cancel is refused with reason `cancelled`, the row stays registered, counter 1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_registration_races_event_cancel() {
    const ROUNDS: u32 = 40;
    let w = world().await;
    let holder = w.users("holder-", 1).await;
    let mut overlap = Overlap::default();
    let (mut registration_first, mut event_first) = (0, 0);

    for round in 0..u64::from(ROUNDS) {
        let (pid, id) = w.event(10, &holder, &[]).await;
        let reg = w.registration_pid(id, holder[0].id).await;
        let (outs, overlapped) = race(
            round,
            w.cancel_registration(&holder[0], &reg),
            w.cancel_event(&pid),
        )
        .await;
        overlap.record(overlapped);

        assert_eq!(code(&outs[1]), "ok", "event cancel: {:?}", outs[1]);
        assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
        let status: i64 = scalar(
            &w.ctx,
            &format!(
                "SELECT (status = 'cancelled')::int::bigint AS n FROM event_registrations \
                 WHERE event_id = {id}"
            ),
        )
        .await;
        match &outs[0] {
            Ok(_) => {
                registration_first += 1;
                assert_eq!(status, 1);
                assert_eq!(w.counts(id).await, (0, 0, 1));
            }
            Err(_) => {
                event_first += 1;
                assert_eq!(code(&outs[0]), "event_not_open_for_registration");
                assert_eq!(reason(&outs[0]), Some("cancelled"));
                assert_eq!(status, 0);
                assert_eq!(w.counts(id).await, (1, 1, 1));
            }
        }
        w.assert_invariant().await;
    }
    overlap.finish(
        "cancel registration vs event cancel",
        ROUNDS,
        &format!("registration first {registration_first}, event cancel first {event_first}"),
    );
}

/// Registration against `complete_past_events`. `registration_closes_at <= starts_at < ends_at`
/// (`ck_events_deadlines`, `ck_events_time_range`), so an event the sweep may complete
/// (`ends_at < now`) always has registration closed already: a registration there can never
/// succeed, whichever side runs first. The refusal is `registration_closed` (register first) or
/// `completed` (sweep first). An event that is still open is untouched by the sweep and its
/// registration succeeds in every round.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn register_races_complete_past_events() {
    const ROUNDS: u32 = 20;
    let w = world().await;
    let users = w.users("racer-", 2).await;
    let (mut closed, mut completed) = (0, 0);
    let mut overlap = Overlap::default();

    for _ in 0..ROUNDS {
        let (ended_pid, ended_id) = w
            .event(
                10,
                &[],
                &[
                    ("starts_at", "now() - interval '3 hours'"),
                    ("ends_at", "now() - interval '1 hour'"),
                ],
            )
            .await;
        let (open_pid, open_id) = w.event(10, &[], &[]).await;
        let jobs = vec![
            w.register(&users[0], &ended_pid),
            w.complete_past(),
            w.register(&users[1], &open_pid),
        ];
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        assert_eq!(code(&run.outs[1]), "ok", "sweep: {:?}", run.outs[1]);
        assert_eq!(code(&run.outs[2]), "ok", "open event: {:?}", run.outs[2]);
        assert_eq!(code(&run.outs[0]), "event_not_open_for_registration");
        match reason(&run.outs[0]) {
            Some("registration_closed") => closed += 1,
            Some("completed") => completed += 1,
            other => panic!("unexpected reason {other:?}"),
        }
        assert_eq!(row(&w.ctx, &ended_pid).await.status, "completed");
        assert_eq!(row(&w.ctx, &open_pid).await.status, "published");
        assert_eq!(w.counts(ended_id).await, (0, 0, 0));
        assert_eq!(w.counts(open_id).await, (1, 1, 1));
        w.assert_invariant().await;
    }
    overlap.finish(
        "register vs complete_past_events",
        ROUNDS,
        &format!("refused as registration_closed {closed}, as completed {completed}"),
    );
}

// ---------------------------------------------------------------------------------------------
// Deterministic lock proofs
// ---------------------------------------------------------------------------------------------

/// Hold `table.id` `FOR UPDATE` on a separate connection, start `job`, prove that it is blocked
/// on the holder (not just slow), apply `mutation` in the holder, commit, and return what the job
/// answered. The job must wait for the commit, then decide on the committed row.
async fn blocked_then(ctx: &AppContext, table: &str, id: i64, mutation: &str, job: Job) -> Out {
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

/// Register waits for the event row and then decides on what the holder committed: a seat taken
/// by someone else (`event_full`), then a cancelled event (`event_not_open_for_registration`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn register_waits_for_the_event_row_and_sees_what_the_holder_committed() {
    let w = world().await;
    let users = w.users("u-", 3).await;

    // Capacity 1: the holder fills the last seat for another user before committing.
    let (pid, id) = w.event(1, &[], &[]).await;
    let taken = format!(
        "{}; UPDATE events SET registered_count = 1 WHERE id = {id}",
        registration_insert_sql(id, users[1].id, &[])
    );
    let out = blocked_then(&w.ctx, "events", id, &taken, w.register(&users[0], &pid)).await;
    assert_eq!(code(&out), "event_full", "{out:?}");
    assert_eq!(w.counts(id).await, (1, 1, 1), "only the holder's seat");
    w.assert_invariant().await;

    // The holder cancels the event before committing.
    let (pid, id) = w.event(10, &[], &[]).await;
    let cancelled = format!(
        "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
         cancellation_reason = 'x' WHERE id = {id}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &cancelled,
        w.register(&users[2], &pid),
    )
    .await;
    assert_eq!(code(&out), "event_not_open_for_registration", "{out:?}");
    assert_eq!(reason(&out), Some("cancelled"));
    assert_eq!(w.counts(id).await, (0, 0, 0));
    w.assert_invariant().await;
}

/// Cancel waits for the event row, then decides on the committed row: a cancelled event refuses
/// (`event_not_open_for_registration`), a deadline moved into the past refuses
/// (`cancellation_window_closed`). The registration stays registered and the counter unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_waits_for_the_event_row_and_sees_what_the_holder_committed() {
    let w = world().await;
    let holders = w.users("h-", 2).await;

    let (pid, id) = w.event(10, &holders[..1], &[]).await;
    let reg = w.registration_pid(id, holders[0].id).await;
    let cancelled = format!(
        "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
         cancellation_reason = 'x' WHERE id = {id}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &cancelled,
        w.cancel_registration(&holders[0], &reg),
    )
    .await;
    assert_eq!(code(&out), "event_not_open_for_registration", "{out:?}");
    assert_eq!(reason(&out), Some("cancelled"));
    assert_eq!(w.counts(id).await, (1, 1, 1));
    assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
    w.assert_invariant().await;

    let (_, id) = w.event(10, &holders[1..], &[]).await;
    let reg = w.registration_pid(id, holders[1].id).await;
    let closed = format!(
        "UPDATE events SET cancellation_deadline = now() - interval '1 hour' WHERE id = {id}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &closed,
        w.cancel_registration(&holders[1], &reg),
    )
    .await;
    assert_eq!(code(&out), "cancellation_window_closed", "{out:?}");
    assert_eq!(w.counts(id).await, (1, 1, 1));
    w.assert_invariant().await;
}

/// Cancel also waits for the registration row (event lock first, then the registration). The
/// holder marks that registration cancelled and commits: the waiting call re-reads it under the
/// lock, sees it already cancelled and answers 200 without touching the counter. The holder does
/// not decrement (touching `events` while holding a registration row would invert the lock order
/// and deadlock with the waiter), so the counter is repaired by hand afterwards; a second
/// decrement by the call would have shown as 0 or a 500.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_waits_for_the_registration_row_and_does_not_decrement_twice() {
    let w = world().await;
    let holder = w.users("h-", 1).await;
    let (_, id) = w.event(10, &holder, &[]).await;
    let reg_id = scalar(
        &w.ctx,
        &format!("SELECT id AS n FROM event_registrations WHERE event_id = {id}"),
    )
    .await;
    let reg = w.registration_pid(id, holder[0].id).await;
    let mutation = format!(
        "UPDATE event_registrations SET status = 'cancelled', cancelled_at = now() \
         WHERE id = {reg_id}"
    );
    let out = blocked_then(
        &w.ctx,
        "event_registrations",
        reg_id,
        &mutation,
        w.cancel_registration(&holder[0], &reg),
    )
    .await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(
        w.counts(id).await,
        (1, 0, 1),
        "the call left the counter alone"
    );
    exec(
        &w.ctx,
        &format!("UPDATE events SET registered_count = 0 WHERE id = {id}"),
    )
    .await;
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// lock_timeout (3 s) -> 503 + Retry-After: 1
// ---------------------------------------------------------------------------------------------

fn assert_service_unavailable_body(text: &str) {
    let body: Value = serde_json::from_str(text).expect("JSON body");
    assert_eq!(body["error"], "service_unavailable", "{text}");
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
        "postgres",
        "sqlx",
        "select ",
    ] {
        assert!(!lower.contains(leak), "`{leak}` leaked: {text}");
    }
}

/// With the event row held, `POST /events/{id}/registrations` waits out `lock_timeout` and answers
/// 503 with `Retry-After: 1`; the database is unchanged; after the lock is released the same call
/// is a 201.
#[tokio::test]
#[serial]
async fn register_on_a_locked_event_is_503_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "boss@example.test").await;
        let speaker = create_speaker(&ctx, "talker@example.test").await;
        create_user(&ctx, "an@example.test", TEST_PASSWORD, true).await;
        let token = login(&request, "an@example.test", TEST_PASSWORD).await;
        let pid = insert_event(&ctx, admin.id, Some(speaker.id), "published", &[]).await;
        let event = row(&ctx, &pid).await;
        let path = format!("/api/v1/events/{pid}/registrations");

        let holder = ctx.db.begin().await.unwrap();
        holder
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM events WHERE id = $1 FOR UPDATE",
                [event.id.into()],
            ))
            .await
            .unwrap();
        let started = Instant::now();
        let response = request.post(&path).authorization_bearer(&token).await;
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
        let rows = scalar(&ctx, "SELECT count(*) AS n FROM event_registrations").await;
        assert_eq!(rows, 0);

        holder.rollback().await.unwrap();
        let retry = request.post(&path).authorization_bearer(&token).await;
        assert_eq!(retry.status_code(), 201, "{}", retry.text());
        assert!(retry.maybe_header("retry-after").is_none());
        let after = row(&ctx, &pid).await;
        assert_eq!(after.registered_count, 1);
        let body: Value = serde_json::from_str(&retry.text()).unwrap();
        assert_eq!(body["status"], json!("registered"));
        let mismatches = EventModel::registration_counter_mismatches(&ctx.db)
            .await
            .unwrap();
        assert!(mismatches.is_empty(), "{mismatches:?}");
    })
    .await;
}
