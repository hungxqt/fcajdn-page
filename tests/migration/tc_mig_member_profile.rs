//! Migration integration test for `m20261206_070100_add_member_profile_fields` (`P4-F01-T01`):
//!
//! 1. Verifies existing `users` rows default to `public_profile_enabled = false`,
//!    empty `interest_tags` / `expertise_tags`, `member_bio IS NULL`, all 8 `profile_show_* = true`,
//!    and preserve existing `users.technical_interests`.
//! 2. Verifies `ck_users_member_bio_len` (`<= 1000`), `ck_users_interest_tags_len` (`<= 10`),
//!    and `ck_users_expertise_tags_len` (`<= 8`).
//! 3. Verifies `idx_users_public_profile_active`, `idx_users_interest_tags_gin`, and
//!    `idx_event_certificates_user_issued`.
//! 4. Verifies `down(1) -> up(1)` round-trip and parity with a fresh migrated DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_070100_add_member_profile_fields";
const PARITY_DB: &str = "event_platform_mig_member_profile_parity";

async fn schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>, Vec<String>) {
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

    let idx = query_all(
        db,
        "SELECT tablename || '.' || indexname || ':' || indexdef \
         FROM pg_indexes WHERE schemaname = 'public' ORDER BY tablename, indexname",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let constraints = query_all(
        db,
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || c.convalidated::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, idx, constraints)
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
async fn tc_mig_member_profile_defaults_constraints_indexes_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("member profile migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before member profile migration");

        db.execute_unprepared(
            "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key, technical_interests) \
             VALUES (1, gen_random_uuid(), 'mig-member@example.test', 'x', 'Mig Member', 'user', 'active', now(), 'k-member-1', ARRAY['aws-serverless'])",
        )
        .await
        .expect("seed pre-migration user");

        Migrator::up(&db, Some(1))
            .await
            .expect("apply member profile migration");

        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        assert!(
            query_scalar_bool(
                &db,
                "SELECT member_bio IS NULL \
                 AND cardinality(interest_tags) = 0 \
                 AND cardinality(expertise_tags) = 0 \
                 AND public_profile_enabled = false \
                 AND profile_show_bio_and_tags = true \
                 AND profile_show_professional_info = true \
                 AND profile_show_links = true \
                 AND profile_show_attendance_history = true \
                 AND profile_show_speaking_history = true \
                 AND profile_show_certificates = true \
                 AND profile_show_badges = true \
                 AND profile_show_volunteering = true \
                 AND technical_interests = ARRAY['aws-serverless'] \
                 FROM users WHERE id = 1",
            )
            .await
        );

        let long_1001 = "x".repeat(1001);
        assert_eq!(
            expect_constraint_failure(
                &db,
                &format!("UPDATE users SET member_bio = '{long_1001}' WHERE id = 1"),
                "23514",
            )
            .await,
            "ck_users_member_bio_len"
        );

        let long_1000 = "x".repeat(1000);
        db.execute_unprepared(&format!(
            "UPDATE users SET member_bio = '{long_1000}' WHERE id = 1"
        ))
        .await
        .expect("1000 char bio allowed");

        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE users SET interest_tags = ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9','t10','t11'] WHERE id = 1",
                "23514",
            )
            .await,
            "ck_users_interest_tags_len"
        );

        db.execute_unprepared(
            "UPDATE users SET interest_tags = ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9','t10'] WHERE id = 1",
        )
        .await
        .expect("10 interest_tags allowed");

        assert_eq!(
            expect_constraint_failure(
                &db,
                "UPDATE users SET expertise_tags = ARRAY['e1','e2','e3','e4','e5','e6','e7','e8','e9'] WHERE id = 1",
                "23514",
            )
            .await,
            "ck_users_expertise_tags_len"
        );

        db.execute_unprepared(
            "UPDATE users SET expertise_tags = ARRAY['e1','e2','e3','e4','e5','e6','e7','e8'] WHERE id = 1",
        )
        .await
        .expect("8 expertise_tags allowed");

        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM pg_indexes WHERE schemaname = 'public' \
                 AND indexname IN ('idx_users_public_profile_active', 'idx_users_interest_tags_gin', 'idx_event_certificates_user_issued')",
            )
            .await,
            3
        );

        db.execute_unprepared("DELETE FROM users WHERE id = 1")
            .await
            .expect("clean seeded test user");

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down member profile migration");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up member profile migration");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up through member profile migration");
        assert_eq!(after, schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
