//! Auth resilience migration (`m20261124_235900_add_auth_attempt_correlation`) tests:
//! validates `user_sessions.login_attempt_hash` column, hex CHECK constraint,
//! partial index, and reversible `down`/`up` round-trip parity.

use event_platform::errors::db_sqlstate;
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
    MIGRATION_PARITY_DB,
};

async fn session_schema_sigs(db: &DatabaseConnection) -> Vec<String> {
    query_all(
        db,
        "SELECT column_name || ':' || data_type || ':' || is_nullable AS sig \
         FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = 'user_sessions' \
         ORDER BY column_name",
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "sig").unwrap())
    .collect()
}

#[tokio::test]
#[serial]
async fn tc_mig_auth_attempt_correlation_checks_and_round_trip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        Migrator::up(&db, None)
            .await
            .expect("full migration chain through auth resilience must succeed");

        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = 'user_sessions' \
                 AND column_name = 'login_attempt_hash' AND is_nullable = 'YES')",
            )
            .await,
            "user_sessions.login_attempt_hash nullable column must exist"
        );

        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM pg_indexes \
                 WHERE schemaname = current_schema() AND tablename = 'user_sessions' \
                 AND indexname = 'ix_user_sessions_attempt_hash')",
            )
            .await,
            "partial index ix_user_sessions_attempt_hash must exist"
        );

        db.execute_unprepared(
            "INSERT INTO users (email, password, name, pid, api_key) \
             VALUES ('corr@example.test', 'hash', 'Corr', gen_random_uuid(), 'k-corr')",
        )
        .await
        .unwrap();

        let err = db
            .execute_unprepared(
                "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method, login_attempt_hash) \
                 SELECT gen_random_uuid(), id, repeat('a', 64), now() + interval '1 hour', now() + interval '7 days', 'password', 'not-hex' \
                 FROM users WHERE email = 'corr@example.test'",
            )
            .await
            .expect_err("invalid login_attempt_hash must violate ck_user_sessions_attempt_hash_hex");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));

        let before = session_schema_sigs(&db).await;
        // Roll back dynamically down through `m20261124_235900_add_auth_attempt_correlation`
        // regardless of how many newer migrations stack on top of it.
        let applied = Migrator::get_applied_migrations(&db)
            .await
            .expect("list applied migrations");
        let target_pos = applied
            .iter()
            .position(|m| m.name().contains("add_auth_attempt_correlation"))
            .expect("auth_attempt_correlation migration must be applied");
        let rollbacks = u32::try_from(applied.len() - target_pos).expect("rollback count fits u32");
        Migrator::down(&db, Some(rollbacks))
            .await
            .expect("down through auth correlation migration must succeed");
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = 'user_sessions' \
                 AND column_name = 'login_attempt_hash')",
            )
            .await,
            "down(1) must drop login_attempt_hash cleanly"
        );

        Migrator::up(&db, None)
            .await
            .expect("re-applying full chain must succeed");
        assert_eq!(before, session_schema_sigs(&db).await);

        let fresh = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        let mut guard = DbCleanupGuard::new(admin_url, MIGRATION_PARITY_DB);
        Migrator::up(&fresh, None).await.unwrap();
        assert_eq!(before, session_schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
