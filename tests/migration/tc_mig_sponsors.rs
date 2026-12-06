//! Migration integration test for `m20261205_070200_add_sponsors_and_event_sponsors`:
//!
//! 1. Verifies `sponsors`, `sponsor_logos`, and `event_sponsors` CHECK/UNIQUE/partial unique indexes.
//! 2. Verifies `admin_audit_logs` expanded CHECK constraints for `'sponsor'`, `'sponsor.*'`, and `'event.sponsors_updated'`.
//! 3. Verifies `public.f_hard_delete_event(bigint)` deletes `event_sponsors` for the deleted event while preserving catalog `sponsors` and `sponsor_logos`.
//! 4. Verifies `app_runtime` `REVOKE DELETE` on `sponsors` and `sponsor_logos` when `app_runtime` role exists.
//! 5. Verifies `down(1) -> up(1)` round-trip restores identical schema to a fresh migrate-up DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261205_070200_add_sponsors_and_event_sponsors";
const PARITY_DB: &str = "event_platform_mig_sponsors_parity";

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
    expected_sqlstate: &str,
) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail constraint: {sql}"));
    assert_eq!(
        db_sqlstate(&err).as_deref(),
        Some(expected_sqlstate),
        "{sql}: {err}"
    );
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn tc_mig_sponsors_constraints_hard_delete_and_roundtrip() {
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
            .expect("migrate up right before sponsors migration");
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
             VALUES (1, gen_random_uuid(), 'mig-sponsors-admin@example.test', 'x', 'Mig Admin', 'admin', 'active', now(), 'k-sp-1')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("status", "'published'"),
                ("published_at", "now() - interval '1 day'"),
            ],
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply sponsors migration");

        let zero_sha = "a".repeat(64);

        // 1. Valid inserts across sponsors, sponsor_logos, event_sponsors, admin_audit_logs.
        db.execute_unprepared(
            "INSERT INTO sponsors \
             (id, name, name_folded, description, website_url, promo_url, promo_label, is_community_partner, community_partner_tier, community_display_order, created_by) \
             VALUES (100, 'Acme Cloud', 'acme cloud', 'Cloud supporter', 'https://acme.example.com', 'https://acme.example.com/offer', 'Get credits', true, 'principal', 1, 1)",
        )
        .await
        .expect("insert valid community partner sponsor");

        db.execute_unprepared(&format!(
            "INSERT INTO sponsor_logos \
             (id, sponsor_id, object_key, status, size_bytes, width, height, sha256, uploaded_by) \
             VALUES (200, 100, 'sponsor-logos/100/logo.webp', 'active', 2048, 256, 128, '{zero_sha}', 1)"
        ))
        .await
        .expect("insert valid active sponsor logo");

        db.execute_unprepared(
            "INSERT INTO event_sponsors \
             (id, event_id, sponsor_id, tier, display_order, is_visible, custom_note, override_promo_url, override_promo_label, created_by) \
             VALUES (300, 10, 100, 'platinum', 0, true, 'Lead host', 'https://acme.example.com/ev', 'Event offer', 1)",
        )
        .await
        .expect("insert valid event sponsor attachment");

        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES \
             (gen_random_uuid(), 1, 'sponsor.created', 'sponsor', gen_random_uuid(), '{}'::jsonb), \
             (gen_random_uuid(), 1, 'event.sponsors_updated', 'event', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("sponsor & event.sponsors_updated audit log entries accepted");

        // 2. CHECK constraint validation (23514).
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO sponsors (name, name_folded, website_url, created_by) \
                 VALUES ('Bad URL', 'bad url', 'http://acme.example.com', 1)",
                "23514",
            )
            .await,
            "ck_sponsors_website_url"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO sponsors (name, name_folded, promo_label, created_by) \
                 VALUES ('No Promo Url', 'no promo url', 'Claim', 1)",
                "23514",
            )
            .await,
            "ck_sponsors_promo_pair"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO sponsors (name, name_folded, is_community_partner, community_partner_tier, created_by) \
                 VALUES ('Bad Partner', 'bad partner', false, 'community', 1)",
                "23514",
            )
            .await,
            "ck_sponsors_community_tier"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                &format!(
                    "INSERT INTO sponsor_logos (sponsor_id, object_key, status, size_bytes, width, height, sha256, uploaded_by) \
                     VALUES (100, 'sponsor-logos/100/wide.webp', 'pending', 100, 513, 128, '{zero_sha}', 1)"
                ),
                "23514",
            )
            .await,
            "ck_sponsor_logos_width"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_sponsors (event_id, sponsor_id, tier, created_by) \
                 VALUES (10, 100, 'diamond', 1)",
                "23514",
            )
            .await,
            "ck_event_sponsors_tier"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'sponsor.created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 3. Partial unique indexes (23505): duplicate active name, duplicate active logo, duplicate attachment.
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO sponsors (name, name_folded, created_by) \
                 VALUES ('acMe Cloud', 'acme cloud', 1)",
                "23505",
            )
            .await,
            "uq_sponsors_name_active"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                &format!(
                    "INSERT INTO sponsor_logos (sponsor_id, object_key, status, size_bytes, width, height, sha256, uploaded_by) \
                     VALUES (100, 'sponsor-logos/100/logo2.webp', 'active', 500, 64, 64, '{zero_sha}', 1)"
                ),
                "23505",
            )
            .await,
            "uq_sponsor_logos_active"
        );
        assert_eq!(
            expect_constraint_failure(
                &db,
                "INSERT INTO event_sponsors (event_id, sponsor_id, tier, created_by) \
                 VALUES (10, 100, 'gold', 1)",
                "23505",
            )
            .await,
            "uq_event_sponsors_event_sponsor"
        );

        // 4. Hard-deleting event removes event_sponsors while preserving catalog sponsors and sponsor_logos.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must remove event_sponsors and keep shared catalog rows");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_sponsors WHERE event_id = 10)").await);
        assert!(query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM sponsors WHERE id = 100)").await);
        assert!(query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM sponsor_logos WHERE id = 200)").await);

        // 5. Verify app_runtime privileges when role exists.
        if query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_runtime')").await {
            assert!(!query_scalar_bool(&db, "SELECT has_table_privilege('app_runtime', 'public.sponsors', 'DELETE')").await);
            assert!(!query_scalar_bool(&db, "SELECT has_table_privilege('app_runtime', 'public.sponsor_logos', 'DELETE')").await);
            assert!(query_scalar_bool(&db, "SELECT has_table_privilege('app_runtime', 'public.event_sponsors', 'DELETE')").await);
        }

        // Clean up data rows before testing down(1) -> up(1).
        db.execute_unprepared("DELETE FROM sponsor_logos")
            .await
            .unwrap();
        db.execute_unprepared("DELETE FROM sponsors")
            .await
            .unwrap();
        db.execute_unprepared(
            "DELETE FROM admin_audit_logs WHERE target_type = 'sponsor' OR action = 'event.sponsors_updated'",
        )
        .await
        .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down sponsors migration");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up sponsors migration");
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
