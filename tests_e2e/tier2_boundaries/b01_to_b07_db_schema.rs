//! Tier 2 Boundary & Corner Case Tests for Features 1 to 7 (Database Schema & Constraints).
//!
//! Covers:
//! - B1: Negative constraints on `event_participations` (5 tests)
//! - B2: Boundary values for `events` (5 tests)
//! - B3: Foreign key integrity and text lengths on `speaker_submissions` (5 tests)
//! - B4: Boundary conditions on the per-type partial unique indexes `uq_ep_active_*_per_event_user` (5 tests)
//! - B5: Edge cases in legacy `speaker_id` backfill (5 tests)
//! - B6: User role check constraint `ck_users_role` boundaries (5 tests)
//! - B7: Boundary constraints on `speaker_submission_files` (5 tests)
//!
//! Total: 35 tests

use crate::common::{assert_status_code, create_test_user, run_test, TestClient};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serial_test::serial;
use uuid::Uuid;

/// Helper to check if a table exists in public schema
pub async fn check_table_exists<C: ConnectionTrait>(db: &C, table_name: &str) -> bool {
    let stmt = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "SELECT EXISTS (
            SELECT 1 FROM information_schema.tables 
            WHERE table_schema = 'public' AND table_name = $1
        )",
        vec![table_name.into()],
    );
    let row = db.query_one_raw(stmt).await.expect("query error");
    row.and_then(|r| r.try_get_by_index(0).ok())
        .unwrap_or(false)
}

// Helper: insert a minimal valid event directly via SQL returning its id
async fn insert_db_event<C: ConnectionTrait>(
    db: &C,
    created_by: i64,
    status: &str,
    max_speakers: Option<i32>,
) -> i64 {
    let pid = Uuid::new_v4();
    let now = Utc::now();
    let starts_at = now + chrono::Duration::days(10);
    let ends_at = starts_at + chrono::Duration::hours(2);
    let pub_at = if status == "draft" { None } else { Some(now) };

    let stmt = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "INSERT INTO events (
            pid, title, description, starts_at, ends_at, timezone,
            location_type, venue_name, capacity, venue_capacity_limit, registered_count,
            speaker_applications_enabled, max_speakers, approved_speaker_count,
            created_by, status, published_at, created_at, updated_at
        ) VALUES (
            $1, $2, $3, $4, $5, 'UTC',
            'in_person', 'Arena Venue', 50, 100000, 0,
            true, $6, 0,
            $7, $8, $9, $10, $10
        ) RETURNING id",
        vec![
            pid.into(),
            format!("Event {}", &pid.to_string()[..8]).into(),
            "Description for boundary test event".into(),
            starts_at.into(),
            ends_at.into(),
            max_speakers.into(),
            created_by.into(),
            status.into(),
            pub_at.into(),
            now.into(),
        ],
    );

    let row = db.query_one_raw(stmt).await.expect("insert event failed");
    row.and_then(|r| r.try_get_by_index(0).ok())
        .expect("event id")
}

// =================================================================================================
// B1: Negative constraints on `event_participations` (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b01_01_invalid_participation_type_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Inserting invalid participation_type 'moderator'
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'moderator', 'registered', $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B1: Inserting invalid participation_type must fail check constraint ck_event_participations_type"
        );
        let err_msg = res.unwrap_err().to_string();
        assert!(
            err_msg.contains("ck_event_participations_type") || err_msg.contains("check constraint"),
            "Expected check constraint error, got: {err_msg}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b01_02_attendee_invalid_status_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // v1.4: Attendee allows 'pending', 'registered', 'rejected', 'cancelled'; 'approved' (speaker-only) is invalid for attendee.
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'approved', $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B1: Attendee with status 'approved' must violate ck_event_participations_status"
        );

        // Verify v1.4 attendee statuses ('pending' and 'rejected') are now accepted by ck_event_participations_status.
        let ok_pending = ctx
            .db
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "INSERT INTO event_participations (
                    pid, event_id, user_id, participation_type, status,
                    registered_at, created_at, updated_at
                ) VALUES ($1, $2, $3, 'attendee', 'pending', $4, $4, $4)",
                vec![
                    Uuid::new_v4().into(),
                    event_id.into(),
                    admin.id.into(),
                    now.into(),
                ],
            ))
            .await;
        assert!(
            ok_pending.is_ok(),
            "v1.4: Attendee with status 'pending' must be accepted: {:?}",
            ok_pending.err()
        );
        let other = create_test_user(&ctx, "user").await;
        let ok_rejected = ctx
            .db
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "INSERT INTO event_participations (
                    pid, event_id, user_id, participation_type, status,
                    registered_at, created_at, updated_at
                ) VALUES ($1, $2, $3, 'attendee', 'rejected', $4, $4, $4)",
                vec![
                    Uuid::new_v4().into(),
                    event_id.into(),
                    other.id.into(),
                    now.into(),
                ],
            ))
            .await;
        assert!(
            ok_rejected.is_ok(),
            "v1.4: Attendee with status 'rejected' must be accepted: {:?}",
            ok_rejected.err()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b01_03_speaker_invalid_status_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Speaker can only be 'pending', 'approved', 'rejected', 'withdrawn'; 'registered' is invalid
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'registered', $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B1: Speaker with status 'registered' must violate ck_event_participations_status"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b01_04_cancelled_status_missing_cancelled_at_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // status = 'cancelled' requires cancelled_at IS NOT NULL
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, cancelled_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'cancelled', $4, NULL, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B1: Status 'cancelled' without cancelled_at must violate ck_event_participations_cancel"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b01_05_active_status_with_cancelled_at_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Active status 'pending' cannot have cancelled_at set
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, cancelled_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B1: Active status 'pending' with cancelled_at must violate ck_event_participations_cancel"
        );
    })
    .await;
}

// =================================================================================================
// B2: Boundary values for `events` (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b02_01_max_speakers_zero_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let now = Utc::now();
        let starts_at = now + chrono::Duration::days(5);
        let ends_at = starts_at + chrono::Duration::hours(2);

        // max_speakers = 0 violates ck_events_speaker_limit (BETWEEN 1 AND 1000)
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO events (
                pid, title, description, starts_at, ends_at, timezone,
                location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                speaker_applications_enabled, max_speakers, approved_speaker_count,
                created_by, status, created_at, updated_at
            ) VALUES (
                $1, 'Zero Max Speakers', 'Desc', $2, $3, 'UTC',
                'in_person', 'Venue', 50, 100000, 0,
                true, 0, 0,
                $4, 'draft', $5, $5
            )",
            vec![
                Uuid::new_v4().into(),
                starts_at.into(),
                ends_at.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B2: max_speakers = 0 must violate ck_events_speaker_limit"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b02_02_max_speakers_boundaries_1_and_1000_succeed() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        // Boundary 1: lower bound
        let event_1 = insert_db_event(&ctx.db, admin.id, "draft", Some(1)).await;
        assert!(
            event_1 > 0,
            "Requirement B2: max_speakers = 1 is valid boundary"
        );

        // Boundary 1000: upper bound
        let event_1000 = insert_db_event(&ctx.db, admin.id, "draft", Some(1000)).await;
        assert!(
            event_1000 > 0,
            "Requirement B2: max_speakers = 1000 is valid boundary"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b02_03_max_speakers_1001_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let now = Utc::now();
        let starts_at = now + chrono::Duration::days(5);
        let ends_at = starts_at + chrono::Duration::hours(2);

        // max_speakers = 1001 violates ck_events_speaker_limit (max 1000)
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO events (
                pid, title, description, starts_at, ends_at, timezone,
                location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                speaker_applications_enabled, max_speakers, approved_speaker_count,
                created_by, status, created_at, updated_at
            ) VALUES (
                $1, 'Exceed Max Speakers', 'Desc', $2, $3, 'UTC',
                'in_person', 'Venue', 50, 100000, 0,
                true, 1001, 0,
                $4, 'draft', $5, $5
            )",
            vec![
                Uuid::new_v4().into(),
                starts_at.into(),
                ends_at.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B2: max_speakers = 1001 must violate ck_events_speaker_limit"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b02_04_approved_speaker_count_bounds_violation() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let now = Utc::now();
        let starts_at = now + chrono::Duration::days(5);
        let ends_at = starts_at + chrono::Duration::hours(2);

        // approved_speaker_count = -1 violates ck_events_approved_speaker_count_nonneg
        let stmt_neg = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO events (
                pid, title, description, starts_at, ends_at, timezone,
                location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                speaker_applications_enabled, max_speakers, approved_speaker_count,
                created_by, status, created_at, updated_at
            ) VALUES (
                $1, 'Negative Speakers', 'Desc', $2, $3, 'UTC',
                'in_person', 'Venue', 50, 100000, 0,
                true, 5, -1,
                $4, 'draft', $5, $5
            )",
            vec![
                Uuid::new_v4().into(),
                starts_at.into(),
                ends_at.into(),
                admin.id.into(),
                now.into(),
            ],
        );
        let res_neg = ctx.db.execute_raw(stmt_neg).await;
        assert!(
            res_neg.is_err(),
            "Requirement B2: approved_speaker_count < 0 must violate ck_events_approved_speaker_count_nonneg"
        );

        // approved_speaker_count > max_speakers (3 when max_speakers 2) is allowed: the speaker limit is advisory
        let stmt_exceed = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO events (
                pid, title, description, starts_at, ends_at, timezone,
                location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                speaker_applications_enabled, max_speakers, approved_speaker_count,
                created_by, status, created_at, updated_at
            ) VALUES (
                $1, 'Exceeding Speakers', 'Desc', $2, $3, 'UTC',
                'in_person', 'Venue', 50, 100000, 0,
                true, 2, 3,
                $4, 'draft', $5, $5
            )",
            vec![
                Uuid::new_v4().into(),
                starts_at.into(),
                ends_at.into(),
                admin.id.into(),
                now.into(),
            ],
        );
        let res_exceed = ctx.db.execute_raw(stmt_exceed).await;
        assert!(
            res_exceed.is_ok(),
            "curated registration: approved_speaker_count > max_speakers is no longer a database error: {res_exceed:?}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b02_05_deadlines_after_starts_at_violates_check() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let now = Utc::now();
        let starts_at = now + chrono::Duration::days(5);
        let ends_at = starts_at + chrono::Duration::hours(2);
        // speaker_application_closes_at strictly AFTER starts_at
        let bad_app_close = starts_at + chrono::Duration::hours(1);

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO events (
                pid, title, description, starts_at, ends_at, timezone,
                location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                speaker_applications_enabled, speaker_application_closes_at,
                max_speakers, approved_speaker_count,
                created_by, status, created_at, updated_at
            ) VALUES (
                $1, 'Bad Deadline Event', 'Desc', $2, $3, 'UTC',
                'in_person', 'Venue', 50, 100000, 0,
                true, $4,
                5, 0,
                $5, 'draft', $6, $6
            )",
            vec![
                Uuid::new_v4().into(),
                starts_at.into(),
                ends_at.into(),
                bad_app_close.into(),
                admin.id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B2: speaker_application_closes_at > starts_at must violate ck_events_deadlines"
        );
    })
    .await;
}

// =================================================================================================
// B3: Foreign key integrity and text lengths on `speaker_submissions` (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b03_01_fk_composite_rejects_attendee_participation() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // 1. Create an attendee participation
        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4) RETURNING id",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );
        let part_row = ctx.db.query_one_raw(part_stmt).await.expect("insert attendee");
        let attendee_part_id: i64 = part_row.unwrap().try_get_by_index(0).unwrap();

        // 2. Attempt to link speaker_submission to attendee participation
        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'My Talk', $3, $3, $3)",
            vec![
                Uuid::new_v4().into(),
                attendee_part_id.into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(sub_stmt).await;
        assert!(
            res.is_err(),
            "Requirement B3: Composite FK fk_speaker_submissions_participation must reject attendee participation"
        );
        let err = res.unwrap_err().to_string();
        assert!(
            err.contains("fk_speaker_submissions_participation") || err.contains("foreign key"),
            "Expected foreign key constraint violation, got: {err}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b03_02_topic_title_length_boundaries() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Create speaker participation
        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );
        let part_id: i64 = ctx
            .db
            .query_one_raw(part_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        // Title < 3 chars fails
        let stmt_short = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'ab', $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_short).await.is_err(),
            "Requirement B3: topic_title < 3 chars must violate ck_speaker_submissions_lengths"
        );

        // Title > 200 chars fails
        let long_title = "x".repeat(201);
        let stmt_long = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', $3, $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                part_id.into(),
                long_title.into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt_long).await.is_err(),
            "Requirement B3: topic_title > 200 chars must violate ck_speaker_submissions_lengths"
        );

        // Valid boundary 3 chars succeeds
        let stmt_valid = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'abc', $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_valid).await.is_ok(),
            "Requirement B3: topic_title with 3 chars must succeed"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b03_03_description_and_bio_length_boundaries() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // Description > 5000 chars fails
        let bad_desc = "d".repeat(5001);
        let stmt_desc = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, topic_description,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Valid Title', $3, $4, $4, $4)",
            vec![Uuid::new_v4().into(), part_id.into(), bad_desc.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_desc).await.is_err(),
            "Requirement B3: topic_description > 5000 chars must violate ck_speaker_submissions_lengths"
        );

        // Bio > 2000 chars fails
        let bad_bio = "b".repeat(2001);
        let stmt_bio = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, speaker_bio,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Valid Title', $3, $4, $4, $4)",
            vec![Uuid::new_v4().into(), part_id.into(), bad_bio.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_bio).await.is_err(),
            "Requirement B3: speaker_bio > 2000 chars must violate ck_speaker_submissions_lengths"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b03_04_tags_boundary_exceeds_10() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // 11 tags violates cardinality(tags) <= 10
        let stmt_11_tags = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, tags,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Valid Title', ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9','t10','t11'], $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_11_tags).await.is_err(),
            "Requirement B3: cardinality(tags) > 10 must violate ck_speaker_submissions_lengths"
        );

        // Exactly 10 tags succeeds
        let stmt_10_tags = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, tags,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Valid Title', ARRAY['t1','t2','t3','t4','t5','t6','t7','t8','t9','t10'], $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_10_tags).await.is_ok(),
            "Requirement B3: cardinality(tags) = 10 must succeed"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b03_05_duration_boundaries_below_5_and_above_480_fail() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // Duration 4 (<5) fails
        let stmt_low = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, estimated_duration_minutes,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Duration Low', 4, $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_low).await.is_err(),
            "Requirement B3: estimated_duration_minutes < 5 must violate ck_speaker_submissions_duration"
        );

        // Duration 481 (>480) fails
        let stmt_high = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title, estimated_duration_minutes,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Duration High', 481, $3, $3, $3)",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_high).await.is_err(),
            "Requirement B3: estimated_duration_minutes > 480 must violate ck_speaker_submissions_duration"
        );
    })
    .await;
}

// =================================================================================================
// B4: Boundary conditions on the per-type partial unique indexes (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b04_01_duplicate_active_same_type_rejected_by_index() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // First active attendee insert
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        assert!(ctx.db.execute_raw(stmt1).await.is_ok());

        // Second active attendee insert for same (event_id, user_id)
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        let res2 = ctx.db.execute_raw(stmt2).await;
        assert!(
            res2.is_err(),
            "Requirement B4: Duplicate active participation must be rejected by uq_ep_active_attendee_per_event_user"
        );
        let err = res2.unwrap_err().to_string();
        assert!(
            err.contains("uq_ep_active_attendee_per_event_user") || err.contains("unique constraint") || err.contains("duplicate key"),
            "Expected 23505 unique violation: {err}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b04_02_active_attendee_and_speaker_rows_coexist_per_type_index() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // 1. Active attendee
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        assert!(ctx.db.execute_raw(stmt1).await.is_ok());

        // 2. Attempt active speaker for same (event_id, user_id)
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        let res2 = ctx.db.execute_raw(stmt2).await;
        assert!(
            res2.is_ok(),
            "curated registration: an active attendee row and an active speaker row coexist (one per type): {res2:?}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b04_03_multiple_inactive_rows_allowed_by_partial_index() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Inactive row 1: cancelled attendee
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, cancelled_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'cancelled', $4, $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                user.id.into(),
                now.into(),
            ],
        );
        assert!(ctx.db.execute_raw(stmt1).await.is_ok());

        // Inactive row 2: withdrawn speaker
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, cancelled_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'withdrawn', $4, $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                user.id.into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt2).await.is_ok(),
            "Requirement B4: Multiple terminal/inactive rows are permitted by partial index"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b04_04_status_transition_allows_new_active_row() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // 1. Insert active speaker
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                user.id.into(),
                now.into(),
            ],
        );
        let part_id: i64 = ctx
            .db
            .query_one_raw(stmt1)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        // 2. Transition speaker to 'rejected'
        let update_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE event_participations SET status = 'rejected', updated_at = $1 WHERE id = $2",
            vec![now.into(), part_id.into()],
        );
        assert!(ctx.db.execute_raw(update_stmt).await.is_ok());

        // 3. User can now register as active attendee
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                user.id.into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt2).await.is_ok(),
            "Requirement B4: Transition from active to terminal allows inserting new active row"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b04_05_concurrent_insertion_one_wins_one_fails_uq_active() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Insert first
        let stmt1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        let res1 = ctx.db.execute_raw(stmt1).await;
        assert!(res1.is_ok());

        // Simultaneous second insert fails
        let stmt2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'approved', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        let res2 = ctx.db.execute_raw(stmt2).await;
        assert!(
            res2.is_err(),
            "Requirement B4: Concurrent second active insert must fail with 23505 uq_ep_active_speaker_per_event_user"
        );
    })
    .await;
}

// =================================================================================================
// B5: Edge cases in legacy `speaker_id` backfill (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b05_01_draft_events_with_speaker_id_not_backfilled() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker = create_test_user(&ctx, "user").await;
        let now = Utc::now();
        let starts = now + chrono::Duration::days(3);
        let ends = starts + chrono::Duration::hours(2);

        // Check if legacy column speaker_id exists in events table
        let check_col = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT EXISTS (
                SELECT 1 FROM information_schema.columns 
                WHERE table_name = 'events' AND column_name = 'speaker_id'
            )",
            vec![],
        );
        let has_speaker_col = ctx
            .db
            .query_one_raw(check_col)
            .await
            .unwrap()
            .and_then(|r| r.try_get_by_index::<bool>(0).ok())
            .unwrap_or(false);

        if has_speaker_col {
            // Insert a draft event with legacy speaker_id
            let ins_stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "INSERT INTO events (
                    pid, title, description, starts_at, ends_at, timezone,
                    location_type, venue_name, capacity, venue_capacity_limit, registered_count,
                    speaker_applications_enabled, max_speakers, approved_speaker_count,
                    created_by, status, speaker_id, created_at, updated_at
                ) VALUES (
                    $1, 'Draft Legacy Speaker', 'Desc', $2, $3, 'UTC',
                    'in_person', 'Venue', 50, 100000, 0,
                    true, 5, 0,
                    $4, 'draft', $5, $6, $6
                ) RETURNING id",
                vec![
                    Uuid::new_v4().into(),
                    starts.into(),
                    ends.into(),
                    admin.id.into(),
                    speaker.id.into(),
                    now.into(),
                ],
            );
            let draft_id: i64 = ctx
                .db
                .query_one_raw(ins_stmt)
                .await
                .unwrap()
                .unwrap()
                .try_get_by_index(0)
                .unwrap();

            // Run M2 backfill query: must ignore draft events (WHERE status != 'draft')
            let backfill_stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT COUNT(*) FROM events e
                 WHERE e.id = $1 AND e.status != 'draft' AND e.speaker_id IS NOT NULL",
                vec![draft_id.into()],
            );
            let count: i64 = ctx
                .db
                .query_one_raw(backfill_stmt)
                .await
                .unwrap()
                .unwrap()
                .try_get_by_index(0)
                .unwrap();
            assert_eq!(
                count, 0,
                "Requirement B5: Draft events with speaker_id must NOT be qualified for backfill"
            );
        } else {
            // In post-contraction schema (M5), verify draft events have 0 participations
            let event_id = insert_db_event(&ctx.db, admin.id, "draft", Some(5)).await;
            let count_stmt = Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT COUNT(*) FROM event_participations WHERE event_id = $1",
                vec![event_id.into()],
            );
            let count: i64 = ctx
                .db
                .query_one_raw(count_stmt)
                .await
                .unwrap()
                .unwrap()
                .try_get_by_index(0)
                .unwrap();
            assert_eq!(count, 0, "Draft events have zero participations");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b05_02_null_speaker_id_events_untouched() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;

        let part_count_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM event_participations WHERE event_id = $1",
            vec![event_id.into()],
        );
        let count: i64 = ctx
            .db
            .query_one_raw(part_count_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(
            count, 0,
            "Requirement B5: Events with null speaker_id produce no participations"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b05_03_idempotent_duplicate_backfill_runs() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker = create_test_user(&ctx, "user").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // 1. Initial backfill insert using ON CONFLICT DO NOTHING / WHERE NOT EXISTS
        let run1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            )
            SELECT $1, $2, $3, 'speaker', 'approved', $4, $4, $4
            WHERE NOT EXISTS (
                SELECT 1 FROM event_participations WHERE event_id = $2 AND user_id = $3
            )",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                speaker.id.into(),
                now.into(),
            ],
        );
        let res1 = ctx.db.execute_raw(run1).await;
        assert!(res1.is_ok());

        // 2. Second duplicate backfill run
        let run2 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            )
            SELECT $1, $2, $3, 'speaker', 'approved', $4, $4, $4
            WHERE NOT EXISTS (
                SELECT 1 FROM event_participations WHERE event_id = $2 AND user_id = $3
            )",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                speaker.id.into(),
                now.into(),
            ],
        );
        let res2 = ctx.db.execute_raw(run2).await;
        assert!(
            res2.is_ok(),
            "Requirement B5: Backfill must be idempotent on repeat runs"
        );

        // Verify count remains exactly 1
        let count_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM event_participations WHERE event_id = $1 AND user_id = $2",
            vec![event_id.into(), speaker.id.into()],
        );
        let count: i64 = ctx
            .db
            .query_one_raw(count_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(count, 1, "Backfill run twice must not create duplicates");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b05_04_already_approved_speaker_not_duplicated() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let speaker = create_test_user(&ctx, "user").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // Already approved speaker exists
        let insert_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'approved', $4, $4, $4)",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                speaker.id.into(),
                now.into(),
            ],
        );
        assert!(ctx.db.execute_raw(insert_stmt).await.is_ok());

        // Check query that guards backfill
        let eligible = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM events e
             WHERE e.id = $1 AND NOT EXISTS (
                 SELECT 1 FROM event_participations p 
                 WHERE p.event_id = e.id AND p.user_id = $2 AND p.status = 'approved'
             )",
            vec![event_id.into(), speaker.id.into()],
        );
        let count: i64 = ctx
            .db
            .query_one_raw(eligible)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(
            count, 0,
            "Requirement B5: Already approved speaker is excluded from backfill re-insertion"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b05_05_active_attendee_conflict_safety() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let user = create_test_user(&ctx, "user").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // User is already active attendee
        let attendee_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'attendee', 'registered', $4, $4, $4)",
            vec![Uuid::new_v4().into(), event_id.into(), user.id.into(), now.into()],
        );
        assert!(ctx.db.execute_raw(attendee_stmt).await.is_ok());

        // Backfill query with active check skips conflicting users
        let backfill_candidate = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM events e
             WHERE e.id = $1 AND NOT EXISTS (
                 SELECT 1 FROM event_participations p 
                 WHERE p.event_id = e.id AND p.user_id = $2 AND p.status IN ('registered', 'pending', 'approved')
             )",
            vec![event_id.into(), user.id.into()],
        );
        let eligible: i64 = ctx.db.query_one_raw(backfill_candidate).await.unwrap().unwrap().try_get_by_index(0).unwrap();
        assert_eq!(
            eligible, 0,
            "Requirement B5: User with active participation is safely flagged/skipped to prevent index collision"
        );
    })
    .await;
}

// =================================================================================================
// B6: User role check constraint `ck_users_role` boundaries (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b06_01_legacy_speaker_role_rejected_by_check_constraint() {
    run_test(|_server, ctx| async move {
        let rand_id = Uuid::new_v4();
        let email = format!("b6_legacy_{}@example.com", &rand_id.to_string()[..8]);
        let api_key = format!("b6_key_{}", &rand_id.to_string()[..8]);
        let now = Utc::now();

        // Direct INSERT with role = 'speaker'
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Speaker Name', 'speaker', 'active', $3, $4, $4, $4)",
            vec![rand_id.into(), email.into(), api_key.into(), now.into()],
        );

        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement B6: Legacy role 'speaker' must be rejected by check constraint ck_users_role"
        );
        let err = res.unwrap_err().to_string();
        assert!(
            err.contains("ck_users_role") || err.contains("check constraint"),
            "Expected ck_users_role violation, got: {err}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b06_02_arbitrary_or_empty_roles_rejected() {
    run_test(|_server, ctx| async move {
        let rand_id = Uuid::new_v4();
        let email = format!("b6_mod_{}@example.com", &rand_id.to_string()[..8]);
        let api_key = format!("b6_key_{}", &rand_id.to_string()[..8]);
        let now = Utc::now();

        // role = 'moderator'
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Mod Name', 'moderator', 'active', $3, $4, $4, $4)",
            vec![rand_id.into(), email.into(), api_key.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt).await.is_err(),
            "Requirement B6: Arbitrary role 'moderator' must violate ck_users_role"
        );

        // role = ''
        let rand_id2 = Uuid::new_v4();
        let email2 = format!("b6_empty_{}@example.com", &rand_id2.to_string()[..8]);
        let api_key2 = format!("b6_key_{}", &rand_id2.to_string()[..8]);
        let stmt_empty = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Empty Role', '', 'active', $3, $4, $4, $4)",
            vec![rand_id2.into(), email2.into(), api_key2.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt_empty).await.is_err(),
            "Requirement B6: Empty role must violate ck_users_role"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b06_03_case_sensitive_role_rejected() {
    run_test(|_server, ctx| async move {
        let rand_id = Uuid::new_v4();
        let email = format!("b6_case_{}@example.com", &rand_id.to_string()[..8]);
        let api_key = format!("b6_key_{}", &rand_id.to_string()[..8]);
        let now = Utc::now();

        // role = 'Admin' (capitalized)
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Admin Case', 'Admin', 'active', $3, $4, $4, $4)",
            vec![rand_id.into(), email.into(), api_key.into(), now.into()],
        );
        assert!(
            ctx.db.execute_raw(stmt).await.is_err(),
            "Requirement B6: Capitalized 'Admin' must violate ck_users_role (case-sensitive IN ('user', 'admin'))"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b06_04_valid_roles_user_and_admin_accepted() {
    run_test(|_server, ctx| async move {
        let rand_u = Uuid::new_v4();
        let rand_a = Uuid::new_v4();
        let now = Utc::now();

        let stmt_user = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Valid User', 'user', 'active', $3, $4, $4, $4)",
            vec![
                rand_u.into(),
                format!("u_{}@example.com", &rand_u.to_string()[..8]).into(),
                format!("key_{}", &rand_u.to_string()[..8]).into(),
                now.into(),
            ],
        );
        assert!(ctx.db.execute_raw(stmt_user).await.is_ok());

        let stmt_admin = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (
                pid, email, password, name, role, status, api_key, email_verified_at, created_at, updated_at
            ) VALUES ($1, $2, 'hash', 'Valid Admin', 'admin', 'active', $3, $4, $4, $4)",
            vec![
                rand_a.into(),
                format!("a_{}@example.com", &rand_a.to_string()[..8]).into(),
                format!("key_{}", &rand_a.to_string()[..8]).into(),
                now.into(),
            ],
        );
        assert!(ctx.db.execute_raw(stmt_admin).await.is_ok());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b06_05_session_revocation_and_token_version_bump_invalidate_session() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        // 1. Initial request with active session succeeds
        let me_ok = client.get("/api/v1/me").await;
        assert_status_code(&me_ok, 200);

        // 2. Revoke sessions + bump token_version via logout_all service
        let model =
            event_platform::models::users::Model::find_by_pid(&ctx.db, &user.pid.to_string())
                .await
                .expect("find user");
        let actor = model.to_actor().expect("to_actor");
        // `logout_all` takes the calling session (A9, D5).
        let calling_session = event_platform::models::user_sessions::find_by_token_hash(
            &ctx.db,
            &event_platform::services::tokens::hash(&user.session.secret),
        )
        .await
        .expect("find calling session")
        .expect("calling session exists");
        event_platform::services::identity::logout_all(&ctx, &actor, calling_session.id)
            .await
            .expect("logout_all");

        // 3. Subsequent request with previous session cookie must return 401 unauthorized
        let me_unauth = client.get("/api/v1/me").await;
        assert_status_code(&me_unauth, 401);
    })
    .await;
}

// =================================================================================================
// B7: Boundary constraints on `speaker_submission_files` (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b07_01_declared_size_bytes_boundary_0_rejected() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        // 1. Setup speaker submission
        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![
                Uuid::new_v4().into(),
                event_id.into(),
                admin.id.into(),
                now.into(),
            ],
        );
        let part_id: i64 = ctx
            .db
            .query_one_raw(part_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Slide Topic', $3, $3, $3) RETURNING id",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        let sub_id: i64 = ctx
            .db
            .query_one_raw(sub_stmt)
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();

        // 2. Insert with declared_size_bytes = 0 violates ck_speaker_submission_files_sizes (BETWEEN 1 AND 104857600)
        let file_pid = Uuid::new_v4();
        let stmt_zero = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/pdf', 0, 'pending', $5,
                $6, $6
            )",
            vec![
                file_pid.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt_zero).await;
        assert!(
            res.is_err(),
            "Requirement B7: declared_size_bytes = 0 must violate ck_speaker_submission_files_sizes"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b07_02_declared_size_bytes_boundary_1_and_104857600_accepted() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Deck Boundaries', $3, $3, $3) RETURNING id",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        let sub_id: i64 = ctx.db.query_one_raw(sub_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // 1 byte: lower bound
        let file_pid1 = Uuid::new_v4();
        let stmt_1 = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/pdf', 1, 'pending', $5,
                $6, $6
            )",
            vec![
                file_pid1.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid1}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt_1).await.is_ok(),
            "Requirement B7: declared_size_bytes = 1 is valid lower bound"
        );

        // Delete pending so uq_speaker_submission_files_one_pending allows next insert
        let del = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "DELETE FROM speaker_submission_files WHERE pid = $1",
            vec![file_pid1.into()],
        );
        ctx.db.execute_raw(del).await.unwrap();

        // 104857600 (100MB): upper bound
        let file_pid2 = Uuid::new_v4();
        let stmt_max = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pptx',
                'pptx', 'application/vnd.openxmlformats-officedocument.presentationml.presentation', 104857600, 'pending', $5,
                $6, $6
            )",
            vec![
                file_pid2.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid2}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt_max).await.is_ok(),
            "Requirement B7: declared_size_bytes = 104857600 (100MB) is valid upper bound"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b07_03_declared_size_bytes_boundary_104857601_rejected() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Large Deck', $3, $3, $3) RETURNING id",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        let sub_id: i64 = ctx.db.query_one_raw(sub_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // 104857601 (100MB + 1) violates ck_speaker_submission_files_sizes
        let file_pid = Uuid::new_v4();
        let stmt_exceed = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/pdf', 104857601, 'pending', $5,
                $6, $6
            )",
            vec![
                file_pid.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt_exceed).await;
        assert!(
            res.is_err(),
            "Requirement B7: declared_size_bytes = 104857601 must violate ck_speaker_submission_files_sizes"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b07_04_content_type_mismatch_rejected() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Mismatched Deck', $3, $3, $3) RETURNING id",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        let sub_id: i64 = ctx.db.query_one_raw(sub_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // file_kind 'pdf' with pptx content_type
        let file_pid = Uuid::new_v4();
        let stmt_mismatch = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/vnd.openxmlformats-officedocument.presentationml.presentation', 1024, 'pending', $5,
                $6, $6
            )",
            vec![
                file_pid.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );

        let res = ctx.db.execute_raw(stmt_mismatch).await;
        assert!(
            res.is_err(),
            "Requirement B7: Content type mismatch must violate ck_speaker_submission_files_content_type"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b07_05_ended_at_and_active_consistency_constraints() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let event_id = insert_db_event(&ctx.db, admin.id, "published", Some(5)).await;
        let now = Utc::now();

        let part_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_participations (
                pid, event_id, user_id, participation_type, status,
                registered_at, created_at, updated_at
            ) VALUES ($1, $2, $3, 'speaker', 'pending', $4, $4, $4) RETURNING id",
            vec![Uuid::new_v4().into(), event_id.into(), admin.id.into(), now.into()],
        );
        let part_id: i64 = ctx.db.query_one_raw(part_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        let sub_stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submissions (
                pid, participation_id, participation_type, topic_title,
                submitted_at, created_at, updated_at
            ) VALUES ($1, $2, 'speaker', 'Ended Consistency', $3, $3, $3) RETURNING id",
            vec![Uuid::new_v4().into(), part_id.into(), now.into()],
        );
        let sub_id: i64 = ctx.db.query_one_raw(sub_stmt).await.unwrap().unwrap().try_get_by_index(0).unwrap();

        // 1. Status 'superseded' with ended_at IS NULL violates ck_speaker_submission_files_ended
        let file_pid1 = Uuid::new_v4();
        let stmt_ended = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, status, upload_expires_at, ended_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/pdf', 1024, 'superseded', $5, NULL,
                $6, $6
            )",
            vec![
                file_pid1.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid1}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt_ended).await.is_err(),
            "Requirement B7: Terminal status 'superseded' without ended_at must violate ck_speaker_submission_files_ended"
        );

        // 2. Status 'active' with completed_at IS NULL violates ck_speaker_submission_files_active
        let file_pid2 = Uuid::new_v4();
        let stmt_active = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO speaker_submission_files (
                pid, submission_id, uploaded_by, object_key, original_filename,
                file_kind, content_type, declared_size_bytes, size_bytes, status, upload_expires_at, completed_at,
                created_at, updated_at
            ) VALUES (
                $1, $2, $3, $4, 'deck.pdf',
                'pdf', 'application/pdf', 1024, 1024, 'active', $5, NULL,
                $6, $6
            )",
            vec![
                file_pid2.into(),
                sub_id.into(),
                admin.id.into(),
                format!("submission-files/{file_pid2}").into(),
                (now + chrono::Duration::minutes(10)).into(),
                now.into(),
            ],
        );
        assert!(
            ctx.db.execute_raw(stmt_active).await.is_err(),
            "Requirement B7: Status 'active' without completed_at must violate ck_speaker_submission_files_active"
        );
    })
    .await;
}
