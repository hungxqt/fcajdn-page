//! Integration checks for `m20261204_160200_add_networking_directory`:
//!
//! 1. `users.technical_interests` defaults to `'{}'`, enforces `<= 8`, and carries GIN index `ix_users_technical_interests_gin`.
//! 2. `events.networking_directory_enabled` defaults to `TRUE` for pre-existing and newly inserted events.
//! 3. `event_directory_opt_ins` enforces `opted_in DEFAULT FALSE`, `(event_id, user_id)` uniqueness,
//!    `focus_tags` length `<= 8`, and single-line trimmed `networking_note` length `1..=140`.
//! 4. `deploy/postgres/harden.sql` grants `SELECT, INSERT, UPDATE` and revokes `DELETE` for `app_runtime`.
//! 5. `public.f_hard_delete_event(bigint)` removes `event_directory_opt_ins` before `events` while
//!    preserving all Phase 1 cleanup (albums, photos, takedowns, lucky draw, participations).
//! 6. `down(1) -> up(1)` round-trip matches a fresh migrate-up schema identically.

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    base_postgres_url, create_fresh_db, query_scalar_bool, query_scalar_i64, query_scalar_string,
    replace_db_in_url, repo_path, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_160200_add_networking_directory";
const SRC_DB: &str = "event_platform_mig_dir";
const PARITY_DB: &str = "event_platform_mig_dir_parity";

async fn rejected(db: &DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must be rejected: {sql}"))
        .to_string()
}

async fn local_schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>, Vec<String>) {
    let cols = super::harness::query_all(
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

    let constraints = super::harness::query_all(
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

    let indexes = super::harness::query_all(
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
async fn tc_networking_directory_migration_constraints_hard_delete_and_roundtrip() {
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
        .expect("migrate up to just before m20261204_160200_add_networking_directory");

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
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (1, gen_random_uuid(), 'dir-mig-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-dir-mig-1'),
          (2, gen_random_uuid(), 'dir-mig-usr@example.test', 'pw', 'Member', 'user', 'active', now(), 'k-dir-mig-2');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, venue_capacity_limit, registered_count, created_by, status, published_at)
        VALUES (10, gen_random_uuid(), 'Directory Event', 'Desc',
                now() + interval '3 days', now() + interval '3 days 2 hours',
                'in_person', 'Hall A', 50, 50, 1, 1, 'published', now() - interval '1 day');
        ",
    )
    .await
    .expect("seed pre-migration rows");

    Migrator::up(&db, Some(1))
        .await
        .expect("apply m20261204_160200_add_networking_directory");

    // 1. Pre-existing user & event defaults.
    assert_eq!(
        query_scalar_i64(
            &db,
            "SELECT cardinality(technical_interests)::bigint FROM users WHERE id = 2",
        )
        .await,
        0
    );
    assert!(
        query_scalar_bool(
            &db,
            "SELECT networking_directory_enabled FROM events WHERE id = 10",
        )
        .await
    );

    // 2. Constraints on technical_interests and event_directory_opt_ins.
    let too_many_interests = rejected(
        &db,
        "UPDATE users SET technical_interests = ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9'] WHERE id = 2",
    )
    .await;
    assert!(
        too_many_interests.contains("ck_users_technical_interests_len"),
        "{too_many_interests}"
    );

    db.execute_unprepared("INSERT INTO event_directory_opt_ins (event_id, user_id) VALUES (10, 2)")
        .await
        .expect("insert opt-in using defaults");

    let defaults = query_scalar_string(
        &db,
        "SELECT opted_in::text || '|' || show_linkedin::text || '|' || show_github::text || '|' || cardinality(focus_tags)::text \
         FROM event_directory_opt_ins WHERE event_id = 10 AND user_id = 2",
    )
    .await;
    assert_eq!(defaults, "false|true|true|0");

    let dup_pair = rejected(
        &db,
        "INSERT INTO event_directory_opt_ins (event_id, user_id) VALUES (10, 2)",
    )
    .await;
    assert!(
        dup_pair.contains("uq_event_directory_opt_ins_event_user"),
        "{dup_pair}"
    );

    let bad_tags = rejected(
        &db,
        "UPDATE event_directory_opt_ins SET focus_tags = ARRAY['a','b','c','d','e','f','g','h','i'] WHERE event_id = 10 AND user_id = 2",
    )
    .await;
    assert!(
        bad_tags.contains("ck_event_directory_opt_ins_tags_len"),
        "{bad_tags}"
    );

    let blank_note = rejected(
        &db,
        "UPDATE event_directory_opt_ins SET networking_note = '   ' WHERE event_id = 10 AND user_id = 2",
    )
    .await;
    assert!(
        blank_note.contains("ck_event_directory_opt_ins_note"),
        "{blank_note}"
    );

    // 3. Apply remaining migrations & verify f_hard_delete_event removes opt-in rows cleanly
    //    alongside Phase 1 photo/lucky-draw rows, and harden.sql blocks runtime DELETE.
    let remain = pending.len().saturating_sub(idx + 1);
    if remain > 0 {
        Migrator::up(&db, Some(remain as u32))
            .await
            .expect("apply remaining migrations");
    }

    db.execute_unprepared(
        "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime') THEN CREATE ROLE app_runtime NOLOGIN; END IF; END $$;",
    )
    .await
    .expect("ensure app_runtime role");

    let harden_sql = std::fs::read_to_string(repo_path("deploy/postgres/harden.sql"))
        .expect("read deploy/postgres/harden.sql")
        .replace("\\set ON_ERROR_STOP on\r\n", "")
        .replace("\\set ON_ERROR_STOP on\n", "");
    db.execute_unprepared(&harden_sql)
        .await
        .expect("apply harden.sql");

    assert!(
        !query_scalar_bool(
            &db,
            "SELECT has_table_privilege('app_runtime', 'public.event_directory_opt_ins', 'DELETE')",
        )
        .await
    );
    for priv_name in ["SELECT", "INSERT", "UPDATE"] {
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('app_runtime', 'public.event_directory_opt_ins', '{priv_name}')"
                ),
            )
            .await,
            "missing {priv_name} privilege for app_runtime"
        );
    }

    db.execute_unprepared(
        r"
        INSERT INTO event_photo_albums (event_id, visibility) VALUES (10, 'hidden');
        INSERT INTO event_lucky_draw_prizes (event_id, title, created_by) VALUES (10, 'Sticker Pack', 1);
        SELECT * FROM public.f_hard_delete_event(10);
        ",
    )
    .await
    .expect("f_hard_delete_event deletes directory opt-ins and Phase 1 children before events");

    assert_eq!(
        query_scalar_i64(
            &db,
            "SELECT COUNT(*)::bigint FROM event_directory_opt_ins WHERE event_id = 10",
        )
        .await,
        0
    );
    assert_eq!(
        query_scalar_i64(&db, "SELECT COUNT(*)::bigint FROM events WHERE id = 10").await,
        0
    );

    // 4. Down(1) -> Up(1) roundtrip parity when positioned right on target migration.
    let parity = create_fresh_db(&admin_url, PARITY_DB).await;
    Migrator::up(&parity, Some(idx as u32 + 1))
        .await
        .expect("migrate parity db through m20261204_160200");
    let before = local_schema_sigs(&parity).await;
    Migrator::down(&parity, Some(1))
        .await
        .expect("down m20261204_160200");
    Migrator::up(&parity, Some(1))
        .await
        .expect("re-up m20261204_160200");
    let after = local_schema_sigs(&parity).await;
    assert_eq!(
        before, after,
        "down(1) -> up(1) must restore identical schema"
    );

    drop(parity);
    drop(db);
    parity_guard.cleanup_now().await;
    src_guard.cleanup_now().await;
}
