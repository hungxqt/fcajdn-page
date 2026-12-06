//! Migration integration test for `m20261206_060100_add_volunteer_management` (`P4-F04-T01`):
//!
//! 1. Verifies `event_volunteer_roles` & `event_volunteer_assignments` CHECK constraints,
//!    composite `(role_id, event_id)` FK rejecting cross-event role bindings, partial unique
//!    index `uq_event_volunteer_active_per_user` allowing re-application after `declined`/`withdrawn`,
//!    and `ck_event_volunteer_assignments_reviewer_not_self`.
//! 2. Verifies seeded volunteer badges (`first-volunteer`, `community-helper`),
//!    `notification_preferences` (`volunteer_updates`), `outbox_events`, `email_notifications`,
//!    and `admin_audit_logs` CHECK constraints.
//! 3. Verifies cumulative `public.f_hard_delete_event(bigint)` removes volunteer roles,
//!    assignments, and `volunteer_assignment` outbox rows alongside the event.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_060100_add_volunteer_management";
const PARITY_DB: &str = "event_platform_mig_volunteer_management_parity";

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
#[allow(clippy::too_many_lines)]
async fn tc_mig_volunteer_management_constraints_hard_delete_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("volunteer management migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before volunteer management");

        Migrator::up(&db, Some(1))
            .await
            .expect("apply volunteer management migration");

        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM badges WHERE slug IN ('first-volunteer', 'community-helper') AND criteria_kind = 'volunteer_events'",
            )
            .await,
            2
        );

        db.execute_unprepared(
            "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key) \
             VALUES (1, gen_random_uuid(), 'vol-admin@example.test', 'x', 'Admin', 'admin', 'active', now(), 'k1'), \
                    (2, gen_random_uuid(), 'vol-member@example.test', 'x', 'Member', 'user', 'active', now(), 'k2')",
        )
        .await
        .expect("seed users");

        let ev_10 = crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("pid", "'00000000-0000-4000-8000-000000000010'"),
                ("title", "'Event 10'"),
                ("status", "'published'"),
                ("published_at", "now()"),
            ],
        );
        let ev_11 = crate::support::event_insert_sql(
            1,
            &[
                ("id", "11"),
                ("pid", "'00000000-0000-4000-8000-000000000011'"),
                ("title", "'Event 11'"),
                ("status", "'published'"),
                ("published_at", "now()"),
            ],
        );
        db.execute_unprepared(&format!("{ev_10}; {ev_11};"))
            .await
            .expect("seed events");

        db.execute_unprepared(
            "INSERT INTO event_volunteer_roles (id, event_id, title, description, capacity, approved_count, status, display_order, created_by) \
             OVERRIDING SYSTEM VALUE \
             VALUES (100, 10, 'Check-in Desk', 'Welcome guests', 2, 0, 'open', 0, 1), \
                    (101, 11, 'Stage Support', 'Run mic', 2, 0, 'open', 0, 1)",
        )
        .await
        .expect("insert volunteer roles");

        // Role capacity bounds check.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_volunteer_roles (event_id, title, capacity, approved_count, created_by) \
                 VALUES (10, 'Overbooked', 2, 3, 1)",
                "23514",
            )
            .await,
            "ck_event_volunteer_roles_approved_bounds"
        );

        // Composite FK rejects cross-event role binding.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_volunteer_assignments (event_id, role_id, user_id, status) \
                 VALUES (10, 101, 2, 'pending')",
                "23503",
            )
            .await,
            "fk_event_volunteer_assignments_role_event"
        );

        // Self-review check constraint blocks reviewed_by == user_id.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_volunteer_assignments (event_id, role_id, user_id, status, reviewed_by, reviewed_at) \
                 VALUES (10, 100, 2, 'approved', 2, now())",
                "23514",
            )
            .await,
            "ck_event_volunteer_assignments_reviewer_not_self"
        );

        // Declined/withdrawn rows allow new active application; duplicate active row fails partial unique index.
        db.execute_unprepared(
            "INSERT INTO event_volunteer_assignments (id, event_id, role_id, user_id, status, motivation) \
             OVERRIDING SYSTEM VALUE \
             VALUES (200, 10, 100, 2, 'declined', 'First try'), \
                    (201, 10, 100, 2, 'approved', 'Approved try')",
        )
        .await
        .expect("insert declined then active assignment");

        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_volunteer_assignments (event_id, role_id, user_id, status) \
                 VALUES (10, 100, 2, 'pending')",
                "23505",
            )
            .await,
            "uq_event_volunteer_active_per_user"
        );

        // New notification preferences, outbox, email, and audit CHECKs accept volunteer values.
        db.execute_unprepared(
            "INSERT INTO notification_preferences (user_id, notification_type, email_enabled) \
             VALUES (2, 'volunteer_updates', false)",
        )
        .await
        .expect("volunteer_updates preference accepted");

        db.execute_unprepared(
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload) \
             VALUES ('volunteer.application_received', 'volunteer_assignment', 201, 'vol-app-201', '{}'::jsonb)",
        )
        .await
        .expect("volunteer.application_received outbox accepted");

        db.execute_unprepared(
            "INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key, status) \
             VALUES (gen_random_uuid(), 'volunteer_assignment_reviewed', 2, 10, 'vol-member@example.test', 'vol-email-201', 'pending')",
        )
        .await
        .expect("volunteer_assignment_reviewed email accepted");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'volunteer_role.created', 'volunteer_role', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("volunteer audit row accepted");

        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'volunteer_role.created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // f_hard_delete_event cleans event 10, its volunteer roles/assignments, emails, and outbox rows.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event on event 10");

        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_volunteer_roles WHERE event_id = 10)",
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_volunteer_assignments WHERE event_id = 10)",
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM outbox_events WHERE aggregate_type = 'volunteer_assignment' AND aggregate_id = 201)",
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM email_notifications WHERE event_id = 10)",
            )
            .await
        );

        // Clean seeded test rows before down(1) -> up(1) parity check.
        db.execute_unprepared(
            "DELETE FROM notification_preferences WHERE notification_type = 'volunteer_updates'; \
             DELETE FROM admin_audit_logs WHERE target_type = 'volunteer_role'; \
             DELETE FROM event_volunteer_roles WHERE event_id = 11;",
        )
        .await
        .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down volunteer management");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up volunteer management");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up through volunteer management");
        assert_eq!(after, schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
