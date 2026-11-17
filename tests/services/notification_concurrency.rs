//! Notifications under concurrency and fault injection (design 10.4, 10.5, 15.4, 15.4.1, 16):
//! TC-PUB-CON-01 in full, TC-SPK-CON-01 (a) and (c) with the outbox assertions, TC-RETRY-02 (a)
//! and (b) looped, TC-EMAIL-LEASE-03 at scale, and the Phase 5 acceptance case "publish, kill the
//! worker in the middle of the fan-out, restart: every in-range recipient has exactly one row and
//! the email is sent".
//!
//! Conventions (HANDOFF 2.4 and 2.5):
//!
//! * Randomised races release every side from one `Barrier`, with a sub-millisecond alternating
//!   busy-wait offset; the rounds whose calls really overlapped are counted and at least 40 % must
//!   have overlapped. Only serialisable end states are asserted; the split is logged, never
//!   asserted.
//! * Locks are proven by the deterministic `blocked_then` (`pg_blocking_pids`).
//! * Bulk users are inserted by SQL with one statement; at most 10 calls are in flight, below the
//!   pool size (25).
//! * Every test has a total timeout.

use std::{
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};

use event_platform::{
    app::App,
    models::{_entities::outbox_events, outbox_events::event_published_dedupe_key},
    services::{
        email_notifications::{self as email_svc},
        events, outbox,
    },
    workers::{
        outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
        send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    },
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement, TransactionTrait};
use serial_test::serial;
use tokio::sync::Barrier;
use uuid::Uuid;

use super::event_concurrency::{
    actor_of, assert_no_server_errors, blocked_then, code, publish, race, reinstate, revoke,
    revoke_sql, spin, status, summary, together, world, Overlap,
};
use crate::{
    support::{
        create_admin, email_notification_insert_sql,
        fake_smtp::{FakeSmtp, Reply},
        insert_event, row,
    },
    workers::{
        auth_email::with_smtp,
        outbox::{
            add_outbox, assert_no_duplicates, bulk_users, eligible_count, email_count,
            expire_lease, int, outbox_row, queue_down, sql, tune,
        },
    },
};

/// A test body with a total timeout of `seconds`.
async fn within_secs<T>(seconds: u64, body: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(seconds), body)
        .await
        .expect("test exceeded its total timeout (a loop that does not terminate?)")
}

/// Run `n` futures released from one barrier, each offset by a busy-wait of 0 to about 0.6 ms
/// that rotates with `round`. Returns the outputs and whether every call's interval overlapped
/// every other's (the latest start is before the earliest end).
async fn spread<T, Fut>(round: u64, n: usize, make: impl Fn(usize) -> Fut) -> (Vec<T>, bool)
where
    T: Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    spread_with_step(round, n, 150, make).await
}

/// Like [`spread`], with an explicit per-slot busy-wait step in microseconds (`0` releases every
/// task at the barrier with no artificial stagger).
async fn spread_with_step<T, Fut>(
    round: u64,
    n: usize,
    step_micros: u64,
    make: impl Fn(usize) -> Fut,
) -> (Vec<T>, bool)
where
    T: Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    let barrier = Arc::new(Barrier::new(n));
    let handles: Vec<_> = (0..n)
        .map(|i| {
            let (fut, barrier) = (make(i), barrier.clone());
            let delay = Duration::from_micros((round + i as u64) % 5 * step_micros);
            tokio::spawn(async move {
                barrier.wait().await;
                spin(delay).await;
                let started = Instant::now();
                let out = fut.await;
                (out, started, Instant::now())
            })
        })
        .collect();
    let (mut outs, mut latest_start, mut earliest_end) = (Vec::new(), None::<Instant>, None);
    for handle in handles {
        let (out, started, ended) = handle.await.expect("task");
        latest_start = Some(latest_start.map_or(started, |t: Instant| t.max(started)));
        earliest_end = Some(earliest_end.map_or(ended, |t: Instant| t.min(ended)));
        outs.push(out);
    }
    (outs, latest_start.unwrap() < earliest_end.unwrap())
}

async fn ids(ctx: &AppContext, statement: &str) -> Vec<i64> {
    ctx.db
        .query_all_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .iter()
        .map(|r| r.try_get_by_index::<i64>(0).unwrap())
        .collect()
}

async fn outbox_rows_of(ctx: &AppContext, event_id: i64) -> Vec<outbox_events::Model> {
    outbox_events::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .into_iter()
        .filter(|o| o.aggregate_id == event_id)
        .collect()
}

/// Interleaved eligible and ineligible users: every 4th opted out, every 9th unverified, every
/// 11th suspended.
const MIXED: &str = "CASE WHEN i % 4 = 0 THEN 'opted_out' WHEN i % 9 = 0 THEN 'unverified' \
                     WHEN i % 11 = 0 THEN 'suspended' ELSE 'ok' END";

// ---------------------------------------------------------------------------------------------
// TC-PUB-CON-01
// ---------------------------------------------------------------------------------------------

/// Ten simultaneous publishes of one draft (five by each admin): all answer
/// 200 with one `published_at`; exactly one outbox row exists; after the workers have run (the
/// test config runs them inline) every eligible recipient has exactly one `sent` row and was
/// mailed once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_pub_con_01_ten_publishes_one_outbox_row_one_email_per_recipient() {
    within_secs(120, async {
        let w = world().await;
        bulk_users(&w.ctx, "pc", 1, 40, MIXED).await;
        let eligible = eligible_count(&w.ctx, "pc").await;
        assert!(eligible >= 20, "fixture: {eligible} eligible recipients");
        let pid = w.draft().await;
        let event_id = row(&w.ctx, &pid).await.id;
        let (admin, co_admin) = (actor_of(&w.admin), actor_of(&w.co_admin));

        let jobs = (0..10)
            .map(|n| publish(&w.ctx, if n % 2 == 0 { &admin } else { &co_admin }, &pid))
            .collect();
        let outs = together(jobs).await;

        assert_no_server_errors(&outs);
        assert!(
            outs.iter().all(|o| status(o) == 200),
            "all publishes succeed: {:?}",
            summary(&outs)
        );
        let stored = row(&w.ctx, &pid).await;
        let at = stored.published_at.expect("published_at");
        for out in &outs {
            let event = out.as_ref().unwrap().as_ref().unwrap();
            assert_eq!(event.published_at, Some(at), "one published_at");
        }

        let outbox = outbox_rows_of(&w.ctx, event_id).await;
        assert_eq!(outbox.len(), 1, "exactly one outbox row");
        let o = &outbox[0];
        assert_eq!(o.dedupe_key, event_published_dedupe_key(event_id));
        assert_eq!(o.dedupe_key, format!("event.published:{event_id}"));
        assert_eq!(
            int(&w.ctx, "SELECT count(*) FROM outbox_events").await,
            1,
            "and no other outbox row exists"
        );
        // The winner's request ran the dispatcher inline (ForegroundBlocking).
        assert_eq!((o.status.as_str(), o.attempts), ("processed", 1));
        assert_eq!(i64::from(o.recipients_created), eligible);

        assert_eq!(email_count(&w.ctx, event_id).await, eligible);
        assert_no_duplicates(&w.ctx, event_id).await;
        assert_eq!(
            int(
                &w.ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications WHERE event_id = {event_id} \
                     AND status = 'sent' AND attempts = 1"
                )
            )
            .await,
            eligible,
            "each recipient's row is sent after one attempt"
        );
        let delivered = w.ctx.mailer.as_ref().unwrap().deliveries().count;
        assert_eq!(delivered as i64, eligible, "one mail per recipient");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-CON-01 (a), (c) with the outbox
// ---------------------------------------------------------------------------------------------

/// (a) The admin's row is held; publish waits for it (proven by `pg_blocking_pids`), the demotion
/// commits: 403, the event is still a draft, and no outbox row was written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_spk_con_01_a_a_refused_publish_writes_no_outbox_row() {
    within_secs(60, async {
        let w = world().await;
        bulk_users(&w.ctx, "sa", 1, 6, "'ok'").await;
        let pid = w.draft().await;
        let event_id = row(&w.ctx, &pid).await.id;
        let admin = actor_of(&w.admin);

        let out = blocked_then(
            &w.ctx,
            "users",
            w.admin.id,
            &revoke_sql(w.admin.id),
            publish(&w.ctx, &admin, &pid),
        )
        .await;

        assert_eq!((status(&out), code(&out)), (403, "forbidden"), "{out:?}");
        let event = row(&w.ctx, &pid).await;
        assert_eq!(event.status, "draft");
        assert!(event.published_at.is_none());
        assert_eq!(outbox_rows_of(&w.ctx, event_id).await.len(), 0);
        assert_eq!(int(&w.ctx, "SELECT count(*) FROM outbox_events").await, 0);
        assert_eq!(email_count(&w.ctx, event_id).await, 0);
    })
    .await;
}

/// (c) 50 rounds of publish vs admin demotion. Every round ends in (200, published, exactly one
/// outbox row) or (403, draft, no outbox row). The split is logged only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_spk_con_01_c_publish_vs_revoke_leaves_an_outbox_row_exactly_when_it_published() {
    within_secs(240, async {
        let w = world().await;
        bulk_users(&w.ctx, "sc", 1, 3, "'ok'").await;
        let admin = actor_of(&w.admin);
        let (mut published, mut refused) = (0, 0);
        let mut overlap = Overlap::default();

        for round in 0..50_u64 {
            reinstate(&w.ctx, w.admin.id).await;
            let pid = w.draft().await;
            let event_id = row(&w.ctx, &pid).await.id;
            let (outs, overlapped) = race(
                round,
                publish(&w.ctx, &admin, &pid),
                revoke(&w.ctx, &w.admin),
                true,
            )
            .await;
            overlap.record(overlapped);

            assert_no_server_errors(&outs);
            let s = summary(&outs);
            assert_eq!(
                status(&outs[1]),
                200,
                "round {round}: demotion succeeds: {s:?}"
            );
            let event = row(&w.ctx, &pid).await;
            let outbox = outbox_rows_of(&w.ctx, event_id).await;
            match status(&outs[0]) {
                200 => {
                    published += 1;
                    assert_eq!(event.status, "published", "round {round}: {s:?}");
                    assert_eq!(outbox.len(), 1, "round {round}: published, one outbox row");
                    assert_eq!(outbox[0].dedupe_key, event_published_dedupe_key(event_id));
                }
                403 => {
                    refused += 1;
                    assert_eq!(code(&outs[0]), "forbidden", "round {round}");
                    assert_eq!(event.status, "draft", "round {round}: {s:?}");
                    assert!(event.published_at.is_none(), "round {round}");
                    assert_eq!(outbox.len(), 0, "round {round}: refused, no outbox row");
                }
                other => panic!("round {round}: publish answered {other}: {s:?}"),
            }
        }
        overlap.finish(
            "notifications: publish vs demotion",
            50,
            &format!("{published} published first, {refused} refused"),
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-RETRY-02 (a), (b) looped
// ---------------------------------------------------------------------------------------------

const ROUNDS: u64 = 24;

/// (a) Six concurrent `OutboxDispatchWorker::perform` calls on one outbox row, 24 rounds, each
/// round on a fresh event: exactly one claims it (`attempts = 1`), one row per recipient, no
/// duplicate.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_retry_02_a_looped_concurrent_dispatchers_claim_the_row_once() {
    within_secs(180, async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        tune(&ctx, |s| s.fanout_batch_size = 3);
        let admin = create_admin(&ctx, "r2a-admin@fixture.test").await;
        bulk_users(&ctx, "ra", 1, 12, "'ok'").await;
        let recipients = eligible_count(&ctx, "ra").await;
        let down = queue_down(&ctx);
        let mut overlap = Overlap::default();

        for round in 0..ROUNDS {
            let pid = insert_event(&ctx, admin.id, "published", &[]).await;
            let event_id = row(&ctx, &pid).await.id;
            let outbox_id = add_outbox(&ctx, event_id, &[]).await;

            let (_, overlapped) = spread(round, 6, |_| {
                let down = down.clone();
                async move {
                    OutboxDispatchWorker::build(&down)
                        .perform(OutboxDispatchArgs {
                            outbox_event_id: outbox_id,
                        })
                        .await
                        .expect("perform returns Ok");
                }
            })
            .await;
            overlap.record(overlapped);

            let o = outbox_row(&ctx, outbox_id).await;
            assert_eq!(o.status, "processed", "round {round}");
            assert_eq!(o.attempts, 1, "round {round}: exactly one task claimed");
            assert_eq!(i64::from(o.recipients_created), recipients, "round {round}");
            assert!(o.lease_token.is_none(), "round {round}");
            assert_eq!(
                email_count(&ctx, event_id).await,
                recipients,
                "round {round}"
            );
            assert_no_duplicates(&ctx, event_id).await;
        }
        overlap.finish(
            "TC-RETRY-02 (a) dispatchers",
            ROUNDS as u32,
            "one claimer per round",
        );
    })
    .await;
}

/// (b) Six concurrent `SendEmailNotificationWorker::perform` calls on one email row, 24 rounds
/// (a new row each round): exactly one SMTP delivery (counted at the fake server), `attempts = 1`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_retry_02_b_looped_concurrent_senders_deliver_once() {
    within_secs(180, async {
        let boot = boot_test::<App>().await.unwrap();
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
        let ctx = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());
        let admin = create_admin(&ctx, "r2b-admin@fixture.test").await;
        let pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event_id = row(&ctx, &pid).await.id;
        bulk_users(&ctx, "rb", 1, ROUNDS as i64, "'ok'").await;
        let users = ids(
            &ctx,
            "SELECT id FROM users WHERE email LIKE 'rb%@bulk.test' ORDER BY id",
        )
        .await;
        assert_eq!(users.len() as u64, ROUNDS);
        let mut overlap = Overlap::default();

        for (round, user_id) in users.iter().enumerate() {
            let round = round as u64;
            let event = event_id.to_string();
            let id = int(
                &ctx,
                &format!(
                    "{} RETURNING id",
                    email_notification_insert_sql(
                        *user_id,
                        &[
                            ("event_id", event.as_str()),
                            ("recipient_email", "'x@bulk.test'")
                        ]
                    )
                ),
            )
            .await;

            let (_, overlapped) = spread(round, 6, |_| {
                let ctx = ctx.clone();
                async move {
                    SendEmailNotificationWorker::build(&ctx)
                        .perform(SendEmailArgs {
                            email_notification_id: id,
                        })
                        .await
                        .expect("perform returns Ok");
                }
            })
            .await;
            overlap.record(overlapped);

            let after = email_svc_row(&ctx, id).await;
            assert_eq!(after, ("sent".to_string(), 1), "round {round}");
            assert_eq!(
                smtp.messages().len() as u64,
                round + 1,
                "round {round}: exactly one delivery for this row"
            );
        }
        overlap.finish(
            "TC-RETRY-02 (b) senders",
            ROUNDS as u32,
            "one delivery per round",
        );
    })
    .await;
}

async fn email_svc_row(ctx: &AppContext, id: i64) -> (String, i32) {
    let r = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!("SELECT status, attempts FROM email_notifications WHERE id = {id}"),
        ))
        .await
        .unwrap()
        .unwrap();
    (
        r.try_get("", "status").unwrap(),
        r.try_get("", "attempts").unwrap(),
    )
}

// ---------------------------------------------------------------------------------------------
// TC-EMAIL-LEASE-03 variant at scale
// ---------------------------------------------------------------------------------------------

/// After A has claimed and revalidated (the lease now covers send + persist margin), ten
/// claimers racing for the row never win, in 30 rounds; A keeps the lease and the attempt count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_email_lease_03_variant_nobody_claims_after_a_revalidate() {
    within_secs(120, async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let admin = create_admin(&ctx, "l03-admin@fixture.test").await;
        let pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event_id = row(&ctx, &pid).await.id;
        bulk_users(&ctx, "lv", 1, 1, "'ok'").await;
        let user_id = ids(
            &ctx,
            "SELECT id FROM users WHERE email LIKE 'lv%@bulk.test'",
        )
        .await[0];
        let event = event_id.to_string();
        let id = int(
            &ctx,
            &format!(
                "{} RETURNING id",
                email_notification_insert_sql(
                    user_id,
                    &[
                        ("event_id", event.as_str()),
                        ("recipient_email", "'x@bulk.test'")
                    ]
                )
            ),
        )
        .await;
        let mut overlap = Overlap::default();

        for round in 0..30_u64 {
            sql(
                &ctx,
                &format!(
                    "UPDATE email_notifications SET status = 'pending', attempts = 0, \
                     lease_token = NULL, lease_expires_at = NULL, send_started_at = NULL, \
                     message_id = NULL, available_at = now() WHERE id = {id}"
                ),
            )
            .await;
            let a = Uuid::new_v4();
            email_svc::claim(&ctx.db, &s, id, a)
                .await
                .unwrap()
                .expect("A claims");
            assert!(email_svc::revalidate(&ctx.db, &s, id, a, "<a@test>")
                .await
                .unwrap());

            // `claim` after `revalidate` is a single non-matching `UPDATE` (~100-300 us on
            // localhost Postgres without row-lock contention), so release all 10 claimers at the
            // barrier with no artificial stagger so their query intervals genuinely overlap.
            let (winners, overlapped) = spread_with_step(round, 10, 0, |_| {
                let (db, s) = (ctx.db.clone(), s.clone());
                async move {
                    email_svc::claim(&db, &s, id, Uuid::new_v4())
                        .await
                        .unwrap()
                        .is_some()
                }
            })
            .await;
            overlap.record(overlapped);

            assert!(winners.iter().all(|won| !won), "round {round}: B claimed");
            let lease: (Option<Uuid>, i32) = {
                let r = ctx
                    .db
                    .query_one_raw(Statement::from_string(
                        DbBackend::Postgres,
                        format!(
                            "SELECT lease_token, attempts FROM email_notifications WHERE id = {id}"
                        ),
                    ))
                    .await
                    .unwrap()
                    .unwrap();
                (
                    r.try_get("", "lease_token").unwrap(),
                    r.try_get("", "attempts").unwrap(),
                )
            };
            assert_eq!(lease, (Some(a), 1), "round {round}: A keeps the lease");
        }
        overlap.finish(
            "TC-EMAIL-LEASE-03 variant",
            30,
            "no claimer won after revalidate",
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Phase 5 acceptance: kill the worker in the middle of the fan-out
// ---------------------------------------------------------------------------------------------

/// Publish to N eligible users with a small batch size; start the dispatcher; stop it after at
/// least one committed batch but before the end; expire the lease; run the outbox sweep, the
/// dispatcher again, the email sweep and the email workers. Every in-range eligible recipient has
/// exactly one `sent` row, nobody above the bound has one, there is no duplicate dedupe key, the
/// outbox row is `processed` with `attempts = 2`, and every address was mailed exactly once.
///
/// How the worker is made to stop "in the middle": a helper transaction inserts, uncommitted, the
/// row that batch 2 would insert for its first user. Batch 2's `INSERT ... ON CONFLICT DO NOTHING`
/// then waits on that transaction (proven with `pg_blocking_pids`), after batch 1 has committed.
/// The dispatcher task is aborted and its backend terminated (a killed process), then the helper
/// transaction rolls back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn acceptance_kill_the_dispatcher_mid_fan_out_and_restart() {
    within_secs(150, async {
        let boot = boot_test::<App>().await.unwrap();
        let smtp = FakeSmtp::start("127.0.0.1:0", vec![Reply::Accept250]).await;
        let live = with_smtp(&boot.app_context, "127.0.0.1", smtp.port());
        let down = queue_down(&live);
        let s = tune(&live, |s| s.fanout_batch_size = 5);

        let w_admin = create_admin(&live, "kill-admin@fixture.test").await;
        bulk_users(&live, "ki", 1, 60, MIXED).await;
        let eligible = eligible_count(&live, "ki").await;
        assert!(eligible > 25, "fixture: {eligible} eligible recipients");
        let pid = insert_event(&live, w_admin.id, "draft", &[]).await;
        let event_id = row(&live, &pid).await.id;

        // 1. Publish (the queue is down: the outbox row stays pending, the response is 200).
        events::publish(&down, &actor_of(&w_admin), &pid)
            .await
            .expect("publish");
        let outbox_id = {
            let rows = outbox_rows_of(&live, event_id).await;
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].status.as_str(), rows[0].attempts), ("pending", 0));
            rows[0].id
        };
        // Users who sign up after the publish are above the bound and must get nothing.
        bulk_users(&live, "kilate", 1, 5, "'ok'").await;

        // The first user of batch 2 (the 6th eligible, ascending).
        let blocked_user = ids(
            &live,
            "SELECT p.user_id FROM notification_preferences p JOIN users u ON u.id = p.user_id \
             WHERE u.email LIKE 'ki%@bulk.test' AND u.email NOT LIKE 'kilate%' AND p.email_enabled \
             AND u.status = 'active' AND u.email_verified_at IS NOT NULL AND u.email_ownership_verified_at IS NOT NULL \
             ORDER BY p.user_id OFFSET 5 LIMIT 1",
        )
        .await[0];
        let holder = live.db.begin().await.unwrap();
        holder
            .execute_unprepared(&email_notification_insert_sql(
                blocked_user,
                &[
                    ("event_id", &event_id.to_string()),
                    (
                        "dedupe_key",
                        &format!("'event_published:{event_id}:{blocked_user}'"),
                    ),
                ],
            ))
            .await
            .unwrap();
        let holder_pid = {
            let r = holder
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT pg_backend_pid()::bigint AS pid",
                ))
                .await
                .unwrap()
                .unwrap();
            r.try_get::<i64>("", "pid").unwrap()
        };

        // 2. Start the dispatcher; wait until batch 1 is committed and batch 2 is blocked.
        let dispatcher = tokio::spawn({
            let down = down.clone();
            async move {
                OutboxDispatchWorker::build(&down)
                    .perform(OutboxDispatchArgs {
                        outbox_event_id: outbox_id,
                    })
                    .await
            }
        });
        let mut waiter = Vec::new();
        for _ in 0..200 {
            waiter = ids(
                &live,
                &format!(
                    "SELECT pid::bigint FROM pg_stat_activity \
                     WHERE wait_event_type = 'Lock' AND {holder_pid} = ANY(pg_blocking_pids(pid))"
                ),
            )
            .await;
            if !waiter.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            waiter.len(),
            1,
            "batch 2 never waited on the helper transaction"
        );
        assert!(
            !dispatcher.is_finished(),
            "the dispatcher finished before it was killed"
        );
        let mid = outbox_row(&live, outbox_id).await;
        assert_eq!(mid.recipients_created, 5, "exactly batch 1 is committed");
        assert!(mid.fanout_cursor > 0);
        assert_eq!(email_count(&live, event_id).await, 5);

        // Kill: abort the task, terminate its backend, release the helper.
        dispatcher.abort();
        let _ = dispatcher.await;
        sql(
            &live,
            &format!("SELECT pg_terminate_backend({})", waiter[0]),
        )
        .await;
        holder.rollback().await.unwrap();
        for _ in 0..200 {
            let alive = ids(
                &live,
                &format!(
                    "SELECT pid::bigint FROM pg_stat_activity WHERE pid = {}",
                    waiter[0]
                ),
            )
            .await;
            if alive.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let dead = outbox_row(&live, outbox_id).await;
        assert_eq!(
            dead.status, "processing",
            "the killed worker never finished the row"
        );
        assert_eq!(dead.recipients_created, 5);

        // 3. Restart: lease expiry, outbox sweep, the dispatcher again, email sweep, senders.
        expire_lease(&live, outbox_id).await;
        let report = outbox::sweep_and_enqueue(&down, &s).await.unwrap();
        assert_eq!(report.marked, vec![outbox_id]);
        OutboxDispatchWorker::build(&down)
            .perform(OutboxDispatchArgs {
                outbox_event_id: outbox_id,
            })
            .await
            .expect("second run");

        let done = outbox_row(&live, outbox_id).await;
        assert_eq!(done.status, "processed");
        assert_eq!(done.attempts, 2, "the killed run plus the restart");
        assert_eq!(i64::from(done.recipients_created), eligible);
        assert_eq!(
            email_count(&live, event_id).await,
            eligible,
            "one row per recipient"
        );
        assert_no_duplicates(&live, event_id).await;
        assert_eq!(
            int(
                &live,
                &format!(
                    "SELECT count(*) FROM email_notifications WHERE event_id = {event_id} \
                     AND status = 'pending'"
                )
            )
            .await,
            eligible,
            "nothing was sent yet: the queue was down"
        );
        assert_eq!(
            int(
                &live,
                &format!(
                    "SELECT count(*) FROM email_notifications e JOIN users u ON u.id = e.user_id \
                     WHERE e.event_id = {event_id} AND u.email LIKE 'kilate%'"
                )
            )
            .await,
            0,
            "users above the bound get no row"
        );

        // The email sweep picks the rows up once their `queued_at` is old enough; the workers
        // run inline (ForegroundBlocking) with the live context.
        sql(
            &live,
            &format!(
                "UPDATE email_notifications SET queued_at = now() - interval '1 hour' \
                 WHERE event_id = {event_id}"
            ),
        )
        .await;
        let swept = email_svc::sweep_and_enqueue(&live, &s).await.unwrap();
        assert_eq!(swept.marked.len() as i64, eligible);
        assert_eq!(swept.enqueue_failures, 0);

        assert_eq!(
            int(
                &live,
                &format!(
                    "SELECT count(*) FROM email_notifications WHERE event_id = {event_id} \
                     AND status = 'sent' AND attempts = 1"
                )
            )
            .await,
            eligible,
            "every in-range recipient has exactly one sent row"
        );
        let messages = smtp.messages();
        assert_eq!(messages.len() as i64, eligible, "one mail per recipient");
        let mut rcpts: Vec<String> = messages.iter().flat_map(|m| m.rcpt.clone()).collect();
        rcpts.sort();
        rcpts.dedup();
        assert_eq!(rcpts.len() as i64, eligible, "no address was mailed twice");
    })
    .await;
}
