//! Integration checks for `m20261216_172918_events_live_engagement_flag`:
//!
//! 1. `events.live_engagement_enabled` is `TRUE` for events that existed before the migration, so
//!    their live reactions and presence keep working until an organizer turns them off.
//! 2. New rows default to `TRUE` and the column accepts an explicit `FALSE`.
//! 3. `down(1) -> up(1)` drops and restores the column without touching other columns.

use migration::{Migrator, MigratorTrait};
use sea_orm::ConnectionTrait;
use serial_test::serial;

use super::harness::{
    base_postgres_url, create_fresh_db, query_scalar_bool, query_scalar_i64, replace_db_in_url,
    DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261216_172918_events_live_engagement_flag";
const SRC_DB: &str = "event_platform_mig_live_engagement";

const COLUMN_EXISTS: &str = "SELECT COUNT(*)::bigint FROM information_schema.columns \
     WHERE table_name = 'events' AND column_name = 'live_engagement_enabled'";

#[tokio::test]
#[serial]
async fn tc_live_engagement_flag_defaults_on_for_existing_and_new_events_and_round_trips() {
    let base_url = base_postgres_url().await;
    let admin_url = replace_db_in_url(&base_url, "postgres");
    let mut src_guard = DbCleanupGuard::new(admin_url.clone(), SRC_DB);
    let db = create_fresh_db(&admin_url, SRC_DB).await;

    let pending = Migrator::get_pending_migrations(&db)
        .await
        .expect("list pending migrations");
    let idx = pending
        .iter()
        .position(|m| m.name() == MIGRATION_NAME)
        .expect("target migration present");
    Migrator::up(&db, Some(u32::try_from(idx).expect("index fits u32")))
        .await
        .expect("migrate up to just before the live engagement flag");
    assert_eq!(query_scalar_i64(&db, COLUMN_EXISTS).await, 0);

    db.execute_unprepared(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES (1, gen_random_uuid(), 'live-mig-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-live-mig-1');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, venue_capacity_limit, registered_count, created_by, status, published_at)
        VALUES (10, gen_random_uuid(), 'Live Event', 'Desc',
                now() + interval '3 days', now() + interval '3 days 2 hours',
                'in_person', 'Hall A', 50, 50, 0, 1, 'published', now() - interval '1 day');
        ",
    )
    .await
    .expect("seed a published event before the migration");

    Migrator::up(&db, Some(1))
        .await
        .expect("apply the live engagement flag migration");

    // 1. The existing event keeps live reactions and presence on.
    assert!(
        query_scalar_bool(
            &db,
            "SELECT live_engagement_enabled FROM events WHERE id = 10"
        )
        .await
    );

    // 2. New rows default to on; an organizer can store off.
    db.execute_unprepared(
        r"
        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, venue_capacity_limit, registered_count, created_by, status)
        VALUES (11, gen_random_uuid(), 'New Event', 'Desc',
                now() + interval '5 days', now() + interval '5 days 2 hours',
                'in_person', 'Hall B', 20, 20, 0, 1, 'draft');
        UPDATE events SET live_engagement_enabled = FALSE WHERE id = 10;
        ",
    )
    .await
    .expect("insert with the default and store an explicit false");
    assert!(
        query_scalar_bool(
            &db,
            "SELECT live_engagement_enabled FROM events WHERE id = 11"
        )
        .await
    );
    assert!(
        !query_scalar_bool(
            &db,
            "SELECT live_engagement_enabled FROM events WHERE id = 10"
        )
        .await
    );

    // 3. Round trip.
    Migrator::down(&db, Some(1))
        .await
        .expect("down the live engagement flag");
    assert_eq!(query_scalar_i64(&db, COLUMN_EXISTS).await, 0);
    assert_eq!(
        query_scalar_i64(&db, "SELECT COUNT(*)::bigint FROM events").await,
        2,
        "rolling back drops the column only"
    );
    Migrator::up(&db, Some(1))
        .await
        .expect("re-apply the live engagement flag");
    assert_eq!(query_scalar_i64(&db, COLUMN_EXISTS).await, 1);
    assert!(
        query_scalar_bool(
            &db,
            "SELECT live_engagement_enabled FROM events WHERE id = 10"
        )
        .await
    );

    drop(db);
    src_guard.cleanup_now().await;
}
