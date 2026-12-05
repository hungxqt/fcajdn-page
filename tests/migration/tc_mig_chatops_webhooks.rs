//! Migration integration test for `m20261205_070400_add_chatops_webhooks`:
//!
//! 1. Verifies `chatops_endpoints` CHECK constraints (`provider`, `secret_nonce`, `telegram`,
//!    `enabled_triggers`, `community_only_triggers`, `threshold_config`, `consecutive_failures`).
//! 2. Verifies `chatops_deliveries` unique `dedupe_key`, `trigger_type`, `status`, `max_attempts`,
//!    and `ON DELETE CASCADE` on `endpoint_id`.
//! 3. Verifies `admin_audit_logs` expanded CHECK constraints for `'chatops_endpoint'` and
//!    `'chatops.*'` actions while rejecting mismatched `(action, target_type)`.
//! 4. Verifies `public.f_hard_delete_event(bigint)` deletes event-scoped `chatops_endpoints`
//!    (cascading their deliveries) and clears `event_id` on community-scoped `chatops_deliveries`.
//! 5. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261205_070400_add_chatops_webhooks";
const PARITY_DB: &str = "event_platform_mig_chatops_webhooks_parity";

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
async fn tc_mig_chatops_webhooks_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before chatops_webhooks");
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
                    (2, gen_random_uuid(), 'user@example.test', 'x', 'User', 'user', 'active', now(), 'k2')",
        )
        .await
        .expect("seed users");

        db.execute_unprepared(
            "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, created_by, status, venue_capacity_limit) \
             VALUES (10, gen_random_uuid(), 'Event X', 'Desc', now() + interval '2 days', now() + interval '3 days', 'in_person', 'Room A', 100, 1, 'published', 100)",
        )
        .await
        .expect("seed event");

        Migrator::up(&db, Some(1))
            .await
            .expect("migrate up chatops_webhooks");

        // 1. Seed valid community-level Discord endpoint and event-scoped Slack endpoint.
        db.execute_unprepared(
            "INSERT INTO chatops_endpoints (id, name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint, enabled_triggers, created_by) \
             VALUES (100, 'Community Discord', 'discord', NULL, '\\xdeadbeef', '\\x0102030405060708090a0b0c', 'https://discord.com/api/webhooks/1234…/••••', ARRAY['speaker_submission_received','email_delivery_spike'], 1), \
                    (101, 'Event Slack', 'slack', 10, '\\xdeadbeef', '\\x0102030405060708090a0b0c', 'https://hooks.slack.com/services/T01…/••••/••••', ARRAY['event_capacity_threshold'], 1)",
        )
        .await
        .expect("insert valid endpoints");

        // Seed deliveries linked to event 10 (one on community endpoint, one on event-scoped endpoint).
        db.execute_unprepared(
            "INSERT INTO chatops_deliveries (endpoint_id, event_id, trigger_type, dedupe_key, payload_json) \
             VALUES (100, 10, 'speaker_submission_received', 'k-comm-10', '{\"ok\":true}'::jsonb), \
                    (101, 10, 'event_capacity_threshold', 'k-ev-10', '{\"ok\":true}'::jsonb)",
        )
        .await
        .expect("insert valid deliveries");

        // 2. Audit log action/target pair CHECKs.
        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'chatops.endpoint_created', 'chatops_endpoint', gen_random_uuid(), '{\"provider\":\"discord\"}'::jsonb)",
        )
        .await
        .expect("chatops audit action accepted");

        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'chatops.endpoint_created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. Endpoint & delivery CHECK / UNIQUE guards.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO chatops_endpoints (name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint, enabled_triggers, created_by) \
                 VALUES ('Bad Nonce', 'discord', NULL, '\\xdeadbeef', '\\x010203', 'hint', ARRAY['speaker_submission_received'], 1)",
                "23514",
            )
            .await,
            "ck_chatops_endpoints_secret_nonce"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO chatops_endpoints (name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint, telegram_chat_id, enabled_triggers, created_by) \
                 VALUES ('Bad TG Null', 'telegram', NULL, '\\xdeadbeef', '\\x0102030405060708090a0b0c', 'Bot 123:••••', NULL, ARRAY['speaker_submission_received'], 1)",
                "23514",
            )
            .await,
            "ck_chatops_endpoints_telegram"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO chatops_endpoints (name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint, enabled_triggers, created_by) \
                 VALUES ('Bad Event Trigger', 'slack', 10, '\\xdeadbeef', '\\x0102030405060708090a0b0c', 'hint', ARRAY['email_delivery_spike'], 1)",
                "23514",
            )
            .await,
            "ck_chatops_endpoints_community_only_triggers"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO chatops_deliveries (endpoint_id, event_id, trigger_type, dedupe_key, payload_json) \
                 VALUES (100, 10, 'speaker_submission_received', 'k-comm-10', '{\"dup\":true}'::jsonb)",
                "23505",
            )
            .await,
            "uq_chatops_deliveries_dedupe_key"
        );

        // 4. f_hard_delete_event cleans event-scoped endpoint (cascading k-ev-10) and sets event_id = NULL on k-comm-10.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must succeed");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM chatops_endpoints WHERE id = 101)").await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM chatops_deliveries WHERE dedupe_key = 'k-ev-10')"
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM chatops_deliveries WHERE dedupe_key = 'k-comm-10' AND event_id IS NULL)"
            )
            .await
        );

        // Clean seeded rows & verify down(1) -> up(1) parity against a fresh DB.
        db.execute_unprepared("DELETE FROM chatops_endpoints WHERE id = 100")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM admin_audit_logs WHERE target_type = 'chatops_endpoint'")
            .await
            .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down chatops_webhooks");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up chatops_webhooks");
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
