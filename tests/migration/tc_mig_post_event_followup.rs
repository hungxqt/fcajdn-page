//! Migration integration test for `m20262104_000001_post_event_followup_notifications`:
//!
//! 1. Verifies expanded CHECK constraints on `notification_preferences`, `outbox_events`, and
//!    `email_notifications` (`post_event_followup` & `event.post_event_followup`), including
//!    `ck_notification_preferences_type_scope` rejecting scoped `post_event_followup` rows and
//!    `ck_outbox_events_fanout_bound` requiring non-null `fanout_upper_bound`.
//! 2. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20262104_000001_post_event_followup_notifications";
const PARITY_DB: &str = "event_platform_mig_post_event_followup_parity";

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

async fn expect_check_failure(db: &DatabaseConnection, sql: &str) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail constraint: {sql}"));
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"), "{sql}: {err}");
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn tc_mig_post_event_followup_constraints_and_roundtrip() {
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
            .expect("migrate up right before post_event_followup");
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
             VALUES (1, gen_random_uuid(), 'mig-pef@example.test', 'x', 'Mig User', 'user', 'active', now(), 'k-pef-1')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("status", "'completed'"),
                ("published_at", "now() - interval '2 days'"),
                ("completed_at", "now() - interval '1 day'"),
            ],
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply post_event_followup migration");

        // 1. notification_preferences accepts global `post_event_followup` & rejects scoped rows.
        db.execute_unprepared(
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
             VALUES (1, 'post_event_followup', false)",
        )
        .await
        .expect("global post_event_followup preference accepted");
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO notification_preferences (user_id, notification_type, topic_tag, email_enabled) \
                 VALUES (1, 'post_event_followup', 'rust', true)",
            )
            .await,
            "ck_notification_preferences_type_scope"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
                 VALUES (1, 'unknown_type', true)",
            )
            .await,
            "ck_notification_preferences_type"
        );

        // 2. outbox_events accepts `event.post_event_followup` with non-null bound and rejects NULL bound.
        db.execute_unprepared(&crate::support::outbox_insert_sql(
            10,
            &[
                ("event_type", "'event.post_event_followup'"),
                ("fanout_upper_bound", "25"),
            ],
        ))
        .await
        .expect("event.post_event_followup outbox accepted");
        assert_eq!(
            expect_check_failure(
                &db,
                &crate::support::outbox_insert_sql(
                    10,
                    &[
                        ("event_type", "'event.post_event_followup'"),
                        ("fanout_upper_bound", "NULL"),
                    ],
                ),
            )
            .await,
            "ck_outbox_events_fanout_bound"
        );

        // 3. email_notifications accepts `post_event_followup`.
        db.execute_unprepared(&crate::support::email_notification_insert_sql(
            1,
            &[
                ("event_id", "10"),
                ("notification_type", "'post_event_followup'"),
            ],
        ))
        .await
        .expect("email_notifications post_event_followup accepted");

        // Clean up new enum values before testing down(1).
        db.execute_unprepared(
            "DELETE FROM email_notifications WHERE notification_type = 'post_event_followup'; \
             DELETE FROM outbox_events WHERE event_type = 'event.post_event_followup'; \
             DELETE FROM notification_preferences WHERE notification_type = 'post_event_followup';",
        )
        .await
        .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down post_event_followup");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up post_event_followup");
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
