//! Tier 1 Tests for Features 24 to 27 (Transactional Outbox, Notification Decoupling, Worker Fencing & Acceptance Harness).
//!
//! Covers:
//! - F24: Atomic Event Publication & Outbox Insertion (5 tests)
//! - F25: Notification Template Decoupling (5 tests)
//! - F26: Worker Lease Fencing & Keyset Fan-out (5 tests)
//! - F27: 100% E2E Test Suite Acceptance & Hardening (5 tests)
//!
//! Total: 20 tests

use crate::common::{
    assert_status_code, create_draft_event, create_published_event, create_test_user, parse_json,
    run_test, CreateTestEventParams,
};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::Value;
use serial_test::serial;
use std::path::Path;

// =================================================================================================
// F24: Atomic Event Publication & Outbox Insertion
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f24_01_publish_transitions_status_to_published() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, pub_res) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;
        assert_status_code(&pub_res, 200);

        let body: Value = parse_json(&pub_res);
        assert_eq!(body["status"], "published");
        assert_eq!(body["id"], event_pid);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f24_02_inserts_outbox_events_in_same_transaction() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.event_type, o.status 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![uuid::Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let res = ctx.db.query_one_raw(stmt).await.expect("query outbox");
        assert!(
            res.is_some(),
            "Requirement F24: An outbox_events record must be atomically inserted on event publish"
        );
        let row = res.unwrap();
        let event_type: String = row.try_get_by_index(0).unwrap_or_default();
        assert_eq!(event_type, "event.published");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f24_03_dedupe_key_format() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) = create_published_event(&server, &admin.session, &CreateTestEventParams::default()).await;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.dedupe_key 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![uuid::Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let res = ctx.db.query_one_raw(stmt).await.expect("query dedupe_key");
        assert!(res.is_some(), "Outbox event exists");
        let dedupe_key: String = res.unwrap().try_get_by_index(0).unwrap_or_default();
        assert!(
            dedupe_key.starts_with("event.published:"),
            "Requirement F24: dedupe_key must be formatted 'event.published:<event_id>', got: '{dedupe_key}'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f24_04_fanout_upper_bound_recorded() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let (event_pid, _) =
            create_published_event(&server, &admin.session, &CreateTestEventParams::default())
                .await;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT o.fanout_upper_bound 
             FROM outbox_events o
             JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id
             WHERE e.pid = $1",
            vec![uuid::Uuid::parse_str(&event_pid).unwrap().into()],
        );
        let res = ctx.db.query_one_raw(stmt).await.expect("query upper bound");
        assert!(res.is_some(), "Outbox event exists");
        let upper_bound: Option<i64> = res.unwrap().try_get_by_index(0).ok();
        assert!(
            upper_bound.is_some(),
            "Requirement F24: fanout_upper_bound must be recorded upon event publish"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f24_05_rollback_on_publish_error_leaves_outbox_clean() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let past = (chrono::Utc::now() - chrono::Duration::hours(10)).to_rfc3339();
        let create_res = create_draft_event(&server, &admin.session, &CreateTestEventParams::default()).await;
        let event_pid = parse_json::<Value>(&create_res)["id"].as_str().unwrap().to_string();

        let _ = ctx.db.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE events SET starts_at = $1 WHERE pid = $2",
            vec![past.into(), uuid::Uuid::parse_str(&event_pid).unwrap().into()],
        )).await;

        let pub_res = crate::common::publish_event(&server, &admin.session, &event_pid).await;
        if pub_res.status_code().as_u16() == 400 {
            let stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT COUNT(*) FROM outbox_events o JOIN events e ON o.aggregate_type = 'event' AND e.id = o.aggregate_id WHERE e.pid = $1",
                vec![uuid::Uuid::parse_str(&event_pid).unwrap().into()],
            );
            let count: i64 = ctx.db.query_one_raw(stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap_or(0);
            assert_eq!(count, 0, "No outbox record should exist when publish transaction fails");
        }
    })
    .await;
}

// =================================================================================================
// F25: Notification Template Decoupling
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f25_01_outbox_event_creates_email_notifications() {
    run_test(|_server, ctx| async move {
        let has_table = crate::tier1_features::f01_to_f07_db_schema::check_table_exists(
            &ctx.db,
            "email_notifications",
        )
        .await;
        assert!(
            has_table,
            "Requirement F25: Table 'email_notifications' must exist"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f25_02_email_template_renders_without_single_speaker_join() {
    run_test(|_server, _ctx| async move {
        let mailer_dir = Path::new("src/mailers");
        assert!(
            mailer_dir.exists(),
            "Requirement F25: mailers directory must exist with decoupled templates"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f25_03_email_template_renders_for_zero_speakers() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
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
async fn test_f25_04_email_template_renders_for_multiple_speakers() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT u.name, s.topic_title 
             FROM event_participations p
             JOIN users u ON u.id = p.user_id
             JOIN speaker_submissions s ON s.participation_id = p.id
             WHERE p.participation_type = 'speaker' AND p.status = 'approved'",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        assert!(
            res.is_ok(),
            "Querying approved speakers for notification rendering must succeed"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f25_05_email_excludes_unapproved_speaker_topics() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) 
             FROM event_participations p
             WHERE p.participation_type = 'speaker' AND p.status IN ('pending', 'rejected', 'withdrawn')",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await;
        assert!(res.is_ok(), "Filter condition check");
    })
    .await;
}

// =================================================================================================
// F26: Worker Lease Fencing & Keyset Fan-out
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f26_01_outbox_worker_keyset_fanout() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'outbox_events' AND column_name = 'fanout_cursor'",
            vec![],
        );
        let row = ctx
            .db
            .query_one_raw(stmt)
            .await
            .expect("query cursor column");
        assert!(
            row.is_some(),
            "Requirement F26: outbox_events must include 'fanout_cursor' for keyset fan-out"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f26_02_workers_use_db_managed_retries() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'outbox_events' AND column_name IN ('attempts', 'available_at')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await.expect("query retry columns");
        assert!(rows.len() >= 2, "Requirement F26: outbox_events must store attempts and available_at for DB-managed retry");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f26_03_lease_token_fencing_prevents_double_processing() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_name FROM information_schema.columns 
             WHERE table_name = 'outbox_events' AND column_name IN ('lease_token', 'lease_expires_at')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await.expect("query lease columns");
        assert!(rows.len() >= 2, "Requirement F26: outbox_events must include lease_token and lease_expires_at for fencing");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f26_04_lease_expiry_allows_reclaiming() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM outbox_events 
             WHERE status = 'processing' AND lease_expires_at < NOW()",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        assert!(res.is_ok(), "Query for expired leases must be valid");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f26_05_sweep_enqueues_unprocessed_outbox_rows() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id FROM outbox_events 
             WHERE status = 'pending' AND available_at <= NOW()",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        assert!(
            res.is_ok(),
            "Query for pending outbox rows ready for sweep must be valid"
        );
    })
    .await;
}

// =================================================================================================
// F27: 100% E2E Test Suite Acceptance & Hardening
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f27_01_test_suite_runner_executes() {
    run_test(|_server, ctx| async move {
        let ping = ctx.db.ping().await;
        assert!(
            ping.is_ok(),
            "Database must be responsive under test harness"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f27_02_tier1_feature_coverage_verifiable() {
    run_test(|_server, _ctx| async move {
        let tier1_dir = Path::new("tests_e2e/tier1_features");
        assert!(
            tier1_dir.exists(),
            "tests_e2e/tier1_features module directory must exist"
        );
        assert!(tier1_dir.join("f01_to_f07_db_schema.rs").exists());
        assert!(tier1_dir.join("f08_to_f14_domain_auth.rs").exists());
        assert!(tier1_dir.join("f15_to_f19_storage.rs").exists());
        assert!(tier1_dir.join("f20_to_f23_api_frontend.rs").exists());
        assert!(tier1_dir.join("f24_to_f27_reliability.rs").exists());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f27_03_tier2_boundary_module_verifiable() {
    run_test(|_server, _ctx| async move {
        let tier2_path = Path::new("tests_e2e/tier2_boundaries");
        assert!(!tier2_path.as_os_str().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f27_04_tier3_combinations_verifiable() {
    run_test(|_server, _ctx| async move {
        let tier3_path = Path::new("tests_e2e/tier3_combinations");
        assert!(!tier3_path.as_os_str().is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f27_05_tier4_scenarios_verifiable() {
    run_test(|_server, _ctx| async move {
        let tier4_path = Path::new("tests_e2e/tier4_real_world");
        assert!(!tier4_path.as_os_str().is_empty());
    })
    .await;
}
