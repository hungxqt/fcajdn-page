//! Speaker & Event Lifecycle Notifications (`m20261801_000001_speaker_and_event_lifecycle_notifications`)
//! and Event Reminder Notifications (`m20261803_000001_event_reminder_notifications`) migration tests:
//! `events.schedule_revision`, expanded 11-type `outbox_events` / `email_notifications` CHECK
//! constraints, `fanout_upper_bound` rules, and disposable-DB `down`/`up` round-trip rehearsal.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::migrate_to_pre_curated;
use crate::migration::harness::{
    create_fresh_db, query_all, query_scalar_i64, with_isolated_migration_db, DbCleanupGuard,
    MIGRATION_PARITY_DB,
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
async fn tc_mig_17_lifecycle_and_reminder_notifications_constraints_and_round_trip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        migrate_to_pre_curated(&db)
            .await
            .expect("full Wave 1 schema succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            33
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM pg_constraint c \
                 JOIN pg_class t ON t.oid = c.conrelid JOIN pg_namespace n ON n.oid = t.relnamespace \
                 WHERE n.nspname = current_schema() AND NOT c.convalidated"
            )
            .await,
            0,
            "every CHECK/FK constraint must be VALIDATED"
        );

        let admin = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig17-adm@example.test', 'x', gen_random_uuid()::text, 'Admin', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let user = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig17-u@example.test', 'x', gen_random_uuid()::text, 'User', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;

        // 1. events.schedule_revision defaults to 0 and rejects negative values.
        db.execute_unprepared(&crate::support::event_insert_sql(
            admin,
            &[("status", "'published'"), ("published_at", "now()")],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;
        assert_eq!(
            query_scalar_i64(&db, &format!("SELECT schedule_revision::bigint FROM events WHERE id = {ev}")).await,
            0
        );
        assert_eq!(
            expect_state(
                &db,
                &crate::support::event_insert_sql(admin, &[("schedule_revision", "-1")]),
                "23514"
            )
            .await,
            "ck_events_schedule_revision_nonneg"
        );

        // 2. outbox_events accepts all 11 event_type values with valid fanout_upper_bound.
        let fanout_types = [
            "event.published",
            "event.cancelled",
            "event.schedule_changed",
            "event.reminder_24h",
        ];
        for et in fanout_types {
            let et_lit = format!("'{et}'");
            db.execute_unprepared(&crate::support::outbox_insert_sql(
                ev,
                &[("event_type", et_lit.as_str()), ("fanout_upper_bound", "100")],
            ))
            .await
            .unwrap_or_else(|e| panic!("fanout type {et} must be accepted: {e}"));

            // Must reject NULL fanout_upper_bound on every fan-out type.
            assert_eq!(
                expect_state(
                    &db,
                    &crate::support::outbox_insert_sql(
                        ev,
                        &[("event_type", et_lit.as_str()), ("fanout_upper_bound", "NULL")],
                    ),
                    "23514"
                )
                .await,
                "ck_outbox_events_fanout_bound",
                "fanout type {et} must require non-null fanout_upper_bound"
            );
        }

        let single_types = [
            ("attendee_application.received", "attendee_application"),
            ("attendee_application.reviewed", "attendee_application"),
            ("waitlist.joined", "attendee_application"),
            ("waitlist.promoted", "attendee_application"),
            ("speaker_fallback.unavailable", "speaker_submission_fallback"),
            ("speaker_submission.received", "speaker_submission"),
            ("speaker_submission.reviewed", "speaker_submission"),
        ];
        for (et, agg) in single_types {
            let et_lit = format!("'{et}'");
            let agg_lit = format!("'{agg}'");
            db.execute_unprepared(&crate::support::outbox_insert_sql(
                1,
                &[
                    ("event_type", et_lit.as_str()),
                    ("aggregate_type", agg_lit.as_str()),
                    ("fanout_upper_bound", "NULL"),
                ],
            ))
            .await
            .unwrap_or_else(|e| panic!("single type {et} with NULL bound must be accepted: {e}"));
        }

        assert_eq!(
            expect_state(
                &db,
                &crate::support::outbox_insert_sql(ev, &[("event_type", "'event.unknown'")]),
                "23514"
            )
            .await,
            "ck_outbox_events_type"
        );

        // 3. email_notifications accepts all 11 notification_type values and rejects unknown.
        let all_11_email_types = [
            "event_published",
            "attendee_application_received",
            "attendee_application_reviewed",
            "waitlist_joined",
            "waitlist_promoted",
            "speaker_fallback_unavailable",
            "speaker_submission_received",
            "speaker_submission_reviewed",
            "event_cancelled",
            "event_schedule_changed",
            "event_reminder_24h",
        ];
        let ev_str = ev.to_string();
        for nt in all_11_email_types {
            let nt_lit = format!("'{nt}'");
            db.execute_unprepared(&crate::support::email_notification_insert_sql(
                user,
                &[
                    ("notification_type", nt_lit.as_str()),
                    ("event_id", ev_str.as_str()),
                ],
            ))
            .await
            .unwrap_or_else(|e| panic!("email notification_type {nt} must be accepted: {e}"));
        }

        assert_eq!(
            expect_state(
                &db,
                &crate::support::email_notification_insert_sql(
                    user,
                    &[
                        ("notification_type", "'unknown_type'"),
                        ("event_id", ev_str.as_str()),
                    ],
                ),
                "23514"
            )
            .await,
            "ck_email_notifications_type"
        );

        // 4. Disposable-DB down(5) + up(None) round-trip matches fresh migrate_to_pre_curated(&parity_db).
        db.execute_unprepared("DELETE FROM email_notifications; DELETE FROM outbox_events;")
            .await
            .unwrap();
        Migrator::down(&db, Some(7))
            .await
            .expect("down(7) for v1.10 + Wave 1 migrations succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            26
        );
        migrate_to_pre_curated(&db)
            .await
            .expect("re-up Wave 1 migrations succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            33
        );

        let mut guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        migrate_to_pre_curated(&parity_db)
            .await
            .expect("fresh parity up succeeds");
        assert_eq!(schema_sigs(&db).await, schema_sigs(&parity_db).await);
        parity_db.close().await.ok();
        guard.cleanup_now().await;
    })
    .await;
}
