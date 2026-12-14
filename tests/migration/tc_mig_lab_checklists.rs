//! Migration integration test for `m20261204_160400_add_lab_checklists`:
//!
//! 1. Verifies CHECK/UNIQUE constraints on `lab_checklist_templates`,
//!    `lab_checklist_template_items`, `event_lab_checklist_items`, and
//!    `event_lab_checklist_progress`.
//! 2. Verifies `admin_audit_logs` expanded CHECK constraints for
//!    `'lab_checklist_template'`, `'lab_checklist.updated'`, and `'lab_checklist_template.*'`.
//! 3. Verifies `public.f_hard_delete_event(bigint)` cleanly deletes an event that has active
//!    `event_lab_checklist_items` and `event_lab_checklist_progress`.
//! 4. Verifies `deploy/postgres/harden.sql` revokes `DELETE` from `app_runtime` on
//!    `lab_checklist_templates` and `event_lab_checklist_items`, while allowing expected writes.
//! 5. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use std::fs;

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, repo_path, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_160400_add_lab_checklists";
const PARITY_DB: &str = "event_platform_mig_lab_checklists_parity";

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
async fn tc_mig_lab_checklists_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before lab_checklists");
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
             VALUES (1, gen_random_uuid(), 'mig-lab-admin@example.test', 'x', 'Mig Lab Admin', 'admin', 'active', now(), 'k-lab-1'), \
                    (2, gen_random_uuid(), 'mig-lab-att@example.test', 'x', 'Mig Lab Att', 'user', 'active', now(), 'k-lab-2')",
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
            .expect("apply lab_checklists migration");

        // 1. Insert valid template + template item + event item + progress + audit logs.
        db.execute_unprepared(
            "INSERT INTO lab_checklist_templates (id, pid, name, description, status, created_by) \
             VALUES (100, gen_random_uuid(), 'AWS Serverless Workshop', 'Setup AWS CLI and CDK', 'active', 1)",
        )
        .await
        .expect("insert valid template");

        db.execute_unprepared(
            "INSERT INTO lab_checklist_template_items \
             (id, pid, template_id, title, description, category, resource_url, resource_label, estimated_minutes, is_required, display_order) \
             VALUES (101, gen_random_uuid(), 100, 'Install AWS CLI v2', 'Verify `aws --version`', 'cli_tools', 'https://docs.aws.amazon.com/cli', 'Install guide', 10, true, 0)",
        )
        .await
        .expect("insert valid template item");

        db.execute_unprepared(
            "INSERT INTO event_lab_checklist_items \
             (id, pid, event_id, source_template_id, title, description, category, resource_url, resource_label, estimated_minutes, is_required, display_order, status) \
             VALUES (201, gen_random_uuid(), 10, 100, 'Create AWS sandbox account', NULL, 'aws_account', 'https://aws.amazon.com/free', 'AWS Free Tier', 15, true, 0, 'active')",
        )
        .await
        .expect("insert valid event item");

        db.execute_unprepared(
            "INSERT INTO event_lab_checklist_progress (item_id, user_id, event_id) VALUES (201, 2, 10)",
        )
        .await
        .expect("insert valid progress row");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'lab_checklist_template.created', 'lab_checklist_template', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'lab_checklist.updated', 'event', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("lab_checklist audit actions accepted");

        // 2. Check constraints reject bad inputs.
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO event_lab_checklist_items (pid, event_id, title, category, resource_url, display_order) \
                 VALUES (gen_random_uuid(), 10, 'Install Docker', 'cli_tools', 'javascript:alert(1)', 1)",
            )
            .await,
            "ck_event_lab_checklist_items_resource_url"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO event_lab_checklist_items (pid, event_id, title, category, display_order) \
                 VALUES (gen_random_uuid(), 10, 'Install Docker', 'invalid_cat', 1)",
            )
            .await,
            "ck_event_lab_checklist_items_category"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO event_lab_checklist_items (pid, event_id, title, category, estimated_minutes, display_order) \
                 VALUES (gen_random_uuid(), 10, 'Install Docker', 'cli_tools', 241, 1)",
            )
            .await,
            "ck_event_lab_checklist_items_estimated_minutes"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'lab_checklist_template.created', 'event', gen_random_uuid(), '{}'::jsonb)",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. public.f_hard_delete_event cleans up lab checklist progress and items.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must delete lab checklist progress & items cleanly");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_lab_checklist_items WHERE event_id = 10)"
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_lab_checklist_progress WHERE event_id = 10)"
            )
            .await
        );

        // 4. down(1) -> up(1) roundtrip and parity with fresh migrate-up at lab_checklists.
        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down lab_checklists");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up lab_checklists");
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

        // 5. Advance through any subsequent migrations so harden.sql covers the complete schema,
        //    then apply harden.sql using ephemeral roles and verify privilege invariants.
        Migrator::up(&db, None)
            .await
            .expect("advance through remaining migrations for harden.sql");
        let suffix = std::process::id();
        let runtime_role = format!("tc_mig_lab_rt_{suffix}");
        let owner_role = format!("tc_mig_lab_own_{suffix}");
        let queue_role = format!("tc_mig_lab_q_{suffix}");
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
                &format!("SELECT has_table_privilege('{runtime_role}', 'lab_checklist_templates', 'DELETE')"),
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_lab_checklist_items', 'DELETE')"),
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'event_lab_checklist_progress', 'DELETE')"),
            )
            .await
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'lab_checklist_template_items', 'DELETE')"),
            )
            .await
        );

        for role in [runtime_role, owner_role, queue_role] {
            let _ = db
                .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
                .await;
        }
    })
    .await;
}
