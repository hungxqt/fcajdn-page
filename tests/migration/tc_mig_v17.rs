//! v1.7 (Waiting List & Attendee Fallback) migration tests: `TC-MIG-13..15`
//! (design 15.11.3, 19.2.6): upgrade from v1.6 with data, constraint/index behaviour of the new
//! schema, reconciliation compatibility, and the dev-only `down` round trip.

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate},
    models::attendee_applications,
};
use loco_rs::{boot::run_task, task};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait};
use serial_test::serial;

use crate::migration::harness::migrate_to_pre_curated;
use crate::migration::harness::{
    boot_for_db, create_fresh_db, query_all, query_scalar_bool, query_scalar_i64,
    query_scalar_string, seed_v12_fixture, with_isolated_migration_db, DbCleanupGuard,
    MIGRATION_PARITY_DB,
};

const V17_NEW_INDEXES: [&str; 5] = [
    "ix_event_participations_waitlist_fifo",
    "uq_attendee_applications_source_submission",
    "uq_speaker_submission_fallbacks_participation",
    "ix_speaker_submission_fallbacks_requested",
    "uq_event_participations_active",
];

const V17_NEW_CONSTRAINTS: [(&str, &str); 17] = [
    ("event_participations", "ck_event_participations_status"),
    (
        "attendee_applications",
        "ck_attendee_applications_source_type",
    ),
    (
        "attendee_applications",
        "ck_attendee_applications_source_pair",
    ),
    (
        "attendee_applications",
        "ck_attendee_applications_promotion_pair",
    ),
    (
        "attendee_applications",
        "ck_attendee_applications_promoted_by",
    ),
    (
        "attendee_applications",
        "ck_attendee_applications_override_reason",
    ),
    (
        "speaker_submission_fallbacks",
        "uq_speaker_submission_fallbacks_pid",
    ),
    (
        "speaker_submission_fallbacks",
        "uq_speaker_submission_fallbacks_submission",
    ),
    (
        "speaker_submission_fallbacks",
        "ck_speaker_submission_fallbacks_reason",
    ),
    (
        "speaker_submission_fallbacks",
        "ck_speaker_submission_fallbacks_status",
    ),
    (
        "speaker_submission_fallbacks",
        "ck_speaker_submission_fallbacks_resolution_pair",
    ),
    (
        "speaker_submission_fallbacks",
        "ck_speaker_submission_fallbacks_activation_pair",
    ),
    (
        "speaker_submission_fallbacks",
        "ck_speaker_submission_fallbacks_outcome",
    ),
    ("outbox_events", "ck_outbox_events_type"),
    ("email_notifications", "ck_email_notifications_type"),
    (
        "speaker_submission_fallbacks",
        "speaker_submission_fallbacks_submission_id_fkey",
    ),
    (
        "speaker_submission_fallbacks",
        "speaker_submission_fallbacks_activated_participation_id_fkey",
    ),
];

async fn row_checksums(db: &DatabaseConnection) -> Vec<String> {
    let mut sums = Vec::new();
    for sql in [
        "SELECT md5(COALESCE(string_agg(row_to_json(t)::text, ',' ORDER BY t.id), '')) FROM event_participations t",
        "SELECT md5(COALESCE(string_agg(row_to_json(t)::text, ',' ORDER BY t.id), '')) FROM speaker_submissions t",
        "SELECT md5(COALESCE(string_agg(row_to_json(t)::text, ',' ORDER BY t.id), '')) FROM outbox_events t",
        "SELECT md5(COALESCE(string_agg(concat_ws('|', a.id, a.pid, a.participation_id, a.participation_type, a.reason, \
                a.submitted_at, a.reviewed_by, a.reviewed_at, a.review_note, a.created_at, a.updated_at), ',' ORDER BY a.id), '')) \
           FROM attendee_applications a",
        "SELECT md5(COALESCE(string_agg(e.id || ':' || e.registered_count || ':' || e.capacity || ':' || e.status, ',' ORDER BY e.id), '')) FROM events e",
    ] {
        sums.push(query_scalar_string(db, sql).await);
    }
    sums
}

async fn insert_user(db: &DatabaseConnection, email: &str, role: &str) -> i64 {
    query_scalar_i64(
        db,
        &format!(
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), '{email}', 'x', gen_random_uuid()::text, 'U', '{role}', 'active', now()) \
             RETURNING id"
        ),
    )
    .await
}

async fn insert_participation(
    db: &DatabaseConnection,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> i64 {
    let cancelled = if matches!(status, "cancelled" | "withdrawn") {
        "now()"
    } else {
        "NULL"
    };
    query_scalar_i64(
        db,
        &format!(
            "INSERT INTO event_participations \
             (pid, event_id, user_id, participation_type, status, registered_at, cancelled_at) \
             VALUES (gen_random_uuid(), {event_id}, {user_id}, '{participation_type}', '{status}', now(), {cancelled}) \
             RETURNING id"
        ),
    )
    .await
}

async fn insert_application(db: &DatabaseConnection, participation_id: i64) -> i64 {
    query_scalar_i64(
        db,
        &format!(
            "INSERT INTO attendee_applications (pid, participation_id, reason) \
             VALUES (gen_random_uuid(), {participation_id}, 'A valid reason of ten plus chars') RETURNING id"
        ),
    )
    .await
}

async fn insert_submission(db: &DatabaseConnection, speaker_participation_id: i64) -> i64 {
    query_scalar_i64(
        db,
        &format!(
            "INSERT INTO speaker_submissions (pid, participation_id, topic_title) \
             VALUES (gen_random_uuid(), {speaker_participation_id}, 'Topic title') RETURNING id"
        ),
    )
    .await
}

/// The statement must fail with SQLSTATE `state` naming one of `constraints`.
/// (When several CHECKs fail at once Postgres reports the first by name, so callers list every
/// constraint that is legitimately violated.)
async fn expect_violation(db: &DatabaseConnection, sql: &str, state: &str, constraints: &[&str]) {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must be rejected: {sql}"));
    assert_eq!(db_sqlstate(&err).as_deref(), Some(state), "{sql}: {err}");
    let name = db_constraint(&err).unwrap_or_default();
    assert!(
        constraints.contains(&name.as_str()),
        "{sql}: violated `{name}`, expected one of {constraints:?}: {err}"
    );
}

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

#[tokio::test]
#[serial]
async fn tc_mig_13_v17_upgrade_from_v16_preserves_data_and_validates_constraints() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        // v1.2 fixture (6 migrations) + M1..M6 + v1.4 + v1.5 + v1.6 = 6 + 11 migrations.
        seed_v12_fixture(&db).await;
        Migrator::up(&db, Some(11)).await.expect("v1.6 schema");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            17
        );

        // v1.6 data: pending + rejected attendee applications, speaker submissions (from the
        // backfill), and an attendee notification outbox row.
        let p6 = insert_participation(&db, 1, 6, "attendee", "pending").await;
        let p7 = insert_participation(&db, 1, 7, "attendee", "rejected").await;
        let app6 = insert_application(&db, p6).await;
        let app7 = insert_application(&db, p7).await;
        db.execute_unprepared(&format!(
            "UPDATE attendee_applications SET reviewed_by = 1, reviewed_at = now(), review_note = 'Full' WHERE id = {app7}; \
             INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, status) \
             VALUES ('attendee_application.received', 'attendee_application', {app6}, 'attendee_application.received:{app6}', \
                     '{{\"application_id\":{app6}}}'::jsonb, 'pending')"
        ))
        .await
        .unwrap();
        assert!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM speaker_submissions").await >= 1,
            "fixture provides speaker submissions"
        );

        let before = row_checksums(&db).await;

        Migrator::up(&db, Some(2))
            .await
            .expect("m20261701 and m20261702 succeed");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            19
        );

        // Old rows are unchanged (event_participations, applications' v1.4 columns,
        // speaker_submissions, outbox_events, events counters).
        assert_eq!(row_checksums(&db).await, before);

        // Historical applications become `direct`, every other new column is NULL.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM attendee_applications WHERE source_type = 'direct'"
            )
            .await,
            2
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM attendee_applications \
                 WHERE source_speaker_submission_id IS NOT NULL OR waitlisted_at IS NOT NULL \
                    OR promoted_at IS NOT NULL OR promoted_by IS NOT NULL OR promotion_override_reason IS NOT NULL"
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM speaker_submission_fallbacks"
            )
            .await,
            0
        );

        // Every constraint in the schema is validated (NOT VALID + VALIDATE leaves none behind) and
        // every index is valid and ready.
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
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM pg_index i JOIN pg_class t ON t.oid = i.indrelid \
                 JOIN pg_namespace n ON n.oid = t.relnamespace \
                 WHERE n.nspname = current_schema() AND NOT (i.indisvalid AND i.indisready)"
            )
            .await,
            0
        );
        for (table, name) in V17_NEW_CONSTRAINTS {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
                          WHERE t.relname = '{table}' AND c.conname = '{name}' AND c.convalidated)"
                    ),
                )
                .await,
                "validated constraint {table}.{name} must exist"
            );
        }
        for index in V17_NEW_INDEXES {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE schemaname = current_schema() AND indexname = '{index}')"
                    ),
                )
                .await,
                "index {index} must exist"
            );
        }
        // The temporary name used for the create-new / drop-old / rename sequence is gone.
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'uq_event_participations_active_v17')"
            )
            .await
        );

        // Status CHECK and active unique index now include `waitlisted`.
        let status_def = query_scalar_string(
            &db,
            "SELECT pg_get_constraintdef(c.oid) FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
             WHERE t.relname = 'event_participations' AND c.conname = 'ck_event_participations_status'",
        )
        .await;
        assert!(status_def.contains("waitlisted"), "{status_def}");
        let active_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE schemaname = current_schema() \
             AND indexname = 'uq_event_participations_active'",
        )
        .await;
        for needle in [
            "UNIQUE",
            "(event_id, user_id)",
            "registered",
            "pending",
            "waitlisted",
            "approved",
        ] {
            assert!(active_def.contains(needle), "{needle}: {active_def}");
        }

        // Uniqueness holds after the index swap: the pre-existing pending row blocks a duplicate.
        expect_violation(
            &db,
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
             VALUES (gen_random_uuid(), 1, 6, 'attendee', 'waitlisted', now())",
            "23505",
            &["uq_event_participations_active"],
        )
        .await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_mig_14_v17_constraints_unique_indexes_and_notification_types() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_curated(&db)
            .await
            .expect("all migrations succeed");

        let admin = insert_user(&db, "adm@v17.test", "admin").await;
        let ua = insert_user(&db, "a@v17.test", "user").await;
        let ub = insert_user(&db, "b@v17.test", "user").await;
        let uc = insert_user(&db, "c@v17.test", "user").await;
        let us = insert_user(&db, "s@v17.test", "user").await;
        let us2 = insert_user(&db, "s2@v17.test", "user").await;
        db.execute_unprepared(&crate::support::event_insert_sql(
            admin,
            &[("status", "'published'"), ("published_at", "now()")],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;

        // --- 1. `waitlisted` is an attendee-only status.
        let pa = insert_participation(&db, ev, ua, "attendee", "waitlisted").await;
        expect_violation(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, capacity_source, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {us}, 'speaker', 'waitlisted', NULL, now())"
            ),
            "23514",
            &["ck_event_participations_status"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, capacity_source, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {ub}, 'attendee', 'approved', NULL, now())"
            ),
            "23514",
            &[
                "ck_event_participations_status",
                "ck_event_participations_capacity_source",
            ],
        )
        .await;
        // `ck_event_participations_cancel` is unchanged: a waitlisted row cannot carry cancelled_at.
        expect_violation(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, cancelled_at) \
                 VALUES (gen_random_uuid(), {ev}, {ub}, 'attendee', 'waitlisted', now(), now())"
            ),
            "23514",
            &["ck_event_participations_cancel"],
        )
        .await;

        // --- 2. The active unique index covers `waitlisted`.
        for status in ["waitlisted", "pending", "registered"] {
            expect_violation(
                &db,
                &format!(
                    "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                     VALUES (gen_random_uuid(), {ev}, {ua}, 'attendee', '{status}', now())"
                ),
                "23505",
                &["uq_event_participations_active"],
            )
            .await;
        }
        // Cross-type: a pending speaker row conflicts with the waitlisted attendee row of the same user.
        expect_violation(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {ua}, 'speaker', 'pending', now())"
            ),
            "23505",
            &["uq_event_participations_active"],
        )
        .await;
        // History (rejected / cancelled) is not active; leaving the waitlist frees the slot.
        insert_participation(&db, ev, ua, "attendee", "rejected").await;
        db.execute_unprepared(&format!(
            "UPDATE event_participations SET status = 'cancelled', cancelled_at = now() WHERE id = {pa}"
        ))
        .await
        .unwrap();
        let pa2 = insert_participation(&db, ev, ua, "attendee", "waitlisted").await;
        // Other users are independent.
        let pb = insert_participation(&db, ev, ub, "attendee", "waitlisted").await;
        let pc = insert_participation(&db, ev, uc, "attendee", "pending").await;

        // --- 3. FIFO index shape and use.
        let fifo_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE schemaname = current_schema() \
             AND indexname = 'ix_event_participations_waitlist_fifo'",
        )
        .await;
        for needle in [
            "(event_id, registered_at, id)",
            "participation_type",
            "'attendee'",
            "'waitlisted'",
        ] {
            assert!(fifo_def.contains(needle), "{needle}: {fifo_def}");
        }
        let tx = db.begin().await.unwrap();
        tx.execute_unprepared("SET LOCAL enable_seqscan = off; SET LOCAL enable_bitmapscan = off;")
            .await
            .unwrap();
        let plan = tx
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "EXPLAIN SELECT id FROM event_participations \
                     WHERE event_id = {ev} AND participation_type = 'attendee' AND status = 'waitlisted' \
                     ORDER BY registered_at ASC, id ASC LIMIT 1"
                ),
            ))
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.try_get_by_index::<String>(0).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        tx.rollback().await.unwrap();
        assert!(
            plan.contains("ix_event_participations_waitlist_fifo"),
            "{plan}"
        );

        // --- 4. attendee_applications v1.7 columns and CHECKs.
        let app_b = insert_application(&db, pb).await;
        assert_eq!(
            query_scalar_string(
                &db,
                &format!("SELECT source_type FROM attendee_applications WHERE id = {app_b}")
            )
            .await,
            "direct",
            "source_type defaults to direct"
        );
        let sp_s = insert_participation(&db, ev, us, "speaker", "pending").await;
        let sub_s = insert_submission(&db, sp_s).await;
        let sp_s2 = insert_participation(&db, ev, us2, "speaker", "pending").await;
        let sub_s2 = insert_submission(&db, sp_s2).await;

        let source_checks = [
            "ck_attendee_applications_source_pair",
            "ck_attendee_applications_source_type",
        ];
        for sql in [
            format!("UPDATE attendee_applications SET source_type = 'bogus' WHERE id = {app_b}"),
            format!(
                "UPDATE attendee_applications SET source_type = 'speaker_fallback' WHERE id = {app_b}"
            ),
            format!(
                "UPDATE attendee_applications SET source_speaker_submission_id = {sub_s} WHERE id = {app_b}"
            ),
            format!(
                "UPDATE attendee_applications SET source_type = 'direct', source_speaker_submission_id = {sub_s} WHERE id = {app_b}"
            ),
        ] {
            expect_violation(&db, &sql, "23514", &source_checks).await;
        }
        expect_violation(
            &db,
            &format!("UPDATE attendee_applications SET promoted_at = now() WHERE id = {app_b}"),
            "23514",
            &["ck_attendee_applications_promotion_pair"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE attendee_applications SET waitlisted_at = now(), promoted_by = {admin} WHERE id = {app_b}"
            ),
            "23514",
            &["ck_attendee_applications_promoted_by"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE attendee_applications SET waitlisted_at = now(), promotion_override_reason = 'why' WHERE id = {app_b}"
            ),
            "23514",
            &["ck_attendee_applications_override_reason"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE attendee_applications SET waitlisted_at = now(), promoted_at = now(), \
                        promotion_override_reason = 'why' WHERE id = {app_b}"
            ),
            "23514",
            &["ck_attendee_applications_override_reason"],
        )
        .await;
        for bad_reason in ["''", "'    '", "repeat('x', 501)"] {
            expect_violation(
                &db,
                &format!(
                    "UPDATE attendee_applications SET waitlisted_at = now(), promoted_at = now(), promoted_by = {admin}, \
                            promotion_override_reason = {bad_reason} WHERE id = {app_b}"
                ),
                "23514",
                &["ck_attendee_applications_override_reason"],
            )
            .await;
        }
        // Valid shapes: waitlisted; auto promotion (promoted_by NULL); admin override with 1 and 500 chars.
        for sql in [
            format!("UPDATE attendee_applications SET waitlisted_at = now() WHERE id = {app_b}"),
            format!("UPDATE attendee_applications SET promoted_at = now() WHERE id = {app_b}"),
            format!(
                "UPDATE attendee_applications SET promoted_by = {admin}, promotion_override_reason = 'x' WHERE id = {app_b}"
            ),
            format!(
                "UPDATE attendee_applications SET promotion_override_reason = repeat('y', 500) WHERE id = {app_b}"
            ),
        ] {
            db.execute_unprepared(&sql)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
        // promoted_by is an FK to users.
        expect_violation(
            &db,
            &format!(
                "UPDATE attendee_applications SET promoted_by = {} WHERE id = {app_b}",
                admin + 10_000
            ),
            "23503",
            &["attendee_applications_promoted_by_fkey"],
        )
        .await;
        // A fallback-sourced application links its speaker submission; one activation per submission.
        let app_c = insert_application(&db, pc).await;
        db.execute_unprepared(&format!(
            "UPDATE attendee_applications SET source_type = 'speaker_fallback', source_speaker_submission_id = {sub_s} WHERE id = {app_c}"
        ))
        .await
        .expect("valid fallback source pair");
        expect_violation(
            &db,
            &format!(
                "UPDATE attendee_applications SET source_type = 'speaker_fallback', source_speaker_submission_id = {sub_s} WHERE id = {app_b}"
            ),
            "23505",
            &["uq_attendee_applications_source_submission"],
        )
        .await;
        db.execute_unprepared(&format!(
            "UPDATE attendee_applications SET source_type = 'speaker_fallback', source_speaker_submission_id = {sub_s2} WHERE id = {app_b}"
        ))
        .await
        .expect("a different submission may be the source of another application");
        expect_violation(
            &db,
            &format!("DELETE FROM speaker_submissions WHERE id = {sub_s}"),
            "23503",
            &["attendee_applications_source_speaker_submission_id_fkey"],
        )
        .await;

        // --- 5. speaker_submission_fallbacks.
        let fb = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                 VALUES (gen_random_uuid(), {sub_s}, 'Fallback reason, ten plus chars') RETURNING id"
            ),
        )
        .await;
        assert_eq!(
            query_scalar_string(
                &db,
                &format!("SELECT intent_status FROM speaker_submission_fallbacks WHERE id = {fb}")
            )
            .await,
            "requested"
        );
        expect_violation(
            &db,
            &format!(
                "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                 VALUES (gen_random_uuid(), {sub_s}, 'Second fallback for same submission')"
            ),
            "23505",
            &["uq_speaker_submission_fallbacks_submission"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                 VALUES ((SELECT pid FROM speaker_submission_fallbacks WHERE id = {fb}), {sub_s2}, 'Duplicate pid reason text')"
            ),
            "23505",
            &["uq_speaker_submission_fallbacks_pid"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                 VALUES (gen_random_uuid(), {}, 'Fallback for a missing submission')",
                sub_s2 + 10_000
            ),
            "23503",
            &["speaker_submission_fallbacks_submission_id_fkey"],
        )
        .await;
        // Reason length 10..1000 after trim.
        for bad in [
            "'123456789'",
            "'   123456789   '",
            "'          '",
            "repeat('x', 1001)",
        ] {
            expect_violation(
                &db,
                &format!(
                    "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                     VALUES (gen_random_uuid(), {sub_s2}, {bad})"
                ),
                "23514",
                &["ck_speaker_submission_fallbacks_reason"],
            )
            .await;
        }
        let fb_pair = ["ck_speaker_submission_fallbacks_resolution_pair"];
        let fb_pair_outcome = [
            "ck_speaker_submission_fallbacks_resolution_pair",
            "ck_speaker_submission_fallbacks_outcome",
        ];
        // Resolution pair.
        expect_violation(
            &db,
            &format!("UPDATE speaker_submission_fallbacks SET resolved_at = now() WHERE id = {fb}"),
            "23514",
            &fb_pair,
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET outcome_reason = 'user_unchecked' WHERE id = {fb}"
            ),
            "23514",
            &fb_pair_outcome,
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'cancelled' WHERE id = {fb}"
            ),
            "23514",
            &fb_pair_outcome,
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'cancelled', outcome_reason = 'user_unchecked' WHERE id = {fb}"
            ),
            "23514",
            &fb_pair,
        )
        .await;
        // Enum.
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'bogus', outcome_reason = 'user_unchecked', \
                        resolved_at = now() WHERE id = {fb}"
            ),
            "23514",
            &[
                "ck_speaker_submission_fallbacks_status",
                "ck_speaker_submission_fallbacks_outcome",
            ],
        )
        .await;
        // Outcome reason must match the status.
        for (status, outcome) in [
            ("cancelled", "created_pending"),
            ("cancelled", "speaker_approved"),
            ("superseded_approved", "user_unchecked"),
            ("unavailable", "created_waitlisted"),
            ("unavailable", "speaker_withdrawn"),
            ("cancelled", "event_started"),
        ] {
            expect_violation(
                &db,
                &format!(
                    "UPDATE speaker_submission_fallbacks SET intent_status = '{status}', outcome_reason = '{outcome}', \
                            resolved_at = now() WHERE id = {fb}"
                ),
                "23514",
                &["ck_speaker_submission_fallbacks_outcome"],
            )
            .await;
        }
        // Activation pair.
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'activated', outcome_reason = 'created_pending', \
                        resolved_at = now() WHERE id = {fb}"
            ),
            "23514",
            &["ck_speaker_submission_fallbacks_activation_pair"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET activated_participation_id = {pc} WHERE id = {fb}"
            ),
            "23514",
            &["ck_speaker_submission_fallbacks_activation_pair"],
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'cancelled', outcome_reason = 'user_unchecked', \
                        resolved_at = now(), activated_participation_id = {pc} WHERE id = {fb}"
            ),
            "23514",
            &["ck_speaker_submission_fallbacks_activation_pair"],
        )
        .await;
        // Valid lifecycle (every allowed status/outcome pair), then re-opening in place.
        for (status, outcome) in [
            ("cancelled", "user_unchecked"),
            ("cancelled", "speaker_withdrawn"),
            ("superseded_approved", "speaker_approved"),
            ("unavailable", "event_started"),
            ("unavailable", "event_cancelled"),
            ("unavailable", "event_completed"),
            ("unavailable", "applicant_not_active"),
            ("unavailable", "application_limit_reached"),
            ("unavailable", "active_conflict"),
        ] {
            db.execute_unprepared(&format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = '{status}', outcome_reason = '{outcome}', \
                        resolved_at = now() WHERE id = {fb}"
            ))
            .await
            .unwrap_or_else(|e| panic!("{status}/{outcome}: {e}"));
        }
        db.execute_unprepared(&format!(
            "UPDATE speaker_submission_fallbacks SET intent_status = 'requested', outcome_reason = NULL, resolved_at = NULL, \
                    requested_at = now() WHERE id = {fb}"
        ))
        .await
        .expect("re-opening a closed intent in place is allowed");
        db.execute_unprepared(&format!(
            "UPDATE speaker_submission_fallbacks SET intent_status = 'activated', outcome_reason = 'created_waitlisted', \
                    resolved_at = now(), activated_participation_id = {pa2} WHERE id = {fb}"
        ))
        .await
        .expect("activated + participation is valid");
        // One fallback per activated participation.
        let fb2 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
                 VALUES (gen_random_uuid(), {sub_s2}, 'Fallback reason for second speaker') RETURNING id"
            ),
        )
        .await;
        expect_violation(
            &db,
            &format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = 'activated', outcome_reason = 'created_pending', \
                        resolved_at = now(), activated_participation_id = {pa2} WHERE id = {fb2}"
            ),
            "23505",
            &["uq_speaker_submission_fallbacks_participation"],
        )
        .await;
        // ON DELETE RESTRICT on the activated participation.
        expect_violation(
            &db,
            &format!("DELETE FROM event_participations WHERE id = {pa2}"),
            "23503",
            &["speaker_submission_fallbacks_activated_participation_id_fkey"],
        )
        .await;
        // The partial index for the stuck-intent scan only lists `requested` rows.
        let requested_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'ix_speaker_submission_fallbacks_requested'",
        )
        .await;
        assert!(
            requested_def.contains("(submission_id)") && requested_def.contains("'requested'"),
            "{requested_def}"
        );

        // --- 6. Outbox / email notification types.
        for (i, ty) in [
            "event.published",
            "attendee_application.received",
            "attendee_application.reviewed",
            "waitlist.joined",
            "waitlist.promoted",
            "speaker_fallback.unavailable",
        ]
        .into_iter()
        .enumerate()
        {
            db.execute_unprepared(&format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, status, fanout_upper_bound) \
                 VALUES ('{ty}', 'x', {i}, 'type-check:{i}', '{{}}'::jsonb, 'pending', 1)"
            ))
            .await
            .unwrap_or_else(|e| panic!("outbox type {ty}: {e}"));
        }
        expect_violation(
            &db,
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, status) \
             VALUES ('waitlist.expired', 'x', 1, 'type-check:bad', '{}'::jsonb, 'pending')",
            "23514",
            &["ck_outbox_events_type"],
        )
        .await;
        for (i, ty) in [
            "event_published",
            "attendee_application_received",
            "attendee_application_reviewed",
            "waitlist_joined",
            "waitlist_promoted",
            "speaker_fallback_unavailable",
        ]
        .into_iter()
        .enumerate()
        {
            db.execute_unprepared(&format!(
                "INSERT INTO email_notifications (pid, notification_type, user_id, recipient_email, dedupe_key) \
                 VALUES (gen_random_uuid(), '{ty}', {ua}, 'a@v17.test', 'email-type-check:{i}')"
            ))
            .await
            .unwrap_or_else(|e| panic!("email type {ty}: {e}"));
        }
        expect_violation(
            &db,
            &format!(
                "INSERT INTO email_notifications (pid, notification_type, user_id, recipient_email, dedupe_key) \
                 VALUES (gen_random_uuid(), 'waitlist_expired', {ua}, 'a@v17.test', 'email-type-check:bad')"
            ),
            "23514",
            &["ck_email_notifications_type"],
        )
        .await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_mig_15_v17_reconciliation_clean_and_dev_only_down_round_trip() {
    with_isolated_migration_db(|db, db_url, admin_url| async move {
        Migrator::up(&db, Some(19))
            .await
            .expect("v1.7 migrations succeed");

        let admin = insert_user(&db, "adm15@v17.test", "admin").await;
        let ua = insert_user(&db, "a15@v17.test", "user").await;
        let ub = insert_user(&db, "b15@v17.test", "user").await;
        db.execute_unprepared(&crate::support::event_insert_sql_without_venue_limit(
            admin,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("capacity", "1"),
            ],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;

        // A valid waitlisted attendee (with application) trips neither the 19.3.6 reconciliation
        // nor the counter task.
        let pa = insert_participation(&db, ev, ua, "attendee", "waitlisted").await;
        let app_a = insert_application(&db, pa).await;
        db.execute_unprepared(&format!(
            "UPDATE attendee_applications SET waitlisted_at = now() WHERE id = {app_a}"
        ))
        .await
        .unwrap();
        let boot = boot_for_db(&db_url).await;
        let report = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert!(report.is_clean(), "{report:?}");
        run_task::<App>(
            &boot.app_context,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("check_registration_counters is clean with a waitlisted attendee");

        // A waitlisted attendee without an application IS caught (19.3.6 (1)).
        let pb = insert_participation(&db, ev, ub, "attendee", "waitlisted").await;
        let report = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert_eq!(report.attendee_without_application, 1, "{report:?}");
        insert_application(&db, pb).await;
        assert!(attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap()
            .is_clean());

        // Dev-only `down` refuses to run while v1.7 data exists ...
        db.execute_unprepared(
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, status) \
             VALUES ('waitlist.joined', 'attendee_application', 1, 'down-check:1', '{}'::jsonb, 'pending')",
        )
        .await
        .unwrap();
        assert!(
            Migrator::down(&db, Some(1)).await.is_err(),
            "m20261702 down must refuse while new notification types exist"
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            19,
            "a refused down leaves the migration applied"
        );
        db.execute_unprepared("DELETE FROM outbox_events WHERE dedupe_key = 'down-check:1'")
            .await
            .unwrap();
        Migrator::down(&db, Some(1)).await.expect("m20261702 down");
        assert!(
            Migrator::down(&db, Some(1)).await.is_err(),
            "m20261701 down must refuse while waitlisted rows exist"
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            18
        );

        // ... and restores the exact v1.6 schema once they are gone.
        db.execute_unprepared(
            "DELETE FROM attendee_applications; DELETE FROM event_participations;",
        )
        .await
        .unwrap();
        Migrator::down(&db, Some(1)).await.expect("m20261701 down");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            17
        );

        let mut parity_guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        Migrator::up(&parity_db, Some(17))
            .await
            .expect("fresh v1.6 schema");
        assert_eq!(
            schema_sigs(&db).await,
            schema_sigs(&parity_db).await,
            "down must restore the exact v1.6 schema"
        );

        // The round trip is repeatable: up again equals a fresh v1.7 schema.
        Migrator::up(&db, Some(2)).await.expect("re-apply v1.7");
        Migrator::up(&parity_db, Some(2))
            .await
            .expect("fresh v1.7 schema");
        assert_eq!(schema_sigs(&db).await, schema_sigs(&parity_db).await);

        drop(parity_db);
        parity_guard.cleanup_now().await;
    })
    .await;
}
