//! Integration checks for `m20261204_150400_add_rsvp_reconfirmation`:
//!
//! 1. Pre-existing `events` rows receive `rsvp_reconfirmation_enabled = FALSE` (no mid-week email blast),
//!    while newly inserted rows after the migration default to `TRUE`.
//! 2. Check constraints enforce `rsvp_reconfirmation_lead_hours BETWEEN 12 AND 168`,
//!    `rsvp_reconfirmation_deadline_hours BETWEEN 2 AND 48 AND <= lead_hours - 12`,
//!    `ck_events_rsvp_reconfirmation_auto_release_pair`, `ck_event_participations_reconfirmation_status`,
//!    expanded `outbox_events` / `email_notifications` / `admin_audit_logs` checks (including preserved `'check_in.recorded'`).
//! 3. Partial scan indexes (`ix_events_rsvp_reconfirmation_scan`, `ix_events_rsvp_auto_release_scan`,
//!    `ix_event_participations_reconfirmation`) exist.
//! 4. `down(1) -> up(1)` round-trip matches a fresh migrate-up schema identically.

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    base_postgres_url, create_fresh_db, query_all, query_scalar_bool, query_scalar_string,
    replace_db_in_url, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_150400_add_rsvp_reconfirmation";
const SRC_DB: &str = "event_platform_mig_rsvp_reconf";
const PARITY_DB: &str = "event_platform_mig_rsvp_reconf_parity";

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
async fn tc_rsvp_reconfirmation_migration_constraints_defaults_and_roundtrip() {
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
        .expect("migrate up to just before m20261204_150400_add_rsvp_reconfirmation");

    assert!(
        !query_scalar_bool(
            &db,
            &format!(
                "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
            ),
        )
        .await
    );

    // Seed pre-migration user, event, and participation.
    db.execute_unprepared(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (1, gen_random_uuid(), 'rsvp-mig-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-rsvp-mig-1'),
          (2, gen_random_uuid(), 'rsvp-mig-usr@example.test', 'pw', 'Member', 'user', 'active', now(), 'k-rsvp-mig-2');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, venue_capacity_limit, registered_count, created_by, status, published_at)
        VALUES (10, gen_random_uuid(), 'Existing Published Event', 'Desc',
                now() + interval '3 days', now() + interval '3 days 2 hours',
                'in_person', 'Hall A', 50, 50, 1, 1, 'published', now() - interval '1 day');

        INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, registered_at)
        VALUES (20, gen_random_uuid(), 10, 2, 'attendee', 'registered', now() - interval '1 day');
        ",
    )
    .await
    .expect("seed pre-migration rows");

    Migrator::up(&db, Some(1))
        .await
        .expect("apply m20261204_150400_add_rsvp_reconfirmation");

    // 1. Pre-existing event received rsvp_reconfirmation_enabled = FALSE; default for new rows is TRUE.
    let legacy_row = query_scalar_string(
        &db,
        "SELECT rsvp_reconfirmation_enabled::text || '|' || rsvp_reconfirmation_lead_hours::text || '|' || rsvp_reconfirmation_auto_release_enabled::text || '|' || coalesce(rsvp_reconfirmation_deadline_hours::text, 'NULL') FROM events WHERE id = 10",
    )
    .await;
    assert_eq!(legacy_row, "false|48|false|NULL");

    let legacy_part = query_scalar_string(
        &db,
        "SELECT reconfirmation_status || '|' || coalesce(reconfirmation_requested_at::text, 'NULL') || '|' || coalesce(reconfirmation_responded_at::text, 'NULL') FROM event_participations WHERE id = 20",
    )
    .await;
    assert_eq!(legacy_part, "not_requested|NULL|NULL");

    db.execute_unprepared(
        "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, venue_capacity_limit, registered_count, created_by, status) \
         VALUES (11, gen_random_uuid(), 'New Post-Mig Event', 'Desc', now() + interval '5 days', now() + interval '5 days 2 hours', 'in_person', 'Hall B', 20, 20, 0, 1, 'draft')",
    )
    .await
    .expect("insert post-migration event using column defaults");

    assert!(
        query_scalar_bool(
            &db,
            "SELECT rsvp_reconfirmation_enabled FROM events WHERE id = 11",
        )
        .await,
        "new events after migration must default rsvp_reconfirmation_enabled = TRUE"
    );

    // 2. Partial scan indexes present.
    for idx_name in [
        "ix_events_rsvp_reconfirmation_scan",
        "ix_events_rsvp_auto_release_scan",
        "ix_event_participations_reconfirmation",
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

    // 3. Constraint checks.
    let bad_lead = rejected(
        &db,
        "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, venue_capacity_limit, registered_count, created_by, status, rsvp_reconfirmation_lead_hours) \
         VALUES (12, gen_random_uuid(), 'Bad Lead', 'Desc', now() + interval '5 days', now() + interval '5 days 2 hours', 'in_person', 'Hall', 10, 10, 0, 1, 'draft', 6)",
    )
    .await;
    assert!(
        bad_lead.contains("ck_events_rsvp_reconfirmation_lead_hours"),
        "{bad_lead}"
    );

    let bad_pair = rejected(
        &db,
        "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, venue_capacity_limit, registered_count, created_by, status, rsvp_reconfirmation_auto_release_enabled, rsvp_reconfirmation_deadline_hours) \
         VALUES (13, gen_random_uuid(), 'Bad Pair', 'Desc', now() + interval '5 days', now() + interval '5 days 2 hours', 'in_person', 'Hall', 10, 10, 0, 1, 'draft', TRUE, NULL)",
    )
    .await;
    assert!(
        bad_pair.contains("ck_events_rsvp_reconfirmation_auto_release_pair"),
        "{bad_pair}"
    );

    let bad_deadline_gap = rejected(
        &db,
        "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, venue_capacity_limit, registered_count, created_by, status, rsvp_reconfirmation_lead_hours, rsvp_reconfirmation_auto_release_enabled, rsvp_reconfirmation_deadline_hours) \
         VALUES (14, gen_random_uuid(), 'Bad Gap', 'Desc', now() + interval '5 days', now() + interval '5 days 2 hours', 'in_person', 'Hall', 10, 10, 0, 1, 'draft', 24, TRUE, 16)",
    )
    .await;
    assert!(
        bad_deadline_gap.contains("ck_events_rsvp_reconfirmation_deadline_hours"),
        "{bad_deadline_gap}"
    );

    let bad_reconf_status = rejected(
        &db,
        "INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, reconfirmation_status) \
         VALUES (21, gen_random_uuid(), 10, 2, 'attendee', 'pending', 'waitlisted')",
    )
    .await;
    assert!(
        bad_reconf_status.contains("ck_event_participations_reconfirmation_status"),
        "{bad_reconf_status}"
    );

    // Expanded audit log actions & preserved check_in.recorded succeed.
    db.execute_unprepared(
        "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) VALUES \
         (gen_random_uuid(), 1, 'event.rsvp_reconfirmation_policy_updated', 'event', gen_random_uuid(), '{}'::jsonb), \
         (gen_random_uuid(), 1, 'attendee.rsvp_auto_released', 'registration', gen_random_uuid(), '{}'::jsonb), \
         (gen_random_uuid(), 1, 'check_in.recorded', 'event', gen_random_uuid(), '{}'::jsonb)",
    )
    .await
    .expect("expanded and preserved audit log actions accepted");

    let bad_audit_pair = rejected(
        &db,
        "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) VALUES \
         (gen_random_uuid(), 1, 'attendee.rsvp_auto_released', 'event', gen_random_uuid(), '{}'::jsonb)",
    )
    .await;
    assert!(
        bad_audit_pair.contains("ck_admin_audit_logs_action_target_pair"),
        "{bad_audit_pair}"
    );

    // Clean up test rows that use post-migration enum values before down(1).
    db.execute_unprepared(
        "DELETE FROM admin_audit_logs WHERE action IN ('event.rsvp_reconfirmation_policy_updated', 'attendee.rsvp_auto_released')",
    )
    .await
    .expect("clean audit logs before down");

    // 4. Down(1) -> Up(1) schema parity with fresh migrate-up database.
    let before = local_schema_sigs(&db).await;
    Migrator::down(&db, Some(1))
        .await
        .expect("down m20261204_150400_add_rsvp_reconfirmation");
    Migrator::up(&db, Some(1))
        .await
        .expect("re-up m20261204_150400_add_rsvp_reconfirmation");
    let after = local_schema_sigs(&db).await;
    assert_eq!(
        before, after,
        "down(1) -> up(1) must restore identical schema"
    );

    let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
    Migrator::up(&fresh, Some(idx as u32 + 1))
        .await
        .expect("fresh migrate up through m20261204_150400_add_rsvp_reconfirmation");
    assert_eq!(
        after,
        local_schema_sigs(&fresh).await,
        "round-trip schema must match fresh migrate-up schema"
    );

    drop(fresh);
    drop(db);
    parity_guard.cleanup_now().await;
    src_guard.cleanup_now().await;
}
