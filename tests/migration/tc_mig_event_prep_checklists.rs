//! Migration integration test for `m20261205_070100_add_event_prep_checklists`:
//!
//! 1. Verifies `"Standard In-Person AWS Meetup"` seed template (`15` items across all `6`
//!    operational categories) is inserted idempotently on migration up.
//! 2. Verifies schema CHECK / UNIQUE constraints (`ck_event_prep_templates_slug`,
//!    `ck_event_prep_template_items_due_offset`, `ck_event_prep_tasks_completed`,
//!    `ck_admin_audit_logs_action_target_pair`).
//! 3. Verifies `public.f_hard_delete_event(bigint)` cleans `event_prep_tasks` while preserving
//!    `event_prep_templates`.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.
//! 5. Verifies `deploy/postgres/harden.sql` revokes `DELETE` on `event_prep_templates` for
//!    `app_runtime` while preserving `SELECT/INSERT/UPDATE` and `DELETE` on items/tasks.

use std::fs;

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, repo_path, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261205_070100_add_event_prep_checklists";
const PARITY_DB: &str = "event_platform_mig_event_prep_parity";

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
async fn tc_mig_event_prep_checklists_seed_constraints_cascade_and_harden() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("event_prep_checklists migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up right before event_prep_checklists");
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
             VALUES (1, gen_random_uuid(), 'mig-prep-admin@example.test', 'x', 'Mig Prep Admin', 'admin', 'active', now(), 'k-prep-1')",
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
            .expect("apply event_prep_checklists migration");

        // 1. Default template seeded idempotently with 15 items across all 6 categories.
        let seeded_item_count = query_all(
            &db,
            "SELECT COUNT(*) AS c \
             FROM event_prep_template_items i \
             JOIN event_prep_templates t ON t.id = i.template_id \
             WHERE t.slug = 'standard-in-person-aws-meetup' AND t.is_archived = false",
        )
        .await[0]
            .try_get::<i64>("", "c")
            .unwrap();
        assert_eq!(seeded_item_count, 15);

        let category_count = query_all(
            &db,
            "SELECT COUNT(DISTINCT i.category) AS c \
             FROM event_prep_template_items i \
             JOIN event_prep_templates t ON t.id = i.template_id \
             WHERE t.slug = 'standard-in-person-aws-meetup'",
        )
        .await[0]
            .try_get::<i64>("", "c")
            .unwrap();
        assert_eq!(category_count, 6);

        // 2. Constraints & admin_audit_logs action/target checks.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_prep_templates (slug, name) VALUES ('-bad-slug', 'Valid Name')",
                "23514",
            )
            .await,
            "ck_event_prep_templates_slug"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_prep_template_items (template_id, category, title, due_offset_days) \
                 VALUES ((SELECT id FROM event_prep_templates WHERE slug = 'standard-in-person-aws-meetup'), 'venue', 'Out of bounds offset', -181)",
                "23514",
            )
            .await,
            "ck_event_prep_template_items_due_offset"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_prep_tasks (event_id, category, title, status, completed_at, created_by) \
                 VALUES (10, 'venue', 'Missing completed timestamp', 'done', NULL, 1)",
                "23514",
            )
            .await,
            "ck_event_prep_tasks_completed"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'prep_template.created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        db.execute_unprepared(
            "INSERT INTO event_prep_tasks (event_id, source_template_id, category, title, status, created_by) \
             VALUES (10, (SELECT id FROM event_prep_templates WHERE slug = 'standard-in-person-aws-meetup'), 'venue', 'Confirm projector cables', 'todo', 1)",
        )
        .await
        .expect("insert event prep task");

        // 3. f_hard_delete_event cleans event_prep_tasks while keeping templates.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event deletes event_prep_tasks cleanly");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_prep_tasks WHERE event_id = 10)")
                .await
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_prep_templates WHERE slug = 'standard-in-person-aws-meetup')",
            )
            .await
        );

        // 4. down(1) -> up(1) parity against a fresh DB.
        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down event_prep_checklists");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up event_prep_checklists");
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

        // 5. harden.sql enforces DELETE revocation on event_prep_templates for app_runtime.
        Migrator::up(&db, None)
            .await
            .expect("advance through remaining migrations for harden.sql");
        let suffix = std::process::id();
        let runtime_role = format!("tc_mig_prep_rt_{suffix}");
        let owner_role = format!("tc_mig_prep_own_{suffix}");
        let queue_role = format!("tc_mig_prep_q_{suffix}");
        db.execute_unprepared(&format!(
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
        db.execute_unprepared(&harden_sql)
            .await
            .expect("apply harden.sql");

        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_prep_templates', 'DELETE')"),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on event_prep_templates"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_prep_templates', 'UPDATE')"),
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_prep_template_items', 'DELETE')"),
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_prep_tasks', 'DELETE')"),
            )
            .await
        );

        let tx = db.begin().await.unwrap();
        tx.execute_unprepared(&format!("SET LOCAL ROLE {runtime_role};"))
            .await
            .unwrap();
        let del_err = tx
            .execute_unprepared("DELETE FROM event_prep_templates WHERE id = -1")
            .await
            .expect_err("runtime DELETE on event_prep_templates must be denied");
        assert!(del_err.to_string().to_lowercase().contains("permission denied"));
        tx.rollback().await.unwrap();

        let _ = db
            .execute_unprepared(&format!(
                "DROP ROLE IF EXISTS {runtime_role}; DROP ROLE IF EXISTS {owner_role}; DROP ROLE IF EXISTS {queue_role};"
            ))
            .await;
    })
    .await;
}
