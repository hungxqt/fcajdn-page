//! PostgreSQL-coordinated SMTP `RateLimiter` integration tests (`ADR-009` / `Q16`).

use std::time::{Duration, Instant};

use event_platform::{
    app::App, models::smtp_rate_limits::Model as SmtpRateLimit, services::rate_limiter::RateLimiter,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serial_test::serial;

async fn read_tokens(db: &sea_orm::DatabaseConnection) -> Option<f64> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT tokens FROM smtp_rate_limits WHERE id = 1",
        ))
        .await
        .unwrap();
    row.map(|r| r.try_get("", "tokens").unwrap())
}

#[tokio::test]
#[serial]
async fn single_limiter_enforces_rate_across_calls() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    SmtpRateLimit::reset_singleton(db, 1.0).await.unwrap();

    let limiter = RateLimiter::new(25, 1); // 40 ms per token after the initial 1.0 permit
    let start = Instant::now();
    for _ in 0..16 {
        assert!(limiter
            .acquire_within(db, Duration::from_secs(5))
            .await
            .unwrap());
    }
    let elapsed = start.elapsed();
    // 1 free + 15 * 40 ms = 600 ms ideal.
    assert!(
        elapsed >= Duration::from_millis(500),
        "too fast: {elapsed:?}"
    );
    assert!(elapsed <= Duration::from_secs(5), "too slow: {elapsed:?}");
}

#[tokio::test]
#[serial]
async fn two_separate_limiter_instances_share_single_db_budget() {
    let boot = boot_test::<App>().await.unwrap();
    let db = boot.app_context.db.clone();
    SmtpRateLimit::reset_singleton(&db, 1.0).await.unwrap();

    let replica_a = RateLimiter::new(20, 1); // 50 ms spacing globally
    let replica_b = RateLimiter::new(20, 1);

    let start = Instant::now();
    let db_a = db.clone();
    let db_b = db.clone();
    let task_a = tokio::spawn(async move {
        let mut count = 0;
        for _ in 0..8 {
            if replica_a
                .acquire_within(&db_a, Duration::from_secs(5))
                .await
                .unwrap()
            {
                count += 1;
            }
        }
        count
    });
    let task_b = tokio::spawn(async move {
        let mut count = 0;
        for _ in 0..8 {
            if replica_b
                .acquire_within(&db_b, Duration::from_secs(5))
                .await
                .unwrap()
            {
                count += 1;
            }
        }
        count
    });

    assert_eq!(task_a.await.unwrap() + task_b.await.unwrap(), 16);
    let elapsed = start.elapsed();
    // Global budget: 16 permits at 20/s (1 free + 15 * 50 ms) = ~750 ms ideal.
    // Two independent in-process buckets would have finished in ~350 ms (2x rate!).
    assert!(
        elapsed >= Duration::from_millis(650),
        "two RateLimiter instances bypassed shared DB rate budget: {elapsed:?}"
    );
    assert!(elapsed <= Duration::from_secs(5), "too slow: {elapsed:?}");
}

#[tokio::test]
#[serial]
async fn smtp_burst_grants_up_to_burst_immediate_permits() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    SmtpRateLimit::reset_singleton(db, 3.0).await.unwrap();

    let limiter = RateLimiter::new(1, 3);
    assert!(limiter.acquire_within(db, Duration::ZERO).await.unwrap());
    assert!(limiter.acquire_within(db, Duration::ZERO).await.unwrap());
    assert!(limiter.acquire_within(db, Duration::ZERO).await.unwrap());
    // Burst exhausted: next immediate call refuses.
    assert!(!limiter.acquire_within(db, Duration::ZERO).await.unwrap());
}

#[tokio::test]
#[serial]
async fn refusal_when_wait_exceeds_max_wait_consumes_zero_tokens() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    SmtpRateLimit::reset_singleton(db, 1.0).await.unwrap();

    let limiter = RateLimiter::new(1, 1);
    let first = Instant::now();
    assert!(limiter.acquire_within(db, Duration::ZERO).await.unwrap());

    // Refusals return immediately without sleeping out max_wait or reserving negative balance.
    let refuse_start = Instant::now();
    for _ in 0..5 {
        assert!(!limiter
            .acquire_within(db, Duration::from_millis(50))
            .await
            .unwrap());
    }
    assert!(
        refuse_start.elapsed() < Duration::from_millis(500),
        "refusals must not sleep: {:?}",
        refuse_start.elapsed()
    );
    let tokens_after_refusals = read_tokens(db).await.expect("row");
    assert!(
        tokens_after_refusals >= -0.2,
        "refusals reserved tokens into debt: {tokens_after_refusals}"
    );

    // Waiting for the 1s refill lets a caller acquire once cleanly.
    assert!(limiter
        .acquire_within(db, Duration::from_millis(1500))
        .await
        .unwrap());
    let since_first = first.elapsed();
    assert!(since_first >= Duration::from_millis(850), "{since_first:?}");
    assert!(since_first < Duration::from_millis(1950), "{since_first:?}");
}

#[tokio::test]
#[serial]
async fn self_heals_if_singleton_row_is_deleted_and_enforces_checks() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;

    db.execute_unprepared("DELETE FROM smtp_rate_limits")
        .await
        .unwrap();
    assert!(read_tokens(db).await.is_none());

    let limiter = RateLimiter::new(5, 2);
    assert!(limiter.acquire_within(db, Duration::ZERO).await.unwrap());
    let tokens = read_tokens(db).await.expect("singleton recreated");
    assert!(
        (tokens - 1.0).abs() < 1e-6,
        "expected burst-1=1.0, got {tokens}"
    );

    // CHECK constraints guard singleton id = 1 and finite tokens.
    let bad_id = db
        .execute_unprepared("INSERT INTO smtp_rate_limits (id, tokens) VALUES (2, 1.0)")
        .await;
    assert!(
        bad_id.is_err(),
        "ck_smtp_rate_limits_singleton must reject id=2"
    );

    for non_finite in ["'NaN'::double precision", "'Infinity'::double precision"] {
        let res = db
            .execute_unprepared(&format!(
                "UPDATE smtp_rate_limits SET tokens = {non_finite} WHERE id = 1"
            ))
            .await;
        assert!(
            res.is_err(),
            "ck_smtp_rate_limits_tokens_finite must reject {non_finite}"
        );
    }

    SmtpRateLimit::reset_singleton(db, 1.0).await.unwrap();
    let reset_tokens = read_tokens(db).await.expect("singleton");
    assert!((reset_tokens - 1.0).abs() < 1e-6);
}
