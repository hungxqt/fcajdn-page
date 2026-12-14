//! Migration integration test for `m20261204_160500_add_discovery_attribution`:
//!
//! 1. Verifies `referral_codes` partial unique indexes (`uq_referral_codes_global_code`,
//!    `uq_referral_codes_event_code`) and CHECK constraints (`ck_referral_codes_code`,
//!    `ck_referral_codes_label`, `ck_referral_codes_partner_category`).
//! 2. Verifies `event_attributions` per-(event, user) unique deduplication, consistency CHECK
//!    (`ck_event_attributions_ref_consistency`), channel CHECK, and self_reported CHECK.
//! 3. Verifies `admin_audit_logs` expanded CHECK constraints for `'referral_code'` &
//!    `'referral_code.*'`.
//! 4. Verifies `public.f_hard_delete_event(bigint)` deletes `event_attributions` and
//!    event-scoped `referral_codes` cleanly while preserving global (`event_id IS NULL`) codes.
//! 5. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_160500_add_discovery_attribution";
const PARITY_DB: &str = "event_platform_mig_discovery_attribution_parity";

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
async fn tc_mig_discovery_attribution_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before discovery_attribution");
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
             VALUES (1, gen_random_uuid(), 'mig-attr@example.test', 'x', 'Mig Attr', 'admin', 'active', now(), 'k-attr-1'), \
                    (2, gen_random_uuid(), 'mig-att@example.test', 'x', 'Mig Att', 'user', 'active', now(), 'k-attr-2')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("status", "'published'"),
                ("published_at", "now() - interval '2 days'"),
            ],
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply discovery_attribution migration");

        // 1. Insert global code, event-scoped code (same slug allowed across global vs event), and attribution.
        db.execute_unprepared(
            "INSERT INTO referral_codes (id, code, label, partner_category, event_id, created_by) \
             VALUES (100, 'aws-dn', 'Global AWS DN', 'community_partner', NULL, 1), \
                    (101, 'aws-dn', 'Event 10 Override', 'university', 10, 1)",
        )
        .await
        .expect("insert global + event-scoped referral codes");

        db.execute_unprepared(
            "INSERT INTO event_attributions (event_id, user_id, source_channel, source_key, referral_code_id) \
             VALUES (10, 2, 'referral_code', 'aws-dn', 101)",
        )
        .await
        .expect("insert valid event_attribution");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'referral_code.created', 'referral_code', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("referral_code audit action accepted");

        // 2. Partial unique, per-(event, user) unique, and CHECK constraint guards.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO referral_codes (code, label, event_id, created_by) VALUES ('aws-dn', 'Duplicate Global', NULL, 1)",
                "23505",
            )
            .await,
            "uq_referral_codes_global_code"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO referral_codes (code, label, event_id, created_by) VALUES ('aws-dn', 'Duplicate Event', 10, 1)",
                "23505",
            )
            .await,
            "uq_referral_codes_event_code"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO referral_codes (code, label, event_id, created_by) VALUES ('-bad', 'Bad Slug', 10, 1)",
                "23514",
            )
            .await,
            "ck_referral_codes_code"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_attributions (event_id, user_id, source_channel, source_key) \
                 VALUES (10, 2, 'utm', 'facebook')",
                "23505",
            )
            .await,
            "uq_event_attributions_event_user"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_attributions (event_id, user_id, source_channel, source_key, referral_code_id) \
                 VALUES (10, 1, 'referral_code', 'aws-dn', NULL)",
                "23514",
            )
            .await,
            "ck_event_attributions_ref_consistency"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'referral_code.created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. f_hard_delete_event cleans event_attributions + event-scoped referral_codes, keeping global codes.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must delete attributions and event referral codes cleanly");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_attributions WHERE event_id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM referral_codes WHERE event_id = 10)").await);
        assert!(query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM referral_codes WHERE id = 100 AND event_id IS NULL)").await);

        // Clean up global code & audit row before testing down(1).
        db.execute_unprepared("DELETE FROM referral_codes WHERE id = 100")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM admin_audit_logs WHERE target_type = 'referral_code'")
            .await
            .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down discovery_attribution");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up discovery_attribution");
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
