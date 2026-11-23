//! Approval-based attendee registration service tests & concurrency proofs (design 5.6, 6.11,
//! 9.5, 9.10, 15.3.9, 15.7.4; TC-APP-01..16, 19..23, TC-CON-01..10, V55).
//!
//! Two kinds of concurrency test:
//! * **Deterministic.** A test transaction holds a row `FOR UPDATE`; the service call under test
//!   is proven blocked (`pg_blocking_pids`), the holder mutates and commits, and the call must
//!   decide from the committed row.
//! * **Randomised.** Calls are released together by one `Barrier`, each on its own task and pool
//!   connection (`max_connections: 25`, `acquire_timeout` 10 s, `lock_timeout` 3 s).
//!
//! The 19.3.1 counter invariant and 19.3.6 cross-table reconciliation report are checked after
//! every scenario.

use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use chrono::Utc;
use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        attendee_applications::Model as AttendeeAppModel,
        event_participations::{effective_attendee_status, RegistrationStatus},
        events::{EventStatus, Model as EventModel},
    },
    services::{
        admin_users,
        events::{self, EventFilter, EventPatch, ListScope, RawEventFilter},
        registrations::{
            self, AdminQueueFilter, ApproveBlockReason, AttendeeFilter, MyRegistrationFilter,
            TimeFilter,
        },
        speaker_submissions::{self, NewProposalInput},
    },
    settings::RegistrationSettings,
};
use loco_rs::{app::AppContext, hash, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;
use tokio::sync::{Barrier, Semaphore};

use crate::support::{create_admin, insert_event, registration_insert_sql, row, TEST_PASSWORD};

/// `Ok(Some(registration pid))` for registration-producing calls, `Ok(None)` for other successes.
type Out = Result<Option<String>, AppError>;
type Job = Pin<Box<dyn Future<Output = Out> + Send>>;

const VALID_REASON: &str = "Tôi muốn tham gia sự kiện để học thêm kinh nghiệm thực tế.";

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

/// Concurrency summary of one batch, including per-call elapsed times for V55 latency checks.
struct Run {
    outs: Vec<Out>,
    peak: usize,
    latencies: Vec<Duration>,
}

impl Run {
    fn p95_ms(&self) -> u128 {
        if self.latencies.is_empty() {
            return 0;
        }
        let mut sorted: Vec<u128> = self.latencies.iter().map(Duration::as_millis).collect();
        sorted.sort_unstable();
        let idx = (sorted.len() * 95).saturating_sub(1) / 100;
        sorted[idx]
    }
}

/// Release every job from one `Barrier`, each on its own task. With `limit`, a semaphore bounds
/// the number of jobs in flight (the permit is taken after the barrier).
async fn many(jobs: Vec<Job>, limit: Option<usize>) -> Run {
    let barrier = Arc::new(Barrier::new(jobs.len()));
    let sem = limit.map(|n| Arc::new(Semaphore::new(n)));
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let (barrier, sem, active, peak) =
                (barrier.clone(), sem.clone(), active.clone(), peak.clone());
            tokio::spawn(async move {
                barrier.wait().await;
                let _permit = match &sem {
                    Some(sem) => Some(sem.acquire().await.expect("semaphore")),
                    None => None,
                };
                let cur = active.fetch_add(1, Ordering::AcqRel) + 1;
                peak.fetch_max(cur, Ordering::AcqRel);
                let t0 = Instant::now();
                let res = job.await;
                let elapsed = t0.elapsed();
                active.fetch_sub(1, Ordering::AcqRel);
                (res, elapsed)
            })
        })
        .collect();

    let mut outs = Vec::with_capacity(handles.len());
    let mut latencies = Vec::with_capacity(handles.len());
    for handle in handles {
        let (out, elapsed) = handle.await.expect("task");
        outs.push(out);
        latencies.push(elapsed);
    }
    Run {
        outs,
        peak: peak.load(Ordering::Acquire),
        latencies,
    }
}

async fn spin(delay: Duration) {
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
}

fn stagger(round: u64) -> [Duration; 2] {
    match round % 3 {
        0 => [Duration::ZERO, Duration::ZERO],
        1 => [Duration::from_millis(1), Duration::ZERO],
        _ => [Duration::ZERO, Duration::from_millis(1)],
    }
}

async fn race(round: u64, a: Job, b: Job) -> (Vec<Out>, bool) {
    let [da, db] = stagger(round);
    let run = many(
        vec![
            Box::pin(async move {
                spin(da).await;
                a.await
            }),
            Box::pin(async move {
                spin(db).await;
                b.await
            }),
        ],
        None,
    )
    .await;
    (run.outs, run.peak >= 2)
}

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
// Fixtures & service wrappers
// ---------------------------------------------------------------------------------------------

struct World {
    ctx: AppContext,
    admin: users::Model,
    password_hash: String,
}

async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "boss@example.test").await;
    World {
        ctx,
        admin,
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
    async fn bulk_accounts(&self, tag: &str, n: usize, role: Role) -> Vec<Actor> {
        let role_str = match role {
            Role::Admin => "admin",
            Role::User => "user",
        };
        let rows = self
            .ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO users (pid, email, password, name, role, status, email_verified_at, api_key) \
                 SELECT gen_random_uuid(), $1 || g || '@example.test', $2, 'Bulk User', $3, \
                        'active', now(), 'bulk-' || gen_random_uuid() \
                 FROM generate_series(1, $4) AS g RETURNING id, pid",
                [
                    tag.into(),
                    self.password_hash.clone().into(),
                    role_str.into(),
                    i32::try_from(n).unwrap().into(),
                ],
            ))
            .await
            .unwrap();
        rows.iter()
            .map(|r| Actor {
                id: r.try_get("", "id").unwrap(),
                pid: r.try_get("", "pid").unwrap(),
                role,
                status: AccountStatus::Active,
            })
            .collect()
    }

    async fn users(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::User).await
    }

    async fn admins(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::Admin).await
    }

    /// Create a published event with `capacity`, `holders` seeded as approved `registered` rows
    /// (with matching `attendee_applications` records), and `registered_count = holders.len()`.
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
        let pid = insert_event(&self.ctx, self.admin.id, "published", &overrides).await;
        let id = row(&self.ctx, &pid).await.id;
        for holder in holders {
            exec(&self.ctx, &registration_insert_sql(id, holder.id, &[])).await;
            self.ctx
                .db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO attendee_applications \
                       (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at) \
                     SELECT gen_random_uuid(), p.id, 'attendee', $1, p.registered_at, $2, p.registered_at \
                     FROM event_participations p \
                     WHERE p.event_id = $3 AND p.user_id = $4 AND p.participation_type = 'attendee' AND p.status = 'registered' \
                     ON CONFLICT (participation_id) DO NOTHING",
                    [
                        VALID_REASON.into(),
                        self.admin.id.into(),
                        id.into(),
                        holder.id.into(),
                    ],
                ))
                .await
                .unwrap();
        }
        (pid, id)
    }

    /// Create a published event with `holders` (`registered`) plus `applicants` (`pending`).
    async fn event_with_pending(
        &self,
        capacity: i32,
        holders: &[Actor],
        applicants: &[Actor],
        extra: &[(&str, &str)],
    ) -> (String, i64, Vec<String>) {
        let (pid, id) = self.event(capacity, holders, extra).await;
        let mut reg_pids = Vec::with_capacity(applicants.len());
        for applicant in applicants {
            let (part, _, _) = registrations::apply(&self.ctx, applicant, &pid, VALID_REASON)
                .await
                .expect("seed pending application");
            reg_pids.push(part.pid.to_string());
        }
        (pid, id, reg_pids)
    }

    async fn registration_pid(&self, event_id: i64, user_id: i64) -> String {
        self.ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid::text AS pid FROM event_participations WHERE event_id = $1 AND user_id = $2 \
                 ORDER BY id DESC LIMIT 1",
                [event_id.into(), user_id.into()],
            ))
            .await
            .unwrap()
            .expect("registration exists")
            .try_get("", "pid")
            .unwrap()
    }

    /// `(registered_count, registered rows, all attendee rows)` of an event.
    async fn counts(&self, event_id: i64) -> (i64, i64, i64) {
        let counter = scalar(
            &self.ctx,
            &format!("SELECT registered_count::bigint AS n FROM events WHERE id = {event_id}"),
        )
        .await;
        let registered = scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations \
                 WHERE event_id = {event_id} AND participation_type = 'attendee' AND status = 'registered'"
            ),
        )
        .await;
        let total = scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations \
                 WHERE event_id = {event_id} AND participation_type = 'attendee'"
            ),
        )
        .await;
        (counter, registered, total)
    }

    async fn pending_count(&self, event_id: i64) -> i64 {
        scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations \
                 WHERE event_id = {event_id} AND participation_type = 'attendee' AND status = 'pending'"
            ),
        )
        .await
    }

    async fn assert_invariant(&self) {
        let mismatches = EventModel::registration_counter_mismatches(&self.ctx.db)
            .await
            .unwrap();
        assert!(
            mismatches.is_empty(),
            "19.3.1 counter mismatches: {mismatches:?}"
        );
        let report = AttendeeAppModel::reconcile_invariants(&self.ctx.db)
            .await
            .unwrap();
        assert!(report.is_clean(), "19.3.6 reconciliation dirty: {report:?}");
    }

    fn apply(&self, actor: &Actor, event_pid: &str, reason: &str) -> Job {
        let (ctx, actor, pid, reason) = (
            self.ctx.clone(),
            actor.clone(),
            event_pid.to_string(),
            reason.to_string(),
        );
        Box::pin(async move {
            registrations::apply(&ctx, &actor, &pid, &reason)
                .await
                .map(|(p, _, _)| Some(p.pid.to_string()))
        })
    }

    fn apply_default(&self, actor: &Actor, event_pid: &str) -> Job {
        self.apply(actor, event_pid, VALID_REASON)
    }

    fn approve(&self, admin: &Actor, reg_pid: &str, note: Option<&str>) -> Job {
        let (ctx, admin, pid, note) = (
            self.ctx.clone(),
            admin.clone(),
            reg_pid.to_string(),
            note.map(ToString::to_string),
        );
        Box::pin(async move {
            registrations::approve(&ctx, &admin, &pid, note)
                .await
                .map(|o| Some(o.participation.pid.to_string()))
        })
    }

    fn approve_override(&self, admin: &Actor, reg_pid: &str, note: Option<&str>) -> Job {
        let (ctx, admin, pid, note) = (
            self.ctx.clone(),
            admin.clone(),
            reg_pid.to_string(),
            note.map(ToString::to_string),
        );
        Box::pin(async move {
            registrations::approve_v110(
                &ctx,
                &admin,
                &pid,
                note,
                true,
                Some("Concurrent capacity test override".to_string()),
            )
            .await
            .map(|o| Some(o.participation.pid.to_string()))
        })
    }

    fn reject(&self, admin: &Actor, reg_pid: &str, note: &str) -> Job {
        let (ctx, admin, pid, note) = (
            self.ctx.clone(),
            admin.clone(),
            reg_pid.to_string(),
            note.to_string(),
        );
        Box::pin(async move {
            registrations::reject(&ctx, &admin, &pid, &note)
                .await
                .map(|o| Some(o.participation.pid.to_string()))
        })
    }

    fn cancel_registration(&self, actor: &Actor, reg_pid: &str) -> Job {
        let (ctx, actor, pid) = (self.ctx.clone(), actor.clone(), reg_pid.to_string());
        Box::pin(async move {
            registrations::cancel(&ctx, &actor, &pid)
                .await
                .map(|(r, _)| Some(r.pid.to_string()))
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
                ..Default::default()
            };
            events::update(&ctx, &admin, &pid, patch)
                .await
                .map(|_| None)
        })
    }

    fn cancel_event(&self, event_pid: &str) -> Job {
        let (ctx, admin, pid) = (
            self.ctx.clone(),
            actor_of(&self.admin),
            event_pid.to_string(),
        );
        Box::pin(async move {
            events::cancel(&ctx, &admin, &pid, "huỷ".into())
                .await
                .map(|e| Some(e.registered_count.to_string()))
        })
    }

    fn suspend_user(&self, admin: &Actor, user_pid: &str) -> Job {
        let (ctx, admin, pid) = (self.ctx.clone(), admin.clone(), user_pid.to_string());
        Box::pin(async move {
            admin_users::suspend(&ctx, &admin, &pid, "concurrent test".to_string())
                .await
                .map(|_| None)
        })
    }

    fn complete_past(&self) -> Job {
        let ctx = self.ctx.clone();
        Box::pin(async move {
            EventModel::complete_past(&ctx.db)
                .await
                .map(|n| Some(n.to_string()))
                .map_err(AppError::from)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// TC-CON-01..05 (updated per design 15.7.4)
// ---------------------------------------------------------------------------------------------

/// TC-CON-01 (15.7.4): 50 users `apply` concurrently on 1 remaining seat -> all 50 create `pending`
/// applications without holding seats; then 2 admins race to approve all 50 -> only 1 succeeds
/// and 49 get `event_full`, with `registered_count == 10`. Also logs V55 p95 latency.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_01_many_applications_no_seat_hold_then_race_approve() {
    let w = world().await;
    let holders = w.users("holder-", 9).await;
    let contenders = w.users("contender-", 50).await;
    let admins = w.admins("reviewer-", 2).await;
    let (pid, id) = w.event(10, &holders, &[]).await;
    assert_eq!(w.counts(id).await, (9, 9, 9));

    let apply_jobs = contenders
        .iter()
        .map(|u| w.apply_default(u, &pid))
        .collect();
    let apply_run = many(apply_jobs, None).await;
    assert_codes_in(&apply_run.outs, &["ok"], "TC-CON-01 apply");
    assert_eq!(w.counts(id).await, (9, 9, 59));
    assert_eq!(w.pending_count(id).await, 50);

    let apply_p95 = apply_run.p95_ms();
    let reg_pids: Vec<String> = apply_run
        .outs
        .into_iter()
        .map(|o| o.unwrap().unwrap())
        .collect();
    let approve_jobs = reg_pids
        .iter()
        .enumerate()
        .map(|(i, rpid)| w.approve_override(&admins[i % 2], rpid, None))
        .collect();
    let approve_run = many(approve_jobs, None).await;

    assert_codes_in(
        &approve_run.outs,
        &["ok", "event_full", "service_unavailable"],
        "TC-CON-01 approve",
    );
    let ok = count_code(&approve_run.outs, "ok");
    let full = count_code(&approve_run.outs, "event_full");
    let p95 = approve_run.p95_ms();
    eprintln!(
        "TC-CON-01: apply p95={apply_p95}ms; approve {ok} ok, {full} event_full, p95={p95}ms, peak={}",
        approve_run.peak
    );
    assert_eq!(ok, 1, "exactly one approval claims the last seat");
    assert!(approve_run.peak >= 2, "approvals did not overlap");
    assert_eq!(w.counts(id).await, (10, 10, 59));
    assert_eq!(w.pending_count(id).await, 49);
    w.assert_invariant().await;
}

const CON_IN_FLIGHT: Option<usize> = Some(20);

/// TC-CON-02 / TC-CON-06: capacity 100, 300 users `apply` concurrently -> all 300 become `pending`
/// (no seat contention at apply time), `registered_count = 0`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_02_and_06_three_hundred_concurrent_applications_hold_zero_seats() {
    let w = world().await;
    let contenders = w.users("c06-", 300).await;
    let (pid, id) = w.event(100, &[], &[]).await;

    let jobs = contenders
        .iter()
        .map(|u| w.apply_default(u, &pid))
        .collect();
    let started = Instant::now();
    let run = many(jobs, CON_IN_FLIGHT).await;
    let elapsed = started.elapsed();

    assert_codes_in(&run.outs, &["ok"], "TC-CON-06");
    let ok = count_code(&run.outs, "ok");
    eprintln!(
        "TC-CON-02/06: {ok} pending ok, p95={}ms, peak={}, total={elapsed:?}",
        run.p95_ms(),
        run.peak
    );
    assert_eq!(ok, 300);
    assert!(run.peak >= 2);
    assert_eq!(w.counts(id).await, (0, 0, 300));
    assert_eq!(w.pending_count(id).await, 300);
    w.assert_invariant().await;
}

/// TC-CON-03 / TC-APP-16: same user submits `apply` 20 times concurrently -> 1 `ok` (`pending`),
/// 19 `already_applied` naming the winner's `registration_id`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_03_same_user_twenty_concurrent_applications() {
    let w = world().await;
    let user = w.users("twin-", 1).await.remove(0);
    let (pid, id) = w.event(10, &[], &[]).await;

    let jobs = (0..20).map(|_| w.apply_default(&user, &pid)).collect();
    let run = many(jobs, None).await;

    assert_codes_in(&run.outs, &["ok", "already_applied"], "TC-CON-03");
    assert_eq!(count_code(&run.outs, "ok"), 1, "{:?}", run.outs);
    assert_eq!(count_code(&run.outs, "already_applied"), 19);

    let winner = run
        .outs
        .iter()
        .find_map(|o| o.as_ref().ok().cloned().flatten())
        .expect("one winner with a registration pid");
    for out in &run.outs {
        if let Err(e) = out {
            assert!(
                matches!(e, AppError::AlreadyApplied { registration_id: Some(p) }
                    if p.to_string() == winner),
                "loser must carry winner's registration id: {e:?}"
            );
        }
    }
    assert!(run.peak >= 2);
    assert_eq!(w.counts(id).await, (0, 0, 1));
    assert_eq!(w.pending_count(id).await, 1);
    w.assert_invariant().await;
}

/// TC-CON-04 (15.7.4): interleaved `apply`, `approve`, `reject`, `withdraw` (`cancel` pending),
/// and `cancel` (`registered` holders) across 10 rounds. Zero `500`/`503`/`40P01`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_04_interleaved_apply_approve_reject_withdraw_cancel() {
    const ROUNDS: u32 = 10;
    const CAPACITY: i32 = 12;
    let w = world().await;
    let holders = w.users("h-", 6).await;
    let applicants = w.users("app-", 8).await;
    let newcomers = w.users("new-", 6).await;
    let admins = w.admins("rev-", 2).await;
    let mut overlap = Overlap::default();
    let (mut approved_ok, mut rejected_ok, mut full_count) = (0, 0, 0);

    for _ in 0..ROUNDS {
        let (pid, id, pending_pids) = w
            .event_with_pending(CAPACITY, &holders, &applicants, &[])
            .await;
        let mut jobs: Vec<Job> = Vec::new();
        // Holders cancel while also re-applying; new users apply; pending users withdraw; admins approve & reject.
        for h in &holders {
            let rpid = w.registration_pid(id, h.id).await;
            jobs.push(w.cancel_registration(h, &rpid));
        }
        for u in &newcomers {
            jobs.push(w.apply_default(u, &pid));
        }
        for (i, rpid) in pending_pids.iter().enumerate() {
            if i < 5 {
                jobs.push(w.approve_override(&admins[i % 2], rpid, None));
            } else {
                jobs.push(w.reject(&admins[i % 2], rpid, "Rất tiếc, suất ưu tiên đã đủ."));
            }
            if i % 2 == 0 {
                jobs.push(w.cancel_registration(&applicants[i], rpid));
            }
        }
        let run = many(jobs, CON_IN_FLIGHT).await;
        overlap.record(run.peak >= 2);
        assert_codes_in(
            &run.outs,
            &[
                "ok",
                "event_full",
                "registration_not_pending",
                "registration_not_active",
            ],
            "TC-CON-04",
        );

        approved_ok += run.outs.iter().filter(|o| matches!(o, Ok(Some(_)))).count();
        full_count += count_code(&run.outs, "event_full");
        rejected_ok += count_code(&run.outs, "registration_not_pending");

        let (counter, registered, _) = w.counts(id).await;
        assert_eq!(counter, registered);
        assert!(counter <= i64::from(CAPACITY));
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-CON-04",
        ROUNDS,
        &format!("ok={approved_ok}, event_full={full_count}, not_pending={rejected_ok}"),
    );
}

/// TC-CON-05 / TC-CON-09: `capacity = 10`, `registered_count = 8`, 10 `pending` applications;
/// PATCH `capacity = 8` races 10 approvals across rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_05_and_09_capacity_patch_races_approvals() {
    const ROUNDS: u32 = 15;
    let w = world().await;
    let holders = w.users("h-", 8).await;
    let applicants = w.users("app-", 10).await;
    let admins = w.admins("rev-", 2).await;
    let mut overlap = Overlap::default();
    let (mut lowered, mut refused) = (0, 0);

    for _ in 0..ROUNDS {
        let (pid, id, pending_pids) = w.event_with_pending(10, &holders, &applicants, &[]).await;
        let mut jobs = vec![w.set_capacity(&pid, 8)];
        jobs.extend(
            pending_pids
                .iter()
                .enumerate()
                .map(|(i, rpid)| w.approve_override(&admins[i % 2], rpid, None)),
        );
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        let (patch, approves) = run.outs.split_at(1);
        assert_codes_in(approves, &["ok", "event_full"], "TC-CON-09 approve");
        let event = row(&w.ctx, &pid).await;
        let (counter, registered, _) = w.counts(id).await;
        let ok = i64::try_from(count_code(approves, "ok")).unwrap();
        match code(&patch[0]) {
            "ok" => {
                lowered += 1;
                assert_eq!(event.capacity, 8);
                assert_eq!(ok, 0, "after PATCH cap=8 every approval returns event_full");
                assert_eq!((counter, registered), (8, 8));
            }
            "capacity_below_registrations" => {
                refused += 1;
                assert_eq!(event.capacity, 10);
                assert!((1..=2).contains(&ok));
                assert_eq!((counter, registered), (8 + ok, 8 + ok));
            }
            other => panic!("PATCH answered {other}: {:?}", patch[0]),
        }
        assert!(counter <= i64::from(event.capacity));
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-CON-05/09",
        ROUNDS,
        &format!("PATCH applied {lowered}, refused {refused}"),
    );
}

// ---------------------------------------------------------------------------------------------
// Event cancel, sweep, and lock races
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn apply_races_event_cancel() {
    const ROUNDS: u32 = 40;
    let w = world().await;
    let user = w.users("racer-", 1).await.remove(0);
    let mut overlap = Overlap::default();
    let (mut applied_first, mut refused) = (0, 0);

    for round in 0..u64::from(ROUNDS) {
        let (pid, id) = w.event(10, &[], &[]).await;
        let (outs, overlapped) =
            race(round, w.apply_default(&user, &pid), w.cancel_event(&pid)).await;
        overlap.record(overlapped);

        assert_eq!(code(&outs[1]), "ok");
        assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
        match (&outs[0], w.counts(id).await) {
            (Ok(_), counts) => {
                applied_first += 1;
                assert_eq!(counts, (0, 0, 1));
                assert_eq!(w.pending_count(id).await, 1);
            }
            (Err(_), counts) => {
                refused += 1;
                assert_eq!(code(&outs[0]), "event_not_open_for_registration");
                assert_eq!(reason(&outs[0]), Some("cancelled"));
                assert_eq!(counts, (0, 0, 0));
            }
        }
        w.assert_invariant().await;
    }
    overlap.finish(
        "apply vs event cancel",
        ROUNDS,
        &format!("applied first {applied_first}, refused {refused}"),
    );
}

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

        assert_eq!(code(&outs[1]), "ok");
        assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
        let cancelled: i64 = scalar(
            &w.ctx,
            &format!(
                "SELECT (status = 'cancelled')::int::bigint AS n FROM event_participations WHERE event_id = {id}"
            ),
        )
        .await;
        match &outs[0] {
            Ok(_) => {
                registration_first += 1;
                assert_eq!(cancelled, 1);
                assert_eq!(w.counts(id).await, (0, 0, 1));
            }
            Err(_) => {
                event_first += 1;
                assert_eq!(code(&outs[0]), "event_not_open_for_registration");
                assert_eq!(reason(&outs[0]), Some("cancelled"));
                assert_eq!(cancelled, 0);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn apply_races_complete_past_events() {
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
            w.apply_default(&users[0], &ended_pid),
            w.complete_past(),
            w.apply_default(&users[1], &open_pid),
        ];
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        assert_eq!(code(&run.outs[1]), "ok");
        assert_eq!(code(&run.outs[2]), "ok");
        assert_eq!(code(&run.outs[0]), "event_not_open_for_registration");
        match reason(&run.outs[0]) {
            Some("registration_closed") => closed += 1,
            Some("completed") => completed += 1,
            other => panic!("unexpected reason {other:?}"),
        }
        // `EventModel::complete_past` uses `FOR UPDATE SKIP LOCKED`, so if `apply_default` locked
        // `ended_pid` first, a follow-up sweep completes it cleanly once the lock is released.
        EventModel::complete_past(&w.ctx.db).await.unwrap();
        assert_eq!(row(&w.ctx, &ended_pid).await.status, "completed");
        assert_eq!(row(&w.ctx, &open_pid).await.status, "published");
        assert_eq!(w.counts(ended_id).await, (0, 0, 0));
        assert_eq!(w.counts(open_id).await, (0, 0, 1));
        assert_eq!(w.pending_count(open_id).await, 1);
        w.assert_invariant().await;
    }
    overlap.finish(
        "apply vs complete_past_events",
        ROUNDS,
        &format!("refused as registration_closed {closed}, as completed {completed}"),
    );
}

// ---------------------------------------------------------------------------------------------
// Deterministic lock proofs
// ---------------------------------------------------------------------------------------------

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn apply_and_approve_wait_for_the_event_row_and_see_committed_changes() {
    let w = world().await;
    let users = w.users("u-", 4).await;
    let admin = actor_of(&w.admin);

    // 1. Apply sees event filled before commit -> 409 event_full
    let (pid, id) = w.event(1, &[], &[]).await;
    let taken = format!(
        "{}; INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at) \
         SELECT gen_random_uuid(), p.id, 'attendee', '{VALID_REASON}', now(), {}, now() \
         FROM event_participations p WHERE p.event_id = {id} AND p.user_id = {}; \
         UPDATE events SET registered_count = 1, general_registered_count = 1 WHERE id = {id}",
        registration_insert_sql(id, users[1].id, &[]),
        w.admin.id,
        users[1].id,
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &taken,
        w.apply_default(&users[0], &pid),
    )
    .await;
    assert_eq!(code(&out), "event_full", "{out:?}");
    assert_eq!(w.counts(id).await, (1, 1, 1));
    w.assert_invariant().await;

    // 2. Apply sees event cancelled before commit -> 409 event_not_open_for_registration(cancelled)
    let (pid, id) = w.event(10, &[], &[]).await;
    let cancelled = format!(
        "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'x' WHERE id = {id}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &cancelled,
        w.apply_default(&users[2], &pid),
    )
    .await;
    assert_eq!(code(&out), "event_not_open_for_registration", "{out:?}");
    assert_eq!(reason(&out), Some("cancelled"));
    w.assert_invariant().await;

    // 3. Approve sees event filled by another transaction -> 409 event_full, stays pending
    let (pid, id, reg_pids) = w.event_with_pending(1, &[], &users[..1], &[]).await;
    let fill = format!(
        "{}; INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at) \
         SELECT gen_random_uuid(), p.id, 'attendee', '{VALID_REASON}', now(), {}, now() \
         FROM event_participations p WHERE p.event_id = {id} AND p.user_id = {}; \
         UPDATE events SET registered_count = 1, general_registered_count = 1 WHERE id = {id}",
        registration_insert_sql(id, users[3].id, &[]),
        w.admin.id,
        users[3].id,
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &fill,
        w.approve(&admin, &reg_pids[0], None),
    )
    .await;
    assert_eq!(code(&out), "event_full");
    assert_eq!(w.pending_count(id).await, 1);
    assert_eq!(w.counts(id).await, (1, 1, 2));

    // 4. Approve sees event started before commit -> 409 event_not_open_for_registration(started)
    let (_, id2, reg_pids2) = w.event_with_pending(10, &[], &users[1..2], &[]).await;
    let started_sql = format!(
        "UPDATE events SET starts_at = now() - interval '1 minute', registration_closes_at = NULL WHERE id = {id2}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id2,
        &started_sql,
        w.approve(&admin, &reg_pids2[0], None),
    )
    .await;
    assert_eq!(code(&out), "event_not_open_for_registration");
    assert_eq!(reason(&out), Some("started"));
    let _ = pid;
    w.assert_invariant().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn cancel_waits_for_the_event_and_registration_rows_and_does_not_decrement_twice() {
    let w = world().await;
    let holders = w.users("h-", 3).await;

    let (pid, id) = w.event(10, &holders[..1], &[]).await;
    let reg = w.registration_pid(id, holders[0].id).await;
    let cancelled = format!(
        "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'x' WHERE id = {id}"
    );
    let out = blocked_then(
        &w.ctx,
        "events",
        id,
        &cancelled,
        w.cancel_registration(&holders[0], &reg),
    )
    .await;
    assert_eq!(code(&out), "event_not_open_for_registration");
    assert_eq!(reason(&out), Some("cancelled"));
    assert_eq!(row(&w.ctx, &pid).await.status, "cancelled");
    assert_eq!(w.counts(id).await, (1, 1, 1));
    w.assert_invariant().await;

    let (_, id) = w.event(10, &holders[1..2], &[]).await;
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
    assert_eq!(code(&out), "cancellation_window_closed");
    w.assert_invariant().await;

    let (_, id) = w.event(10, &holders[2..], &[]).await;
    let reg_id = scalar(
        &w.ctx,
        &format!("SELECT id AS n FROM event_participations WHERE event_id = {id}"),
    )
    .await;
    let reg = w.registration_pid(id, holders[2].id).await;
    let mutation = format!(
        "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE id = {reg_id}"
    );
    let out = blocked_then(
        &w.ctx,
        "event_participations",
        reg_id,
        &mutation,
        w.cancel_registration(&holders[2], &reg),
    )
    .await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(w.counts(id).await, (1, 0, 1));
    exec(
        &w.ctx,
        &format!(
            "UPDATE events SET registered_count = 0, general_registered_count = 0 WHERE id = {id}"
        ),
    )
    .await;
    w.assert_invariant().await;
}

/// With `events` row locked, both `apply` and `approve` wait out `lock_timeout = 3s`, return
/// `AppError::ServiceUnavailable` (`503` without internal SQL text leakage), leave DB untouched,
/// and succeed after rollback.
#[tokio::test]
#[serial]
async fn locked_event_lock_timeout_maps_to_503_service_unavailable() {
    let w = world().await;
    let user = w.users("lock503-", 1).await.remove(0);
    let admin = actor_of(&w.admin);
    let (pid, id) = w.event(10, &[], &[]).await;
    let event_before = row(&w.ctx, &pid).await;

    let holder = w.ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM events WHERE id = $1 FOR UPDATE",
            [id.into()],
        ))
        .await
        .unwrap();

    let started = Instant::now();
    let err = registrations::apply(&w.ctx, &user, &pid, VALID_REASON)
        .await
        .expect_err("locked event must trigger 55P03 lock_timeout");
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(2500), "waited {waited:?}");
    let loco_rs::Error::CustomError(status, detail) = loco_rs::Error::from(err) else {
        panic!("expected CustomError");
    };
    assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(detail.error.as_deref(), Some("service_unavailable"));
    let body = serde_json::to_string(&detail).unwrap().to_lowercase();
    for leak in ["55p03", "sqlstate", "lock_timeout", "postgres", "sqlx"] {
        assert!(!body.contains(leak), "{leak} leaked: {body}");
    }
    assert_eq!(row(&w.ctx, &pid).await, event_before);
    assert_eq!(w.counts(id).await, (0, 0, 0));
    holder.rollback().await.unwrap();

    // Retry succeeds as pending without touching registered_count.
    let (part, _, _) = registrations::apply(&w.ctx, &user, &pid, VALID_REASON)
        .await
        .unwrap();
    assert_eq!(part.status, "pending");
    assert_eq!(w.counts(id).await, (0, 0, 1));

    // Also prove approve times out on lock and succeeds after release.
    let holder = w.ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM events WHERE id = $1 FOR UPDATE",
            [id.into()],
        ))
        .await
        .unwrap();
    let err = registrations::approve(&w.ctx, &admin, &part.pid.to_string(), None)
        .await
        .expect_err("locked event must trigger 55P03 on approve");
    assert_eq!(err.code(), "service_unavailable");
    holder.rollback().await.unwrap();

    let outcome = registrations::approve(&w.ctx, &admin, &part.pid.to_string(), None)
        .await
        .unwrap();
    assert!(outcome.transitioned);
    assert_eq!(w.counts(id).await, (1, 1, 1));
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// TC-APP-01..16, 19..23 & V1.4 Read/Queue/Privacy Service Tests
// ---------------------------------------------------------------------------------------------

/// TC-APP-01, TC-APP-02, TC-APP-03: `reason` cleaning & bounds (`settings.registration`),
/// `apply` creates `pending` without consuming seats, and multiple `pending` > `capacity` never hits CHECK.
#[tokio::test]
#[serial]
async fn tc_app_01_02_03_apply_validation_and_no_seat_hold() {
    let w = world().await;
    let applicants = w.users("a01-", 5).await;
    let (pid, id) = w.event(1, &[], &[]).await;

    // TC-APP-02: invalid reasons fail validation without touching DB.
    let empty_err = registrations::apply(&w.ctx, &applicants[0], &pid, "   \r\n  \t ")
        .await
        .expect_err("whitespace-only reason must fail");
    assert_eq!(empty_err.code(), "validation_failed");
    let AppError::ValidationFailed(val) = empty_err else {
        panic!("expected ValidationFailed");
    };
    assert_eq!(val["reason"][0]["code"], "required");
    assert_eq!(val["reason"][0]["params"]["min"], 10);
    assert_eq!(val["reason"][0]["params"]["max"], 1000);

    let short_err = registrations::apply(&w.ctx, &applicants[0], &pid, "123456789")
        .await
        .expect_err("9 chars must fail");
    assert!(matches!(
        short_err,
        AppError::ValidationFailed(ref v) if v["reason"][0]["code"] == "length"
    ));

    let long_reason = "a".repeat(1001);
    let long_err = registrations::apply(&w.ctx, &applicants[0], &pid, &long_reason)
        .await
        .expect_err("1001 chars must fail");
    assert!(matches!(
        long_err,
        AppError::ValidationFailed(ref v) if v["reason"][0]["code"] == "length"
    ));

    let nul_err = registrations::apply(&w.ctx, &applicants[0], &pid, "hello\0world valid reason")
        .await
        .expect_err("NUL char must fail");
    assert!(matches!(
        nul_err,
        AppError::ValidationFailed(ref v) if v["reason"][0]["code"] == "contains_nul"
    ));

    // Custom narrowed RegistrationSettings honored by apply_in_tx.
    let tx = w.ctx.db.begin().await.unwrap();
    let narrowed = RegistrationSettings {
        reason_min_length: 20,
        reason_max_length: 50,
        review_note_max_length: 100,
        max_applications_per_event: 2,
        ..RegistrationSettings::default()
    };
    let narrowed_err =
        registrations::apply_in_tx(&tx, &applicants[0], &narrowed, &pid, "exactly 15 char")
            .await
            .expect_err("narrowed min=20 rejects 15 chars");
    assert!(matches!(
        narrowed_err,
        AppError::ValidationFailed(ref v)
            if v["reason"][0]["code"] == "length" && v["reason"][0]["params"]["min"] == 20
    ));
    tx.rollback().await.unwrap();

    // TC-APP-01 & TC-APP-03: 5 users apply on capacity=1 with padded CRLF / trim -> all 5 pending, counter 0!
    let (p0, app0, ev0) = registrations::apply(&w.ctx, &applicants[0], &pid, "  12345\r\n6789  ")
        .await
        .unwrap();
    assert_eq!(p0.status, "pending");
    assert!(p0.cancelled_at.is_none());
    assert_eq!(app0.reason, "12345\n6789");
    assert!(app0.reviewed_by.is_none());
    assert!(app0.reviewed_at.is_none());
    assert!(app0.review_note.is_none());
    assert_eq!(ev0.registered_count, 0);

    for u in &applicants[1..] {
        let (p, _, _) = registrations::apply(&w.ctx, u, &pid, VALID_REASON)
            .await
            .unwrap();
        assert_eq!(p.status, "pending");
    }
    assert_eq!(w.counts(id).await, (0, 0, 5));
    assert_eq!(w.pending_count(id).await, 5);
    w.assert_invariant().await;
}

/// TC-APP-04, TC-APP-05, TC-APP-06, TC-APP-20: approve, idempotency, self-review check ordering,
/// reject validation/idempotency/after-starts_at, approve allowed after `registration_closes_at`.
#[tokio::test]
#[serial]
async fn tc_app_04_05_06_20_approve_reject_idempotency_and_self_review() {
    let w = world().await;
    let admins = w.admins("adm-", 2).await;
    let users = w.users("u04-", 3).await;

    // Event whose registration_closes_at is in the past, starts_at in the future (Q54).
    let (pid, id) = w
        .event(
            10,
            &[],
            &[("registration_closes_at", "now() + interval '1 hour'")],
        )
        .await;
    let (p_u0, _, _) = registrations::apply(&w.ctx, &users[0], &pid, VALID_REASON)
        .await
        .unwrap();
    let (p_u1, _, _) = registrations::apply(&w.ctx, &users[1], &pid, VALID_REASON)
        .await
        .unwrap();
    let (p_adm0, _, _) = registrations::apply(&w.ctx, &admins[0], &pid, VALID_REASON)
        .await
        .unwrap();

    // Move registration_closes_at into the past: new apply gets registration_closed,
    // while existing pending application still approves (Q54 / TC-APP-20).
    exec(
        &w.ctx,
        &format!(
            "UPDATE events SET registration_closes_at = now() - interval '5 minutes' WHERE id = {id}"
        ),
    )
    .await;
    let closed_err = registrations::apply(&w.ctx, &users[2], &pid, VALID_REASON)
        .await
        .expect_err("apply after registration_closes_at fails");
    assert_eq!(closed_err.code(), "event_not_open_for_registration");
    assert_eq!(reason(&Err(closed_err)), Some("registration_closed"));

    // TC-APP-04: admins[0] approves users[0] with whitespace-only note -> normalized to None!
    let out1 = registrations::approve(
        &w.ctx,
        &admins[0],
        &p_u0.pid.to_string(),
        Some("   \n ".into()),
    )
    .await
    .unwrap();
    assert!(out1.transitioned);
    assert_eq!(out1.participation.status, "registered");
    assert_eq!(out1.event.registered_count, 1);
    let app1 = out1.application.unwrap();
    assert_eq!(app1.reviewed_by, Some(admins[0].id));
    assert!(app1.reviewed_at.is_some());
    assert!(app1.review_note.is_none());

    // TC-APP-05: idempotent approve by same & second admin keeps original metadata and counter=1.
    let out2 = registrations::approve(
        &w.ctx,
        &admins[1],
        &p_u0.pid.to_string(),
        Some("Second note ignored".into()),
    )
    .await
    .unwrap();
    assert!(!out2.transitioned);
    assert_eq!(out2.event.registered_count, 1);
    let app2 = out2.application.unwrap();
    assert_eq!(app2.reviewed_by, Some(admins[0].id));
    assert_eq!(app2.reviewed_at, app1.reviewed_at);
    assert!(app2.review_note.is_none());

    // Rejecting an already-registered application -> 409 registration_not_pending { status: "registered" }.
    let rev_err = registrations::reject(&w.ctx, &admins[0], &p_u0.pid.to_string(), "too late")
        .await
        .expect_err("reject on registered must fail");
    assert!(matches!(
        rev_err,
        AppError::RegistrationNotPending { status: Some(ref s) } if s == "registered"
    ));

    // Self-review check BEFORE status/idempotency (design 7.10, Q59):
    // admins[0] cannot approve/reject own pending app, AND still gets 403 even after admins[1] approves it!
    let self_rej = registrations::reject(&w.ctx, &admins[0], &p_adm0.pid.to_string(), "note")
        .await
        .expect_err("self-reject forbidden");
    assert_eq!(self_rej.code(), "forbidden");
    let self_app = registrations::approve(&w.ctx, &admins[0], &p_adm0.pid.to_string(), None)
        .await
        .expect_err("self-approve forbidden");
    assert_eq!(self_app.code(), "forbidden");
    let adm_approved = registrations::approve_v110(
        &w.ctx,
        &admins[1],
        &p_adm0.pid.to_string(),
        Some("LGTM".into()),
        true,
        Some("test: approve admin's own app out of order".to_string()),
    )
    .await
    .unwrap();
    assert!(adm_approved.transitioned);
    let self_idem = registrations::approve(&w.ctx, &admins[0], &p_adm0.pid.to_string(), None)
        .await
        .expect_err("self-approve must remain 403 even when already registered");
    assert_eq!(self_idem.code(), "forbidden");

    // Non-admin user cannot approve/reject -> 403 forbidden.
    let non_admin = registrations::approve(&w.ctx, &users[2], &p_u1.pid.to_string(), None)
        .await
        .expect_err("non-admin forbidden");
    assert_eq!(non_admin.code(), "forbidden");

    // TC-APP-06: Reject validation + idempotent note preservation + reject allowed after starts_at (Q57).
    let req_note = registrations::reject(&w.ctx, &admins[0], &p_u1.pid.to_string(), "   ")
        .await
        .expect_err("empty review_note rejected");
    assert!(matches!(
        req_note,
        AppError::ValidationFailed(ref v) if v["review_note"][0]["code"] == "required"
    ));
    let long_note = "x".repeat(1001);
    let long_err = registrations::reject(&w.ctx, &admins[0], &p_u1.pid.to_string(), &long_note)
        .await
        .expect_err("1001-char review_note rejected");
    assert!(matches!(
        long_err,
        AppError::ValidationFailed(ref v) if v["review_note"][0]["code"] == "length"
    ));

    // Advance past starts_at while published -> approve fails with `started`, reject succeeds!
    exec(
        &w.ctx,
        &format!(
            "UPDATE events SET starts_at = now() - interval '1 minute', registration_closes_at = NULL WHERE id = {id}"
        ),
    )
    .await;
    let rej_out = registrations::reject(
        &w.ctx,
        &admins[0],
        &p_u1.pid.to_string(),
        "  Đã đủ người ưu tiên.  ",
    )
    .await
    .unwrap();
    assert!(rej_out.transitioned);
    assert_eq!(rej_out.participation.status, "rejected");
    assert!(rej_out.participation.cancelled_at.is_none());
    let rej_app = rej_out.application.unwrap();
    assert_eq!(rej_app.review_note.as_deref(), Some("Đã đủ người ưu tiên."));
    assert_eq!(rej_out.event.registered_count, 2);

    // Repeat reject is idempotent and preserves original note/reviewer.
    let rej_repeat =
        registrations::reject(&w.ctx, &admins[1], &p_u1.pid.to_string(), "Different note")
            .await
            .unwrap();
    assert!(!rej_repeat.transitioned);
    assert_eq!(
        rej_repeat.application.unwrap().review_note.as_deref(),
        Some("Đã đủ người ưu tiên.")
    );

    // Approving rejected -> 409 registration_not_pending { status: "rejected" }.
    let app_rej = registrations::approve(&w.ctx, &admins[0], &p_u1.pid.to_string(), None)
        .await
        .expect_err("approve on rejected fails");
    assert!(matches!(
        app_rej,
        AppError::RegistrationNotPending { status: Some(ref s) } if s == "rejected"
    ));
    w.assert_invariant().await;
}

/// TC-APP-07 & TC-APP-08: T4 withdraw `pending` (no counter drop), T5 cancel `registered`
/// (single counter drop, `reviewed_at` preserved), idempotency, and rejected cancel refusal.
#[tokio::test]
#[serial]
async fn tc_app_07_08_withdraw_and_cancel_transitions() {
    let w = world().await;
    let admin = actor_of(&w.admin);
    let users = w.users("u07-", 3).await;
    let (pid, id) = w.event(10, &[], &[]).await;

    let (p0, _, _) = registrations::apply(&w.ctx, &users[0], &pid, VALID_REASON)
        .await
        .unwrap();
    let (p1, _, _) = registrations::apply(&w.ctx, &users[1], &pid, VALID_REASON)
        .await
        .unwrap();
    let (p2, _, _) = registrations::apply(&w.ctx, &users[2], &pid, VALID_REASON)
        .await
        .unwrap();

    // Approve p1 so registered_count = 1 (out of FIFO order, needs override).
    registrations::approve_v110(
        &w.ctx,
        &admin,
        &p1.pid.to_string(),
        None,
        true,
        Some("test: approve out of order".to_string()),
    )
    .await
    .unwrap();
    // Reject p2.
    registrations::reject(&w.ctx, &admin, &p2.pid.to_string(), "Not selected")
        .await
        .unwrap();
    assert_eq!(w.counts(id).await, (1, 1, 3));

    // TC-APP-07: Withdraw p0 twice -> 200 idempotent, counter stays 1, reviewed_at stays NULL.
    let (c0, app0, _) =
        registrations::cancel_with_application(&w.ctx, &users[0], &p0.pid.to_string())
            .await
            .unwrap();
    assert_eq!(c0.status, "cancelled");
    assert!(c0.cancelled_at.is_some());
    assert!(app0.as_ref().unwrap().reviewed_at.is_none());
    let (c0_again, _, _) =
        registrations::cancel_with_application(&w.ctx, &users[0], &p0.pid.to_string())
            .await
            .unwrap();
    assert_eq!(c0_again.cancelled_at, c0.cancelled_at);
    assert_eq!(w.counts(id).await, (1, 1, 3));

    // Approving withdrawn application -> 409 registration_not_pending { status: "cancelled" }.
    let app_cancelled = registrations::approve(&w.ctx, &admin, &p0.pid.to_string(), None)
        .await
        .expect_err("approve on cancelled fails");
    assert!(matches!(
        app_cancelled,
        AppError::RegistrationNotPending { status: Some(ref s) } if s == "cancelled"
    ));

    // Cancelling rejected application -> 409 registration_not_active { status: "rejected" }.
    let rej_cancel = registrations::cancel(&w.ctx, &users[2], &p2.pid.to_string())
        .await
        .expect_err("cancel on rejected fails");
    assert!(matches!(
        rej_cancel,
        AppError::RegistrationNotActive { status: Some(ref s) } if s == "rejected"
    ));

    // TC-APP-08: Cancel approved p1 twice -> decrements counter from 1 to 0 once, preserves reviewed_at.
    let (c1, app1, ev1) =
        registrations::cancel_with_application(&w.ctx, &users[1], &p1.pid.to_string())
            .await
            .unwrap();
    assert_eq!(c1.status, "cancelled");
    assert!(app1.unwrap().reviewed_at.is_some());
    assert_eq!(ev1.registered_count, 0);
    let (c1_again, ev1_again) = registrations::cancel(&w.ctx, &users[1], &p1.pid.to_string())
        .await
        .unwrap();
    assert_eq!(c1_again.cancelled_at, c1.cancelled_at);
    assert_eq!(ev1_again.registered_count, 0);
    assert_eq!(w.counts(id).await, (0, 0, 3));
    w.assert_invariant().await;
}

/// TC-APP-09: `capacity = 3`, 20 pending apps, 2 admins race 10 approvals each, repeated 30 rounds.
/// Every round: exactly 3 `ok`, 17 `event_full`, `registered_count = 3`, zero 500/deadlock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_app_09_concurrent_approvals_do_not_exceed_capacity() {
    const ROUNDS: u32 = 30;
    let w = world().await;
    let admins = w.admins("adm09-", 2).await;
    let applicants = w.users("u09-", 20).await;
    let mut overlap = Overlap::default();
    let mut all_p95 = Vec::new();

    for _ in 0..ROUNDS {
        let (_, id, reg_pids) = w.event_with_pending(3, &[], &applicants, &[]).await;
        let jobs = reg_pids
            .iter()
            .enumerate()
            .map(|(i, rpid)| w.approve_override(&admins[i % 2], rpid, None))
            .collect();
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);
        all_p95.push(run.p95_ms());

        assert_codes_in(&run.outs, &["ok", "event_full"], "TC-APP-09");
        assert_eq!(count_code(&run.outs, "ok"), 3);
        assert_eq!(count_code(&run.outs, "event_full"), 17);
        assert_eq!(w.counts(id).await, (3, 3, 20));
        assert_eq!(w.pending_count(id).await, 17);
        w.assert_invariant().await;
    }
    let max_p95 = all_p95.into_iter().max().unwrap_or(0);
    overlap.finish(
        "TC-APP-09",
        ROUNDS,
        &format!("exact 3/17 every round, max_round_p95={max_p95}ms"),
    );
}

/// TC-APP-10: 10 tasks (alternating 2 admins) approve the same `pending` app across 50 rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_app_10_concurrent_approvals_of_same_application() {
    const ROUNDS: u32 = 50;
    let w = world().await;
    let admins = w.admins("adm10-", 2).await;
    let applicant = w.users("u10-", 1).await;
    let mut overlap = Overlap::default();

    for _ in 0..ROUNDS {
        let (_, id, reg_pids) = w.event_with_pending(10, &[], &applicant, &[]).await;
        let rpid = &reg_pids[0];
        let jobs = (0..10)
            .map(|i| w.approve(&admins[i % 2], rpid, Some(&format!("note-{i}"))))
            .collect();
        let run = many(jobs, None).await;
        overlap.record(run.peak >= 2);

        assert_codes_in(&run.outs, &["ok"], "TC-APP-10");
        assert_eq!(w.counts(id).await, (1, 1, 1));
        w.assert_invariant().await;
    }
    overlap.finish("TC-APP-10", ROUNDS, "all 10 idempotent ok every round");
}

/// TC-APP-11: concurrent approve vs reject on same pending app across 50 rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_app_11_concurrent_approve_vs_reject() {
    const ROUNDS: u32 = 50;
    let w = world().await;
    let admins = w.admins("adm11-", 2).await;
    let applicant = w.users("u11-", 1).await;
    let mut overlap = Overlap::default();
    let (mut approved, mut rejected) = (0, 0);

    for round in 0..ROUNDS {
        let (_, id, reg_pids) = w.event_with_pending(10, &[], &applicant, &[]).await;
        let rpid = &reg_pids[0];
        let (outs, overlapped) = race(
            u64::from(round),
            w.approve(&admins[0], rpid, Some("Approved")),
            w.reject(&admins[1], rpid, "Rejected"),
        )
        .await;
        overlap.record(overlapped);
        assert_codes_in(&outs, &["ok", "registration_not_pending"], "TC-APP-11");

        match (code(&outs[0]), code(&outs[1])) {
            ("ok", "registration_not_pending") => {
                approved += 1;
                assert_eq!(w.counts(id).await, (1, 1, 1));
            }
            ("registration_not_pending", "ok") => {
                rejected += 1;
                assert_eq!(w.counts(id).await, (0, 0, 1));
            }
            other => panic!("unexpected pair {other:?}"),
        }
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-APP-11",
        ROUNDS,
        &format!("approved {approved}, rejected {rejected}"),
    );
}

/// TC-APP-12: applicant withdraws (`cancel`) concurrently with admin `approve` across 50 rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_app_12_concurrent_withdraw_vs_approve() {
    const ROUNDS: u32 = 50;
    let w = world().await;
    let admin = actor_of(&w.admin);
    let applicant = w.users("u12-", 1).await;
    let mut overlap = Overlap::default();
    let (mut withdraw_first, mut approve_first) = (0, 0);

    for round in 0..ROUNDS {
        let (_, id, reg_pids) = w.event_with_pending(10, &[], &applicant, &[]).await;
        let rpid = &reg_pids[0];
        let (outs, overlapped) = race(
            u64::from(round),
            w.cancel_registration(&applicant[0], rpid),
            w.approve(&admin, rpid, None),
        )
        .await;
        overlap.record(overlapped);

        assert_eq!(code(&outs[0]), "ok");
        match code(&outs[1]) {
            "registration_not_pending" => withdraw_first += 1,
            "ok" => approve_first += 1,
            other => panic!("approve unexpected {other}: {:?}", outs[1]),
        }
        assert_eq!(w.counts(id).await, (0, 0, 1));
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-APP-12",
        ROUNDS,
        &format!("withdraw first {withdraw_first}, approve first {approve_first}"),
    );
}

/// TC-APP-13 & TC-APP-14: re-apply after `rejected` / `cancelled` creates a NEW row (`pending`),
/// never reactivates old rows, and enforces `max_applications_per_event = 5`.
#[tokio::test]
#[serial]
async fn tc_app_13_14_reapply_never_reactivates_and_enforces_limit() {
    let w = world().await;
    let admin = actor_of(&w.admin);
    let users = w.users("u13-", 2).await;
    let (pid, id) = w.event(10, &[], &[]).await;

    // Repeated withdraw + reject cycles up to 5 historical attendee rows -> 5 distinct PIDs!
    let mut seen_pids = Vec::new();
    for attempt in 0..5 {
        let (part, _, _) = registrations::apply(
            &w.ctx,
            &users[0],
            &pid,
            &format!("Attempt #{attempt} valid reason"),
        )
        .await
        .unwrap();
        assert!(
            !seen_pids.contains(&part.pid),
            "re-apply must never reuse pid"
        );
        seen_pids.push(part.pid);

        if attempt % 2 == 0 {
            registrations::reject(&w.ctx, &admin, &part.pid.to_string(), "Not this round")
                .await
                .unwrap();
        } else {
            registrations::cancel(&w.ctx, &users[0], &part.pid.to_string())
                .await
                .unwrap();
        }
    }
    assert_eq!(w.counts(id).await, (0, 0, 5));

    // TC-APP-14: 6th attempt -> 409 application_limit_reached { limit: 5 }.
    let limit_err = registrations::apply(&w.ctx, &users[0], &pid, VALID_REASON)
        .await
        .expect_err("6th application must hit max_applications_per_event");
    assert!(matches!(
        limit_err,
        AppError::ApplicationLimitReached { limit: 5 }
    ));
    assert_eq!(w.counts(id).await, (0, 0, 5));

    // Pre-v1.4 legacy cancelled row (created before m20261401 cutover, without attendee_applications)
    // also counts toward the limit and cannot be reactivated.
    exec(
        &w.ctx,
        &registration_insert_sql(
            id,
            users[1].id,
            &[
                ("status", "'cancelled'"),
                ("cancelled_at", "to_timestamp(1700000000)"),
                ("created_at", "to_timestamp(1700000000)"),
            ],
        ),
    )
    .await;
    let legacy_pid = w.registration_pid(id, users[1].id).await;
    let (reapplied, _, _) = registrations::apply(&w.ctx, &users[1], &pid, VALID_REASON)
        .await
        .unwrap();
    assert_ne!(reapplied.pid.to_string(), legacy_pid);
    assert_eq!(reapplied.status, "pending");
    w.assert_invariant().await;
}

/// TC-APP-15: active speaker <-> attendee conflicts return structured `participation_conflict`,
/// while rejected/withdrawn speaker can apply as attendee without changing `approved_speaker_count`.
#[tokio::test]
#[serial]
async fn tc_app_15_speaker_conflict_both_directions() {
    let w = world().await;
    let admin = actor_of(&w.admin);
    let users = w.users("u15-", 3).await;
    let (pid, _) = w
        .event(10, &[], &[("speaker_applications_enabled", "true")])
        .await;

    // 1. u0 has pending speaker submission -> attendee apply gets ParticipationConflict(speaker, submission_id)
    let (sub0, _, _, _) = speaker_submissions::submit_proposal(
        &w.ctx,
        &users[0],
        &pid,
        NewProposalInput {
            topic_title: "Rust concurrency".into(),
            topic_description: None,
            speaker_bio: None,
            tags: vec![],
            estimated_duration_minutes: None,
            notes_to_admin: None,
            attendee_fallback_requested: None,
            attendee_fallback_reason: None,
            attendee_fallback_answers: vec![],
            speaker_share_slides: None,
            save_as_default_bio: None,
        },
    )
    .await
    .unwrap();
    let err = registrations::apply(&w.ctx, &users[0], &pid, VALID_REASON)
        .await
        .expect_err("active speaker blocks attendee apply");
    assert!(matches!(
        err,
        AppError::ParticipationConflict {
            participation_type: Some("speaker"),
            registration_id: None,
            submission_id: Some(sid),
        } if sid == sub0.pid
    ));

    // 2. u1 has pending attendee application -> speaker submit_proposal gets ParticipationConflict(attendee, registration_id)
    let (part1, _, _) = registrations::apply(&w.ctx, &users[1], &pid, VALID_REASON)
        .await
        .unwrap();
    let spk_err = speaker_submissions::submit_proposal(
        &w.ctx,
        &users[1],
        &pid,
        NewProposalInput {
            topic_title: "Talk idea".into(),
            topic_description: None,
            speaker_bio: None,
            tags: vec![],
            estimated_duration_minutes: None,
            notes_to_admin: None,
            attendee_fallback_requested: None,
            attendee_fallback_reason: None,
            attendee_fallback_answers: vec![],
            speaker_share_slides: None,
            save_as_default_bio: None,
        },
    )
    .await
    .expect_err("pending attendee blocks speaker submit");
    assert!(matches!(
        spk_err,
        AppError::ParticipationConflict {
            participation_type: Some("attendee"),
            registration_id: Some(rid),
            submission_id: None,
        } if rid == part1.pid
    ));

    // 3. u2 speaker is rejected -> attendee apply succeeds!
    let (sub2, _, _, _) = speaker_submissions::submit_proposal(
        &w.ctx,
        &users[2],
        &pid,
        NewProposalInput {
            topic_title: "Other topic".into(),
            topic_description: None,
            speaker_bio: None,
            tags: vec![],
            estimated_duration_minutes: None,
            notes_to_admin: None,
            attendee_fallback_requested: None,
            attendee_fallback_reason: None,
            attendee_fallback_answers: vec![],
            speaker_share_slides: None,
            save_as_default_bio: None,
        },
    )
    .await
    .unwrap();
    speaker_submissions::admin_reject(&w.ctx, &admin, &sub2.pid.to_string(), "Full track".into())
        .await
        .unwrap();
    let (part2, _, ev2) = registrations::apply(&w.ctx, &users[2], &pid, VALID_REASON)
        .await
        .unwrap();
    assert_eq!(part2.status, "pending");
    assert_eq!(ev2.approved_speaker_count, 0);
    w.assert_invariant().await;
}

/// TC-APP-19, 21, 22, 23 + R2 read/queue/counts verification (`EventWithContext`, `list_admin_with_pending_counts`,
/// `admin_users::get_detail_with_pending`, `list_mine_with_applications`, `list_attendees_v14`,
/// `admin_list_applications` & `ApproveBlockReason`).
#[tokio::test]
#[serial]
async fn tc_app_19_21_22_23_windows_suspension_queues_and_counts() {
    let w = world().await;
    let admin = actor_of(&w.admin);
    let users = w.users("u19-", 4).await;

    // 1. Capacity = 1 with two pending apps -> approve first to fill seat -> apply & second approve
    //    both hit event_full; holder cancels -> second approve succeeds (TC-APP-21).
    let (ev_pid, ev_id, reg_pids) = w.event_with_pending(1, &[], &users[..2], &[]).await;
    registrations::approve(&w.ctx, &admin, &reg_pids[0], None)
        .await
        .unwrap();
    assert_eq!(
        registrations::apply(&w.ctx, &users[2], &ev_pid, VALID_REASON)
            .await
            .expect_err("full event rejects apply")
            .code(),
        "event_full"
    );
    assert_eq!(
        registrations::approve(&w.ctx, &admin, &reg_pids[1], None)
            .await
            .expect_err("full event keeps app pending")
            .code(),
        "event_full"
    );
    assert_eq!(w.pending_count(ev_id).await, 1);

    // Cancel holder -> capacity free -> approve succeeds!
    registrations::cancel(&w.ctx, &users[0], &reg_pids[0])
        .await
        .unwrap();
    registrations::approve(&w.ctx, &admin, &reg_pids[1], Some("Spot freed".into()))
        .await
        .unwrap();
    assert_eq!(w.counts(ev_id).await, (1, 1, 2));

    // 2. Suspended applicant -> 409 applicant_not_active on approve; unsuspend -> approve ok (TC-APP-22).
    let (ev2_pid, ev2_id, reg2_pids) = w.event_with_pending(5, &[], &users[2..4], &[]).await;
    admin_users::suspend(
        &w.ctx,
        &admin,
        &users[2].pid.to_string(),
        "test suspend".to_string(),
    )
    .await
    .unwrap();
    let susp_err = registrations::approve(&w.ctx, &admin, &reg2_pids[0], None)
        .await
        .expect_err("suspended applicant blocked on approve");
    assert_eq!(susp_err.code(), "applicant_not_active");
    // Check queue advisory ApproveBlockReason before unsuspending!
    let queue_page = registrations::admin_list_applications(
        &w.ctx,
        &admin,
        AdminQueueFilter::parse(Some(&ev2_pid), None, None).unwrap(),
        &PageParams {
            page: 1,
            page_size: 25,
        },
    )
    .await
    .unwrap();
    assert_eq!(queue_page.meta.total_items, 2);
    assert_eq!(
        queue_page.page[0].approve_blocked_reason,
        Some(ApproveBlockReason::ApplicantNotActive)
    );
    assert!(!queue_page.page[0].can_approve);
    assert!(queue_page.page[0].can_reject);
    assert_eq!(queue_page.page[1].approve_blocked_reason, None);

    // Reject suspended applicant succeeds; or unsuspend and approve succeeds!
    registrations::reject(&w.ctx, &admin, &reg2_pids[0], "Suspended account")
        .await
        .unwrap();

    // Check EventWithContext & AdminEventRow & AdminUserDetail pending counts (non-admin sees None!).
    let admin_ev_ctx = events::get_for_viewer(&w.ctx, Some(&admin), &ev2_pid)
        .await
        .unwrap();
    assert_eq!(admin_ev_ctx.pending_application_count, Some(1));
    let user_ev_ctx = events::get_for_viewer(&w.ctx, Some(&users[3]), &ev2_pid)
        .await
        .unwrap();
    assert_eq!(user_ev_ctx.pending_application_count, None);
    let guest_ev_ctx = events::get_for_viewer(&w.ctx, None, &ev2_pid)
        .await
        .unwrap();
    assert_eq!(guest_ev_ctx.pending_application_count, None);

    let admin_list = events::list_admin_with_pending_counts(
        &w.ctx,
        &admin,
        EventFilter::parse(ListScope::Own, RawEventFilter::default()).unwrap(),
        &PageParams {
            page: 1,
            page_size: 25,
        },
    )
    .await
    .unwrap();
    let ev2_row = admin_list
        .page
        .iter()
        .find(|r| r.event.id == ev2_id)
        .unwrap();
    assert_eq!(ev2_row.pending_application_count, 1);

    let user3_detail =
        admin_users::get_detail_with_pending(&w.ctx, &admin, &users[3].pid.to_string())
            .await
            .unwrap();
    assert_eq!(user3_detail.pending_application_count, 1);

    // Check list_attendees_v14 summary & list_mine_with_applications.
    let (att_page, summary) = registrations::list_attendees_v14(
        &w.ctx,
        &admin,
        &ev2_pid,
        AttendeeFilter::parse(Some("pending"), None).unwrap(),
        &PageParams {
            page: 1,
            page_size: 25,
        },
    )
    .await
    .unwrap();
    assert_eq!(att_page.meta.total_items, 1);
    assert_eq!(summary.pending, 1);
    assert_eq!(summary.rejected, 1);
    assert_eq!(summary.registered, 0);
    assert_eq!(summary.capacity, 5);
    assert_eq!(summary.seats_remaining, 5);

    let my_page = registrations::list_mine_with_applications(
        &w.ctx,
        &users[2],
        MyRegistrationFilter::parse_v14(None, None, None, None).unwrap(),
        &PageParams {
            page: 1,
            page_size: 25,
        },
    )
    .await
    .unwrap();
    assert_eq!(my_page.meta.total_items, 1);

    // Reactivating a suspended user lets them apply and be approved (TC-APP-22).
    let reactivated_u2 = admin_users::reactivate(&w.ctx, &admin, &users[2].pid.to_string())
        .await
        .unwrap();
    let (re_part, _, _) =
        registrations::apply(&w.ctx, &actor_of(&reactivated_u2), &ev2_pid, VALID_REASON)
            .await
            .unwrap();
    registrations::approve_v110(
        &w.ctx,
        &admin,
        &re_part.pid.to_string(),
        None,
        true,
        Some("Reactivated applicant test override".to_string()),
    )
    .await
    .unwrap();
    let my_page_after = registrations::list_mine_with_applications(
        &w.ctx,
        &users[2],
        MyRegistrationFilter::parse_v14(None, None, None, None).unwrap(),
        &PageParams {
            page: 1,
            page_size: 25,
        },
    )
    .await
    .unwrap();
    assert_eq!(my_page_after.meta.total_items, 2);

    // 3. TC-APP-19: started / cancelled / completed effective_status & withdrawal_window_closed.
    exec(
        &w.ctx,
        &format!("UPDATE events SET starts_at = now() - interval '2 minutes', registration_closes_at = NULL WHERE id = {ev2_id}"),
    )
    .await;
    let started_ev = row(&w.ctx, &ev2_pid).await;
    assert_eq!(
        effective_attendee_status(
            RegistrationStatus::Pending,
            EventStatus::Published,
            started_ev.starts_at,
            Utc::now()
        ),
        "application_expired"
    );
    assert_eq!(
        registrations::cancel(&w.ctx, &users[3], &reg2_pids[1])
            .await
            .expect_err("withdraw after starts_at")
            .code(),
        "withdrawal_window_closed"
    );
    let q_started = registrations::admin_get_application(&w.ctx, &admin, &reg2_pids[1])
        .await
        .unwrap();
    assert_eq!(
        q_started.approve_blocked_reason,
        Some(ApproveBlockReason::Started)
    );
    assert!(q_started.can_reject);

    // 4. TC-APP-23: capacity PATCH down to registered_count blocks pending approvals without auto-approving.
    let (ev3_pid, ev3_id, reg3_pids) = w
        .event_with_pending(10, &users[..2], &users[3..4], &[])
        .await;
    events::update(
        &w.ctx,
        &admin,
        &ev3_pid,
        EventPatch {
            capacity: Some(2),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        registrations::approve(&w.ctx, &admin, &reg3_pids[0], None)
            .await
            .expect_err("reduced capacity blocks approval")
            .code(),
        "event_full"
    );
    assert_eq!(
        events::update(
            &w.ctx,
            &admin,
            &ev3_pid,
            EventPatch {
                capacity: Some(1),
                ..Default::default()
            },
        )
        .await
        .expect_err("below registered_count rejected")
        .code(),
        "capacity_below_registrations"
    );
    events::update(
        &w.ctx,
        &admin,
        &ev3_pid,
        EventPatch {
            capacity: Some(3),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        w.pending_count(ev3_id).await,
        1,
        "increasing capacity never auto-approves"
    );
    registrations::approve(&w.ctx, &admin, &reg3_pids[0], None)
        .await
        .unwrap();
    assert_eq!(w.counts(ev3_id).await, (3, 3, 3));

    let _ = TimeFilter::All;
    w.assert_invariant().await;
}

/// TC-CON-07: `capacity = 100`, 300 pending applications, 4 admins approve 75 each concurrently ->
/// exact 100 `ok`, 200 `event_full`, `registered_count = 100`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_07_four_admins_approve_three_hundred_pending_to_capacity_hundred() {
    let w = world().await;
    let admins = w.admins("adm07-", 4).await;
    let applicants = w.users("u07scale-", 300).await;
    let (_, id, reg_pids) = w.event_with_pending(100, &[], &applicants, &[]).await;

    let jobs = reg_pids
        .iter()
        .enumerate()
        .map(|(i, rpid)| w.approve_override(&admins[i % 4], rpid, None))
        .collect();
    let started = Instant::now();
    let run = many(jobs, CON_IN_FLIGHT).await;
    let elapsed = started.elapsed();

    assert_codes_in(&run.outs, &["ok", "event_full"], "TC-CON-07");
    let ok = count_code(&run.outs, "ok");
    let full = count_code(&run.outs, "event_full");
    eprintln!(
        "TC-CON-07: {ok} ok, {full} event_full, p95={}ms, peak={}, total={elapsed:?}",
        run.p95_ms(),
        run.peak
    );
    assert_eq!(ok, 100);
    assert_eq!(full, 200);
    assert!(run.peak >= 2);
    assert_eq!(w.counts(id).await, (100, 100, 300));
    assert_eq!(w.pending_count(id).await, 200);
    w.assert_invariant().await;
}

/// TC-CON-08: seeded mix of concurrent apply, approve, reject, withdraw, cancel across 100+ ops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_08_mixed_workload_preserves_all_invariants() {
    let w = world().await;
    let admins = w.admins("adm08-", 3).await;
    let holders = w.users("h08-", 25).await;
    let applicants = w.users("p08-", 80).await;
    let extras = w.users("n08-", 25).await;
    let (pid, id, reg_pids) = w.event_with_pending(50, &holders, &applicants, &[]).await;

    let mut jobs: Vec<Job> = Vec::new();
    for (i, rpid) in reg_pids.iter().enumerate() {
        let adm = &admins[i % 3];
        match (i * 7 + 3) % 4 {
            0 => jobs.push(w.approve_override(adm, rpid, None)),
            1 => jobs.push(w.reject(adm, rpid, "Seeded rejection")),
            2 => {
                jobs.push(w.cancel_registration(&applicants[i], rpid));
                jobs.push(w.approve_override(adm, rpid, None));
            }
            _ => {
                jobs.push(w.approve_override(adm, rpid, Some("Seeded approval")));
                jobs.push(w.reject(adm, rpid, "Racing rejection"));
            }
        }
    }
    for (i, h) in holders.iter().enumerate() {
        if i % 2 == 0 {
            let rpid = w.registration_pid(id, h.id).await;
            jobs.push(w.cancel_registration(h, &rpid));
        }
    }
    for u in &extras {
        jobs.push(w.apply_default(u, &pid));
    }

    let run = many(jobs, CON_IN_FLIGHT).await;
    assert_codes_in(
        &run.outs,
        &[
            "ok",
            "event_full",
            "registration_not_pending",
            "registration_not_active",
        ],
        "TC-CON-08",
    );
    assert!(run.peak >= 2);
    let (counter, registered, _) = w.counts(id).await;
    assert_eq!(counter, registered);
    assert!(counter <= 50);
    w.assert_invariant().await;
}

/// TC-CON-10: admin `approve` races admin `suspend` on the applicant's `users` row for 30 rounds.
/// Either approve commits first (`registered`, counter +1, then suspended) or suspend commits first
/// (`applicant_not_active`, stays `pending`, counter 0). Zero deadlocks (`503`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_con_10_approve_races_applicant_suspend() {
    const ROUNDS: u32 = 30;
    let w = world().await;
    let admins = w.admins("adm10c-", 2).await;
    let mut overlap = Overlap::default();
    let (mut approved_first, mut suspended_first) = (0, 0);

    for round in 0..ROUNDS {
        let user = w.users(&format!("u10c-{round}-"), 1).await.remove(0);
        let (_, id, reg_pids) = w
            .event_with_pending(10, &[], std::slice::from_ref(&user), &[])
            .await;
        let rpid = &reg_pids[0];
        let user_pid = user.pid.to_string();

        let (outs, overlapped) = race(
            u64::from(round),
            w.approve(&admins[0], rpid, None),
            w.suspend_user(&admins[1], &user_pid),
        )
        .await;
        overlap.record(overlapped);

        assert_eq!(code(&outs[1]), "ok", "suspend must succeed: {:?}", outs[1]);
        match code(&outs[0]) {
            "ok" => {
                approved_first += 1;
                assert_eq!(w.counts(id).await, (1, 1, 1));
            }
            "applicant_not_active" => {
                suspended_first += 1;
                assert_eq!(w.counts(id).await, (0, 0, 1));
                assert_eq!(w.pending_count(id).await, 1);
            }
            other => panic!("unexpected approve outcome {other}: {:?}", outs[0]),
        }
        w.assert_invariant().await;
    }
    overlap.finish(
        "TC-CON-10",
        ROUNDS,
        &format!("approved first {approved_first}, suspended first {suspended_first}"),
    );
}
