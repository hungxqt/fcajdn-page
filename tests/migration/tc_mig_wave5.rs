//! Wave 5 (`m20261124_081709_add_wave5_core_features` and
//! `m20261124_081737_add_wave5_engagement_and_hard_delete`) migration tests:
//! all new tables/columns/indexes/CHECKs, 6 seeded badges, `UNLOGGED` `event_presence`,
//! `public.f_hard_delete_event(bigint)` cleanup across Wave 5 relations, and `down`/`up` parity.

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
async fn tc_mig_wave5_schema_checks_hard_delete_and_round_trip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        Migrator::up(&db, None)
            .await
            .expect("full migration chain through Wave 5 must succeed");

        // 1. All 16 new Wave 5 tables exist, plus unlogged status for event_presence.
        for tbl in [
            "event_series",
            "speaker_submission_co_speakers",
            "event_questions",
            "event_question_upvotes",
            "user_passkeys",
            "webauthn_challenges",
            "user_calendar_feeds",
            "community_topic_requests",
            "community_topic_votes",
            "badges",
            "user_badges",
            "event_reactions",
            "event_venue_maps",
            "event_presence",
            "user_event_recaps",
            "user_ui_hint_dismissals",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
                         WHERE table_schema = current_schema() AND table_name = '{tbl}')"
                    ),
                )
                .await,
                "missing Wave 5 table {tbl}"
            );
        }

        let presence_persistence = query_scalar_string(
            &db,
            "SELECT c.relpersistence::text FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = current_schema() AND c.relname = 'event_presence'",
        )
        .await;
        assert_eq!(presence_persistence, "u", "event_presence must be UNLOGGED");

        // 2. Seeded Wave 5 badges count == 6.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM badges WHERE criteria_kind IN ('first_check_in', 'regular_attendee', 'first_talk', 'co_speaker_collab', 'qa_contributor', 'topic_creator')",
            )
            .await,
            6
        );

        // 3. Seed two users, one series, one event, one speaker submission, and all Wave 5 child rows.
        let admin_id = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES ('00000000-0000-4000-8000-000000000101', 'w5-admin@example.com', 'hash', gen_random_uuid()::text, 'Admin Five', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let _member_id = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES ('00000000-0000-4000-8000-000000000102', 'w5-member@example.com', 'hash', gen_random_uuid()::text, 'Member Five', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;

        db.execute_unprepared(
            r#"
INSERT INTO event_series (pid, slug, title, description, region, created_by)
SELECT '00000000-0000-4000-8000-000000000201', 'rust-danang', 'Rust Da Nang', 'Monthly Rust meetup', 'Da Nang', id
FROM users WHERE email = 'w5-admin@example.com';
"#,
        )
        .await
        .expect("insert event_series");

        let ev_sql = crate::support::event_insert_sql(
            admin_id,
            &[
                ("pid", "'00000000-0000-4000-8000-000000000301'"),
                ("title", "'Wave 5 Architecture Night'"),
                ("status", "'published'"),
                ("published_at", "now()"),
                ("topic_tags", "ARRAY['rust', 'postgres']::text[]"),
                ("qa_enabled", "true"),
            ],
        );
        db.execute_unprepared(&format!(
            "{ev_sql}; UPDATE events SET series_id = (SELECT id FROM event_series WHERE slug = 'rust-danang') WHERE pid = '00000000-0000-4000-8000-000000000301';"
        ))
        .await
        .expect("insert event in series");

        db.execute_unprepared(
            r#"
INSERT INTO event_participations (pid, event_id, user_id, participation_type, status)
SELECT '00000000-0000-4000-8000-000000000401', e.id, u.id, 'speaker', 'approved'
FROM events e, users u
WHERE e.pid = '00000000-0000-4000-8000-000000000301'
  AND u.email = 'w5-admin@example.com';

INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, topic_description, speaker_bio, estimated_duration_minutes)
SELECT '00000000-0000-4000-8000-000000000501', ep.id, 'speaker', 'Safe PG Migrations', 'Abstract text long enough', 'Bio text', 30
FROM event_participations ep WHERE ep.pid = '00000000-0000-4000-8000-000000000401';

INSERT INTO speaker_submission_co_speakers (pid, submission_id, event_id, user_id, invited_by, status)
SELECT '00000000-0000-4000-8000-000000000601', ss.id, e.id, u2.id, u1.id, 'accepted'
FROM speaker_submissions ss
JOIN events e ON e.pid = '00000000-0000-4000-8000-000000000301'
JOIN users u1 ON u1.email = 'w5-admin@example.com'
JOIN users u2 ON u2.email = 'w5-member@example.com';

INSERT INTO event_questions (pid, event_id, submission_id, author_user_id, body, status)
SELECT '00000000-0000-4000-8000-000000000701', e.id, ss.id, u2.id, 'How does Wave 5 handle co-speakers?', 'open'
FROM events e
JOIN speaker_submissions ss ON ss.pid = '00000000-0000-4000-8000-000000000501'
JOIN users u2 ON u2.email = 'w5-member@example.com';

INSERT INTO event_question_upvotes (question_id, user_id)
SELECT eq.id, u1.id
FROM event_questions eq, users u1
WHERE eq.pid = '00000000-0000-4000-8000-000000000701' AND u1.email = 'w5-admin@example.com';

INSERT INTO event_reactions (pid, event_id, user_id, reaction_kind)
SELECT '00000000-0000-4000-8000-000000000801', e.id, u2.id, 'applause'
FROM events e, users u2
WHERE e.pid = '00000000-0000-4000-8000-000000000301' AND u2.email = 'w5-member@example.com';

INSERT INTO event_presence (event_id, user_id, surface, is_typing)
SELECT e.id, u2.id, 'qa', true
FROM events e, users u2
WHERE e.pid = '00000000-0000-4000-8000-000000000301' AND u2.email = 'w5-member@example.com';

INSERT INTO event_venue_maps (pid, event_id, title, zones_json, updated_by)
SELECT '00000000-0000-4000-8000-000000000901', e.id, 'Main Floor', '[{"id":"stage-a","label":"Stage A"}]'::jsonb, u1.id
FROM events e, users u1
WHERE e.pid = '00000000-0000-4000-8000-000000000301' AND u1.email = 'w5-admin@example.com';

INSERT INTO user_event_recaps (pid, event_id, user_id, summary_json)
SELECT '00000000-0000-4000-8000-000000000a01', e.id, u2.id, '{"checked_in":false}'::jsonb
FROM events e, users u2
WHERE e.pid = '00000000-0000-4000-8000-000000000301' AND u2.email = 'w5-member@example.com';

INSERT INTO user_badges (pid, user_id, badge_id, event_id)
SELECT '00000000-0000-4000-8000-000000000b01', u2.id, b.id, e.id
FROM users u2, badges b, events e
WHERE u2.email = 'w5-member@example.com'
  AND b.slug = 'first-check-in'
  AND e.pid = '00000000-0000-4000-8000-000000000301';

INSERT INTO community_topic_requests (pid, author_user_id, title, tags, status, target_event_id)
SELECT '00000000-0000-4000-8000-000000000c01', u2.id, 'Zero-downtime Postgres upgrades', ARRAY['postgres']::text[], 'scheduled', e.id
FROM users u2, events e
WHERE u2.email = 'w5-member@example.com'
  AND e.pid = '00000000-0000-4000-8000-000000000301';
"#,
        )
        .await
        .expect("seed Wave 5 domain rows");

        // 4. Constraint enforcement spot checks across Wave 5 tables.
        assert_eq!(
            expect_state(
                &db,
                "INSERT INTO speaker_submission_co_speakers (pid, submission_id, event_id, user_id, invited_by) \
                 SELECT gen_random_uuid(), ss.id, e.id, u.id, u.id \
                 FROM speaker_submissions ss, events e, users u LIMIT 1",
                "23514",
            )
            .await,
            "ck_co_speakers_not_self_invited"
        );

        assert_eq!(
            expect_state(
                &db,
                "INSERT INTO event_questions (pid, event_id, author_user_id, body, status) \
                 SELECT gen_random_uuid(), e.id, u.id, 'Answered without ts', 'answered' \
                 FROM events e, users u LIMIT 1",
                "23514",
            )
            .await,
            "ck_event_questions_answered"
        );

        assert_eq!(
            expect_state(
                &db,
                "INSERT INTO notification_preferences (user_id, notification_type, email_enabled, series_id, topic_tag) \
                 SELECT u.id, 'event_published', true, s.id, 'rust' \
                 FROM users u, event_series s LIMIT 1",
                "23514",
            )
            .await,
            "ck_notification_preferences_scope"
        );

        assert_eq!(
            expect_state(
                &db,
                "INSERT INTO event_reactions (pid, event_id, user_id, reaction_kind) \
                 SELECT gen_random_uuid(), e.id, u.id, 'unknown_kind' FROM events e, users u LIMIT 1",
                "23514",
            )
            .await,
            "ck_event_reactions_kind"
        );

        assert_eq!(
            expect_state(
                &db,
                "INSERT INTO event_presence (event_id, user_id, surface) \
                 SELECT e.id, u.id, 'invalid' FROM events e, users u LIMIT 1",
                "23514",
            )
            .await,
            "ck_event_presence_surface"
        );

        // 5. public.f_hard_delete_event(bigint) cleanly removes event & clears/deletes Wave 5 rows.
        db.execute_unprepared(
            "SELECT * FROM public.f_hard_delete_event((SELECT id FROM events WHERE pid = '00000000-0000-4000-8000-000000000301'))",
        )
        .await
        .expect("f_hard_delete_event must succeed with all Wave 5 child rows present");

        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM events").await,
            0
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_questions").await,
            0
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_reactions").await,
            0
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_venue_maps").await,
            0
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM user_event_recaps").await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM user_badges WHERE event_id IS NULL",
            )
            .await,
            1,
            "user_badges preserved with event_id = NULL after hard delete"
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM community_topic_requests WHERE target_event_id IS NULL",
            )
            .await,
            1,
            "community_topic_requests preserved with target_event_id = NULL after hard delete"
        );

        // 6. Clean down(2) -> up(2) schema parity on disposable DB.
        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(2))
            .await
            .expect("Wave 5 migrations down(2) must succeed");
        Migrator::up(&db, Some(2))
            .await
            .expect("Wave 5 migrations up(2) must succeed");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "Wave 5 down/up must restore identical schema");

        // Compare against completely fresh migrate up on MIGRATION_PARITY_DB.
        let fresh = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        let mut guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        Migrator::up(&fresh, None)
            .await
            .expect("fresh migration through Wave 5 must succeed");
        assert_eq!(
            after,
            schema_sigs(&fresh).await,
            "round-trip schema must match fresh migration"
        );
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
