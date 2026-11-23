//! Event Agenda & Slide Sharing (`m20261802_000001_event_agenda_and_slide_sharing`) migration tests:
//! `speaker_submissions` defaults, `ck_speaker_submissions_session_bounds`,
//! `ck_speaker_submissions_session_room_len`, `ck_speaker_submissions_display_order_range`, and
//! `ix_speaker_submissions_agenda_order`.

use event_platform::errors::{db_constraint, db_sqlstate};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::migrate_to_pre_curated;
use crate::migration::harness::{
    query_scalar_bool, query_scalar_i64, query_scalar_string, with_isolated_migration_db,
};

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
async fn tc_mig_18_agenda_and_slide_sharing_schema_defaults_constraints_and_index() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_curated(&db)
            .await
            .expect("full Wave 1 Stage 1 schema succeeds");

        let admin = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'mig18-adm@example.test', 'x', gen_random_uuid()::text, 'Admin', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        db.execute_unprepared(&crate::support::event_insert_sql(
            admin,
            &[("status", "'published'"), ("published_at", "now()")],
        ))
        .await
        .unwrap();
        let ev = query_scalar_i64(&db, "SELECT id FROM events LIMIT 1").await;

        let new_speaker_part = |idx: i32| {
            let db = db.clone();
            async move {
                let u = query_scalar_i64(
                    &db,
                    &format!(
                        "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
                         VALUES (gen_random_uuid(), 'mig18-spk-{idx}@example.test', 'x', gen_random_uuid()::text, 'Spk', 'user', 'active', now()) \
                         RETURNING id"
                    ),
                )
                .await;
                query_scalar_i64(
                    &db,
                    &format!(
                        "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                         VALUES (gen_random_uuid(), {ev}, {u}, 'speaker', 'approved', now()) RETURNING id"
                    ),
                )
                .await
            }
        };

        // 1. Default values on speaker_submissions.
        let p0 = new_speaker_part(0).await;
        let sub0 = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title) \
                 VALUES (gen_random_uuid(), {p0}, 'Default Row') RETURNING id"
            ),
        )
        .await;
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT session_starts_at IS NULL \
                        AND session_ends_at IS NULL \
                        AND session_room IS NULL \
                        AND display_order = 0 \
                        AND speaker_share_slides = false \
                        AND admin_share_slides_approved = false \
                     FROM speaker_submissions WHERE id = {sub0}"
                )
            )
            .await
        );

        // 2. ck_speaker_submissions_session_bounds rejects half-null pairs and >= bounds, accepts < bounds.
        let p1 = new_speaker_part(1).await;
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_starts_at, session_ends_at) \
                     VALUES (gen_random_uuid(), {p1}, 'Half Start', now(), NULL)"
                ),
                "23514"
            )
            .await,
            "ck_speaker_submissions_session_bounds"
        );
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_starts_at, session_ends_at) \
                     VALUES (gen_random_uuid(), {p1}, 'Half End', NULL, now())"
                ),
                "23514"
            )
            .await,
            "ck_speaker_submissions_session_bounds"
        );
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_starts_at, session_ends_at) \
                     VALUES (gen_random_uuid(), {p1}, 'Equal Bounds', '2026-12-01T10:00:00Z', '2026-12-01T10:00:00Z')"
                ),
                "23514"
            )
            .await,
            "ck_speaker_submissions_session_bounds"
        );
        assert_eq!(
            expect_state(
                &db,
                &format!(
                    "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_starts_at, session_ends_at) \
                     VALUES (gen_random_uuid(), {p1}, 'Reversed Bounds', '2026-12-01T11:00:00Z', '2026-12-01T10:00:00Z')"
                ),
                "23514"
            )
            .await,
            "ck_speaker_submissions_session_bounds"
        );
        db.execute_unprepared(&format!(
            "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_starts_at, session_ends_at, session_room, display_order) \
             VALUES (gen_random_uuid(), {p1}, 'Valid Slot', '2026-12-01T09:00:00Z', '2026-12-01T09:45:00Z', 'Hall A', 10)"
        ))
        .await
        .expect("valid session bounds, room, and display_order succeed");

        // 3. ck_speaker_submissions_session_room_len rejects empty, whitespace-only, and >120 chars.
        let p2 = new_speaker_part(2).await;
        for bad_room in ["", "   "] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_room) \
                         VALUES (gen_random_uuid(), {p2}, 'Bad Room', '{bad_room}')"
                    ),
                    "23514"
                )
                .await,
                "ck_speaker_submissions_session_room_len"
            );
        }
        let too_long_room = "R".repeat(121);
        let _ = expect_state(
            &db,
            &format!(
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title, session_room) \
                 VALUES (gen_random_uuid(), {p2}, 'Too Long Room', '{too_long_room}')"
            ),
            "22001",
        )
        .await;

        // 4. ck_speaker_submissions_display_order_range rejects -1 and 10001, accepts 10000.
        for bad_order in [-1, 10_001] {
            assert_eq!(
                expect_state(
                    &db,
                    &format!(
                        "INSERT INTO speaker_submissions (pid, participation_id, topic_title, display_order) \
                         VALUES (gen_random_uuid(), {p2}, 'Bad Order', {bad_order})"
                    ),
                    "23514"
                )
                .await,
                "ck_speaker_submissions_display_order_range"
            );
        }
        db.execute_unprepared(&format!(
            "INSERT INTO speaker_submissions (pid, participation_id, topic_title, display_order) \
             VALUES (gen_random_uuid(), {p2}, 'Max Order', 10000)"
        ))
        .await
        .expect("display_order 10000 succeeds");

        // 5. ix_speaker_submissions_agenda_order exists with expected columns.
        let idx_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE schemaname = current_schema() \
             AND indexname = 'ix_speaker_submissions_agenda_order'",
        )
        .await;
        for token in ["session_starts_at", "display_order", "reviewed_at", "id"] {
            assert!(idx_def.contains(token), "missing {token} in {idx_def}");
        }
    })
    .await;
}
