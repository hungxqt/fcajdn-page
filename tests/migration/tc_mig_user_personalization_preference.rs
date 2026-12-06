//! Migration integration test for `m20261206_070300_user_personalization_preference`:
//!
//! 1. Verifies `users.personalization_enabled` defaults to `true` (NOT NULL) for existing and new rows.
//! 2. Verifies partial indexes `idx_events_upcoming_published` and `idx_notif_prefs_user_active_follows`.
//! 3. Verifies `down(1) -> up(1)` round-trip restores identical schema & indexes to a fresh migrate-up DB.

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_string, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_070300_user_personalization_preference";
const PARITY_DB: &str = "event_platform_mig_personalization_parity";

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

    let indexes = query_all(
        db,
        "SELECT tablename || '.' || indexname || ':' || indexdef \
         FROM pg_indexes WHERE schemaname = 'public' ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, constraints, indexes)
}

#[tokio::test]
#[serial]
async fn tc_mig_user_personalization_preference_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("target migration present");

        Migrator::up(&db, Some(u32::try_from(idx).unwrap()))
            .await
            .expect("migrate up right before user_personalization_preference");

        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (
                   SELECT 1 FROM information_schema.columns
                   WHERE table_schema = 'public' AND table_name = 'users' AND column_name = 'personalization_enabled'
                 )"
            )
            .await
        );

        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, name, role, status, email_verified_at, api_key)
             VALUES (gen_random_uuid(), 'rec-mig-pre@example.test', 'pw', 'Pre User', 'user', 'active', now(), 'k-rec-mig-pre')",
        )
        .await
        .expect("seed pre-migration user");

        Migrator::up(&db, Some(1))
            .await
            .expect("apply m20261206_070300_user_personalization_preference");

        // Pre-existing user inherits `personalization_enabled = true`.
        assert!(
            query_scalar_bool(
                &db,
                "SELECT personalization_enabled FROM users WHERE email = 'rec-mig-pre@example.test'"
            )
            .await
        );

        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT data_type || ':' || is_nullable || ':' || COALESCE(column_default, '')
                 FROM information_schema.columns
                 WHERE table_schema = 'public' AND table_name = 'users' AND column_name = 'personalization_enabled'"
            )
            .await,
            "boolean:NO:true"
        );

        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (
                   SELECT 1 FROM pg_indexes
                   WHERE schemaname = 'public' AND indexname = 'idx_events_upcoming_published'
                 )"
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (
                   SELECT 1 FROM pg_indexes
                   WHERE schemaname = 'public' AND indexname = 'idx_notif_prefs_user_active_follows'
                 )"
            )
            .await
        );

        db.execute_unprepared("DELETE FROM users WHERE email = 'rec-mig-pre@example.test'")
            .await
            .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down user_personalization_preference");
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (
                   SELECT 1 FROM information_schema.columns
                   WHERE table_schema = 'public' AND table_name = 'users' AND column_name = 'personalization_enabled'
                 )"
            )
            .await
        );
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up user_personalization_preference");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(u32::try_from(idx + 1).unwrap()))
            .await
            .expect("fresh migrate up");
        assert_eq!(after, schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
