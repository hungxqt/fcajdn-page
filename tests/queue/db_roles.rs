//! Database & queue role least-privilege verification (`V42`, `TC-DB-QUEUE-01`, `BL-15`).
//!
//! Verifies both:
//! 1. Static deploy wiring (`deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`,
//!    `deploy/postgres/roles.sql`, `deploy/postgres/harden.sql`) routes queue operations through
//!    `app_queue`, runtime queries through `app_runtime`, and migrations/grants through `app_owner`.
//! 2. Live PostgreSQL 17 role isolation in an ephemeral isolated database (`event_platform_test_db_roles`)
//!    with uniquely named temporary roles cleaned up unconditionally after the test so
//!    `event_platform_test`, `event_platform_test_queue`, and cluster roles remain untouched.

use std::{fs, path::PathBuf};

use event_platform::app::App;
use loco_rs::{
    app::Hooks,
    bgworker::{pg::create_provider, Queue},
    config::PostgresQueueConfig,
    environment::Environment,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement};
use serde_json::json;
use serial_test::serial;

const TEST_ROLES_DB: &str = "event_platform_test_db_roles";

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn replace_db_in_url(url: &str, db_name: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let (prefix, _) = base
        .rsplit_once('/')
        .unwrap_or_else(|| panic!("invalid postgres url: {url}"));
    match query {
        Some(q) => format!("{prefix}/{db_name}?{q}"),
        None => format!("{prefix}/{db_name}"),
    }
}

fn url_with_credentials(base_url: &str, user: &str, pass: &str, db_name: &str) -> String {
    let (scheme, rest) = base_url
        .split_once("://")
        .unwrap_or_else(|| panic!("invalid postgres url scheme: {base_url}"));
    let (_, host_and_path) = rest
        .rsplit_once('@')
        .unwrap_or_else(|| panic!("invalid postgres url authority: {base_url}"));
    let host_only = match host_and_path.split_once('/') {
        Some((h, _)) => h,
        None => host_and_path,
    };
    let query = base_url.split_once('?').map(|(_, q)| q);
    match query {
        Some(q) => format!("{scheme}://{user}:{pass}@{host_only}/{db_name}?{q}"),
        None => format!("{scheme}://{user}:{pass}@{host_only}/{db_name}"),
    }
}

async fn admin_postgres_url() -> String {
    if let Ok(url) = std::env::var("TEST_QUEUE_DATABASE_URL") {
        if !url.trim().is_empty() {
            return replace_db_in_url(&url, "postgres");
        }
    }
    if let Ok(url) = std::env::var("DATABASE_URL") {
        if !url.trim().is_empty() {
            return replace_db_in_url(&url, "postgres");
        }
    }
    let cfg = App::load_config(&Environment::Test)
        .await
        .expect("load test config for postgres URL");
    replace_db_in_url(&cfg.database.uri, "postgres")
}

async fn exec_sql(db: &DatabaseConnection, sql: &str) -> Result<(), String> {
    db.execute_unprepared(sql)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

async fn assert_permission_denied(db: &DatabaseConnection, sql: &str, context: &str) {
    let res = db.execute_unprepared(sql).await;
    let err = res.err().unwrap_or_else(|| {
        panic!("{context}: expected permission error, but SQL succeeded: {sql}")
    });
    let msg = err.to_string().to_lowercase();
    assert!(
        msg.contains("permission denied")
            || msg.contains("insufficient privilege")
            || msg.contains("must be owner"),
        "{context}: expected permission denied, got: {err}"
    );
}

#[test]
fn compose_and_roles_sql_enforce_least_privilege_wiring() {
    let compose = fs::read_to_string(repo_path("deploy/docker-compose.prod.yml"))
        .expect("read docker-compose.prod.yml")
        .replace("\r\n", "\n");
    let env_example =
        fs::read_to_string(repo_path("deploy/.env.prod.example")).expect("read .env.prod.example");
    let roles_sql =
        fs::read_to_string(repo_path("deploy/postgres/roles.sql")).expect("read roles.sql");
    let harden_sql =
        fs::read_to_string(repo_path("deploy/postgres/harden.sql")).expect("read harden.sql");

    // Shared `x-app-env: &app-env` anchor defines runtime DATABASE_URL (`app_runtime`) and QUEUE_URL (`app_queue`).
    assert!(
        compose.contains("x-app-env: &app-env"),
        "expected shared x-app-env: &app-env anchor in docker-compose.prod.yml"
    );

    let queue_url_lines: Vec<&str> = compose
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') && line.contains("QUEUE_URL:"))
        .collect();
    assert!(
        !queue_url_lines.is_empty(),
        "expected non-comment QUEUE_URL definition in shared compose environment"
    );
    for line in &queue_url_lines {
        assert!(
            line.contains("app_queue:") && line.contains("APP_QUEUE_PASSWORD"),
            "QUEUE_URL must authenticate as app_queue: {line}"
        );
        assert!(
            !line.contains("app_owner") && !line.contains("app_runtime"),
            "QUEUE_URL must not reuse app_owner or app_runtime: {line}"
        );
    }

    // `api` and `worker` must inherit `*app-env` (`app_runtime` DB + `app_queue` queue) without overriding URLs with `app_owner`.
    let runtime_db_lines: Vec<&str> = compose
        .lines()
        .filter(|line| {
            !line.trim_start().starts_with('#')
                && line.contains("DATABASE_URL:")
                && line.contains("app_runtime")
        })
        .collect();
    assert!(
        !runtime_db_lines.is_empty(),
        "expected shared DATABASE_URL entry using app_runtime"
    );
    let api_block = compose
        .split("\n  api:\n")
        .nth(1)
        .and_then(|s| s.split("\n  worker:\n").next())
        .expect("find api service block in docker-compose.prod.yml");
    let worker_block = compose
        .split("\n  worker:\n")
        .nth(1)
        .and_then(|s| s.split("\n  scheduler:\n").next())
        .expect("find worker service block in docker-compose.prod.yml");
    let scheduler_block = compose
        .split("\n  scheduler:\n")
        .nth(1)
        .and_then(|s| s.split("\n  proxy:\n").next())
        .expect("find scheduler service block in docker-compose.prod.yml");
    for (svc, block) in [
        ("api", api_block),
        ("worker", worker_block),
        ("scheduler", scheduler_block),
    ] {
        assert!(
            block.contains("<<: *app-env"),
            "{svc} service must inherit shared *app-env anchor"
        );
        assert!(
            !block.lines().any(|line| {
                let trimmed = line.trim_start();
                !trimmed.starts_with('#')
                    && (trimmed.starts_with("DATABASE_URL:") || trimmed.starts_with("QUEUE_URL:"))
            }),
            "{svc} service must not override shared *app-env DATABASE_URL/QUEUE_URL"
        );
    }
    assert!(
        worker_block.contains(r#"command: ["start", "--worker", "--no-banner"]"#),
        "worker service must run worker mode: {worker_block}"
    );
    assert!(
        scheduler_block.contains(r#"command: ["scheduler"]"#),
        "scheduler service must run dedicated scheduler mode: {scheduler_block}"
    );
    assert!(
        !scheduler_block.contains("--no-banner"),
        "loco scheduler CLI does not accept --no-banner: {scheduler_block}"
    );
    assert!(
        scheduler_block.contains("replicas: 1"),
        "scheduler service must remain a single replica: {scheduler_block}"
    );
    assert!(
        compose.contains("APP_OWNER_PASSWORD"),
        "expected privileged DB commands to reference APP_OWNER_PASSWORD"
    );

    // Distinct role passwords must exist in `.env.prod.example`.
    for var in [
        "APP_OWNER_PASSWORD",
        "APP_RUNTIME_PASSWORD",
        "APP_QUEUE_PASSWORD",
    ] {
        assert!(
            env_example.contains(var),
            ".env.prod.example must declare {var}"
        );
    }

    // `roles.sql` must isolate `loco_queue` and scope search_paths cleanly.
    let roles_normalized: String = roles_sql
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    for required in [
        "app_owner",
        "app_runtime",
        "app_queue",
        "loco_queue",
        "authorization",
        "search_path",
        "revoke",
    ] {
        assert!(
            roles_normalized.contains(required),
            "roles.sql missing required least-privilege clause `{required}`"
        );
    }

    // `harden.sql` must enforce freeze & append-only revocations for `app_runtime`.
    for table in [
        "users",
        "speaker_applications",
        "speaker_profiles",
        "event_participations",
        "event_participation_restrictions",
        "attendee_applications",
        "speaker_submissions",
        "speaker_submission_files",
        "event_feedbacks",
        "speaker_session_feedbacks",
        "seaql_migrations",
        "smtp_rate_limits",
        "event_announcements",
        "event_tickets",
        "event_check_ins",
        "backup_runs",
        "event_staff_assignments",
        "email_suppressions",
        "email_delivery_events",
        "user_notifications",
        "event_certificates",
        "http_rate_limits",
        "event_intake_questions",
        "attendee_application_answers",
        "event_series",
        "speaker_submission_co_speakers",
        "event_questions",
        "event_question_upvotes",
        "user_passkeys",
        "webauthn_challenges",
        "user_calendar_feeds",
        "community_topic_requests",
        "community_topic_votes",
        "community_topic_speaker_interests",
        "badges",
        "user_badges",
        "event_reactions",
        "event_venue_maps",
        "event_presence",
        "user_event_recaps",
        "user_ui_hint_dismissals",
        "account_session_audit_logs",
    ] {
        assert!(
            harden_sql.contains(table),
            "harden.sql must restrict or declare app_runtime grants on `{table}`"
        );
    }
    // Tables dropped by the curated Phase 2 migration must not be referenced: a REVOKE/GRANT on a
    // missing table aborts `harden.sql` (ON_ERROR_STOP) after every migration.
    for dropped in [
        "event_capacity_audits",
        "attendee_approval_priority_audits",
        "event_extra_slot_allocations",
        "speaker_submission_fallbacks",
    ] {
        let live_statement = harden_sql.lines().any(|line| {
            let line = line.trim_start();
            !line.starts_with("--") && line.contains(dropped)
        });
        assert!(
            !live_statement,
            "harden.sql must not reference dropped table `{dropped}` outside comments"
        );
    }
}

struct RolesCleanupGuard {
    admin_url: Option<String>,
    owner_role: String,
    runtime_role: String,
    queue_role: String,
}

impl RolesCleanupGuard {
    async fn cleanup_sql(admin_url: &str, owner_role: &str, runtime_role: &str, queue_role: &str) {
        if let Ok(admin_db) = Database::connect(admin_url).await {
            let _ = exec_sql(
                &admin_db,
                &format!("DROP DATABASE IF EXISTS {TEST_ROLES_DB} WITH (FORCE);"),
            )
            .await;
            for role in [queue_role, runtime_role, owner_role] {
                let _ = exec_sql(&admin_db, &format!("DROP OWNED BY {role} CASCADE;")).await;
                let _ = exec_sql(&admin_db, &format!("DROP ROLE IF EXISTS {role};")).await;
            }
        }
    }

    async fn cleanup_now(&mut self) {
        if let Some(admin_url) = self.admin_url.take() {
            Self::cleanup_sql(
                &admin_url,
                &self.owner_role,
                &self.runtime_role,
                &self.queue_role,
            )
            .await;
        }
    }
}

impl Drop for RolesCleanupGuard {
    fn drop(&mut self) {
        if let Some(admin_url) = self.admin_url.take() {
            let owner_role = self.owner_role.clone();
            let runtime_role = self.runtime_role.clone();
            let queue_role = self.queue_role.clone();
            let _ = std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(Self::cleanup_sql(
                        &admin_url,
                        &owner_role,
                        &runtime_role,
                        &queue_role,
                    ));
                }
            })
            .join();
        }
    }
}

#[tokio::test]
#[serial]
async fn postgres17_role_boundaries_and_loco_queue_isolation_hold() {
    let admin_url = admin_postgres_url().await;
    let admin_db = Database::connect(&admin_url)
        .await
        .expect("connect to postgres admin database");

    let suffix = std::process::id();
    let owner_role = format!("tc_v42_owner_{suffix}");
    let runtime_role = format!("tc_v42_runtime_{suffix}");
    let queue_role = format!("tc_v42_queue_{suffix}");
    let test_pass = "TcV42_Ephemeral_Pass_99";

    // Clean stale database/roles from any aborted prior run before starting,
    // and arm RAII Drop guard so panics cannot leak ephemeral roles/DB.
    RolesCleanupGuard::cleanup_sql(&admin_url, &owner_role, &runtime_role, &queue_role).await;
    let mut guard = RolesCleanupGuard {
        admin_url: Some(admin_url.clone()),
        owner_role: owner_role.clone(),
        runtime_role: runtime_role.clone(),
        queue_role: queue_role.clone(),
    };

    let result: Result<(), Box<dyn std::error::Error>> = async {
        for role in [&owner_role, &runtime_role, &queue_role] {
            exec_sql(
                &admin_db,
                &format!("CREATE ROLE {role} WITH LOGIN PASSWORD '{test_pass}';"),
            )
            .await?;
        }

        exec_sql(&admin_db, &format!("CREATE DATABASE {TEST_ROLES_DB};")).await?;

        let target_admin_url = replace_db_in_url(&admin_url, TEST_ROLES_DB);
        let target_admin_db = Database::connect(&target_admin_url).await?;

        // Replicate `deploy/postgres/roles.sql` least-privilege topology on the isolated DB verbatim.
        for stmt in [
            format!("ALTER DATABASE {TEST_ROLES_DB} OWNER TO {owner_role}"),
            format!("REVOKE ALL ON DATABASE {TEST_ROLES_DB} FROM PUBLIC"),
            format!(
                "GRANT CONNECT ON DATABASE {TEST_ROLES_DB} TO {runtime_role}, {queue_role}"
            ),
            "REVOKE CREATE ON SCHEMA public FROM PUBLIC".to_string(),
            format!("GRANT USAGE ON SCHEMA public TO {runtime_role}"),
            format!(
                "ALTER DEFAULT PRIVILEGES FOR ROLE {owner_role} IN SCHEMA public \
                 GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {runtime_role}"
            ),
            format!(
                "ALTER DEFAULT PRIVILEGES FOR ROLE {owner_role} IN SCHEMA public \
                 GRANT USAGE, SELECT ON SEQUENCES TO {runtime_role}"
            ),
            format!("CREATE SCHEMA loco_queue AUTHORIZATION {queue_role}"),
            format!(
                "ALTER ROLE {queue_role} IN DATABASE {TEST_ROLES_DB} SET search_path = loco_queue"
            ),
            format!("GRANT USAGE ON SCHEMA loco_queue TO {owner_role}"),
            format!(
                "ALTER DEFAULT PRIVILEGES FOR ROLE {queue_role} IN SCHEMA loco_queue \
                 GRANT SELECT ON TABLES TO {owner_role}"
            ),
            format!(
                "ALTER DEFAULT PRIVILEGES FOR ROLE {queue_role} IN SCHEMA loco_queue \
                 GRANT USAGE, SELECT ON SEQUENCES TO {owner_role}"
            ),
            format!(
                "ALTER ROLE {owner_role} IN DATABASE {TEST_ROLES_DB} SET search_path = public, loco_queue"
            ),
        ] {
            exec_sql(&target_admin_db, &stmt).await?;
        }
        drop(target_admin_db);

        // 1. `app_owner` owns schema migrations in `public`.
        let owner_url = url_with_credentials(&admin_url, &owner_role, test_pass, TEST_ROLES_DB);
        let owner_db = Database::connect(&owner_url).await?;
        Migrator::up(&owner_db, None).await?;

        // 2. `app_queue` connects ONLY to `loco_queue`, bootstraps `pg_loco_queue`, enqueues, and runs reaper.
        let queue_url = url_with_credentials(&admin_url, &queue_role, test_pass, TEST_ROLES_DB);
        let queue_db = Database::connect(&queue_url).await?;

        let search_path_row = queue_db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SHOW search_path".to_string(),
            ))
            .await?
            .expect("search_path row");
        let search_path: String = search_path_row.try_get("", "search_path")?;
        assert_eq!(search_path.trim(), "loco_queue");

        let qcfg: PostgresQueueConfig =
            serde_json::from_value(json!({ "uri": queue_url.clone() }))?;
        let queue: Queue = create_provider(&qcfg).await?;
        queue.setup().await?;
        queue.ping().await?;
        let job_id = queue
            .enqueue(
                "V42TestWorker".to_string(),
                None,
                json!({ "ok": true }),
                None,
                None,
            )
            .await?;
        assert!(job_id.is_some(), "app_queue must be able to enqueue jobs");
        queue.requeue(&0).await?;
        queue.clear().await?;
        queue.shutdown()?;
        drop(queue);

        // `app_queue` MUST NOT read/write `public` application tables or create tables in `public`.
        assert_permission_denied(
            &queue_db,
            "SELECT count(*) FROM public.users",
            "app_queue reading public.users",
        )
        .await;
        assert_permission_denied(
            &queue_db,
            "SELECT count(*) FROM public.events",
            "app_queue reading public.events",
        )
        .await;
        assert_permission_denied(
            &queue_db,
            "SELECT count(*) FROM public.user_notifications",
            "app_queue reading public.user_notifications",
        )
        .await;
        assert_permission_denied(
            &queue_db,
            "SELECT count(*) FROM public.http_rate_limits",
            "app_queue reading public.http_rate_limits",
        )
        .await;
        assert_permission_denied(
            &queue_db,
            "CREATE TABLE public.unauthorized_queue_table (id int)",
            "app_queue creating table in public",
        )
        .await;
        drop(queue_db);

        // 3. Apply real `deploy/postgres/harden.sql` as `app_owner` (preserving `DO $$ ... END $$;` blocks) and verify `app_runtime` limits.
        let harden_sql: String = fs::read_to_string(repo_path("deploy/postgres/harden.sql"))?
            .lines()
            .filter(|line| !line.trim_start().starts_with('\\'))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("app_runtime", &runtime_role)
            .replace("app_owner", &owner_role)
            .replace("app_queue", &queue_role);
        exec_sql(&owner_db, &harden_sql).await?;

        let runtime_url = url_with_credentials(&admin_url, &runtime_role, test_pass, TEST_ROLES_DB);
        let runtime_db = Database::connect(&runtime_url).await?;

        // Verify Vietnamese diacritic-insensitive folding for app_runtime
        let fold_result: String = runtime_db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT public.f_vn_fold('Đà Nẵng')".to_string(),
            ))
            .await?
            .expect("missing f_vn_fold row")
            .try_get("", "f_vn_fold")?;
        assert_eq!(fold_result, "da nang");

        // `app_owner` can read `loco_queue.pg_loco_queue` (search_path = public, loco_queue + default SELECT grant),
        // can write backup_runs heartbeats, and cannot mutate pg_loco_queue.
        exec_sql(&owner_db, "SELECT count(*) FROM pg_loco_queue;").await?;
        exec_sql(&owner_db, "SELECT count(*) FROM loco_queue.pg_loco_queue;").await?;
        exec_sql(
            &owner_db,
            "INSERT INTO public.backup_runs (backup_kind, size_bytes, sha256, toc_verified) \
             VALUES ('scheduled', 4096, repeat('a', 64), true)",
        )
        .await?;
        assert_permission_denied(
            &owner_db,
            "DELETE FROM loco_queue.pg_loco_queue",
            "app_owner deleting from loco_queue.pg_loco_queue",
        )
        .await;
        drop(owner_db);

        // `app_runtime` can query operational public tables (`users`, `events`) and update feedback ...
        exec_sql(&runtime_db, "SELECT count(*) FROM public.users;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.events;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.backup_runs;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.user_notifications;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.event_staff_assignments;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.email_suppressions;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.email_delivery_events;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.event_certificates;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.http_rate_limits;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.user_oauth_identities;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.oauth_transactions;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.user_step_up_proofs;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.event_intake_questions;").await?;
        exec_sql(&runtime_db, "SELECT count(*) FROM public.attendee_application_answers;").await?;
        exec_sql(
            &runtime_db,
            "UPDATE public.event_feedbacks SET comment = NULL WHERE id = -1",
        )
        .await?;
        exec_sql(
            &runtime_db,
            "UPDATE public.speaker_session_feedbacks SET comment = NULL WHERE id = -1",
        )
        .await?;
        exec_sql(
            &runtime_db,
            "DELETE FROM public.user_notifications WHERE id = -1",
        )
        .await?;
        exec_sql(
            &runtime_db,
            "DELETE FROM public.http_rate_limits WHERE bucket_key = 'nonexistent'",
        )
        .await?;
        exec_sql(
            &runtime_db,
            "DELETE FROM public.oauth_transactions WHERE state_hash = 'nonexistent'",
        )
        .await?;
        exec_sql(
            &runtime_db,
            "DELETE FROM public.user_step_up_proofs WHERE proof_token_hash = 'nonexistent'",
        )
        .await?;

        // Verify F28 `http_rate_limits` is UNLOGGED ('u') and all F26 9 indexes exist.
        let unlogged_row = runtime_db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT relpersistence::text AS rp FROM pg_class WHERE relname = 'http_rate_limits' AND relnamespace = 'public'::regnamespace".to_string(),
            ))
            .await?
            .expect("http_rate_limits in pg_class");
        assert_eq!(unlogged_row.try_get::<String>("", "rp")?, "u");

        for expected_idx in [
            "ix_backup_runs_completed_at",
            "ix_email_notifications_outbox_event",
            "ix_outbox_events_processed_purge",
            "ix_email_notifications_created_id",
            "ix_event_check_ins_checked_in_by",
            "ix_events_finalized_by",
            "ix_event_feedbacks_user_id",
            "ix_speaker_session_feedbacks_user_id",
            "ix_speaker_session_feedbacks_participation_id",
        ] {
            let idx_row = runtime_db
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'public' AND indexname = $1) AS present",
                    [expected_idx.into()],
                ))
                .await?
                .expect("pg_indexes lookup");
            assert!(
                idx_row.try_get::<bool>("", "present")?,
                "missing expected Wave 4 F26 index `{expected_idx}`"
            );
        }

        // ... but CANNOT DELETE protected tables, CANNOT mutate legacy/migration tables, and CANNOT bypass into `loco_queue` or DDL.
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.users WHERE id = -1",
            "app_runtime deleting from users",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_participations WHERE id = -1",
            "app_runtime deleting from event_participations",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.attendee_applications WHERE id = -1",
            "app_runtime deleting from attendee_applications",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.speaker_submissions WHERE id = -1",
            "app_runtime deleting from speaker_submissions",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.speaker_submission_files WHERE id = -1",
            "app_runtime deleting from speaker_submission_files",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_feedbacks WHERE id = -1",
            "app_runtime deleting from event_feedbacks",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.speaker_session_feedbacks WHERE id = -1",
            "app_runtime deleting from speaker_session_feedbacks",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.event_announcements SET subject = 'tampered' WHERE id = -1",
            "app_runtime updating event_announcements",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_announcements WHERE id = -1",
            "app_runtime deleting from event_announcements",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.speaker_applications SET status = 'approved' WHERE id = -1",
            "app_runtime mutating speaker_applications",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.speaker_profiles SET bio = 'x' WHERE id = -1",
            "app_runtime mutating speaker_profiles",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.seaql_migrations WHERE version = 'none'",
            "app_runtime mutating seaql_migrations",
        )
        .await;
        // ADR-009: app_runtime can upsert smtp_rate_limits via try_acquire_permit, never DELETE.
        assert!(
            event_platform::models::smtp_rate_limits::Model::try_acquire_permit(
                &runtime_db,
                5.0,
                1.0,
                std::time::Duration::ZERO,
            )
            .await
            .expect("app_runtime must be able to acquire smtp_rate_limits permit")
            .is_some()
        );
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.smtp_rate_limits WHERE id = 1",
            "app_runtime deleting from smtp_rate_limits",
        )
        .await;
        // Finding 28: `http_rate_limits` is UNLOGGED ('u') and app_runtime can upsert + purge.
        let relpers: String = runtime_db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT relpersistence::text AS p FROM pg_class WHERE relname = 'http_rate_limits'"
                    .to_string(),
            ))
            .await?
            .expect("http_rate_limits pg_class row")
            .try_get("", "p")?;
        assert_eq!(relpers, "u", "http_rate_limits must be UNLOGGED");
        assert!(matches!(
            event_platform::models::http_rate_limits::Model::check_and_consume(
                &runtime_db,
                "db_roles_probe",
                1.0,
                2.0,
                60,
            )
            .await?,
            event_platform::models::http_rate_limits::RateLimitDecision::Allowed { .. }
        ));
        exec_sql(
            &runtime_db,
            "UPDATE public.http_rate_limits SET expires_at = now() - interval '1 minute' WHERE bucket_key = 'db_roles_probe'",
        )
        .await?;
        assert_eq!(
            event_platform::models::http_rate_limits::Model::purge_expired(&runtime_db, 100)
                .await?,
            1
        );
        assert_permission_denied(
            &runtime_db,
            "INSERT INTO public.backup_runs (backup_kind, size_bytes, sha256, toc_verified) VALUES ('manual', 1024, repeat('b', 64), true)",
            "app_runtime inserting backup_runs",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.backup_runs SET toc_verified = false WHERE id = 1",
            "app_runtime updating backup_runs",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.backup_runs WHERE id = 1",
            "app_runtime deleting backup_runs",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.event_tickets SET ticket_code = '00000000000000000000' WHERE id = -1",
            "app_runtime updating event_tickets",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_tickets WHERE id = -1",
            "app_runtime deleting event_tickets",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_participation_restrictions WHERE id = -1",
            "app_runtime deleting event_participation_restrictions",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.event_check_ins SET method = 'manual' WHERE id = -1",
            "app_runtime updating event_check_ins",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_check_ins WHERE id = -1",
            "app_runtime deleting event_check_ins",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_staff_assignments WHERE id = -1",
            "app_runtime deleting event_staff_assignments",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.email_suppressions WHERE id = -1",
            "app_runtime deleting email_suppressions",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.email_delivery_events SET diagnostic_code = 'x' WHERE id = -1",
            "app_runtime updating email_delivery_events",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.email_delivery_events WHERE id = -1",
            "app_runtime deleting email_delivery_events",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.event_certificates SET recipient_name_snapshot = 'x' WHERE id = -1",
            "app_runtime updating event_certificates",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_certificates WHERE id = -1",
            "app_runtime deleting event_certificates",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.event_intake_questions WHERE id = -1",
            "app_runtime deleting event_intake_questions",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.attendee_application_answers SET answer_text = 'x' WHERE id = -1",
            "app_runtime updating attendee_application_answers",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "DELETE FROM public.attendee_application_answers WHERE id = -1",
            "app_runtime deleting attendee_application_answers",
        )
        .await;
        // Wave 5 least-privilege assertions.
        for protected_delete_table in [
            "event_series",
            "speaker_submission_co_speakers",
            "event_questions",
            "user_passkeys",
            "user_calendar_feeds",
            "community_topic_requests",
            "badges",
            "user_badges",
            "event_reactions",
            "event_venue_maps",
            "user_event_recaps",
        ] {
            assert_permission_denied(
                &runtime_db,
                &format!("DELETE FROM public.{protected_delete_table} WHERE id = -1"),
                &format!("app_runtime deleting {protected_delete_table}"),
            )
            .await;
        }
        assert_permission_denied(
            &runtime_db,
            "UPDATE public.event_reactions SET reaction_kind = 'heart' WHERE id = -1",
            "app_runtime updating append-only event_reactions",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "INSERT INTO public.badges (pid, slug, name, description, icon_key, criteria_kind, threshold) VALUES (gen_random_uuid(), 'forged', 'x', 'y', 'z', 'first_check_in', 1)",
            "app_runtime inserting into read-only badges catalog",
        )
        .await;
        let presence_row = runtime_db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT relpersistence::text AS p FROM pg_class WHERE relname = 'event_presence' AND relnamespace = 'public'::regnamespace".to_string(),
            ))
            .await?
            .expect("event_presence pg_class row");
        assert_eq!(
            presence_row.try_get::<String>("", "p")?,
            "u",
            "event_presence must be UNLOGGED"
        );
        assert_permission_denied(
            &runtime_db,
            "SELECT count(*) FROM loco_queue.pg_loco_queue",
            "app_runtime reading loco_queue.pg_loco_queue directly",
        )
        .await;
        assert_permission_denied(
            &runtime_db,
            "CREATE TABLE public.unauthorized_runtime_table (id int)",
            "app_runtime creating DDL in public",
        )
        .await;

        drop(runtime_db);
        Ok(())
    }
    .await;

    guard.cleanup_now().await;
    result.expect("TC-DB-QUEUE-01 Postgres 17 role isolation suite failed");
}
