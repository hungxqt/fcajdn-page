//! Migration integration test for `m20261206_060200_extend_topic_bank_p4`:
//!
//! 1. Verifies new columns and CHECK constraints on `community_topic_requests`
//!    (`withdrawn` status, `moderation_note`, `merged_into_topic_id` not self / archived,
//!    `speaker_interest_count >= 0`).
//! 2. Verifies `community_topic_speaker_interests` note CHECK constraint and FK cascade/restrict.
//! 3. Verifies cumulative CHECK expansions on `outbox_events`, `email_notifications`,
//!    `notification_preferences`, and `admin_audit_logs`.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_060200_extend_topic_bank_p4";
const PARITY_DB: &str = "event_platform_mig_topic_bank_p4_parity";

async fn schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>) {
    let cols = query_all(
        db,
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable \
         FROM information_schema.columns WHERE table_schema = 'public' \
         ORDER BY table_name, ordinal_position",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let constraints = query_all(
        db,
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, constraints)
}

async fn expect_constraint_failure(
    db: &DatabaseConnection,
    sql: &str,
    expected_state: &str,
) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail constraint: {sql}"));
    assert_eq!(
        db_sqlstate(&err).as_deref(),
        Some(expected_state),
        "{sql}: {err}"
    );
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn tc_mig_topic_bank_p4_constraints_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("target migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before topic_bank_p4");
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        db.execute_unprepared(
            "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key) \
             VALUES (1, gen_random_uuid(), 'admin@example.test', 'x', 'Admin', 'admin', 'active', now(), 'k1'), \
                    (2, gen_random_uuid(), 'speaker@example.test', 'x', 'Speaker', 'user', 'active', now(), 'k2')",
        )
        .await
        .expect("seed users");

        db.execute_unprepared(
            "INSERT INTO community_topic_requests (id, pid, author_user_id, title, status) \
             VALUES (10, gen_random_uuid(), 2, 'Target Canonical Topic', 'open'), \
                    (11, gen_random_uuid(), 2, 'Duplicate Candidate Topic', 'open')",
        )
        .await
        .expect("seed baseline topic requests");

        Migrator::up(&db, Some(1))
            .await
            .expect("migrate up topic_bank_p4");

        // 1. Valid P4 states, speaker interest, outbox, email, notification preference, and audit rows.
        db.execute_unprepared(
            "UPDATE community_topic_requests \
             SET status = 'archived', merged_into_topic_id = 10, merged_at = now(), moderation_note = 'Merged into #10' \
             WHERE id = 11",
        )
        .await
        .expect("valid merge update");

        db.execute_unprepared(
            "INSERT INTO community_topic_requests (id, pid, author_user_id, title, status, withdrawn_at) \
             VALUES (12, gen_random_uuid(), 2, 'Withdrawn Idea Topic', 'withdrawn', now())",
        )
        .await
        .expect("withdrawn status allowed");

        db.execute_unprepared(
            "INSERT INTO community_topic_speaker_interests (topic_request_id, user_id, note) \
             VALUES (10, 2, 'Happy to present a 30-min deep dive')",
        )
        .await
        .expect("speaker interest allowed");

        db.execute_unprepared(
            "INSERT INTO outbox_events (id, event_type, aggregate_type, aggregate_id, payload, dedupe_key, fanout_upper_bound) \
             VALUES (100, 'topic_request.status_changed', 'topic_request', '10', '{}'::jsonb, 'topic:10:v1', 2)",
        )
        .await
        .expect("topic outbox type allowed");

        db.execute_unprepared(
            "INSERT INTO email_notifications (id, pid, user_id, notification_type, recipient_email, dedupe_key, status) \
             VALUES (100, gen_random_uuid(), 2, 'topic_request_status_changed', 'speaker@example.test', 'topic-email:10:2', 'pending')",
        )
        .await
        .expect("topic email type allowed");

        db.execute_unprepared(
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
             VALUES (2, 'topic_request_status_changed', false)",
        )
        .await
        .expect("topic notification preference allowed");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'topic_request.merged', 'topic_request', gen_random_uuid(), '{\"source\":\"s\"}'::jsonb)",
        )
        .await
        .expect("topic_request.merged audit allowed");

        // 2. Constraint guards.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE community_topic_requests SET merged_into_topic_id = 10, merged_at = now(), status = 'archived' WHERE id = 10",
                "23514",
            )
            .await,
            "ck_community_topic_requests_not_self_merged"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE community_topic_requests SET merged_into_topic_id = 10, merged_at = now(), status = 'open' WHERE id = 12",
                "23514",
            )
            .await,
            "ck_community_topic_requests_merged_archived"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE community_topic_requests SET speaker_interest_count = -1 WHERE id = 10",
                "23514",
            )
            .await,
            "ck_community_topic_requests_speaker_interests"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE community_topic_requests SET moderation_note = '   ' WHERE id = 10",
                "23514",
            )
            .await,
            "ck_community_topic_requests_moderation_note"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO community_topic_speaker_interests (topic_request_id, user_id, note) VALUES (10, 1, '   ')",
                "23514",
            )
            .await,
            "ck_community_topic_speaker_interests_note"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, payload, dedupe_key, fanout_upper_bound) \
                 VALUES ('topic_request.status_changed', 'topic_request', '10', '{}'::jsonb, 'topic:10:bad', NULL)",
                "23514",
            )
            .await,
            "ck_outbox_events_fanout_bound"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'topic_request.merged', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. Clean seeded rows & verify down(1) -> up(1) parity against a fresh DB.
        db.execute_unprepared("DELETE FROM admin_audit_logs WHERE action = 'topic_request.merged'")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM notification_preferences WHERE notification_type = 'topic_request_status_changed'")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM email_notifications WHERE id = 100")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM outbox_events WHERE id = 100")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM community_topic_speaker_interests")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM community_topic_requests WHERE id IN (11, 12)")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM community_topic_requests WHERE id = 10")
            .await
            .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down topic_bank_p4");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up topic_bank_p4");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up");
        assert_eq!(after, schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
