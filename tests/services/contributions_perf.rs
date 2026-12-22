//! Performance budgets of the contribution reads and the backfill batch (ADR-056, FEAT-004;
//! design 2.3 and 6): 5,000 members and 200,000 ledger rows.
//!
//! - the ranking statement (board page, and the contribution page's standing) under 150 ms p95;
//! - the member breakdown, trend and latest-badge statements under 50 ms p95;
//! - a 50-event backfill apply batch holds the ledger lock under 500 ms.
//!
//! Ignored by default: `cargo test --test mod -- --ignored services::contributions_perf
//! --nocapture` prints the timings and the `EXPLAIN (ANALYZE)` of the ranking statement.

use std::time::{Duration, Instant};

use event_platform::{
    app::App,
    models::contribution_backfill_runs::{Model as RunModel, RunMode, RunScope, TriggeredBy},
    services::{
        begin_locking_tx,
        contributions::{
            profile::{BREAKDOWN_SQL, LATEST_BADGE_SQL, TREND_SQL},
            ranking::{self, month_start, Period},
        },
    },
    tasks::contributions_backfill::apply_events_in_tx,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serial_test::serial;

use super::contributions_reconcile::{completed_event, exec, member, scalar_i64};
use crate::support::create_admin;

const MEMBERS: i64 = 5_000;
const ROWS_PER_MEMBER: i64 = 40;
const RUNS: usize = 20;

fn p95(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    let index = (samples.len() * 95).div_ceil(100).saturating_sub(1);
    samples[index]
}

async fn seed(ctx: &AppContext) -> i64 {
    let template = member(ctx, "lb-perf-template@example.test").await;
    exec(
        ctx,
        "INSERT INTO users
         SELECT (jsonb_populate_record(NULL::users, to_jsonb(t) || jsonb_build_object(
                   'id', nextval(pg_get_serial_sequence('users', 'id')),
                   'pid', gen_random_uuid(),
                   'email', 'lb-perf-' || g || '@example.test',
                   'api_key', gen_random_uuid()::text,
                   'name', 'Perf member ' || g))).*
           FROM users t, generate_series(1, $2::int - 1) g
          WHERE t.id = $1",
        vec![template.id.into(), i32::try_from(MEMBERS).unwrap().into()],
    )
    .await;
    exec(
        ctx,
        "UPDATE users SET public_profile_enabled = TRUE WHERE email LIKE 'lb-perf-%'",
        vec![],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at, updated_at)
         SELECT id, (id % 10) <> 0, now(), now() FROM users WHERE email LIKE 'lb-perf-%'",
        vec![],
    )
    .await;
    // 40 rows per member over three years: awards on 200 events, some adjustments.
    exec(
        ctx,
        "INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, event_pid, event_title_snapshot,
            contributed_at, origin, revision)
         SELECT u.id,
                CASE WHEN g % 13 = 0 THEN 'adjustment' ELSE 'award' END,
                CASE WHEN g % 13 = 0 THEN 'adjustment' ELSE 'event_attendance' END,
                CASE WHEN g % 13 = 0 THEN -3 ELSE 1 + ((u.id * 7 + g) % 50)::int END,
                CASE WHEN g % 13 = 0 THEN NULL
                     ELSE ('00000000-0000-4000-8000-' || lpad(((u.id + g) % 200)::text, 12, '0'))::uuid END,
                CASE WHEN g % 13 = 0 THEN NULL ELSE 'Perf event' END,
                timestamptz '2024-01-01 00:00:00+07' + ((u.id * 37 + g * 101) % 1080) * interval '1 day',
                'system',
                1 + (row_number() OVER ()) / 1000
           FROM users u, generate_series(1, $1::int) g
          WHERE u.email LIKE 'lb-perf-%'",
        vec![i32::try_from(ROWS_PER_MEMBER).unwrap().into()],
    )
    .await;
    exec(
        ctx,
        "UPDATE contribution_ledger_state
            SET revision = (SELECT max(revision) FROM contribution_entries),
                public_revision = (SELECT max(revision) FROM contribution_entries)
          WHERE id = 1",
        vec![],
    )
    .await;
    // Steady state, as autovacuum leaves a production table: hint bits and the visibility map
    // set, statistics current. Measuring right after a 200,000-row insert instead times the first
    // readers setting hint bits and heap fetches of index-only scans, and races autovacuum.
    ctx.db
        .execute_unprepared(
            "VACUUM (ANALYZE) contribution_entries, users, member_leaderboard_settings",
        )
        .await
        .unwrap();
    scalar_i64(
        ctx,
        "SELECT revision FROM contribution_ledger_state",
        vec![],
    )
    .await
}

async fn time_ranking(
    ctx: &AppContext,
    period: Period,
    revision: i64,
    viewer: Option<i64>,
    offset: i64,
    limit: i64,
) -> Duration {
    let mut samples = Vec::with_capacity(RUNS);
    // One discarded warm-up run per group (connection statement cache, buffers).
    for run in 0..=RUNS {
        // The endpoints rank inside the public read transaction, with its planner settings.
        let started = Instant::now();
        let tx = ranking::begin_public_read(&ctx.db).await.unwrap();
        let r = ranking::rank(&tx, period, revision, viewer, offset, limit)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        if run > 0 {
            samples.push(started.elapsed());
        }
        assert!(r.ranked_members > 0);
    }
    p95(samples)
}

async fn time_statement(ctx: &AppContext, sql: &str, values: Vec<Value>) -> Duration {
    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        ctx.db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                sql,
                values.clone(),
            ))
            .await
            .unwrap();
        samples.push(started.elapsed());
    }
    p95(samples)
}

#[tokio::test]
#[serial]
#[ignore = "performance budget run: 5,000 members and 200,000 rows"]
async fn contribution_reads_and_batches_stay_within_their_budgets() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let seeded = Instant::now();
    let revision = seed(ctx).await;
    let rows = scalar_i64(
        ctx,
        "SELECT COUNT(*)::bigint FROM contribution_entries",
        vec![],
    )
    .await;
    assert_eq!(rows, MEMBERS * ROWS_PER_MEMBER);
    println!(
        "seeded {rows} rows for {MEMBERS} members in {:?}",
        seeded.elapsed()
    );
    let viewer = scalar_i64(
        ctx,
        "SELECT id FROM users WHERE email = 'lb-perf-2500@example.test'",
        vec![],
    )
    .await;

    // Group 1: the ranking statement (150 ms p95).
    let board_all = time_ranking(ctx, Period::All, revision, Some(viewer), 0, 25).await;
    let board_page_40 = time_ranking(ctx, Period::All, revision, None, 975, 25).await;
    let board_year = time_ranking(ctx, Period::Year(2025), revision, Some(viewer), 0, 25).await;
    let board_month = time_ranking(ctx, Period::Month(2025, 6), revision, None, 0, 25).await;
    let standing = time_ranking(ctx, Period::All, revision, Some(viewer), 0, 0).await;
    println!(
        "ranking p95: all-time page 1 {board_all:?}, all-time page 40 {board_page_40:?}, year {board_year:?}, month {board_month:?}, contribution-page standing {standing:?}"
    );

    // Group 2: the member statements (50 ms p95).
    let breakdown = time_statement(ctx, BREAKDOWN_SQL, vec![viewer.into()]).await;
    let window_start = month_start(2025, 1);
    let trend = time_statement(ctx, TREND_SQL, vec![viewer.into(), window_start.into()]).await;
    let badge = time_statement(ctx, LATEST_BADGE_SQL, vec![viewer.into()]).await;
    println!("member p95: breakdown {breakdown:?}, trend {trend:?}, latest badge {badge:?}");

    let (from, to) = Period::All.bounds();
    let tx = ranking::begin_public_read(&ctx.db).await.unwrap();
    let explain = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("EXPLAIN (ANALYZE, BUFFERS) {}", ranking::ranking_sql()),
            [
                from.into(),
                to.into(),
                revision.into(),
                Some(viewer).into(),
                0i64.into(),
                25i64.into(),
            ],
        ))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    println!("EXPLAIN (ANALYZE, BUFFERS) ranking statement, all time:");
    for row in explain {
        let line: String = row.try_get_by_index(0).unwrap();
        println!("  {line}");
    }

    // Group 3: a 50-event backfill apply batch, 20 attendees each (1,000 awards).
    let admin = create_admin(ctx, "lb-perf-admin@example.test").await;
    let mut event_ids = Vec::new();
    for _ in 0..50 {
        event_ids.push(completed_event(ctx, admin.id).await.0);
    }
    exec(
        ctx,
        "INSERT INTO event_participations
           (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at)
         SELECT gen_random_uuid(), e.id, u.id, 'attendee', 'registered', now(), now(), now()
           FROM unnest($1::bigint[]) e(id)
          CROSS JOIN (SELECT id FROM users WHERE email LIKE 'lb-perf-%' ORDER BY id LIMIT 20) u",
        vec![Value::from(event_ids.clone())],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO event_tickets (pid, participation_id, ticket_code)
         SELECT gen_random_uuid(), p.id, upper(substr(md5(random()::text || p.id::text), 1, 20))
           FROM event_participations p WHERE p.event_id = ANY($1::bigint[])",
        vec![Value::from(event_ids.clone())],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method)
         SELECT gen_random_uuid(), t.id, p.event_id, p.user_id, $2, now() - interval '150 minutes', 'qr'
           FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id
          WHERE p.event_id = ANY($1::bigint[])",
        vec![Value::from(event_ids.clone()), admin.id.into()],
    )
    .await;
    let run = RunModel::start_run(
        &ctx.db,
        RunMode::Apply,
        RunScope::All,
        TriggeredBy::Cli,
        false,
    )
    .await
    .unwrap()
    .run;
    let mut holds = Vec::new();
    for attempt in 0..2 {
        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        let (outcome, locked_at) = apply_events_in_tx(&tx, run.id, &event_ids).await.unwrap();
        tx.commit().await.unwrap();
        let held = locked_at.elapsed();
        println!(
            "backfill batch {attempt}: 50 events, {} rows written, ledger lock held {held:?}",
            outcome.changes.rows_written
        );
        if attempt == 0 {
            assert_eq!(outcome.changes.rows_written, 1_000);
        } else {
            assert_eq!(outcome.changes.rows_written, 0, "a rerun writes nothing");
        }
        holds.push(held);
    }

    let budget_ranking = Duration::from_millis(150);
    for (name, t) in [
        ("all-time page 1", board_all),
        ("all-time page 40", board_page_40),
        ("year", board_year),
        ("month", board_month),
        ("standing", standing),
    ] {
        assert!(t < budget_ranking, "ranking {name} p95 {t:?} >= 150 ms");
    }
    let budget_member = Duration::from_millis(50);
    for (name, t) in [
        ("breakdown", breakdown),
        ("trend", trend),
        ("latest badge", badge),
    ] {
        assert!(t < budget_member, "{name} p95 {t:?} >= 50 ms");
    }
    for held in holds {
        assert!(
            held < Duration::from_millis(500),
            "ledger lock held {held:?} >= 500 ms"
        );
    }
}
