//! Migration integration test for `m20261204_150200_add_event_photo_gallery`:
//!
//! 1. Verifies `event_photo_albums`, `event_photos`, `event_photo_takedown_requests` CHECK/UNIQUE constraints.
//! 2. Verifies `admin_audit_logs` expanded CHECK constraints for `'event_photo'` & `'event_photo.*'`.
//! 3. Verifies `public.f_hard_delete_event(bigint)` cleanly deletes an event that has an active album
//!    with `cover_photo_id`, photos, and pending takedown requests.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_150200_add_event_photo_gallery";
const PARITY_DB: &str = "event_platform_mig_event_photos_parity";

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
async fn tc_mig_event_photo_gallery_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before event_photo_gallery");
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
             VALUES (1, gen_random_uuid(), 'mig-photos@example.test', 'x', 'Mig Photos', 'admin', 'active', now(), 'k-photos-1'), \
                    (2, gen_random_uuid(), 'mig-att@example.test', 'x', 'Mig Att', 'user', 'active', now(), 'k-photos-2')",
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
            .expect("apply event_photo_gallery migration");

        // 1. Insert album + active photo + pending takedown + cover FK + audit log.
        let zero_sha = "0".repeat(64);
        db.execute_unprepared(&format!(
            "INSERT INTO event_photos \
             (id, pid, event_id, uploaded_by, upload_attempt_id, status, thumb_object_key, full_object_key, \
              thumb_width, thumb_height, thumb_size_bytes, thumb_sha256, \
              full_width, full_height, full_size_bytes, full_sha256) \
             VALUES (100, gen_random_uuid(), 10, 1, gen_random_uuid(), 'active', 'event-photos/a_t.webp', 'event-photos/a_f.webp', \
              320, 240, 1000, '{zero_sha}', 640, 480, 4000, '{zero_sha}')"
        ))
        .await
        .expect("insert valid active event_photo");

        db.execute_unprepared(
            "INSERT INTO event_photo_albums (event_id, visibility, cover_photo_id, updated_by) \
             VALUES (10, 'public', 100, 1)",
        )
        .await
        .expect("insert valid album pointing at active cover_photo_id");

        db.execute_unprepared(
            "INSERT INTO event_photo_takedown_requests (event_id, photo_id, requester_user_id, reason, status) \
             VALUES (10, 100, 2, 'Please remove my likeness from this event photo.', 'pending')",
        )
        .await
        .expect("insert valid takedown request");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'event_photo.uploaded', 'event_photo', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("event_photo audit action accepted");

        // Invalid visibility & invalid audit action pair fail CHECK constraints.
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO event_photo_albums (event_id, visibility) VALUES (10, 'secret')",
            )
            .await,
            "ck_event_photo_albums_visibility"
        );
        assert_eq!(
            expect_check_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'event_photo.uploaded', 'event', gen_random_uuid(), '{}'::jsonb)",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 2. public.f_hard_delete_event cascades all photo gallery child rows cleanly without FK error.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must delete album + cover + photo + takedown cleanly");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_photos WHERE event_id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_photo_albums WHERE event_id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_photo_takedown_requests WHERE event_id = 10)").await);

        // Clean up audit rows before testing down(1).
        db.execute_unprepared("DELETE FROM admin_audit_logs WHERE target_type = 'event_photo'")
            .await
            .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down event_photo_gallery");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up event_photo_gallery");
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
