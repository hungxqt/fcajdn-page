//! Attendance User Index (`m20261804_000001_add_event_check_ins_user_index`) and Post-Event
//! Feedback (`m20261805_000001_add_post_event_feedback`) migration tests:
//! `ix_event_check_ins_user_time`, `event_feedbacks` & `speaker_session_feedbacks` rating/comment
//! `CHECK` constraints, `UNIQUE` constraints, `ON DELETE RESTRICT`, and disposable-DB `down`/`up`
//! parity (Plan 4 Task 1 & Plan 5 Task 1).

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, with_isolated_migration_db,
    DbCleanupGuard, MIGRATION_PARITY_DB,
};

async fn migrate_through_post_event_feedback(
    db: &DatabaseConnection,
) -> Result<(), sea_orm::DbErr> {
    let pending = Migrator::get_pending_migrations(db).await?;
    let steps = pending
        .iter()
        .position(|m| {
            m.name()
                .contains("m20261805_000001_add_post_event_feedback")
        })
        .expect("m20261805_000001_add_post_event_feedback must be pending")
        + 1;
    Migrator::up(db, Some(u32::try_from(steps).expect("steps fit u32"))).await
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
async fn tc_mig_19_attendance_index_and_post_event_feedback_constraints_and_round_trip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        migrate_through_post_event_feedback(&db)
            .await
            .expect("full Wave 1 Stage 2 schema succeeds");
        let applied_count =
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await;
        assert!(applied_count >= 25);

        // 1. Verify ix_event_check_ins_user_time and feedback indexes exist.
        for (tbl, idx) in [
            ("event_check_ins", "ix_event_check_ins_user_time"),
            ("event_feedbacks", "ix_event_feedbacks_event_created"),
            (
                "speaker_session_feedbacks",
                "ix_speaker_session_feedbacks_sub_created",
            ),
            (
                "speaker_session_feedbacks",
                "ix_speaker_session_feedbacks_event_sub",
            ),
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes \
                         WHERE schemaname = current_schema() \
                           AND tablename = '{tbl}' AND indexname = '{idx}')"
                    ),
                )
                .await,
                "missing index {tbl}.{idx}"
            );
        }

        // Seed admin, attendee, speaker, event, participations, and approved speaker submission.
        let admin = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig19-adm@example.test', 'x', gen_random_uuid()::text, 'Admin', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let attendee = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig19-att@example.test', 'x', gen_random_uuid()::text, 'Attendee', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;
        let attendee2 = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig19-att2@example.test', 'x', gen_random_uuid()::text, 'Attendee 2', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;
        let speaker = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig19-spk@example.test', 'x', gen_random_uuid()::text, 'Speaker', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;

        db.execute_unprepared(&crate::support::event_insert_sql_without_venue_limit(
            admin,
            &[("status", "'completed'"), ("published_at", "now() - interval '2 days'"), ("completed_at", "now()")],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;

        let att_part = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {attendee}, 'attendee', 'registered', now()) RETURNING id"
            ),
        )
        .await;
        let att_part2 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {attendee2}, 'attendee', 'registered', now()) RETURNING id"
            ),
        )
        .await;
        let spk_part = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev}, {speaker}, 'speaker', 'approved', now()) RETURNING id"
            ),
        )
        .await;
        let sub_id = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title) \
                 VALUES (gen_random_uuid(), {spk_part}, 'PostgreSQL Lock Ordering') RETURNING id"
            ),
        )
        .await;

        // 2. event_feedbacks CHECK constraints: rating 0 & 6 rejected; 1..=5 accepted.
        for bad_rating in [0, 6, -1] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating) \
                         VALUES (gen_random_uuid(), {ev}, {att_part}, {attendee}, {bad_rating})"
                    ),
                    "23514"
                )
                .await,
                "ck_event_feedbacks_rating"
            );
        }

        // Empty/whitespace-only and >2000 char comments rejected by ck_event_feedbacks_comment.
        let over_2000 = "a".repeat(2001);
        for bad_comment in ["''", "'   '", &format!("'{over_2000}'")] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, comment) \
                         VALUES (gen_random_uuid(), {ev}, {att_part}, {attendee}, 5, {bad_comment})"
                    ),
                    "23514"
                )
                .await,
                "ck_event_feedbacks_comment"
            );
        }

        // Valid NULL comment and 2000-char comment succeed; ratings 1..=5 succeed.
        let exact_2000 = "b".repeat(2000);
        let ef_id = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, comment) \
                 VALUES (gen_random_uuid(), {ev}, {att_part}, {attendee}, 1, NULL) RETURNING id"
            ),
        )
        .await;
        for r in 2..=5 {
            db.execute_unprepared(&format!(
                "UPDATE event_feedbacks SET overall_rating = {r}, comment = '{exact_2000}' WHERE id = {ef_id}"
            ))
            .await
            .unwrap();
        }

        // Duplicate (event_id, user_id) and duplicate participation_id rejected by UNIQUE.
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating) \
                     VALUES (gen_random_uuid(), {ev}, {att_part2}, {attendee}, 4)"
                ),
                "23505"
            )
            .await,
            "uq_event_feedbacks_event_user"
        );
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating) \
                     VALUES (gen_random_uuid(), {ev}, {att_part}, {attendee2}, 4)"
                ),
                "23505"
            )
            .await,
            "uq_event_feedbacks_participation"
        );

        // 3. speaker_session_feedbacks CHECK & UNIQUE constraints.
        for bad_rating in [0, 6, -2] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO speaker_session_feedbacks \
                         (pid, event_id, submission_id, attendee_participation_id, user_id, rating) \
                         VALUES (gen_random_uuid(), {ev}, {sub_id}, {att_part}, {attendee}, {bad_rating})"
                    ),
                    "23514"
                )
                .await,
                "ck_speaker_session_feedbacks_rating"
            );
        }
        let over_1000 = "c".repeat(1001);
        for bad_comment in ["''", "'   '", &format!("'{over_1000}'")] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO speaker_session_feedbacks \
                         (pid, event_id, submission_id, attendee_participation_id, user_id, rating, comment) \
                         VALUES (gen_random_uuid(), {ev}, {sub_id}, {att_part}, {attendee}, 5, {bad_comment})"
                    ),
                    "23514"
                )
                .await,
                "ck_speaker_session_feedbacks_comment"
            );
        }

        let exact_1000 = "d".repeat(1000);
        let sf_id = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO speaker_session_feedbacks \
                 (pid, event_id, submission_id, attendee_participation_id, user_id, rating, comment) \
                 VALUES (gen_random_uuid(), {ev}, {sub_id}, {att_part}, {attendee}, 1, NULL) RETURNING id"
            ),
        )
        .await;
        for r in 2..=5 {
            db.execute_unprepared(&format!(
                "UPDATE speaker_session_feedbacks SET rating = {r}, comment = '{exact_1000}' WHERE id = {sf_id}"
            ))
            .await
            .unwrap();
        }

        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO speaker_session_feedbacks \
                     (pid, event_id, submission_id, attendee_participation_id, user_id, rating) \
                     VALUES (gen_random_uuid(), {ev}, {sub_id}, {att_part}, {attendee}, 3)"
                ),
                "23505"
            )
            .await,
            "uq_speaker_session_feedbacks_sub_user"
        );

        // 4. ON DELETE RESTRICT blocks parent deletes.
        for del_sql in [
            format!("DELETE FROM speaker_submissions WHERE id = {sub_id}"),
            format!("DELETE FROM event_participations WHERE id = {att_part}"),
            format!("DELETE FROM events WHERE id = {ev}"),
            format!("DELETE FROM users WHERE id = {attendee}"),
        ] {
            let _ = expect_state(&db, &del_sql, "23503").await;
        }

        // 5. Disposable-DB down(2) + up(None) round-trip matches fresh parity DB.
        Migrator::down(&db, Some(2))
            .await
            .expect("down(2) for Stage 2 migrations succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            applied_count - 2
        );
        migrate_through_post_event_feedback(&db)
            .await
            .expect("re-up Stage 2 migrations succeeds");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM seaql_migrations").await,
            applied_count
        );

        let mut guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        migrate_through_post_event_feedback(&parity_db)
            .await
            .expect("fresh parity up succeeds");
        assert_eq!(schema_sigs(&db).await, schema_sigs(&parity_db).await);
        parity_db.close().await.ok();
        guard.cleanup_now().await;
    })
    .await;
}
