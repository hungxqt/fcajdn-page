//! Migration integration test for `m20261205_070300_add_kiosk_mode_and_badges` (`P3-F02-T01`):
//!
//! 1. Verifies `event_kiosk_configs` UNIQUE, FK, and CHECK constraints (`auto_reset_seconds` 2..=15,
//!    `default_badge_layout` allowlist, unique per event).
//! 2. Verifies `user_sessions` lock & cooldown columns and `ck_user_sessions_kiosk_unlock_attempts`.
//! 3. Verifies `admin_audit_logs` accepts `kiosk.*` & `badge.roster_exported` actions on `'event'`
//!    while preserving all Phase 1 + Phase 2 actions and rejecting invalid pairings.
//! 4. Verifies `public.f_hard_delete_event(bigint)` clears `user_sessions.kiosk_locked_event_id`
//!    and removes `event_kiosk_configs` before deleting `events`.
//! 5. Verifies `down(1) -> up(1)` parity and `deploy/postgres/harden.sql` `REVOKE DELETE` on
//!    `event_kiosk_configs` for `app_runtime`.

use std::fs;

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, repo_path, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261205_070300_add_kiosk_mode_and_badges";
const PARITY_DB: &str = "event_platform_mig_kiosk_mode_parity";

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

async fn expect_sqlstate_failure(
    db: &DatabaseConnection,
    sql: &str,
    expected_sqlstate: &str,
) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail {expected_sqlstate}: {sql}"));
    assert_eq!(
        db_sqlstate(&err).as_deref(),
        Some(expected_sqlstate),
        "{sql}: {err}"
    );
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn tc_mig_kiosk_mode_constraints_hard_delete_harden_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("kiosk mode migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before kiosk mode");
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
             VALUES (1, gen_random_uuid(), 'mig-kiosk-adm@example.test', 'x', 'Kiosk Admin', 'admin', 'active', now(), 'k-kiosk-1')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("status", "'published'"),
                ("published_at", "now() - interval '1 day'"),
            ],
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply kiosk mode migration");

        // 1. Insert valid config & locked session.
        db.execute_unprepared(
            "INSERT INTO event_kiosk_configs (id, event_id, exit_pin_hash, auto_reset_seconds, allow_manual_lookup, allow_badge_print, default_badge_layout, updated_by) \
             VALUES (100, 10, '$argon2id$v=19$m=19456,t=2,p=1$fake$hash', 4, true, true, 'a4_8up', 1)",
        )
        .await
        .expect("insert valid event_kiosk_configs row");

        db.execute_unprepared(
            "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method, kiosk_locked_event_id, kiosk_locked_at, kiosk_unlock_failed_attempts) \
             VALUES (gen_random_uuid(), 1, '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef', now() + interval '1 hour', now() + interval '7 days', 'password', 10, now(), 2)",
        )
        .await
        .expect("insert locked user_sessions row");

        // 2. Enforce UNIQUE & CHECK constraints on event_kiosk_configs and user_sessions.
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_kiosk_configs (event_id, exit_pin_hash, updated_by) VALUES (10, 'hash2', 1)",
                "23505",
            )
            .await,
            "uq_event_kiosk_configs_event"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_kiosk_configs (event_id, exit_pin_hash, auto_reset_seconds, updated_by) VALUES (10, 'h', 1, 1)",
                "23514",
            )
            .await,
            "ck_event_kiosk_configs_auto_reset"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_kiosk_configs (event_id, exit_pin_hash, default_badge_layout, updated_by) VALUES (10, 'h', 'invalid_sheet', 1)",
                "23514",
            )
            .await,
            "ck_event_kiosk_configs_badge_layout"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method, kiosk_unlock_failed_attempts) \
                 VALUES (gen_random_uuid(), 1, 'kiosk_mig_neg_attempts', now() + interval '1 hour', now() + interval '7 days', 'password', -1)",
                "23514",
            )
            .await,
            "ck_user_sessions_kiosk_unlock_attempts"
        );

        // 3. Audit log checks: accept new kiosk/badge actions + preserve Phase 1 & Phase 2 actions.
        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'kiosk.config_updated', 'event', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'kiosk.session_locked', 'event', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'kiosk.session_unlocked', 'event', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'badge.roster_exported', 'event', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'referral_code.created', 'referral_code', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'poll.created', 'event_poll', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("new kiosk/badge and carried-forward audit logs accepted");

        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'kiosk.config_updated', 'user', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 4. f_hard_delete_event clears user_sessions.kiosk_locked_event_id and removes event_kiosk_configs.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must clean kiosk config & unlock sessions");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_kiosk_configs WHERE event_id = 10)"
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM user_sessions WHERE token_hash = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' AND kiosk_locked_event_id IS NULL AND kiosk_locked_at IS NULL)"
            )
            .await,
            "f_hard_delete_event must unlock kiosk-locked sessions before deleting event"
        );

        db.execute_unprepared("DELETE FROM user_sessions")
            .await
            .unwrap();
        db.execute_unprepared(
            "DELETE FROM admin_audit_logs WHERE target_type IN ('event', 'referral_code', 'event_poll')",
        )
        .await
        .unwrap();

        // 5. down(1) -> up(1) parity against a fresh DB migrated to the same slot.
        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down kiosk mode");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up kiosk mode");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up to kiosk mode slot");
        assert_eq!(after, schema_sigs(&fresh).await);

        // 6. Verify deploy/postgres/harden.sql grants SELECT/INSERT/UPDATE and revokes DELETE on event_kiosk_configs.
        Migrator::up(&fresh, None)
            .await
            .expect("advance fresh parity db to head for harden.sql check");
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let runtime_role = format!("tc_mig_kiosk_runtime_{suffix}");
        let owner_role = format!("tc_mig_kiosk_owner_{suffix}");
        let queue_role = format!("tc_mig_kiosk_queue_{suffix}");
        fresh
            .execute_unprepared(&format!(
                "DROP ROLE IF EXISTS {runtime_role}; DROP ROLE IF EXISTS {owner_role}; DROP ROLE IF EXISTS {queue_role}; \
                 CREATE ROLE {runtime_role} NOLOGIN; CREATE ROLE {owner_role} NOLOGIN; CREATE ROLE {queue_role} NOLOGIN; \
                 GRANT USAGE ON SCHEMA public TO {runtime_role}; \
                 GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {runtime_role}; \
                 GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO {runtime_role};"
            ))
            .await
            .unwrap();

        let harden_sql: String = fs::read_to_string(repo_path("deploy/postgres/harden.sql"))
            .expect("read deploy/postgres/harden.sql")
            .lines()
            .filter(|line| !line.trim_start().starts_with('\\'))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("app_runtime", &runtime_role)
            .replace("app_owner", &owner_role)
            .replace("app_queue", &queue_role);
        fresh.execute_unprepared(&harden_sql).await.unwrap();

        assert!(
            !query_scalar_bool(
                &fresh,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_kiosk_configs', 'DELETE')"),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on event_kiosk_configs"
        );
        assert!(
            query_scalar_bool(
                &fresh,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_kiosk_configs', 'INSERT')"),
            )
            .await
                && query_scalar_bool(
                    &fresh,
                    &format!("SELECT has_table_privilege('{runtime_role}', 'event_kiosk_configs', 'UPDATE')"),
                )
                .await,
            "app_runtime must retain INSERT and UPDATE privileges on event_kiosk_configs"
        );

        drop(fresh);
        if let Ok(adb) = sea_orm::Database::connect(&admin_url).await {
            for role in [&runtime_role, &owner_role, &queue_role] {
                let _ = adb
                    .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
                    .await;
            }
        }
        guard.cleanup_now().await;
    })
    .await;
}
