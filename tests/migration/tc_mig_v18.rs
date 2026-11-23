//! Ticket & Check-in (`m20261117_150421_add_event_tickets_and_check_ins`) migration tests:
//! schema constraints, indexes, `ON DELETE RESTRICT`, and disposable-DB `down`/`up` round-trip
//! rehearsal (Plan Section 2 & Task 7).

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, query_scalar_string,
    with_isolated_migration_db, DbCleanupGuard, MIGRATION_PARITY_DB,
};

async fn schema_sigs(db: &DatabaseConnection) -> Vec<(String, Vec<String>)> {
    let cols_sql =
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable AS sig \
         FROM information_schema.columns WHERE table_schema = current_schema() \
         ORDER BY table_name, column_name";
    let idx_sql = "SELECT tablename || '.' || indexname || ':' || indexdef AS sig \
                   FROM pg_indexes WHERE schemaname = current_schema() ORDER BY tablename, indexname";
    let cons_sql = "SELECT t.relname || '.' || c.conname || ':' || c.contype::text || ':' || c.convalidated::text || ':' || pg_get_constraintdef(c.oid) AS sig \
                    FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
                    JOIN pg_namespace n ON n.oid = t.relnamespace \
                    WHERE n.nspname = current_schema() ORDER BY t.relname, c.conname";
    let mut out = Vec::new();
    for (label, sql) in [
        ("columns", cols_sql),
        ("indexes", idx_sql),
        ("constraints", cons_sql),
    ] {
        let sigs = query_all(db, sql)
            .await
            .into_iter()
            .map(|r| r.try_get("", "sig").unwrap())
            .collect();
        out.push((label.to_string(), sigs));
    }
    out
}

async fn expect_state(db: &DatabaseConnection, sql: &str, expected_sqlstate: &str) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail: {sql}"));
    assert_eq!(
        db_sqlstate(&err).as_deref(),
        Some(expected_sqlstate),
        "{sql}: {err}"
    );
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_mig_16_ticket_and_check_in_schema_constraints_and_down_up_round_trip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        // 1. Upgrade from v1.7 (19 migrations) -> 20 migrations with pre-existing participations.
        Migrator::up(&db, Some(19))
            .await
            .expect("v1.7 schema succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            19
        );

        let admin = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig16-adm@example.test', 'x', gen_random_uuid()::text, 'Admin', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let user = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig16-u@example.test', 'x', gen_random_uuid()::text, 'User', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;
        db.execute_unprepared(&crate::support::event_insert_sql_without_venue_limit(
            admin,
            &[("status", "'published'"), ("published_at", "now()")],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;

        let p1 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, cancelled_at) \
                 VALUES (gen_random_uuid(), {ev}, {user}, 'attendee', 'cancelled', now(), now()) RETURNING id"
            ),
        )
        .await;
        let p2 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {user}, 'attendee', 'registered', now()) RETURNING id"
            ),
        )
        .await;

        Migrator::up(&db, Some(1))
            .await
            .expect("m20261117_150421_add_event_tickets_and_check_ins succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            20
        );

        // Every constraint and index is validated and ready.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM pg_constraint c \
                 JOIN pg_class t ON t.oid = c.conrelid JOIN pg_namespace n ON n.oid = t.relnamespace \
                 WHERE n.nspname = current_schema() AND NOT c.convalidated"
            )
            .await,
            0
        );
        let idx_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE schemaname = current_schema() \
             AND indexname = 'ix_event_check_ins_event_time'",
        )
        .await;
        assert!(
            idx_def.contains("event_id")
                && idx_def.contains("checked_in_at DESC")
                && idx_def.contains("id DESC"),
            "{idx_def}"
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'uq_event_check_ins_person')"
            )
            .await
        );

        // 2. `event_tickets` CHECK, UNIQUE, and FK `ON DELETE RESTRICT` enforcement.
        for bad_code in [
            "7a2f9c10bd63e08452ac", // lowercase rejected
            "7A2F9C10BD63E08452AG", // non-hex rejected
            "7A2F9C10BD63E08452A",  // 19 chars rejected
            " 7A2F9C10BD63E08452A", // leading space rejected
        ] {
            let _ = expect_state(
                &db,
                &format!(
                    "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                     VALUES (gen_random_uuid(), {p1}, '{bad_code}')"
                ),
                "23514",
            )
            .await;
        }

        let t1 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {p1}, '00001234ABCD5678EF90') RETURNING id"
            ),
        )
        .await;
        let t2 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {p2}, '7A2F9C10BD63E08452AC') RETURNING id"
            ),
        )
        .await;

        // Duplicate participation_id or duplicate ticket_code rejected with 23505.
        let _ = expect_state(
            &db,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {p1}, 'ABCDEF0123456789ABCD')"
            ),
            "23505",
        )
        .await;
        let _ = expect_state(
            &db,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {p2}, '00001234ABCD5678EF90')"
            ),
            "23505",
        )
        .await;
        let _ = expect_state(
            &db,
            &format!("DELETE FROM event_participations WHERE id = {p1}"),
            "23503",
        )
        .await;

        // 3. `event_check_ins` method CHECK, `(event_id, user_id)` UNIQUE, `ticket_id` UNIQUE, and FK RESTRICT.
        let _ = expect_state(
            &db,
            &format!(
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
                 VALUES (gen_random_uuid(), {t1}, {ev}, {user}, {admin}, 'nfc')"
            ),
            "23514",
        )
        .await;

        let ci1 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
                 VALUES (gen_random_uuid(), {t1}, {ev}, {user}, {admin}, 'qr') RETURNING id"
            ),
        )
        .await;
        assert!(ci1 > 0);

        // Second check-in for the same `(event_id, user_id)` via replacement ticket `t2` fails `uq_event_check_ins_person`!
        let c_name = expect_state(
            &db,
            &format!(
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method) \
                 VALUES (gen_random_uuid(), {t2}, {ev}, {user}, {admin}, 'manual')"
            ),
            "23505",
        )
        .await;
        assert_eq!(c_name, "uq_event_check_ins_person");

        // ON DELETE RESTRICT on ticket, event, participant, and admin actor.
        for del_sql in [
            format!("DELETE FROM event_tickets WHERE id = {t1}"),
            format!("DELETE FROM events WHERE id = {ev}"),
            format!("DELETE FROM users WHERE id = {user}"),
            format!("DELETE FROM users WHERE id = {admin}"),
        ] {
            let _ = expect_state(&db, &del_sql, "23503").await;
        }

        // 4. Disposable DB `down` -> `up` round-trip preserves exact schema parity.
        Migrator::down(&db, Some(1))
            .await
            .expect("disposable DB down drops event_check_ins and event_tickets cleanly");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            19
        );

        let mut parity_guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        Migrator::up(&parity_db, Some(19))
            .await
            .expect("fresh 19-migration schema");
        assert_eq!(
            schema_sigs(&db).await,
            schema_sigs(&parity_db).await,
            "down must restore exact pre-ticket schema without drift"
        );

        Migrator::up(&db, Some(1)).await.expect("re-apply 20th migration");
        Migrator::up(&parity_db, Some(1))
            .await
            .expect("apply 20th migration on parity DB");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            20
        );
        assert_eq!(
            schema_sigs(&db).await,
            schema_sigs(&parity_db).await,
            "up after down must match fresh 20-migration schema"
        );

        drop(parity_db);
        parity_guard.cleanup_now().await;
    })
    .await;
}
