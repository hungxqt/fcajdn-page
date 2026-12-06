//! Integration checks for `m20261206_060400_extend_user_calendar_feeds` (`P4-F07-T01`):
//!
//! 1. Pre-existing `user_calendar_feeds` rows keep active `token_hash`, receive `revoked_at = NULL`,
//!    `include_volunteer_shifts = true`, and `reminder_minutes = NULL`.
//! 2. `ck_user_calendar_feeds_hash` enforces mutual exclusivity between active (`token_hash`
//!    64-char hex, `revoked_at IS NULL`) and soft-revoked preference rows (`token_hash IS NULL`,
//!    `revoked_at IS NOT NULL`), while partial index `uq_user_calendar_feeds_active_hash` allows
//!    multiple revoked preference rows and forbids duplicate active token hashes.
//! 3. `ck_user_calendar_feeds_reminder` accepts only `NULL` or `{15, 30, 60, 1440}` and
//!    `idx_events_public_calendar_feed` exists.
//! 4. `down(1) -> up(1)` round-trip matches a fresh migrate-up schema identically, and
//!    `deploy/postgres/harden.sql` preserves `SELECT/INSERT/UPDATE` while revoking `DELETE` on
//!    `user_calendar_feeds` from `app_runtime`.

use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, Database, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    base_postgres_url, create_fresh_db, query_all, query_scalar_bool, query_scalar_string,
    replace_db_in_url, repo_path, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261206_060400_extend_user_calendar_feeds";
const SRC_DB: &str = "event_platform_mig_calendar_feeds";
const PARITY_DB: &str = "event_platform_mig_calendar_feeds_parity";

async fn rejected(db: &DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must be rejected: {sql}"))
        .to_string()
}

async fn local_schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>, Vec<String>) {
    let cols = query_all(
        db,
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable \
         FROM information_schema.columns \
         WHERE table_schema = 'public' \
         ORDER BY table_name, ordinal_position",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let constraints = query_all(
        db,
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c \
         JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let indexes = query_all(
        db,
        "SELECT tablename || '.' || indexname || ':' || indexdef \
         FROM pg_indexes \
         WHERE schemaname = 'public' \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, constraints, indexes)
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_calendar_feeds_migration_constraints_harden_and_roundtrip() {
    let base_url = base_postgres_url().await;
    let admin_url = replace_db_in_url(&base_url, "postgres");
    let mut src_guard = DbCleanupGuard::new(admin_url.clone(), SRC_DB);
    let mut parity_guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
    let db = create_fresh_db(&admin_url, SRC_DB).await;

    let pending = Migrator::get_pending_migrations(&db)
        .await
        .expect("list pending migrations");
    let idx = pending
        .iter()
        .position(|m| m.name() == MIGRATION_NAME)
        .expect("target migration present");

    Migrator::up(&db, Some(idx as u32))
        .await
        .expect("migrate up to just before m20261206_060400_extend_user_calendar_feeds");

    assert!(
        !query_scalar_bool(
            &db,
            &format!(
                "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
            ),
        )
        .await
    );

    // Seed pre-migration users and an active user_calendar_feeds row.
    db.execute_unprepared(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (1, gen_random_uuid(), 'cal-mig-1@example.test', 'pw', 'One', 'user', 'active', now(), 'k-cal-mig-1'),
          (2, gen_random_uuid(), 'cal-mig-2@example.test', 'pw', 'Two', 'user', 'active', now(), 'k-cal-mig-2'),
          (3, gen_random_uuid(), 'cal-mig-3@example.test', 'pw', 'Three', 'user', 'active', now(), 'k-cal-mig-3'),
          (4, gen_random_uuid(), 'cal-mig-4@example.test', 'pw', 'Four', 'user', 'active', now(), 'k-cal-mig-4');

        INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, created_at)
        VALUES (
          10,
          gen_random_uuid(),
          1,
          repeat('a', 64),
          now() - interval '2 days',
          now() - interval '2 days'
        );
        ",
    )
    .await
    .expect("seed pre-migration rows");

    Migrator::up(&db, Some(1))
        .await
        .expect("apply m20261206_060400_extend_user_calendar_feeds");

    // 1. Existing active row preserves token_hash and gets expected column defaults.
    let legacy_row = query_scalar_string(
        &db,
        "SELECT coalesce(revoked_at::text, 'NULL') || '|' || include_volunteer_shifts::text || '|' || coalesce(reminder_minutes::text, 'NULL') FROM user_calendar_feeds WHERE id = 10",
    )
    .await;
    assert_eq!(legacy_row, "NULL|true|NULL");

    // 2. Partial indexes exist.
    for idx_name in [
        "uq_user_calendar_feeds_active_hash",
        "idx_events_public_calendar_feed",
    ] {
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = 'public' AND indexname = '{idx_name}')"
                ),
            )
            .await,
            "missing partial index {idx_name}"
        );
    }

    // 3. Soft-revoked rows with token_hash = NULL allow multiple users without colliding.
    db.execute_unprepared(
        r"
        INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, revoked_at, include_volunteer_shifts, reminder_minutes, created_at)
        VALUES
          (11, gen_random_uuid(), 2, NULL, now(), now(), false, 30, now()),
          (12, gen_random_uuid(), 3, NULL, now(), now(), true, 1440, now());
        ",
    )
    .await
    .expect("multiple soft-revoked preference rows allowed");

    // Rejected states:
    let bad_null_pair = rejected(
        &db,
        "INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, revoked_at, created_at) \
         VALUES (13, gen_random_uuid(), 4, NULL, now(), NULL, now())",
    )
    .await;
    assert!(
        bad_null_pair.contains("ck_user_calendar_feeds_hash"),
        "{bad_null_pair}"
    );

    let bad_both_set = rejected(
        &db,
        "INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, revoked_at, created_at) \
         VALUES (14, gen_random_uuid(), 4, repeat('b', 64), now(), now(), now())",
    )
    .await;
    assert!(
        bad_both_set.contains("ck_user_calendar_feeds_hash"),
        "{bad_both_set}"
    );

    let bad_reminder = rejected(
        &db,
        "INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, revoked_at, reminder_minutes, created_at) \
         VALUES (15, gen_random_uuid(), 4, repeat('c', 64), now(), NULL, 45, now())",
    )
    .await;
    assert!(
        bad_reminder.contains("ck_user_calendar_feeds_reminder"),
        "{bad_reminder}"
    );

    let dup_hash = rejected(
        &db,
        "INSERT INTO user_calendar_feeds (id, pid, user_id, token_hash, rotated_at, revoked_at, created_at) \
         VALUES (16, gen_random_uuid(), 4, repeat('a', 64), now(), NULL, now())",
    )
    .await;
    assert!(
        dup_hash.contains("uq_user_calendar_feeds_active_hash"),
        "{dup_hash}"
    );

    // 4. Down(1) -> Up(1) schema parity with fresh migrate-up database.
    let before = local_schema_sigs(&db).await;
    Migrator::down(&db, Some(1))
        .await
        .expect("down m20261206_060400_extend_user_calendar_feeds");
    Migrator::up(&db, Some(1))
        .await
        .expect("re-up m20261206_060400_extend_user_calendar_feeds");
    let after = local_schema_sigs(&db).await;
    assert_eq!(
        before, after,
        "down(1) -> up(1) must restore identical schema"
    );

    let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
    Migrator::up(&fresh, Some(idx as u32 + 1))
        .await
        .expect("fresh migrate up through m20261206_060400_extend_user_calendar_feeds");
    assert_eq!(
        after,
        local_schema_sigs(&fresh).await,
        "round-trip schema must match fresh migrate-up schema"
    );

    // 5. Verify harden.sql grants SELECT/INSERT/UPDATE and revokes DELETE on user_calendar_feeds.
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let runtime_role = format!("tc_mig_cal_runtime_{suffix}");
    let owner_role = format!("tc_mig_cal_owner_{suffix}");
    let queue_role = format!("tc_mig_cal_queue_{suffix}");
    fresh
        .execute_unprepared(&format!(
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
    fresh.execute_unprepared(&harden_sql).await.unwrap();

    assert!(
        !query_scalar_bool(
            &fresh,
            &format!(
                "SELECT has_table_privilege('{runtime_role}', 'public.user_calendar_feeds', 'DELETE')"
            ),
        )
        .await,
        "app_runtime must NOT have DELETE privilege on user_calendar_feeds"
    );
    assert!(
        query_scalar_bool(
            &fresh,
            &format!(
                "SELECT has_table_privilege('{runtime_role}', 'public.user_calendar_feeds', 'UPDATE')"
            ),
        )
        .await
            && query_scalar_bool(
                &fresh,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'public.user_calendar_feeds', 'INSERT')"
                ),
            )
            .await,
        "app_runtime must retain INSERT and UPDATE privileges on user_calendar_feeds"
    );

    drop(fresh);
    drop(db);
    if let Ok(adb) = Database::connect(&admin_url).await {
        for role in [&runtime_role, &owner_role, &queue_role] {
            let _ = adb
                .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
                .await;
        }
    }
    parity_guard.cleanup_now().await;
    src_guard.cleanup_now().await;
}
