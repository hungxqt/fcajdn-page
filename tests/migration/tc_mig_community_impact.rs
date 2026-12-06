//! Migration integration test for `m20261206_070200_community_impact_analytics_indexes` (`P4-F05`).
//!
//! 1. Verifies all 4 covering partial indexes exist after `up(1)`:
//!    `idx_events_eligible_starts_at`, `idx_ep_confirmed_user_event`,
//!    `idx_ep_speaker_approved_event`, `idx_users_active_verified`.
//! 2. Verifies `down(1)` drops all 4 indexes cleanly.
//! 3. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use migration::{Migrator, MigratorTrait};
use sea_orm::DatabaseConnection;
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_070200_community_impact_analytics_indexes";
const PARITY_DB: &str = "event_platform_mig_community_impact_parity";

const INDEX_NAMES: [&str; 4] = [
    "idx_events_eligible_starts_at",
    "idx_ep_confirmed_user_event",
    "idx_ep_speaker_approved_event",
    "idx_users_active_verified",
];

async fn schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>) {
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
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (idx, constraints)
}

#[tokio::test]
#[serial]
async fn community_impact_analytics_indexes_up_down_and_fresh_parity() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("community impact index migration registered in Migrator");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before community impact indexes");

        for name in INDEX_NAMES {
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'public' AND indexname = '{name}')"
                    ),
                )
                .await,
                "index {name} must not exist before applying {MIGRATION_NAME}"
            );
        }

        Migrator::up(&db, Some(1))
            .await
            .expect("apply m20261206_070200_community_impact_analytics_indexes");

        for name in INDEX_NAMES {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'public' AND indexname = '{name}')"
                    ),
                )
                .await,
                "index {name} missing after up(1)"
            );
        }

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down community impact indexes");

        for name in INDEX_NAMES {
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'public' AND indexname = '{name}')"
                    ),
                )
                .await,
                "down(1) must drop {name}"
            );
        }

        Migrator::up(&db, Some(1))
            .await
            .expect("re-up community impact indexes");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up through community impact indexes");
        let fresh_sigs = schema_sigs(&fresh).await;
        drop(fresh);
        guard.cleanup_now().await;

        assert_eq!(
            after, fresh_sigs,
            "re-applied migration schema must match fresh migrate-up schema"
        );
    })
    .await;
}
