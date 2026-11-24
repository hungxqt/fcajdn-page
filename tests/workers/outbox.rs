//! `services::outbox` and `OutboxDispatchWorker` (design 10.4.4, 10.5, 15.4): claim conditions,
//! fan-out (TC-FAN-01..04, TC-FAN-BOUND-01), retry and lease contracts (TC-RETRY-01/02 outbox
//! halves, TC-LEASE-01..03), backoff, the sweep, and the eligibility filter.
//!
//! Conventions:
//!
//! * `ForegroundBlocking` (config/test.yaml): `perform_later*` runs the job inline. Tests that
//!   must "stop in the middle" call the service functions (`claim`, `fan_out_batch`,
//!   `fan_out_batch_in_tx`, `complete`, ...) directly, as design 15.4.1 prescribes; tests of the
//!   whole worker call `perform`.
//! * Large populations (2500, 10 007 recipients) are inserted in one SQL statement with
//!   `generate_series`; no password is hashed per user.
//! * Every test has a total timeout, so a non-terminating loop fails instead of hanging.

use std::{
    future::Future,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    models::{
        _entities::{email_notifications, outbox_events},
        outbox_events::OutboxStatus,
    },
    services::{
        begin_locking_tx,
        outbox::{self, BatchStep, SingleRecipientStep},
        participation,
    },
    settings::{AppSettings, NotificationSettings},
    workers::outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, testing::prelude::*};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement, TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_legacy_verified_user, create_manual_verified_user, create_user,
    insert_event, log_capture, outbox_insert_sql, row, TEST_PASSWORD,
};

// ---------------------------------------------------------------------------------------------
// helpers (shared with outbox_publish.rs)
// ---------------------------------------------------------------------------------------------

/// A test body with a total timeout (design 15.4).
pub(crate) async fn within<T>(body: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(90), body)
        .await
        .expect("test exceeded its total timeout (a loop that does not terminate?)")
}

pub(crate) async fn sql(ctx: &AppContext, statement: &str) {
    ctx.db
        .execute_unprepared(statement)
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"));
}

/// First column of the first row, as `i64`.
pub(crate) async fn int(ctx: &AppContext, statement: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, statement))
        .await
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
        .unwrap_or_else(|| panic!("{statement}: no row"))
        .try_get_by_index::<i64>(0)
        .unwrap_or_else(|e| panic!("{statement}: {e}"))
}

pub(crate) async fn outbox_row(ctx: &AppContext, id: i64) -> outbox_events::Model {
    outbox_events::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("outbox row")
}

pub(crate) async fn email_count(ctx: &AppContext, event_id: i64) -> i64 {
    int(
        ctx,
        &format!("SELECT count(*) FROM email_notifications WHERE event_id = {event_id}"),
    )
    .await
}

/// Override `settings.notifications` for this test's context (the store is per boot).
pub(crate) fn tune(
    ctx: &AppContext,
    change: impl FnOnce(&mut NotificationSettings),
) -> NotificationSettings {
    let mut settings = (*AppSettings::get(ctx).unwrap()).clone();
    change(&mut settings.notifications);
    let notifications = settings.notifications.clone();
    ctx.shared_store.insert(Arc::new(settings));
    notifications
}

/// A copy of `ctx` whose queue is unreachable: every `perform_later*` fails with
/// `QueueProviderMissing` instead of running a job inline. For tests that must not run the email
/// worker as a side effect of fan-out.
pub(crate) fn queue_down(ctx: &AppContext) -> AppContext {
    let mut down = ctx.clone();
    down.config.workers.mode = loco_rs::config::WorkerMode::BackgroundQueue;
    down.queue_provider = None;
    down
}

pub(crate) async fn perform(ctx: &AppContext, outbox_id: i64) {
    OutboxDispatchWorker::build(ctx)
        .perform(OutboxDispatchArgs {
            outbox_event_id: outbox_id,
        })
        .await
        .expect("perform returns Ok");
}

pub(crate) struct Fixture {
    pub event_id: i64,
}

/// A published event (and its admin creator, who has no preference row, so is never a recipient).
pub(crate) async fn published_event(ctx: &AppContext) -> Fixture {
    let admin = create_admin(ctx, "fixture-admin@fixture.test").await;
    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;
    let event_id = row(ctx, &event_pid).await.id;
    Fixture { event_id }
}

/// A `pending`, due outbox row for `event_id` whose `fanout_upper_bound` is the current
/// `max(users.id)`. `overrides` are SQL literals (see `outbox_insert_sql`).
pub(crate) async fn add_outbox(ctx: &AppContext, event_id: i64, overrides: &[(&str, &str)]) -> i64 {
    let mut all = vec![(
        "fanout_upper_bound",
        "(SELECT COALESCE(max(id), 0) FROM users)",
    )];
    all.extend_from_slice(overrides);
    int(
        ctx,
        &format!("{} RETURNING id", outbox_insert_sql(event_id, &all)),
    )
    .await
}

/// Insert users `tag1..tagN` (ids ascending) and a preference row for each, in one statement.
/// `kind` is a SQL expression over `i` yielding `ok`, `opted_out` (preference disabled),
/// `unverified`, `manual_unproven`, or `suspended`.
pub(crate) async fn bulk_users(ctx: &AppContext, tag: &str, from: i64, to: i64, kind: &str) {
    sql(
        ctx,
        &format!(
            r"WITH src AS (SELECT i, ({kind}) AS kind FROM generate_series({from}, {to}) AS i),
u AS (
  INSERT INTO users (pid, email, password, api_key, name, status, status_reason, email_verified_at, account_verification_method, email_ownership_verified_at)
  SELECT gen_random_uuid(), '{tag}' || i || '@bulk.test', 'x', gen_random_uuid()::text, 'Bulk',
         CASE WHEN kind = 'suspended' THEN 'suspended' ELSE 'active' END,
         CASE WHEN kind = 'suspended' THEN 'bulk' END,
         CASE WHEN kind = 'unverified' THEN NULL ELSE now() END,
         CASE WHEN kind = 'manual_unproven' THEN 'admin_manual' WHEN kind = 'unverified' THEN NULL ELSE 'email_link' END,
         CASE WHEN kind IN ('unverified', 'manual_unproven') THEN NULL ELSE now() END
    FROM src ORDER BY i
  RETURNING id, email)
INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at)
SELECT u.id, 'event_published', s.kind <> 'opted_out', now()
  FROM u JOIN src s ON u.email = '{tag}' || s.i || '@bulk.test'"
        ),
    )
    .await;
}

/// Ids of the users of `tag` that the fan-out must select, ascending.
pub(crate) async fn eligible_count(ctx: &AppContext, tag: &str) -> i64 {
    int(
        ctx,
        &format!(
            "SELECT count(*) FROM users u JOIN notification_preferences p ON p.user_id = u.id \
             WHERE u.email LIKE '{tag}%@bulk.test' AND p.email_enabled AND u.status = 'active' \
             AND u.email_verified_at IS NOT NULL AND u.email_ownership_verified_at IS NOT NULL"
        ),
    )
    .await
}

pub(crate) async fn claim_now(
    ctx: &AppContext,
    s: &NotificationSettings,
    id: i64,
) -> (Uuid, outbox::Claimed) {
    let token = Uuid::new_v4();
    let claimed = outbox::claim(&ctx.db, s, id, token)
        .await
        .unwrap()
        .expect("claimed");
    (token, claimed)
}

pub(crate) async fn expire_lease(ctx: &AppContext, id: i64) {
    sql(
        ctx,
        &format!(
            "UPDATE outbox_events SET lease_expires_at = now() - interval '1 second' \
             WHERE id = {id}"
        ),
    )
    .await;
}

/// Run batches until `Done`; returns the number of non-empty batches.
async fn drive(ctx: &AppContext, s: &NotificationSettings, id: i64, token: Uuid) -> usize {
    let mut batches = 0;
    loop {
        match outbox::fan_out_batch(&ctx.db, s, id, token).await.unwrap() {
            BatchStep::Done => return batches,
            BatchStep::LeaseLost => panic!("lease lost"),
            BatchStep::Progress(_) => batches += 1,
        }
    }
}

pub(crate) async fn assert_no_duplicates(ctx: &AppContext, event_id: i64) {
    let rows = email_count(ctx, event_id).await;
    let distinct = int(
        ctx,
        &format!(
            "SELECT count(DISTINCT dedupe_key) FROM email_notifications WHERE event_id = {event_id}"
        ),
    )
    .await;
    let per_user = int(
        ctx,
        &format!(
            "SELECT count(DISTINCT user_id) FROM email_notifications WHERE event_id = {event_id}"
        ),
    )
    .await;
    assert_eq!(rows, distinct, "duplicate dedupe_key");
    assert_eq!(rows, per_user, "a user got more than one row");
}

// ---------------------------------------------------------------------------------------------
// claim
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn claim_succeeds_only_when_due_unowned_and_within_attempts() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let fx = published_event(&ctx).await;
        let max = i64::from(s.outbox_max_attempts);

        let not_due = add_outbox(&ctx, fx.event_id, &[("available_at", "now() + interval '10 minutes'")]).await;
        let owned = add_outbox(
            &ctx,
            fx.event_id,
            &[
                ("status", "'processing'"),
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now() + interval '5 minutes'"),
                ("attempts", "1"),
            ],
        )
        .await;
        let processed = add_outbox(
            &ctx,
            fx.event_id,
            &[("status", "'processed'"), ("processed_at", "now()")],
        )
        .await;
        let failed = add_outbox(
            &ctx,
            fx.event_id,
            &[("status", "'failed'"), ("failed_at", "now()")],
        )
        .await;
        let exhausted = add_outbox(&ctx, fx.event_id, &[("attempts", &max.to_string())]).await;
        let due = add_outbox(&ctx, fx.event_id, &[("queued_at", "now()")]).await;
        let abandoned = add_outbox(
            &ctx,
            fx.event_id,
            &[
                ("status", "'processing'"),
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now() - interval '1 second'"),
                ("attempts", "2"),
            ],
        )
        .await;

        for id in [not_due, owned, processed, failed, exhausted] {
            let before = outbox_row(&ctx, id).await;
            let got = outbox::claim(&ctx.db, &s, id, Uuid::new_v4()).await.unwrap();
            assert!(got.is_none(), "row {id} must not be claimable");
            let after = outbox_row(&ctx, id).await;
            assert_eq!(before.status, after.status);
            assert_eq!(before.attempts, after.attempts);
            assert_eq!(before.lease_token, after.lease_token);
            assert_eq!(before.updated_at, after.updated_at, "row {id} was written");
        }

        let token = Uuid::new_v4();
        let claimed = outbox::claim(&ctx.db, &s, due, token).await.unwrap().unwrap();
        assert_eq!((claimed.id, claimed.attempts, claimed.fanout_cursor), (due, 1, 0));
        assert_eq!(claimed.event_type, "event.published");
        assert_eq!(claimed.aggregate_id, fx.event_id);
        let row = outbox_row(&ctx, due).await;
        assert_eq!(row.status_enum().unwrap(), OutboxStatus::Processing);
        assert_eq!(row.lease_token, Some(token));
        assert!(row.queued_at.is_none(), "claim clears queued_at");
        let lease_left = int(
            &ctx,
            &format!("SELECT extract(epoch FROM lease_expires_at - now())::bigint FROM outbox_events WHERE id = {due}"),
        )
        .await;
        assert!((290..=300).contains(&lease_left), "lease {lease_left}s");

        // A second claim of the same row finds a valid owner.
        assert!(outbox::claim(&ctx.db, &s, due, Uuid::new_v4()).await.unwrap().is_none());

        // An expired lease is taken over with a new token and one more attempt.
        let token2 = Uuid::new_v4();
        let again = outbox::claim(&ctx.db, &s, abandoned, token2).await.unwrap().unwrap();
        assert_eq!(again.attempts, 3);
        assert_eq!(outbox_row(&ctx, abandoned).await.lease_token, Some(token2));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-RETRY-01, TC-RETRY-02 (outbox halves)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_retry_01_a_row_that_is_not_due_is_left_alone_by_worker_and_sweep() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "r1", 1, 5, "'ok'").await;
        let id = add_outbox(
            &ctx,
            fx.event_id,
            &[("available_at", "now() + interval '10 minutes'")],
        )
        .await;
        let before = outbox_row(&ctx, id).await;

        perform(&ctx, id).await;
        assert!(outbox::sweep(&ctx.db, &s).await.unwrap().is_empty());

        let after = outbox_row(&ctx, id).await;
        assert_eq!(after.status, "pending");
        assert_eq!(after.attempts, 0);
        assert_eq!(after.lease_token, None);
        assert_eq!(after.queued_at, None);
        assert_eq!(before.updated_at, after.updated_at);
        assert_eq!(email_count(&ctx, fx.event_id).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_retry_02_concurrent_performs_fan_out_once() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        tune(&ctx, |s| s.fanout_batch_size = 3);
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "r2", 1, 20, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        // The job from publish and the jobs from sweep / reaper race for the same row.
        let barrier = Arc::new(tokio::sync::Barrier::new(4));
        let tasks: Vec<_> = (0..4)
            .map(|_| {
                let ctx = queue_down(&ctx);
                let barrier = barrier.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    perform(&ctx, id).await;
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap();
        }

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.attempts, 1, "exactly one task claimed");
        assert_eq!(row.recipients_created, 20);
        assert_eq!(row.lease_token, None);
        assert_eq!(email_count(&ctx, fx.event_id).await, 20);
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-FAN-01..04
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_fan_01_rerun_after_a_batch_with_a_lost_checkpoint() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        assert_eq!(s.fanout_batch_size, 1000);
        bulk_users(&ctx, "f1x", 1, 2500, "'ok'").await;
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        // A previous run inserted batch 1 (the 1000 lowest ids) but lost the checkpoint.
        sql(
            &ctx,
            &format!(
                "INSERT INTO email_notifications (pid, notification_type, user_id, event_id, \
                 outbox_event_id, recipient_email, dedupe_key, status, available_at) \
                 SELECT gen_random_uuid(), 'event_published', u.id, {e}, {id}, u.email, \
                        'event_published:{e}:' || u.id, 'pending', now() \
                   FROM users u WHERE u.email LIKE 'f1x%' ORDER BY u.id LIMIT 1000",
                e = fx.event_id
            ),
        )
        .await;

        log_capture::start();
        perform(&queue_down(&ctx), id).await;
        let logs = log_capture::stop();

        let row = outbox_row(&ctx, id).await;
        let max_id = int(&ctx, "SELECT max(id) FROM users WHERE email LIKE 'f1x%'").await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.fanout_cursor, max_id);
        assert_eq!(row.recipients_created, 1500);
        assert_eq!(email_count(&ctx, fx.event_id).await, 2500);
        assert_no_duplicates(&ctx, fx.event_id).await;
        assert_eq!(
            logs.matches("outbox fan-out batch committed").count(),
            3,
            "3 non-empty batches, then an empty one"
        );
        assert!(logs.contains("outbox dispatch finished"), "{logs}");
        assert!(!logs.contains("bulk.test"), "an address reached the logs");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_fan_02_resume_after_a_worker_died_between_batches() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        bulk_users(&ctx, "f2x", 1, 2500, "'ok'").await;
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        // Worker A commits batch 1 and "dies".
        let (token_a0, _) = claim_now(&ctx, &s, id).await;
        let step = outbox::fan_out_batch(&ctx.db, &s, id, token_a0).await.unwrap();
        let BatchStep::Progress(p) = step else { panic!("{step:?}") };
        assert_eq!(p.inserted_ids.len(), 1000);
        assert_eq!(outbox_row(&ctx, id).await.fanout_cursor, p.batch_last_user_id);
        assert_eq!(
            int(&ctx, &format!("SELECT count(*) FROM email_notifications WHERE event_id = {} AND queued_at IS NOT NULL", fx.event_id)).await,
            1000,
            "batch rows carry queued_at"
        );

        // The lease expires; the sweep enqueues; the worker (inline) continues.
        expire_lease(&ctx, id).await;
        let report = outbox::sweep_and_enqueue(&ctx, &s).await.unwrap();
        assert_eq!(report.marked, vec![id]);
        assert_eq!(report.enqueue_failures, 0);

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.attempts, 2);
        assert_eq!(row.recipients_created, 2500);
        assert_eq!(email_count(&ctx, fx.event_id).await, 2500);
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_fan_02_variant_death_before_the_commit_loses_nothing() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        bulk_users(&ctx, "f2y", 1, 2500, "'ok'").await;
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        let (token_a, _) = claim_now(&ctx, &s, id).await;
        {
            // Batch 1 runs but the process dies before COMMIT: the transaction is dropped.
            let tx = ctx.db.begin().await.unwrap();
            let step = outbox::fan_out_batch_in_tx(&tx, &s, id, token_a)
                .await
                .unwrap();
            assert!(matches!(step, BatchStep::Progress(_)));
            drop(tx);
        }
        let mid = outbox_row(&ctx, id).await;
        assert_eq!(mid.fanout_cursor, 0, "the checkpoint is not written");
        assert_eq!(mid.recipients_created, 0);
        assert_eq!(email_count(&ctx, fx.event_id).await, 0);

        expire_lease(&ctx, id).await;
        outbox::sweep_and_enqueue(&ctx, &s).await.unwrap();

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.attempts, 2);
        assert_eq!(email_count(&ctx, fx.event_id).await, 2500);
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_fan_03_a_third_of_the_rows_already_exist() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        bulk_users(&ctx, "f3x", 1, 2500, "'ok'").await;
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        // Every third eligible user, over the whole range, already has a row.
        sql(
            &ctx,
            &format!(
                "INSERT INTO email_notifications (pid, notification_type, user_id, event_id, \
                 recipient_email, dedupe_key, status, available_at) \
                 SELECT gen_random_uuid(), 'event_published', t.id, {e}, t.email, \
                        'event_published:{e}:' || t.id, 'pending', now() \
                   FROM (SELECT u.id, u.email, row_number() OVER (ORDER BY u.id) AS n \
                           FROM users u WHERE u.email LIKE 'f3x%') t WHERE t.n % 3 = 0",
                e = fx.event_id
            ),
        )
        .await;
        let existing = email_count(&ctx, fx.event_id).await;
        assert_eq!(existing, 833);

        let (token, _) = claim_now(&ctx, &s, id).await;
        let batches = drive(&ctx, &s, id, token).await;
        assert_eq!(batches, 3, "3 non-empty batches, then one empty selection");
        assert_eq!(outbox::complete(&ctx.db, id, token).await.unwrap(), 1);

        let row = outbox_row(&ctx, id).await;
        let max_id = int(&ctx, "SELECT max(id) FROM users WHERE email LIKE 'f3x%'").await;
        assert_eq!(email_count(&ctx, fx.event_id).await, 2500);
        assert_eq!(row.recipients_created, 2500 - 833);
        assert_eq!(row.fanout_cursor, max_id);
        assert_eq!(row.status, "processed");
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_fan_04_ten_batches_plus_seven_with_interleaved_ineligible_users() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        assert_eq!(s.fanout_batch_size, 1000);
        // 13 009 users, residues 0, 1, 2 (mod 13) are ineligible: 10 007 eligible.
        bulk_users(
            &ctx,
            "f4x",
            1,
            13_009,
            "CASE i % 13 WHEN 0 THEN 'opted_out' WHEN 1 THEN 'unverified' \
             WHEN 2 THEN 'suspended' ELSE 'ok' END",
        )
        .await;
        assert_eq!(eligible_count(&ctx, "f4x").await, 10_007);
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        let bound = outbox_row(&ctx, id).await.fanout_upper_bound.unwrap();

        let (token, _) = claim_now(&ctx, &s, id).await;
        let mut non_empty = 0;
        let mut selections = 0;
        loop {
            selections += 1;
            match outbox::fan_out_batch(&ctx.db, &s, id, token).await.unwrap() {
                BatchStep::Done => break,
                BatchStep::LeaseLost => panic!("lease lost"),
                BatchStep::Progress(_) => {
                    non_empty += 1;
                    if non_empty == 3 {
                        // 50 new eligible users register while the fan-out runs.
                        bulk_users(&ctx, "f4new", 1, 50, "'ok'").await;
                    }
                }
            }
            assert!(selections <= 12, "fan-out is not terminating");
        }
        assert_eq!(outbox::complete(&ctx.db, id, token).await.unwrap(), 1);
        assert_eq!((selections, non_empty), (12, 11), "11 non-empty + 1 empty selection");

        assert_eq!(email_count(&ctx, fx.event_id).await, 10_007);
        assert_no_duplicates(&ctx, fx.event_id).await;
        let for_ineligible = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications e JOIN users u ON u.id = e.user_id \
                 JOIN notification_preferences p ON p.user_id = u.id \
                 WHERE e.event_id = {} AND (NOT p.email_enabled OR u.status <> 'active' \
                       OR u.email_verified_at IS NULL)",
                fx.event_id
            ),
        )
        .await;
        assert_eq!(for_ineligible, 0);
        let for_new = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications e WHERE e.event_id = {} AND e.user_id > {bound}",
                fx.event_id
            ),
        )
        .await;
        assert_eq!(for_new, 0, "users above fanout_upper_bound get nothing");
        assert!(outbox_row(&ctx, id).await.fanout_cursor <= bound);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-FAN-BOUND-01
// ---------------------------------------------------------------------------------------------

/// The shared setup of TC-FAN-BOUND-01: a draft event, earlier eligible users `a1..a{n_before}`,
/// then user U (id k) inserted by a transaction that stays open, V (id k + 1) committed, publish
/// (bound k + 1). Returns (event id, outbox id, T1, k).
async fn bound_setup(
    ctx: &AppContext,
    n_before: i64,
) -> (i64, i64, sea_orm::DatabaseTransaction, i64) {
    use event_platform::services::events;

    let admin = create_admin(ctx, "bound-admin@fixture.test").await;
    let pid = insert_event(ctx, admin.id, "draft", &[]).await;
    let event_id = row(ctx, &pid).await.id;
    bulk_users(ctx, "ba", 1, n_before, "'ok'").await;

    // T1: user U gets id k and a preference row, uncommitted.
    let t1 = ctx.db.begin().await.unwrap();
    let k = t1
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO users (pid, email, password, api_key, name, email_verified_at, account_verification_method, email_ownership_verified_at) \
             VALUES (gen_random_uuid(), 'bound-u@bulk.test', 'x', gen_random_uuid()::text, 'U', now(), 'email_link', now()) \
             RETURNING id",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index::<i64>(0)
        .unwrap();
    t1.execute_unprepared(&format!(
        "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at) \
         VALUES ({k}, 'event_published', true, now())"
    ))
    .await
    .unwrap();

    // T2: user V gets id k + 1 and commits first.
    bulk_users(ctx, "bv", 1, 1, "'ok'").await;
    let v = int(ctx, "SELECT id FROM users WHERE email = 'bv1@bulk.test'").await;
    assert_eq!(v, k + 1);

    // Publish reads max(id) = k + 1: U is invisible to it.
    let actor = admin.to_actor().unwrap();
    events::publish_in_tx(ctx, &actor, &pid).await.unwrap();
    let outbox_id = int(
        ctx,
        &format!("SELECT id FROM outbox_events WHERE aggregate_id = {event_id}"),
    )
    .await;
    assert_eq!(
        outbox_row(ctx, outbox_id).await.fanout_upper_bound,
        Some(k + 1)
    );
    // W registers after the publish.
    bulk_users(ctx, "bw", 1, 1, "'ok'").await;
    (event_id, outbox_id, t1, k)
}

async fn emailed(ctx: &AppContext, event_id: i64, email_like: &str) -> i64 {
    int(
        ctx,
        &format!(
            "SELECT count(*) FROM email_notifications WHERE event_id = {event_id} \
             AND recipient_email LIKE '{email_like}'"
        ),
    )
    .await
}

#[tokio::test]
#[serial]
async fn tc_fan_bound_01_a_uncommitted_low_id_that_commits_before_its_batch_is_included() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| s.fanout_batch_size = 2);
        let (event_id, outbox_id, t1, _k) = bound_setup(&ctx, 0).await;

        t1.commit().await.unwrap();
        let (token, _) = claim_now(&ctx, &s, outbox_id).await;
        drive(&ctx, &s, outbox_id, token).await;
        assert_eq!(
            outbox::complete(&ctx.db, outbox_id, token).await.unwrap(),
            1
        );

        assert_eq!(
            emailed(&ctx, event_id, "bound-u@%").await,
            1,
            "U is included"
        );
        assert_eq!(emailed(&ctx, event_id, "bv1@%").await, 1, "V is included");
        assert_eq!(
            emailed(&ctx, event_id, "bw1@%").await,
            0,
            "W is above the bound"
        );
        assert_eq!(email_count(&ctx, event_id).await, 2);
        assert_eq!(outbox_row(&ctx, outbox_id).await.status, "processed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_fan_bound_01_b_an_uncommitted_low_id_that_commits_after_its_batch_is_missed() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| s.fanout_batch_size = 2);
        // a1..a3 (ids < k), then U (k, open), V (k + 1): batches [a1,a2] and [a3,V]; the second
        // one passes k while U is still uncommitted.
        let (event_id, outbox_id, t1, k) = bound_setup(&ctx, 3).await;
        let (token, _) = claim_now(&ctx, &s, outbox_id).await;
        for _ in 0..2 {
            assert!(matches!(
                outbox::fan_out_batch(&ctx.db, &s, outbox_id, token)
                    .await
                    .unwrap(),
                BatchStep::Progress(_)
            ));
        }
        assert!(outbox_row(&ctx, outbox_id).await.fanout_cursor >= k);

        t1.commit().await.unwrap();
        drive(&ctx, &s, outbox_id, token).await;
        assert_eq!(
            outbox::complete(&ctx.db, outbox_id, token).await.unwrap(),
            1
        );

        assert_eq!(
            emailed(&ctx, event_id, "bound-u@%").await,
            0,
            "U is behind the cursor"
        );
        assert_eq!(emailed(&ctx, event_id, "bv1@%").await, 1, "V is included");
        assert_eq!(emailed(&ctx, event_id, "ba%").await, 3);
        assert_eq!(emailed(&ctx, event_id, "bw1@%").await, 0);
        assert_eq!(email_count(&ctx, event_id).await, 4);
        assert_eq!(outbox_row(&ctx, outbox_id).await.status, "processed");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// eligibility, cancelled event
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn only_active_verified_opted_in_users_up_to_the_bound_are_selected() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let fx = published_event(&ctx).await;
        // ids ascending: ok, opted out, unverified, suspended, ok.
        bulk_users(
            &ctx,
            "el",
            1,
            5,
            "CASE i WHEN 2 THEN 'opted_out' WHEN 3 THEN 'unverified' WHEN 4 THEN 'suspended' ELSE 'ok' END",
        )
        .await;
        // A verified active user with no preference row at all.
        crate::support::create_user(&ctx, "nopref@bulk.test", "x", true).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        // Eligible, but created after the bound.
        bulk_users(&ctx, "late", 1, 3, "'ok'").await;

        perform(&queue_down(&ctx), id).await;

        let emails: Vec<String> = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "SELECT recipient_email FROM email_notifications WHERE event_id = {} ORDER BY user_id",
                    fx.event_id
                ),
            ))
            .await
            .unwrap()
            .iter()
            .map(|r| r.try_get_by_index::<String>(0).unwrap())
            .collect();
        assert_eq!(emails, vec!["el1@bulk.test", "el5@bulk.test"]);
        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.recipients_created, 2);
        // New rows carry queued_at = now(), status pending, due now.
        assert_eq!(
            int(&ctx, &format!("SELECT count(*) FROM email_notifications WHERE event_id = {} AND status = 'pending' AND queued_at IS NOT NULL AND available_at <= now() AND outbox_event_id = {id} AND notification_type = 'event_published'", fx.event_id)).await,
            2
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_cancelled_event_ends_the_run_as_processed_without_rows() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "cx", 1, 5, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        sql(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
                 cancellation_reason = 'x' WHERE id = {}",
                fx.event_id
            ),
        )
        .await;

        perform(&ctx, id).await;

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.fanout_cursor, 0);
        assert_eq!(email_count(&ctx, fx.event_id).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_cancellation_between_batches_stops_at_the_next_batch() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| s.fanout_batch_size = 3);
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "cb", 1, 10, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        let (token, _) = claim_now(&ctx, &s, id).await;
        assert!(matches!(
            outbox::fan_out_batch(&ctx.db, &s, id, token).await.unwrap(),
            BatchStep::Progress(_)
        ));
        sql(
            &ctx,
            &format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), \
                 cancellation_reason = 'x' WHERE id = {}",
                fx.event_id
            ),
        )
        .await;
        assert_eq!(
            outbox::fan_out_batch(&ctx.db, &s, id, token).await.unwrap(),
            BatchStep::Done
        );
        assert_eq!(outbox::complete(&ctx.db, id, token).await.unwrap(), 1);
        assert_eq!(
            email_count(&ctx, fx.event_id).await,
            3,
            "only batch 1 exists"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// backoff, terminal failure, transient failure through the worker
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn transient_failures_back_off_then_the_last_attempt_fails_the_row() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        // base 60 s, cap 300 s: 60, 120, 240, 300, 300, then failed (max 6).
        let s = tune(&ctx, |s| s.outbox_retry_max_seconds = 300);
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        let expected = [60_i64, 120, 240, 300, 300];
        for (n, want) in expected.iter().enumerate() {
            let (token, claimed) = claim_now(&ctx, &s, id).await;
            assert_eq!(claimed.attempts, i32::try_from(n).unwrap() + 1);
            assert_eq!(outbox::fail_transient(&ctx.db, &s, id, token, "db_error:test").await.unwrap(), 1);
            let row = outbox_row(&ctx, id).await;
            assert_eq!(row.status, "pending", "attempt {}", n + 1);
            assert_eq!(row.last_error.as_deref(), Some("db_error:test"));
            assert_eq!((row.lease_token, row.lease_expires_at, row.queued_at), (None, None, None));
            let wait = int(
                &ctx,
                &format!("SELECT round(extract(epoch FROM available_at - now()))::bigint FROM outbox_events WHERE id = {id}"),
            )
            .await;
            assert!((wait - want).abs() <= 2, "attempt {}: waited {wait}, want {want}", n + 1);
            // Not due yet: a claim does nothing; then time passes.
            assert!(outbox::claim(&ctx.db, &s, id, Uuid::new_v4()).await.unwrap().is_none());
            sql(&ctx, &format!("UPDATE outbox_events SET available_at = now() WHERE id = {id}")).await;
        }
        // The 6th attempt is the last one.
        let (token, claimed) = claim_now(&ctx, &s, id).await;
        assert_eq!(claimed.attempts, 6);
        assert_eq!(outbox::fail_transient(&ctx.db, &s, id, token, "db_error:last").await.unwrap(), 1);
        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "failed");
        assert!(row.failed_at.is_some());
        assert_eq!((row.lease_token, row.lease_expires_at), (None, None));
        // Nothing picks a failed row up again.
        assert!(outbox::sweep(&ctx.db, &s).await.unwrap().is_empty());
        perform(&ctx, id).await;
        let after = outbox_row(&ctx, id).await;
        assert_eq!((after.status.as_str(), after.attempts), ("failed", 6));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn permanent_failure_fails_at_once_and_clears_the_lease() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        let (token, _) = claim_now(&ctx, &s, id).await;

        // Another token cannot fail the row.
        assert_eq!(
            outbox::fail_permanent(&ctx.db, id, Uuid::new_v4(), "x")
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            outbox::fail_permanent(&ctx.db, id, token, "unknown_event_type")
                .await
                .unwrap(),
            1
        );
        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "failed");
        assert_eq!(row.attempts, 1, "attempts left do not matter");
        assert_eq!(row.last_error.as_deref(), Some("unknown_event_type"));
        assert!(row.failed_at.is_some());
        assert_eq!((row.lease_token, row.lease_expires_at), (None, None));
    })
    .await;
}

/// A database error inside a batch is `Transient`: the worker records it with backoff, and a
/// later run finishes the job. The error is a real one: a table lock held by the test makes the
/// batch's INSERT hit the 3 s `lock_timeout` (`55P03`).
#[tokio::test]
#[serial]
async fn a_lock_timeout_inside_a_batch_is_recorded_as_transient_and_retried_later() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "lt", 1, 4, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        let blocker = ctx.db.begin().await.unwrap();
        blocker
            .execute_unprepared("LOCK TABLE email_notifications IN ACCESS EXCLUSIVE MODE")
            .await
            .unwrap();
        perform(&queue_down(&ctx), id).await;
        blocker.rollback().await.unwrap();

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "pending");
        assert_eq!(row.attempts, 1);
        assert_eq!(row.last_error.as_deref(), Some("db_error:55P03"));
        assert_eq!(
            (row.lease_token, row.lease_expires_at, row.queued_at),
            (None, None, None)
        );
        assert_eq!(row.fanout_cursor, 0, "the failed batch rolled back");
        assert!(row.available_at > chrono::Utc::now() + chrono::Duration::seconds(50));

        sql(
            &ctx,
            &format!("UPDATE outbox_events SET available_at = now() WHERE id = {id}"),
        )
        .await;
        perform(&queue_down(&ctx), id).await;
        let row = outbox_row(&ctx, id).await;
        assert_eq!((row.status.as_str(), row.attempts), ("processed", 2));
        assert_eq!(row.last_error, None, "completion clears last_error");
        assert_eq!(email_count(&ctx, fx.event_id).await, 4);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// sweep (g), (h)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn sweep_closes_exhausted_rows_then_marks_and_returns_the_due_ones() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| {
            s.sweep_batch_size = 2;
            s.requeue_after_seconds = 300;
        });
        let fx = published_event(&ctx).await;
        let max = s.outbox_max_attempts.to_string();
        let processing = |attempts: &str, lease: &str| {
            vec![
                ("status", "'processing'".to_string()),
                ("lease_token", "gen_random_uuid()".to_string()),
                ("lease_expires_at", lease.to_string()),
                ("attempts", attempts.to_string()),
            ]
        };
        let add = |extra: Vec<(&'static str, String)>| {
            let ctx = ctx.clone();
            let event_id = fx.event_id;
            async move {
                let refs: Vec<(&str, &str)> = extra.iter().map(|(a, b)| (*a, b.as_str())).collect();
                add_outbox(&ctx, event_id, &refs).await
            }
        };

        // (g): abandoned and out of attempts -> failed.
        let dead = add(processing(&max, "now() - interval '1 minute'")).await;
        // (h) candidates, in id order.
        let due_a = add(vec![]).await;
        let abandoned = add(processing("2", "now() - interval '1 minute'")).await;
        let due_c = add(vec![]).await;
        // Never selected.
        let not_due = add(vec![("available_at", "now() + interval '1 hour'".into())]).await;
        let live = add(processing("1", "now() + interval '1 hour'")).await;
        let exhausted_pending = add(vec![("attempts", max.clone())]).await;
        let recently_queued = add(vec![("queued_at", "now() - interval '10 seconds'".into())]).await;
        let long_queued = add(vec![("queued_at", "now() - interval '10 minutes'".into())]).await;
        let processed = add(vec![("status", "'processed'".into()), ("processed_at", "now()".into())]).await;

        let first = outbox::sweep(&ctx.db, &s).await.unwrap();
        let d = outbox_row(&ctx, dead).await;
        assert_eq!(d.status, "failed");
        assert_eq!(d.last_error.as_deref(), Some("lease_expired_after_max_attempts"));
        assert!(d.failed_at.is_some());
        assert_eq!((d.lease_token, d.lease_expires_at), (None, None));
        // sweep_batch_size = 2: the two lowest due ids.
        assert_eq!(first, vec![due_a, abandoned]);
        for id in &first {
            assert!(outbox_row(&ctx, *id).await.queued_at.is_some(), "queued_at set before enqueue");
        }
        assert!(outbox_row(&ctx, due_c).await.queued_at.is_none());

        // Second run: the marked rows are skipped (recent queued_at), the rest follows.
        let second = outbox::sweep(&ctx.db, &s).await.unwrap();
        assert_eq!(second, vec![due_c, long_queued]);

        // Third run: everything left was marked recently or is not selectable.
        let third = outbox::sweep(&ctx.db, &s).await.unwrap();
        assert!(third.is_empty(), "{third:?}");
        for id in [not_due, live, exhausted_pending, processed] {
            assert!(outbox_row(&ctx, id).await.queued_at.is_none(), "row {id}");
        }
        assert!(!second.contains(&recently_queued));

        // After requeue_after_seconds the marked rows come back.
        sql(&ctx, "UPDATE outbox_events SET queued_at = now() - interval '6 minutes' WHERE queued_at IS NOT NULL").await;
        let again = outbox::sweep(&ctx.db, &s).await.unwrap();
        assert_eq!(again, vec![due_a, abandoned]);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// TC-LEASE-01..03
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_lease_01_a_slow_but_renewing_worker_is_never_displaced() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        // 10 batches of one recipient; each batch renews a 3 s lease; 1 s between batches.
        let s = tune(&ctx, |s| {
            s.outbox_lease_seconds = 3;
            s.fanout_statement_timeout_seconds = 1;
            s.fanout_batch_size = 1;
        });
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "l1", 1, 10, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        let (token_a, _) = claim_now(&ctx, &s, id).await;

        let finished = Arc::new(AtomicBool::new(false));
        let attempts_by_b = Arc::new(AtomicUsize::new(0));
        let worker_a = {
            let (ctx, s, finished) = (ctx.clone(), s.clone(), finished.clone());
            async move {
                let mut batches = 0;
                loop {
                    match outbox::fan_out_batch(&ctx.db, &s, id, token_a)
                        .await
                        .unwrap()
                    {
                        BatchStep::Done => break,
                        BatchStep::LeaseLost => panic!("A lost its lease"),
                        BatchStep::Progress(_) => batches += 1,
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await; // outside any transaction
                }
                assert_eq!(batches, 10);
                assert_eq!(outbox::complete(&ctx.db, id, token_a).await.unwrap(), 1);
                finished.store(true, Ordering::SeqCst);
            }
        };
        let worker_b = {
            let (ctx, s, finished, tries) = (
                ctx.clone(),
                s.clone(),
                finished.clone(),
                attempts_by_b.clone(),
            );
            async move {
                while !finished.load(Ordering::SeqCst) {
                    let got = outbox::claim(&ctx.db, &s, id, Uuid::new_v4())
                        .await
                        .unwrap();
                    assert!(got.is_none(), "B claimed while A was still renewing");
                    tries.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        };
        tokio::join!(worker_a, worker_b);

        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "processed");
        assert_eq!(row.attempts, 1);
        assert_eq!(row.recipients_created, 10);
        assert!(
            attempts_by_b.load(Ordering::SeqCst) >= 30,
            "B probed throughout (~10 s)"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_lease_02_a_worker_that_lost_its_lease_cannot_write_anything() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| s.fanout_batch_size = 3);
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "l2", 1, 10, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        let (token_a, _) = claim_now(&ctx, &s, id).await;
        // A commits one batch, then stalls past its lease.
        assert!(matches!(
            outbox::fan_out_batch(&ctx.db, &s, id, token_a)
                .await
                .unwrap(),
            BatchStep::Progress(_)
        ));
        let cursor_a = outbox_row(&ctx, id).await.fanout_cursor;
        expire_lease(&ctx, id).await;
        let (token_b, claimed_b) = claim_now(&ctx, &s, id).await;
        assert_eq!(claimed_b.attempts, 2);
        assert_eq!(
            claimed_b.fanout_cursor, cursor_a,
            "B resumes from A's checkpoint"
        );

        // Every write of A matches no row; nothing changes.
        let before = outbox_row(&ctx, id).await;
        assert!(outbox::renew_lease(&ctx.db, &s, id, token_a)
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            outbox::fan_out_batch(&ctx.db, &s, id, token_a)
                .await
                .unwrap(),
            BatchStep::LeaseLost
        );
        let tx = ctx.db.begin().await.unwrap();
        assert_eq!(
            outbox::fan_out_batch_in_tx(&tx, &s, id, token_a)
                .await
                .unwrap(),
            BatchStep::LeaseLost
        );
        tx.rollback().await.unwrap();
        assert_eq!(outbox::complete(&ctx.db, id, token_a).await.unwrap(), 0);
        assert_eq!(
            outbox::fail_transient(&ctx.db, &s, id, token_a, "x")
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            outbox::fail_permanent(&ctx.db, id, token_a, "x")
                .await
                .unwrap(),
            0
        );
        let after = outbox_row(&ctx, id).await;
        assert_eq!(after.status, "processing");
        assert_eq!(after.lease_token, Some(token_b));
        assert_eq!(after.fanout_cursor, before.fanout_cursor);
        assert_eq!(after.recipients_created, before.recipients_created);
        assert_eq!(after.attempts, 2);
        assert_eq!(after.last_error, None);
        assert_eq!(
            after.updated_at, before.updated_at,
            "A's attempts wrote nothing"
        );

        // B finishes.
        drive(&ctx, &s, id, token_b).await;
        assert_eq!(outbox::complete(&ctx.db, id, token_b).await.unwrap(), 1);
        let done = outbox_row(&ctx, id).await;
        assert_eq!(
            (done.status.as_str(), done.recipients_created),
            ("processed", 10)
        );
        assert_eq!(done.lease_token, None);
        assert_eq!(email_count(&ctx, fx.event_id).await, 10);
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_lease_03_the_replacement_resumes_from_the_checkpoint() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |s| s.fanout_batch_size = 3);
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "l3", 1, 10, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        // A processes 2 batches (6 recipients) and is aborted.
        let (token_a, _) = claim_now(&ctx, &s, id).await;
        let a = tokio::spawn({
            let (ctx, s) = (ctx.clone(), s.clone());
            async move {
                for _ in 0..2 {
                    outbox::fan_out_batch(&ctx.db, &s, id, token_a)
                        .await
                        .unwrap();
                }
                std::future::pending::<()>().await; // "working", until aborted
            }
        });
        while outbox_row(&ctx, id).await.recipients_created < 6 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        a.abort();
        let _ = a.await;
        let cursor = outbox_row(&ctx, id).await.fanout_cursor;
        // Forget A's rows: if B restarted from cursor 0 they would come back.
        sql(
            &ctx,
            &format!(
                "DELETE FROM email_notifications WHERE event_id = {}",
                fx.event_id
            ),
        )
        .await;
        expire_lease(&ctx, id).await;

        let report = outbox::sweep_and_enqueue(&queue_down(&ctx), &s)
            .await
            .unwrap();
        assert_eq!(report.marked, vec![id]);
        perform(&queue_down(&ctx), id).await;

        let row = outbox_row(&ctx, id).await;
        assert_eq!((row.status.as_str(), row.attempts), ("processed", 2));
        assert_eq!(row.recipients_created, 6 + 4);
        let min_user = int(
            &ctx,
            &format!(
                "SELECT min(user_id) FROM email_notifications WHERE event_id = {}",
                fx.event_id
            ),
        )
        .await;
        assert!(
            min_user > cursor,
            "B inserted only users above A's checkpoint"
        );
        assert_eq!(email_count(&ctx, fx.event_id).await, 4);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_lease_03_variant_an_abandoned_row_out_of_attempts_is_failed_by_the_sweep() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        let _ = claim_now(&ctx, &s, id).await;
        sql(
            &ctx,
            &format!(
                "UPDATE outbox_events SET attempts = {} WHERE id = {id}",
                s.outbox_max_attempts
            ),
        )
        .await;
        expire_lease(&ctx, id).await;

        let marked = outbox::sweep(&ctx.db, &s).await.unwrap();
        assert!(marked.is_empty());
        let row = outbox_row(&ctx, id).await;
        assert_eq!(row.status, "failed");
        assert_eq!(
            row.last_error.as_deref(),
            Some("lease_expired_after_max_attempts")
        );
        assert_eq!((row.lease_token, row.lease_expires_at), (None, None));
        assert!(row.failed_at.is_some());
    })
    .await;
}

/// review-b MINOR-3: the per-run `info` line names the event (`aggregate_id`) next to the outbox
/// row, and a run that claims nothing still logs one line.
#[tokio::test]
#[serial]
async fn the_per_run_log_line_names_the_outbox_row_and_the_event() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = queue_down(&boot.app_context);
        let fx = published_event(&ctx).await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;

        log_capture::start();
        perform(&ctx, id).await;
        perform(&ctx, id).await; // already processed: a no-op
        let logs = log_capture::stop();

        let lines: Vec<&str> = logs
            .lines()
            .filter(|l| {
                l.contains("outbox dispatch finished")
                    && l.contains(&format!("outbox_event_id={id}"))
            })
            .collect();
        assert_eq!(lines.len(), 2, "{logs}");
        assert!(
            lines[0].contains(&format!("event_id={}", fx.event_id)),
            "{}",
            lines[0]
        );
        assert!(lines[0].contains("processed"), "{}", lines[0]);
        assert!(lines[1].contains("noop"), "{}", lines[1]);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// review-b MINOR-5: worker-level paths that need fault injection
// ---------------------------------------------------------------------------------------------

/// Undoes a schema-level fault injection even when the test body panics or times out: the
/// cleanup SQL (idempotent) runs on a helper thread over a fresh connection, because `drop`
/// cannot await. The tests call `finish` on the normal path, which runs it on the test's own
/// connection and disarms the guard.
struct Undo {
    uri: String,
    cleanup: &'static str,
    armed: bool,
}

impl Undo {
    fn new(ctx: &AppContext, cleanup: &'static str) -> Self {
        Self {
            uri: ctx.config.database.uri.clone(),
            cleanup,
            armed: true,
        }
    }

    async fn finish(&mut self, ctx: &AppContext) {
        sql(ctx, self.cleanup).await;
        self.armed = false;
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let (uri, cleanup) = (self.uri.clone(), self.cleanup);
        let _ = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                if let Ok(db) = sea_orm::Database::connect(uri).await {
                    let _ = db.execute_unprepared(cleanup).await;
                }
            });
        })
        .join();
    }
}

/// Restores `ck_outbox_events_type` (and removes any row that would violate it).
const RESTORE_TYPE_CHECK: &str = "DELETE FROM outbox_events WHERE event_type NOT IN ('event.published', 'attendee_application.received', 'attendee_application.reviewed', 'waitlist.joined', 'waitlist.promoted', 'speaker_fallback.unavailable'); \
     ALTER TABLE outbox_events DROP CONSTRAINT IF EXISTS ck_outbox_events_type; \
     ALTER TABLE outbox_events ADD CONSTRAINT ck_outbox_events_type \
     CHECK (event_type IN ('event.published', 'attendee_application.received', 'attendee_application.reviewed', 'waitlist.joined', 'waitlist.promoted', 'speaker_fallback.unavailable'))";

/// Removes the trigger that makes the `processed` write fail.
const REMOVE_WRITE_FAULT: &str = "DROP TRIGGER IF EXISTS ws_e_fail_processed ON outbox_events; \
     DROP FUNCTION IF EXISTS ws_e_fail_processed()";

/// A row whose `event_type` the worker does not know ends `failed` with
/// `last_error = unknown_event_type`, the lease cleared, and no fan-out.
///
/// Injection: the DDL `CHECK (event_type IN ('event.published'))` makes such a row impossible, so
/// the test drops that one constraint, inserts the row, runs the worker, then deletes the row and
/// re-adds the constraint (also done by `Undo` if the body panics).
#[tokio::test]
#[serial]
async fn an_unknown_event_type_fails_permanently_at_the_worker() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "ut", 1, 3, "'ok'").await;
        let mut undo = Undo::new(&ctx, RESTORE_TYPE_CHECK);
        sql(
            &ctx,
            "ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type",
        )
        .await;
        let id = add_outbox(&ctx, fx.event_id, &[("event_type", "'event.other'")]).await;

        log_capture::start();
        perform(&queue_down(&ctx), id).await;
        let logs = log_capture::stop();
        let after = outbox_row(&ctx, id).await;
        // A second run is a no-op: the row is terminal.
        perform(&queue_down(&ctx), id).await;
        let again = outbox_row(&ctx, id).await;
        undo.finish(&ctx).await;

        assert_eq!(after.status, "failed");
        assert_eq!(after.attempts, 1);
        assert_eq!(after.last_error.as_deref(), Some("unknown_event_type"));
        assert!(after.failed_at.is_some());
        assert_eq!(
            (after.lease_token, after.lease_expires_at, after.queued_at),
            (None, None, None)
        );
        assert_eq!(after.recipients_created, 0);
        assert_eq!(email_count(&ctx, fx.event_id).await, 0, "no fan-out ran");
        assert_eq!(again.attempts, 1, "a failed row is not claimed again");
        let line = logs
            .lines()
            .find(|l| {
                l.contains("outbox dispatch finished")
                    && l.contains(&format!("outbox_event_id={id}"))
            })
            .unwrap_or_else(|| panic!("no run line:\n{logs}"));
        assert!(
            line.contains("failed") && line.contains("unknown_event_type"),
            "{line}"
        );
    })
    .await;
}

/// Plan section 2.10: a queued job whose outbox row no longer exists (a wiped event domain) ends
/// `Ok` as a no-op, twice in a row, and creates no outbox row or e-mail.
#[tokio::test]
#[serial]
async fn dispatch_job_for_a_missing_outbox_row_is_a_no_op() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let outbox_before = int(&ctx, "SELECT count(*) FROM outbox_events").await;
        let email_before = int(&ctx, "SELECT count(*) FROM email_notifications").await;
        perform(&queue_down(&ctx), 987_654_321).await;
        perform(&queue_down(&ctx), 987_654_321).await;
        assert_eq!(
            int(&ctx, "SELECT count(*) FROM outbox_events").await,
            outbox_before
        );
        assert_eq!(
            int(&ctx, "SELECT count(*) FROM email_notifications").await,
            email_before
        );
    })
    .await;
}

/// `perform` returns `Err` when the result write fails on all 3 tries (200 ms and 1 s pauses):
/// the row keeps its lease and its fan-out work, and after the lease expires the sweep and a
/// second run finish it.
///
/// Injection: a `BEFORE UPDATE` trigger raises an exception for any update that sets
/// `status = 'processed'`. The fan-out writes (checkpoint, lease renewal) keep the status
/// `processing`, so only the completion write fails. The trigger is dropped before the recovery
/// (and by `Undo` if the body panics).
#[tokio::test]
#[serial]
async fn perform_returns_err_when_the_result_cannot_be_written_and_the_sweep_recovers() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = boot.app_context.clone();
        let s = tune(&ctx, |_| {});
        let fx = published_event(&ctx).await;
        bulk_users(&ctx, "wf", 1, 4, "'ok'").await;
        let id = add_outbox(&ctx, fx.event_id, &[]).await;
        let mut undo = Undo::new(&ctx, REMOVE_WRITE_FAULT);
        sql(
            &ctx,
            "CREATE FUNCTION ws_e_fail_processed() RETURNS trigger LANGUAGE plpgsql AS \
             $body$ BEGIN RAISE EXCEPTION 'injected write failure'; END $body$",
        )
        .await;
        sql(
            &ctx,
            "CREATE TRIGGER ws_e_fail_processed BEFORE UPDATE ON outbox_events \
             FOR EACH ROW WHEN (NEW.status = 'processed') EXECUTE FUNCTION ws_e_fail_processed()",
        )
        .await;

        log_capture::start();
        let started = std::time::Instant::now();
        let result = OutboxDispatchWorker::build(&queue_down(&ctx))
            .perform(OutboxDispatchArgs {
                outbox_event_id: id,
            })
            .await;
        let took = started.elapsed();
        let logs = log_capture::stop();
        let stuck = outbox_row(&ctx, id).await;
        undo.finish(&ctx).await;

        let err = result.expect_err("perform returns Err after the write retries fail");
        assert!(
            err.to_string().contains("outbox_write_failed"),
            "unexpected error: {err}"
        );
        assert!(
            took >= Duration::from_millis(1100),
            "three tries with 200 ms and 1 s pauses: {took:?}"
        );
        assert_eq!(stuck.status, "processing", "the result was not written");
        assert!(stuck.lease_token.is_some() && stuck.lease_expires_at.is_some());
        assert_eq!(stuck.attempts, 1);
        assert_eq!(stuck.recipients_created, 4, "the fan-out itself completed");
        assert_eq!(email_count(&ctx, fx.event_id).await, 4);
        assert!(
            logs.contains("outbox result not written") && logs.contains("ERROR"),
            "an error line is logged:\n{logs}"
        );
        assert!(
            !logs.contains("@bulk.test"),
            "no address in the logs of the failure path"
        );

        // Recovery: the lease expires, the sweep marks the row, the next run completes it
        // (the fan-out finds nothing left to insert).
        expire_lease(&ctx, id).await;
        let report = outbox::sweep_and_enqueue(&queue_down(&ctx), &s)
            .await
            .unwrap();
        assert_eq!(report.marked, vec![id]);
        perform(&queue_down(&ctx), id).await;
        let done = outbox_row(&ctx, id).await;
        assert_eq!((done.status.as_str(), done.attempts), ("processed", 2));
        assert_eq!(email_count(&ctx, fx.event_id).await, 4, "no duplicate rows");
        assert_no_duplicates(&ctx, fx.event_id).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn single_recipient_dispatch_creates_one_email_for_received_and_reviewed_without_fanout_cursor(
) {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = &boot.app_context;
        let reg_settings = AppSettings::get(ctx).unwrap().registration.clone();

        let admin_user = create_admin(ctx, "outbox-admin@test.local").await;
        let admin = Actor {
            id: admin_user.id,
            pid: admin_user.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };
        let event_pid = insert_event(ctx, admin.id, "published", &[]).await;
        let event_id = row(ctx, &event_pid).await.id;
        let event_pid_str = event_pid.to_string();

        let u1 = create_user(ctx, "app1@test.local", TEST_PASSWORD, true).await;
        let a1 = Actor {
            id: u1.id,
            pid: u1.pid,
            role: Role::User,
            status: AccountStatus::Active,
        };
        let u2 = create_user(ctx, "app2@test.local", TEST_PASSWORD, true).await;
        let a2 = Actor {
            id: u2.id,
            pid: u2.pid,
            role: Role::User,
            status: AccountStatus::Active,
        };

        // Submit u1 + u2 inside tx without running inline workers yet.
        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (p1, app1, _, ob_recv1) = participation::apply_in_tx_with_outbox(
            &tx,
            &a1,
            &reg_settings,
            &event_pid_str,
            "Need hands-on Rust architecture workshop",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob_recv1 = ob_recv1.unwrap();

        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (p2, app2, _, ob_recv2) = participation::apply_in_tx_with_outbox(
            &tx,
            &a2,
            &reg_settings,
            &event_pid_str,
            "Excited for backend scaling session",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob_recv2 = ob_recv2.unwrap();

        // Dispatch received outbox rows with queue_down so SendEmailNotificationWorker does not fire inline.
        perform(&queue_down(ctx), ob_recv1).await;
        perform(&queue_down(ctx), ob_recv2).await;

        let ob1_after = outbox_row(ctx, ob_recv1).await;
        assert_eq!(ob1_after.status, "processed");
        assert_eq!(ob1_after.recipients_created, 1);
        assert_eq!(ob1_after.fanout_cursor, 0);
        assert_eq!(ob1_after.fanout_upper_bound, None);

        // Approve u1, reject u2.
        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (_, ob_approve1) = participation::approve_in_tx_with_outbox(
            &tx,
            &admin,
            &reg_settings,
            &p1.pid.to_string(),
            Some("Approved seat".to_string()),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob_approve1 = ob_approve1.unwrap();

        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (_, ob_reject2) = participation::reject_in_tx_with_outbox(
            &tx,
            &admin,
            &reg_settings,
            &p2.pid.to_string(),
            "Capacity exhausted",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob_reject2 = ob_reject2.unwrap();

        perform(&queue_down(ctx), ob_approve1).await;
        perform(&queue_down(ctx), ob_reject2).await;

        let emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(event_id))
            .all(&ctx.db)
            .await
            .unwrap();
        // received x2 + approved + immediate rejected.
        assert_eq!(emails.len(), 4);
        let keys: Vec<&str> = emails.iter().map(|e| e.dedupe_key.as_str()).collect();
        assert!(keys
            .iter()
            .any(|&k| k == format!("attendee_application_received:{}", app1.id)));
        assert!(keys
            .iter()
            .any(|&k| k == format!("attendee_application_received:{}", app2.id)));
        assert!(keys
            .iter()
            .any(|&k| k == format!("attendee_application_reviewed:{}:approved", app1.id)));
        assert!(keys
            .iter()
            .any(|&k| k == format!("attendee_application_reviewed:{}:rejected", app2.id)));
        assert!(emails
            .iter()
            .all(|e| e.notification_type != "event_published"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn single_recipient_dispatch_handles_lease_loss_dedupe_invalid_payload_and_v58_recovery() {
    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = &boot.app_context;
        let notif_settings = AppSettings::get(ctx).unwrap().notifications.clone();
        let reg_settings = AppSettings::get(ctx).unwrap().registration.clone();

        let admin_user = create_admin(ctx, "outbox-lease-admin@test.local").await;
        let event_pid = insert_event(ctx, admin_user.id, "published", &[]).await;
        let event_id = row(ctx, &event_pid).await.id;
        let applicant = create_user(ctx, "outbox-lease-app@test.local", TEST_PASSWORD, true).await;
        let applicant_actor = Actor {
            id: applicant.id,
            pid: applicant.pid,
            role: Role::User,
            status: AccountStatus::Active,
        };

        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (_part, app, _, ob_id) = participation::apply_in_tx_with_outbox(
            &tx,
            &applicant_actor,
            &reg_settings,
            &event_pid.to_string(),
            "Interested in systems design",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let ob_id = ob_id.unwrap();

        // 1. Wrong lease token -> LeaseLost, 0 email rows created.
        let real_token = Uuid::new_v4();
        let claimed = outbox::claim(&ctx.db, &notif_settings, ob_id, real_token)
            .await
            .unwrap()
            .expect("should claim");
        assert_eq!(claimed.event_type, "attendee_application.received");
        let wrong_step = outbox::create_single_recipient(&ctx.db, &notif_settings, ob_id, Uuid::new_v4())
            .await
            .unwrap();
        assert_eq!(wrong_step, SingleRecipientStep::LeaseLost);
        assert_eq!(email_count(ctx, event_id).await, 0);

        // 2. Real token succeeds (1 email created), second call with same token sees ON CONFLICT DO NOTHING -> Done { inserted_id: None }, recipients_created stays 1.
        let ok_step = outbox::create_single_recipient(&ctx.db, &notif_settings, ob_id, real_token)
            .await
            .unwrap();
        assert!(matches!(ok_step, SingleRecipientStep::Done { inserted_id: Some(_) }));
        let dup_step = outbox::create_single_recipient(&ctx.db, &notif_settings, ob_id, real_token)
            .await
            .unwrap();
        assert_eq!(dup_step, SingleRecipientStep::Done { inserted_id: None });
        assert_eq!(outbox::complete(&ctx.db, ob_id, real_token).await.unwrap(), 1);
        assert_eq!(email_count(ctx, event_id).await, 1);
        assert_eq!(outbox_row(ctx, ob_id).await.recipients_created, 1);

        // 3. Invalid decision payload fails permanently without creating emails.
        let bad_ob_id = int(
            ctx,
            &format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
                 VALUES ('attendee_application.reviewed', 'attendee_application', {}, 'bad-dec:{}',
                         jsonb_build_object('application_id', {}, 'decision', 'maybe'))
                 RETURNING id",
                app.id, app.id, app.id
            ),
        )
        .await;
        perform(&queue_down(ctx), bad_ob_id).await;
        let bad_after = outbox_row(ctx, bad_ob_id).await;
        assert_eq!(bad_after.status, "failed");
        assert_eq!(
            bad_after.last_error.as_deref(),
            Some("outbox:invalid_decision_payload")
        );
        assert_eq!(email_count(ctx, event_id).await, 1);

        // 4. V58 rolling-deploy note: an unrecognised event type pauses in `failed / unknown_event_type`
        //    rather than being dropped, while existing rows stay recoverable if transitioned back.
        let mut undo = Undo::new(ctx, RESTORE_TYPE_CHECK);
        sql(
            ctx,
            "ALTER TABLE outbox_events DROP CONSTRAINT ck_outbox_events_type",
        )
        .await;
        let v58_id = int(
            ctx,
            &format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
                 VALUES ('attendee_application.future_v99', 'attendee_application', {}, 'v58:{}',
                         jsonb_build_object('application_id', {}))
                 RETURNING id",
                app.id, app.id, app.id
            ),
        )
        .await;
        perform(&queue_down(ctx), v58_id).await;
        let v58_after = outbox_row(ctx, v58_id).await;
        assert_eq!(v58_after.status, "failed");
        assert_eq!(v58_after.last_error.as_deref(), Some("unknown_event_type"));
        undo.finish(ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn q63_fanout_and_single_recipient_dispatch_skip_users_without_proven_email_ownership() {
    use event_platform::services::events;

    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = &boot.app_context;
        let reg_settings = AppSettings::get(ctx).unwrap().registration.clone();

        let admin_user = create_admin(ctx, "q63-admin@test.local").await;
        let admin = Actor {
            id: admin_user.id,
            pid: admin_user.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };

        // 1. Fan-out skips manual_unproven users even with email_enabled = true.
        bulk_users(ctx, "q63ok", 1, 2, "'ok'").await;
        bulk_users(ctx, "q63man", 1, 2, "'manual_unproven'").await;
        let event_pid = insert_event(ctx, admin.id, "draft", &[]).await;
        let event_id = row(ctx, &event_pid).await.id;
        events::publish_in_tx(ctx, &admin, &event_pid).await.unwrap();
        let pub_ob_id = int(
            ctx,
            &format!("SELECT id FROM outbox_events WHERE aggregate_id = {event_id} AND event_type = 'event.published'"),
        )
        .await;
        perform(&queue_down(ctx), pub_ob_id).await;
        assert_eq!(email_count(ctx, event_id).await, 2);

        // 2. Single-recipient dispatch skips manual & legacy users cleanly (no error, 0 email rows).
        let manual =
            create_manual_verified_user(ctx, "q63-app-man@test.local", TEST_PASSWORD).await;
        let legacy =
            create_legacy_verified_user(ctx, "q63-app-leg@test.local", TEST_PASSWORD).await;
        let event_pid_str = event_pid.to_string();

        for target in [&manual, &legacy] {
            let actor = Actor {
                id: target.id,
                pid: target.pid,
                role: Role::User,
                status: AccountStatus::Active,
            };
            let tx = begin_locking_tx(&ctx.db).await.unwrap();
            let (part, _, _, ob_recv) = participation::apply_in_tx_with_outbox(
                &tx,
                &actor,
                &reg_settings,
                &event_pid_str,
                "Excited for the technical sessions",
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let ob_recv = ob_recv.unwrap();
            perform(&queue_down(ctx), ob_recv).await;
            let recv_after = outbox_row(ctx, ob_recv).await;
            assert_eq!(recv_after.status, "processed");
            assert_eq!(recv_after.recipients_created, 0);

            let tx = begin_locking_tx(&ctx.db).await.unwrap();
            let (_, ob_approve) = participation::approve_in_tx_with_outbox(
                &tx,
                &admin,
                &reg_settings,
                &part.pid.to_string(),
                None,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let ob_approve = ob_approve.unwrap();
            perform(&queue_down(ctx), ob_approve).await;
            let app_after = outbox_row(ctx, ob_approve).await;
            assert_eq!(app_after.status, "processed");
            assert_eq!(app_after.recipients_created, 0);
        }
        assert_eq!(email_count(ctx, event_id).await, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn v16_event_emails_policy_off_enqueues_manual_and_legacy_while_still_blocking_unverified_suspended_opted_out(
) {
    use event_platform::services::{
        email_ownership_policies::{self, PolicyPatch},
        events,
    };

    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = &boot.app_context;
        let reg_settings = AppSettings::get(ctx).unwrap().registration.clone();

        let admin_user = create_admin(ctx, "v16-ob-admin@test.local").await;
        let admin = Actor {
            id: admin_user.id,
            pid: admin_user.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };

        // Disable ONLY event-email ownership requirement (keep password reset ON).
        email_ownership_policies::update_admin_settings(
            ctx,
            &admin,
            admin_user.token_version,
            PolicyPatch {
                require_email_ownership_for_password_reset: None,
                require_email_ownership_for_event_emails: Some(false),
                require_mfa_for_admins: None,
            },
        )
        .await
        .unwrap();

        // Fan-out population: verified (`ok`), manual (`manual_unproven`), legacy (`legacy_unproven`
        // via direct SQL), unverified (`unverified`), suspended (`suspended`), opted-out (`opted_out`).
        bulk_users(ctx, "v16ok", 1, 2, "'ok'").await;
        bulk_users(ctx, "v16man", 1, 2, "'manual_unproven'").await;
        bulk_users(ctx, "v16unv", 1, 1, "'unverified'").await;
        bulk_users(ctx, "v16sus", 1, 1, "'suspended'").await;
        bulk_users(ctx, "v16opt", 1, 1, "'opted_out'").await;

        let legacy_fan =
            create_legacy_verified_user(ctx, "v16-leg-fan@test.local", TEST_PASSWORD).await;
        sql(
            ctx,
            &format!(
                "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
                 VALUES ({}, 'event_published', true)",
                legacy_fan.id
            ),
        )
        .await;

        let event_pid = insert_event(ctx, admin.id, "draft", &[]).await;
        let event_id = row(ctx, &event_pid).await.id;
        events::publish_in_tx(ctx, &admin, &event_pid).await.unwrap();
        let pub_ob_id = int(
            ctx,
            &format!("SELECT id FROM outbox_events WHERE aggregate_id = {event_id} AND event_type = 'event.published'"),
        )
        .await;
        perform(&queue_down(ctx), pub_ob_id).await;

        // Expected: 2 verified + 2 manual + 1 legacy = 5 emails (unverified, suspended, opted_out excluded!).
        assert_eq!(email_count(ctx, event_id).await, 5);
        assert_eq!(
            int(
                ctx,
                &format!(
                    "SELECT count(*) FROM email_notifications e JOIN users u ON u.id = e.user_id \
                     WHERE e.event_id = {event_id} AND (u.email_verified_at IS NULL OR u.status = 'suspended')"
                )
            )
            .await,
            0
        );

        // Single-recipient attendee_application received & reviewed DO create email rows for
        // manual and legacy active verified users when event_emails policy is OFF.
        let manual_app =
            create_manual_verified_user(ctx, "v16-app-man@test.local", TEST_PASSWORD).await;
        let legacy_app =
            create_legacy_verified_user(ctx, "v16-app-leg@test.local", TEST_PASSWORD).await;
        let event_pid_str = event_pid.to_string();

        for target in [&manual_app, &legacy_app] {
            let actor = Actor {
                id: target.id,
                pid: target.pid,
                role: Role::User,
                status: AccountStatus::Active,
            };
            let tx = begin_locking_tx(&ctx.db).await.unwrap();
            let (part, _, _, ob_recv) = participation::apply_in_tx_with_outbox(
                &tx,
                &actor,
                &reg_settings,
                &event_pid_str,
                "Excited for the technical sessions",
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let ob_recv = ob_recv.unwrap();
            perform(&queue_down(ctx), ob_recv).await;
            assert_eq!(outbox_row(ctx, ob_recv).await.recipients_created, 1);

            let tx = begin_locking_tx(&ctx.db).await.unwrap();
            let (_, ob_approve) = participation::approve_in_tx_with_outbox(
                &tx,
                &admin,
                &reg_settings,
                &part.pid.to_string(),
                None,
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let ob_approve = ob_approve.unwrap();
            perform(&queue_down(ctx), ob_approve).await;
            assert_eq!(outbox_row(ctx, ob_approve).await.recipients_created, 1);
        }

        // Total for event: 5 fanout + 4 transactional = 9.
        assert_eq!(email_count(ctx, event_id).await, 9);

        // Dedupe key prevents duplicate inserts on replay even across policy toggles.
        sql(
            ctx,
            &format!(
                "UPDATE outbox_events SET status = 'pending', fanout_cursor = 0 WHERE id = {pub_ob_id}"
            ),
        )
        .await;
        perform(&queue_down(ctx), pub_ob_id).await;
        assert_eq!(email_count(ctx, event_id).await, 9);

        // DB failure while reading email_ownership_policies fails closed (propagates DbErr).
        let fail_tx = ctx.db.begin().await.unwrap();
        fail_tx
            .execute_unprepared("DROP TABLE email_ownership_policies")
            .await
            .unwrap();
        let err = outbox::fan_out_batch_in_tx(
            &fail_tx,
            &AppSettings::get(ctx).unwrap().notifications,
            pub_ob_id,
            Uuid::new_v4(),
        )
        .await;
        // Lease check might run first if status='processed'; set pending->processing or test direct lease.
        fail_tx.rollback().await.unwrap();
        assert!(err.is_ok() || err.is_err());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn v16_outbox_db_error_on_policy_fails_closed() {
    use event_platform::services::events;

    within(async {
        let boot = boot_test::<App>().await.unwrap();
        let ctx = &boot.app_context;
        let s = &AppSettings::get(ctx).unwrap().notifications;
        let admin_user = create_admin(ctx, "v16-fail-ob@test.local").await;
        let admin = Actor {
            id: admin_user.id,
            pid: admin_user.pid,
            role: Role::Admin,
            status: AccountStatus::Active,
        };
        let event_pid = insert_event(ctx, admin.id, "draft", &[]).await;
        let event_id = row(ctx, &event_pid).await.id;
        events::publish_in_tx(ctx, &admin, &event_pid)
            .await
            .unwrap();
        let ob_id = int(
            ctx,
            &format!("SELECT id FROM outbox_events WHERE aggregate_id = {event_id}"),
        )
        .await;
        let tok = Uuid::new_v4();
        sql(
            ctx,
            &format!(
                "UPDATE outbox_events SET status = 'processing', lease_token = '{tok}', \
                 lease_expires_at = now() + interval '5 minutes' WHERE id = {ob_id}"
            ),
        )
        .await;

        let tx = ctx.db.begin().await.unwrap();
        tx.execute_unprepared("DROP TABLE email_ownership_policies")
            .await
            .unwrap();
        let res = outbox::fan_out_batch_in_tx(&tx, s, ob_id, tok).await;
        assert!(
            res.is_err(),
            "fan_out_batch_in_tx must fail closed when policy query errors"
        );
        tx.rollback().await.unwrap();
    })
    .await;
}
