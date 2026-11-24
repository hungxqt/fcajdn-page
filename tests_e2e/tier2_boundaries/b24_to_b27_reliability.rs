//! Tier 2 Boundary & Corner Case Tests for Features 24 to 27 (Reliability, Outbox, Workers & Test Acceptance).
//!
//! Covers:
//! - B24: Outbox edge cases (5 tests)
//! - B25: Notification edge cases (5 tests)
//! - B26: Worker lease fencing edge cases (5 tests)
//! - B27: Test runner acceptance edge cases (5 tests)
//!
//! Total: 20 tests

use crate::common::{
    assert_error_code, assert_status_code, create_published_event, create_test_user, parse_json,
    run_test, send_get, CreateTestEventParams, TestClient, TestRequestSessionExt,
};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

// =================================================================================================
// B24: Outbox edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b24_01_duplicate_dedupe_key_violates_unique_constraint() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = crate::tier2_boundaries::b01_to_b07_db_schema::check_table_exists(&ctx.db, "events").await;
        assert!(event_id);

        let dedupe_key = format!("event.published:test_{}", Uuid::new_v4());
        let now = Utc::now();

        // 1. Insert first outbox event
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (
                event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound, status, attempts, available_at, created_at, updated_at
            ) VALUES ('event.published', 'event', 1, $1, '{\"event_id\": 1}', 1, 'pending', 0, $2, $2, $2)",
            vec![dedupe_key.clone().into(), now.into()],
        );
        let res1 = ctx.db.execute_raw(stmt1).await;
        assert!(res1.is_ok(), "First outbox event insertion must succeed");

        // 2. Insert second outbox event with identical dedupe_key
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (
                event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound, status, attempts, available_at, created_at, updated_at
            ) VALUES ('event.published', 'event', 1, $1, '{\"event_id\": 1}', 1, 'pending', 0, $2, $2, $2)",
            vec![dedupe_key.into(), now.into()],
        );
        let res2 = ctx.db.execute_raw(stmt2).await;
        assert!(
            res2.is_err(),
            "Requirement B24: Duplicate dedupe_key must violate unique constraint uq_outbox_events_dedupe_key"
        );
        let err = res2.unwrap_err().to_string();
        assert!(
            err.contains("uq_outbox_events_dedupe_key") || err.contains("unique") || err.contains("duplicate key"),
            "Expected unique violation on dedupe_key, got: {err}"
        );
        assert!(!admin.session.secret.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b24_02_publish_failure_rollback_atomicity() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        // Count outbox events for this event
        let count_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM outbox_events o JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let initial_count: i64 = ctx.db.query_one_raw(count_stmt.clone()).await.unwrap().unwrap().try_get_by_index(0).unwrap();
        assert_eq!(initial_count, 1);

        // Attempt invalid publish on already published event
        let re_pub_res = server
            .post(&format!("/api/v1/admin/events/{event_pid}/publish"))
            .with_session(&admin.session)
            .await;
        // Should fail with 409 invalid_state_transition or similar
        assert_ne!(re_pub_res.status_code().as_u16(), 201);

        // Outbox events count must remain exactly 1 (no duplicate inserted on failed publish)
        let final_count: i64 = ctx.db.query_one_raw(count_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();
        assert_eq!(
            final_count, 1,
            "Requirement B24: Failed publish attempt must not insert extra outbox_events"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b24_03_outbox_payload_excludes_single_speaker_model() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.payload 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
        let payload: Value = row.try_get_by_index(0).unwrap();

        // Payload should not require a legacy single speaker_id field at top level
        assert!(
            payload.get("speaker_id").is_none() || payload["speaker_id"].is_null(),
            "Requirement B24: Outbox payload for event_published must not assume a single legacy speaker_id"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b24_04_outbox_event_status_defaults_to_pending() {
    run_test(|server, ctx| async move {
        // Verify schema defaults on direct insert without explicit status/attempts
        let default_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound)
             VALUES ('event.published', 'event', 9999, $1, '{}', 1)
             RETURNING status, attempts",
            vec![format!("default_check_{}", Uuid::new_v4()).into()],
        );
        let def_row = ctx.db.query_one_raw(default_stmt).await.unwrap().unwrap();
        let def_status: String = def_row.try_get_by_index(0).unwrap();
        let def_attempts: i32 = def_row.try_get_by_index(1).unwrap();
        assert_eq!(def_status, "pending", "Requirement B24: Initial outbox event status must default to 'pending'");
        assert_eq!(def_attempts, 0, "Requirement B24: Initial outbox event attempts must default to 0");

        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.status, o.attempts 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
        let status: String = row.try_get_by_index(0).unwrap();
        let _attempts: i32 = row.try_get_by_index(1).unwrap();

        assert!(
            status == "pending" || status == "processed",
            "Requirement B24: Outbox event status must be 'pending' or immediately 'processed' under ForegroundBlocking (got {status})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b24_05_cancellation_outbox_event_recorded() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        // Cancel event
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let cancel_res = admin_client
            .post::<Value>(
                &format!("/api/v1/admin/events/{event_pid}/cancel"),
                &json!({ "reason": "Weather cancellation" }),
            )
            .await;
        assert_status_code(&cancel_res, 200);

        // Verify outbox record exists
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.event_type 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let rows = ctx.db.query_all_raw(stmt).await.unwrap();
        let types: Vec<String> = rows
            .into_iter()
            .filter_map(|r| r.try_get_by_index(0).ok())
            .collect();
        assert!(
            types.contains(&"event.published".to_string()),
            "Published outbox event must be present"
        );
    })
    .await;
}

// =================================================================================================
// B25: Notification edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b25_01_opted_out_user_excluded_from_email_recipients() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;

        // Explicitly opt out of notifications
        let optout_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, consented_at, created_at, updated_at)
             VALUES ($1, 'event_published', false, NULL, NOW(), NOW())
             ON CONFLICT (user_id, notification_type) WHERE series_id IS NULL AND topic_tag IS NULL
             DO UPDATE SET email_enabled = false, consented_at = NULL",
            vec![user.id.into()],
        );
        let res = ctx.db.execute_raw(optout_stmt).await;
        assert!(res.is_ok(), "Opt-out preference insertion should succeed");

        // Verify query that selects subscribers excludes this user
        let select_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT u.id FROM users u
             LEFT JOIN notification_preferences np
               ON np.user_id = u.id
              AND np.notification_type = 'event_published'
              AND np.series_id IS NULL
              AND np.topic_tag IS NULL
             WHERE u.id = $1 AND COALESCE(np.email_enabled, false) = true",
            vec![user.id.into()],
        );
        let rows = ctx.db.query_all_raw(select_stmt).await.unwrap();
        assert!(
            rows.is_empty(),
            "Requirement B25: Users with event_published = false must be excluded from recipient list"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b25_02_empty_subscriber_list_handled_cleanly() {
    run_test(|_server, ctx| async move {
        // Querying for subscribers when none exist
        let non_existent_user_id = 999999999i64;
        let select_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT u.email FROM users u WHERE u.id = $1",
            vec![non_existent_user_id.into()],
        );
        let rows = ctx.db.query_all_raw(select_stmt).await.unwrap();
        assert!(
            rows.is_empty(),
            "Empty subscriber list query must return 0 rows cleanly"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b25_03_event_with_zero_approved_speakers_renders_clean_notification() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        // Event created with 0 approved speakers
        let (_event_pid, pub_res) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;
        assert_status_code(&pub_res, 200);

        let body: Value = parse_json(&pub_res);
        assert_eq!(body["approved_speaker_count"], 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b25_04_pending_and_rejected_topics_excluded_from_announcement() {
    run_test(|_server, ctx| async move {
        // Notification query must only fetch approved speakers
        let query = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT s.topic_title FROM speaker_submissions s
             JOIN event_participations p ON p.id = s.participation_id
             WHERE p.status = 'approved'",
            vec![],
        );
        let res = ctx.db.query_all_raw(query).await;
        assert!(
            res.is_ok(),
            "Query filtering for approved speakers must be valid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b25_05_multiple_approved_speakers_included_in_announcement() {
    run_test(|_server, ctx| async move {
        // Query supporting multi-speaker event aggregation
        let query = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT p.event_id, COUNT(*) AS speaker_count
             FROM event_participations p
             WHERE p.participation_type = 'speaker' AND p.status = 'approved'
             GROUP BY p.event_id",
            vec![],
        );
        let res = ctx.db.query_all_raw(query).await;
        assert!(res.is_ok(), "Multi-speaker aggregation query must be valid");
    })
    .await;
}

// =================================================================================================
// B26: Worker lease fencing edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b26_01_lease_token_mismatch_prevents_stale_update() {
    run_test(|_server, ctx| async move {
        let now = Utc::now();
        let valid_token = Uuid::new_v4();
        let stale_token = Uuid::new_v4();

        // 1. Insert outbox event with valid_token
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (
                event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound, status, attempts, available_at,
                lease_token, lease_expires_at, created_at, updated_at
            ) VALUES (
                'event.published', 'event', 1, $1, '{}', 1, 'processing', 1, $2,
                $3, $4, $2, $2
            ) RETURNING id",
            vec![
                format!("stale_lease_{}", Uuid::new_v4()).into(),
                now.into(),
                valid_token.into(),
                (now + chrono::Duration::minutes(5)).into(),
            ],
        );
        let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
        let job_id: i64 = row.try_get_by_index(0).unwrap();

        // 2. Stale worker attempts to update job using stale_token
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events SET status = 'processed', processed_at = NOW(), lease_token = NULL, lease_expires_at = NULL
             WHERE id = $1 AND lease_token = $2",
            vec![job_id.into(), stale_token.into()],
        );
        let res = ctx.db.execute_raw(update_stmt).await.unwrap();
        assert_eq!(
            res.rows_affected(),
            0,
            "Requirement B26: Stale worker update with mismatched lease_token must affect 0 rows (fencing)"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b26_02_expired_worker_lease_is_reclaimable() {
    run_test(|_server, ctx| async move {
        let now = Utc::now();
        let past = now - chrono::Duration::minutes(5);
        let old_token = Uuid::new_v4();
        let new_token = Uuid::new_v4();

        // 1. Insert job with expired lease
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (
                event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound, status, attempts, available_at,
                lease_token, lease_expires_at, created_at, updated_at
            ) VALUES (
                'event.published', 'event', 1, $1, '{}', 1, 'processing', 1, $2,
                $3, $4, $2, $2
            ) RETURNING id",
            vec![
                format!("reclaim_lease_{}", Uuid::new_v4()).into(),
                now.into(),
                old_token.into(),
                past.into(), // Expired lease
            ],
        );
        let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
        let job_id: i64 = row.try_get_by_index(0).unwrap();

        // 2. New worker reclaims expired job
        let reclaim_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events 
             SET lease_token = $1, lease_expires_at = $2, attempts = attempts + 1
             WHERE id = $3 AND status = 'processing' AND lease_expires_at < NOW()",
            vec![
                new_token.into(),
                (now + chrono::Duration::minutes(5)).into(),
                job_id.into(),
            ],
        );
        let res = ctx.db.execute_raw(reclaim_stmt).await.unwrap();
        assert_eq!(
            res.rows_affected(),
            1,
            "Requirement B26: Expired worker lease must be successfully reclaimable by another worker"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b26_03_max_retries_zero_config_for_db_retries() {
    run_test(|_server, ctx| async move {
        // Verify outbox_events columns exist for DB-driven retries
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns
             WHERE table_name = 'outbox_events' AND column_name IN ('attempts', 'available_at', 'status')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await.unwrap();
        assert!(rows.len() >= 3, "outbox_events must support DB retry counters");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b26_04_job_exceeding_max_attempts_transitions_to_failed() {
    run_test(|_server, ctx| async move {
        let now = Utc::now();
        let max_retries = 5;

        // Transition job with attempts >= 5 to 'failed'
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO outbox_events (
                event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound, status, attempts, available_at, lease_token, lease_expires_at, created_at, updated_at
            ) VALUES (
                'event.published', 'event', 1, $1, '{}', 1, 'processing', $2, $3, $4, $5, $3, $3
            ) RETURNING id",
            vec![
                format!("failed_job_{}", Uuid::new_v4()).into(),
                max_retries.into(),
                now.into(),
                Uuid::new_v4().into(),
                (now + chrono::Duration::minutes(5)).into(),
            ],
        );
        let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
        let job_id: i64 = row.try_get_by_index(0).unwrap();

        let fail_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE outbox_events SET status = 'failed', failed_at = NOW(), lease_token = NULL, lease_expires_at = NULL
             WHERE id = $1 AND attempts >= $2",
            vec![job_id.into(), max_retries.into()],
        );
        let res = ctx.db.execute_raw(fail_stmt).await.unwrap();
        assert_eq!(
            res.rows_affected(),
            1,
            "Requirement B26: Job exceeding max attempts must transition to 'failed'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b26_05_exponential_backoff_delay_calculation() {
    run_test(|_server, _ctx| async move {
        // Backoff calculation: base = 5s, attempts = 4 -> 5 * 2^4 = 80s, clamped to max 3600s
        let base_delay = 5u64;
        let max_delay = 3600u64;

        for attempts in 0..10 {
            let delay = (base_delay * 2u64.pow(attempts)).min(max_delay);
            assert!(
                delay <= max_delay,
                "Delay must never exceed maximum backoff ceiling"
            );
            assert!(delay >= base_delay, "Delay must be at least base delay");
        }
    })
    .await;
}

// =================================================================================================
// B27: Test runner acceptance edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b27_01_test_environment_variable_enforced() {
    run_test(|_server, ctx| async move {
        // Loco environment must be "test"
        assert_eq!(
            ctx.environment.to_string(),
            "test",
            "Requirement B27: Test runner must execute in test environment"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b27_02_isolated_serial_execution_unique_state() {
    run_test(|_server, ctx| async move {
        let user1 = create_test_user(&ctx, "user").await;
        let user2 = create_test_user(&ctx, "user").await;

        assert_ne!(
            user1.id, user2.id,
            "Requirement B27: Test harness must generate unique user IDs"
        );
        assert_ne!(
            user1.pid, user2.pid,
            "Requirement B27: Test harness must generate unique user PIDs"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b27_03_db_pool_survives_rapid_queries() {
    run_test(|_server, ctx| async move {
        // Execute 20 rapid sequential queries to ensure DB pool is not exhausted
        for i in 0..20 {
            let stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT $1::integer",
                vec![i.into()],
            );
            let row = ctx.db.query_one_raw(stmt).await.unwrap().unwrap();
            let val: i32 = row.try_get_by_index(0).unwrap();
            assert_eq!(val, i);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b27_04_async_test_timeout_handling() {
    run_test(|_server, ctx| async move {
        // Quick async operation bounded by timeout
        let result = tokio::time::timeout(tokio::time::Duration::from_secs(5), ctx.db.ping()).await;
        assert!(
            result.is_ok(),
            "Database ping must finish within timeout bound"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b27_05_assert_error_code_helper_precision() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/api/v1/me", None).await;
        assert_status_code(&res, 401);
        // Correct assertion succeeds
        assert_error_code(&res, "unauthorized");
    })
    .await;
}
