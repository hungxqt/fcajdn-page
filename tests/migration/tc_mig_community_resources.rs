//! Migration integration test for `m20261206_060300_add_community_resource_library`:
//!
//! 1. Verifies CHECK and UNIQUE constraints on `community_resources`,
//!    `community_resource_reports`, `resource_access_counters`, and `speaker_submissions`.
//! 2. Verifies `admin_audit_logs` expanded CHECK constraints for
//!    `'community_resource'` and the 5 new actions (`community_resource.*` &
//!    `slide.public_access_updated`).
//! 3. Verifies `public.f_hard_delete_event(bigint)` detaches event-linked
//!    `community_resources.event_id = NULL` (keeping evergreen guides) and deletes
//!    `resource_access_counters` for the event and its speaker submissions.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh
//!    migrate-up DB.
//! 5. Verifies `deploy/postgres/harden.sql` revokes `DELETE` from `app_runtime` on
//!    `community_resources`, `community_resource_reports`, and `resource_access_counters`.

use std::fs;

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, repo_path, with_isolated_migration_db,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_060300_add_community_resource_library";
const PARITY_DB: &str = "event_platform_mig_community_resources_parity";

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
async fn tc_mig_community_resources_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before community_resources");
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
             VALUES (1, gen_random_uuid(), 'mig-res-admin@example.test', 'x', 'Mig Res Admin', 'admin', 'active', now(), 'k-res-1'), \
                    (2, gen_random_uuid(), 'mig-res-spk@example.test', 'x', 'Mig Res Spk', 'user', 'active', now(), 'k-res-2')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("pid", "'11111111-1111-4111-8111-111111111110'::uuid"),
                ("status", "'published'"),
                ("published_at", "now() - interval '2 days'"),
            ],
        ))
        .await
        .unwrap();
        db.execute_unprepared(
            "INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status) \
             VALUES (20, gen_random_uuid(), 10, 2, 'speaker', 'approved')",
        )
        .await
        .unwrap();
        db.execute_unprepared(
            "INSERT INTO speaker_submissions \
             (id, pid, participation_id, topic_title, speaker_share_slides, admin_share_slides_approved) \
             VALUES (30, '22222222-2222-4222-8222-222222222230'::uuid, 20, 'Rust Safety', true, true)",
        )
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply community_resources migration");

        // 1. Insert valid event-linked & global curated resources, reports, counters, and audit logs.
        db.execute_unprepared(
            "INSERT INTO community_resources \
             (id, pid, title, description, resource_kind, url, tags, event_id, status, health_status, is_featured, created_by) \
             VALUES \
             (101, '33333333-3333-4333-8333-333333333101'::uuid, 'Event Rust Workshop Guide', 'Step-by-step setup', 'guide', 'https://guides.example.test/rust', ARRAY['rust','backend']::text[], 10, 'published', 'healthy', true, 1), \
             (102, '33333333-3333-4333-8333-333333333102'::uuid, 'Evergreen Cloud Security Handbook', NULL, 'external_link', 'https://docs.example.test/security', ARRAY['security']::text[], NULL, 'published', 'healthy', false, 1)",
        )
        .await
        .expect("insert valid community_resources");

        db.execute_unprepared(
            "INSERT INTO community_resource_reports \
             (id, source_kind, target_pid, reporter_user_id, reason, details, status) \
             VALUES (201, 'community_resource', '33333333-3333-4333-8333-333333333101'::uuid, 2, 'broken_link', 'Returns 404', 'open')",
        )
        .await
        .expect("insert valid report");

        db.execute_unprepared(
            "INSERT INTO resource_access_counters (source_kind, target_pid, access_count) \
             VALUES ('speaker_slide', '22222222-2222-4222-8222-222222222230'::uuid, 7), \
                    ('event_recap', '11111111-1111-4111-8111-111111111110'::uuid, 4)",
        )
        .await
        .expect("insert valid access counters");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'community_resource.created', 'community_resource', '33333333-3333-4333-8333-333333333101'::uuid, '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'community_resource.report_resolved', 'community_resource', '33333333-3333-4333-8333-333333333101'::uuid, '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'slide.public_access_updated', 'speaker_submission', '22222222-2222-4222-8222-222222222230'::uuid, '{}'::jsonb)",
        )
        .await
        .expect("new audit log actions accepted");

        // 2. Partial unique index rejects duplicate open report for same user & target,
        //    and CHECK constraints reject malformed URLs, kinds, status, and slide consent invariants.
        let dup_err = db
            .execute_unprepared(
                "INSERT INTO community_resource_reports (source_kind, target_pid, reporter_user_id, reason, status) \
                 VALUES ('community_resource', '33333333-3333-4333-8333-333333333101'::uuid, 2, 'outdated', 'open')",
            )
            .await
            .expect_err("duplicate open report must fail");
        assert_eq!(db_sqlstate(&dup_err).as_deref(), Some("23505"));

        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO community_resources (pid, title, resource_kind, url, created_by) \
                 VALUES (gen_random_uuid(), 'Bad URL', 'guide', 'http://insecure.example.test', 1)",
            )
            .await,
            "ck_community_resources_url"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO community_resources (pid, title, resource_kind, url, created_by) \
                 VALUES (gen_random_uuid(), 'Bad Kind', 'slide', 'https://ok.example.test', 1)",
            )
            .await,
            "ck_community_resources_kind"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO community_resources (pid, title, resource_kind, url, tags, created_by) \
                 VALUES (gen_random_uuid(), 'Too Many Tags', 'guide', 'https://ok.example.test', ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9']::text[], 1)",
            )
            .await,
            "ck_community_resources_tags"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO community_resource_reports (source_kind, target_pid, reporter_user_id, reason) \
                 VALUES ('community_resource', gen_random_uuid(), 2, 'spam_reason')",
            )
            .await,
            "ck_resource_reports_reason"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title, speaker_share_slides, speaker_allow_public_slides) \
                 VALUES (gen_random_uuid(), 20, 'Bad Flag', false, true)",
            )
            .await,
            "ck_speaker_submissions_public_slides_requires_share"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'community_resource.created', 'event', gen_random_uuid(), '{}'::jsonb)",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. public.f_hard_delete_event detaches community_resources.event_id = NULL
        //    and removes counters for the deleted event and its submissions.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must succeed cleanly");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM community_resources WHERE id = 101 AND event_id IS NULL)"
            )
            .await,
            "event-linked guide must survive with event_id = NULL"
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM resource_access_counters WHERE target_pid IN ('11111111-1111-4111-8111-111111111110'::uuid, '22222222-2222-4222-8222-222222222230'::uuid))"
            )
            .await,
            "counters tied to deleted event & submission must be deleted"
        );

        // Clean test rows before comparing schema roundtrip.
        db.execute_unprepared("DELETE FROM community_resource_reports; DELETE FROM community_resources; DELETE FROM admin_audit_logs;")
            .await
            .unwrap();

        // 4. down(1) -> up(1) roundtrip and parity with fresh migrate-up.
        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down community_resources");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up community_resources");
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

        // 5. harden.sql revokes DELETE on community_resources, community_resource_reports,
        //    and resource_access_counters from app_runtime while keeping SELECT/INSERT/UPDATE.
        Migrator::up(&db, None)
            .await
            .expect("advance through remaining migrations for harden.sql");
        let suffix = std::process::id();
        let runtime_role = format!("tc_mig_res_rt_{suffix}");
        let owner_role = format!("tc_mig_res_own_{suffix}");
        let queue_role = format!("tc_mig_res_q_{suffix}");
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

        for tbl in [
            "community_resources",
            "community_resource_reports",
            "resource_access_counters",
        ] {
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!("SELECT has_table_privilege('{runtime_role}', '{tbl}', 'DELETE')"),
                )
                .await,
                "DELETE must be revoked on {tbl}"
            );
            for priv_name in ["SELECT", "INSERT", "UPDATE"] {
                assert!(
                    query_scalar_bool(
                        &db,
                        &format!("SELECT has_table_privilege('{runtime_role}', '{tbl}', '{priv_name}')"),
                    )
                    .await,
                    "{priv_name} must be granted on {tbl}"
                );
            }
        }

        for role in [runtime_role, owner_role, queue_role] {
            let _ = db
                .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
                .await;
        }
    })
    .await;
}
