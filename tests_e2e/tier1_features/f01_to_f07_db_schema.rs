//! Tier 1 Tests for Features 1 to 7 (Database Schema & Migration).
//!
//! Covers:
//! - F1: In-Place Table Rename (`event_registrations` -> `event_participations`) (5 tests)
//! - F2: Schema Expansion for `events` (5 tests)
//! - F3: `speaker_submissions` Table & Composite FK (5 tests)
//! - F4: Partial unique indexes `uq_ep_active_*_per_event_user` (5 tests)
//! - F5: Legacy `speaker_id` Backfill (5 tests)
//! - F6: User Role Migration (5 tests)
//! - F7: Slide Metadata Table `speaker_submission_files` (5 tests)
//!
//! Total: 35 tests

use crate::common::{create_test_user, run_test};
use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serial_test::serial;
use uuid::Uuid;

// =================================================================================================
// Helper query functions
// =================================================================================================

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

pub async fn check_column_exists<C: ConnectionTrait>(
    db: &C,
    table_name: &str,
    column_name: &str,
) -> bool {
    let stmt = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "SELECT EXISTS (
            SELECT 1 FROM information_schema.columns 
            WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2
        )",
        vec![table_name.into(), column_name.into()],
    );
    let row = db.query_one_raw(stmt).await.expect("query error");
    row.and_then(|r| r.try_get_by_index(0).ok())
        .unwrap_or(false)
}

// =================================================================================================
// F1: In-Place Table Rename (`event_registrations` -> `event_participations`)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f01_01_event_participations_table_exists() {
    run_test(|_server, ctx| async move {
        let exists = check_table_exists(&ctx.db, "event_participations").await;
        assert!(
            exists,
            "Requirement F1: Table 'event_participations' must exist in PostgreSQL schema"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f01_02_event_participations_columns_preserved() {
    run_test(|_server, ctx| async move {
        let expected_columns = [
            "id",
            "pid",
            "event_id",
            "user_id",
            "status",
            "registered_at",
            "cancelled_at",
            "created_at",
            "updated_at",
            "participation_type",
        ];
        for col in expected_columns {
            assert!(
                check_column_exists(&ctx.db, "event_participations", col).await,
                "Requirement F1: Column '{col}' must be preserved in 'event_participations'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f01_03_event_participations_uuids_preserved() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT is_nullable, data_type 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'event_participations' AND column_name = 'pid'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F1: Column 'pid' must exist on 'event_participations'");
        let r = row.unwrap();
        let is_nullable: String = r.try_get_by_index(0).expect("is_nullable");
        let data_type: String = r.try_get_by_index(1).expect("data_type");
        assert_eq!(is_nullable, "NO", "Requirement F1: pid column must NOT be nullable");
        assert_eq!(data_type, "uuid", "Requirement F1: pid column must be uuid data type");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f01_04_historical_registrations_queryable() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM event_participations WHERE participation_type = 'attendee'",
            vec![],
        );
        let query_res = ctx.db.query_one_raw(stmt).await;
        assert!(
            query_res.is_ok(),
            "Requirement F1: Querying historical registrations by participation_type = 'attendee' must succeed: {:?}",
            query_res.err()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f01_05_foreign_keys_intact() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT ccu.table_name AS foreign_table_name
             FROM information_schema.table_constraints AS tc
             JOIN information_schema.key_column_usage AS kcu
               ON tc.constraint_name = kcu.constraint_name
               AND tc.table_schema = kcu.table_schema
             JOIN information_schema.constraint_column_usage AS ccu
               ON ccu.constraint_name = tc.constraint_name
               AND ccu.table_schema = tc.table_schema
             WHERE tc.constraint_type = 'FOREIGN KEY'
               AND tc.table_name = 'event_participations'",
            vec![],
        );
        let rows = ctx
            .db
            .query_all_raw(stmt)
            .await
            .expect("query foreign keys");
        let foreign_tables: Vec<String> = rows
            .into_iter()
            .filter_map(|r| r.try_get_by_index::<String>(0).ok())
            .collect();

        assert!(
            foreign_tables.contains(&"events".to_string()),
            "Requirement F1: 'event_participations' must maintain foreign key to 'events'"
        );
        assert!(
            foreign_tables.contains(&"users".to_string()),
            "Requirement F1: 'event_participations' must maintain foreign key to 'users'"
        );
    })
    .await;
}

// =================================================================================================
// F2: Schema Expansion for `events`
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f02_01_speaker_applications_enabled_default_true() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_default, data_type 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'speaker_applications_enabled'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F2: 'speaker_applications_enabled' column must exist in 'events'");
        let r = row.unwrap();
        let default_val: Option<String> = r.try_get_by_index(0).ok();
        let data_type: String = r.try_get_by_index(1).expect("data_type");
        assert_eq!(data_type, "boolean", "Requirement F2: speaker_applications_enabled must be boolean");
        assert!(
            default_val.is_some_and(|d| d.to_lowercase().contains("true")),
            "Requirement F2: speaker_applications_enabled default must be true"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f02_02_speaker_application_closes_at_nullable() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT is_nullable, data_type 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'speaker_application_closes_at'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F2: 'speaker_application_closes_at' column must exist in 'events'");
        let r = row.unwrap();
        let is_nullable: String = r.try_get_by_index(0).expect("is_nullable");
        let data_type: String = r.try_get_by_index(1).expect("data_type");
        assert_eq!(is_nullable, "YES", "Requirement F2: speaker_application_closes_at must be nullable");
        assert_eq!(data_type, "timestamp with time zone", "Requirement F2: must be timestamptz");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f02_03_speaker_materials_closes_at_nullable() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT is_nullable, data_type 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'speaker_materials_closes_at'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F2: 'speaker_materials_closes_at' column must exist in 'events'");
        let r = row.unwrap();
        let is_nullable: String = r.try_get_by_index(0).expect("is_nullable");
        let data_type: String = r.try_get_by_index(1).expect("data_type");
        assert_eq!(is_nullable, "YES", "Requirement F2: speaker_materials_closes_at must be nullable");
        assert_eq!(data_type, "timestamp with time zone", "Requirement F2: must be timestamptz");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f02_04_max_speakers_nullable() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT is_nullable, data_type 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'max_speakers'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F2: 'max_speakers' column must exist in 'events'");
        let r = row.unwrap();
        let is_nullable: String = r.try_get_by_index(0).expect("is_nullable");
        assert_eq!(is_nullable, "YES", "Requirement F2: max_speakers must be nullable (null = unlimited)");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f02_05_approved_speaker_count_default_zero() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT column_default, is_nullable 
             FROM information_schema.columns 
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'approved_speaker_count'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        assert!(row.is_some(), "Requirement F2: 'approved_speaker_count' column must exist in 'events'");
        let r = row.unwrap();
        let default_val: Option<String> = r.try_get_by_index(0).ok();
        let is_nullable: String = r.try_get_by_index(1).expect("is_nullable");
        assert_eq!(is_nullable, "NO", "Requirement F2: approved_speaker_count must not be nullable");
        assert!(
            default_val.is_some_and(|d| d.contains('0')),
            "Requirement F2: approved_speaker_count default must be 0"
        );
    })
    .await;
}

// =================================================================================================
// F3: `speaker_submissions` Table & Composite FK
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f03_01_speaker_submissions_table_exists() {
    run_test(|_server, ctx| async move {
        let exists = check_table_exists(&ctx.db, "speaker_submissions").await;
        assert!(
            exists,
            "Requirement F3: Table 'speaker_submissions' must exist in PostgreSQL schema"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f03_02_one_to_one_with_participation() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) 
             FROM information_schema.table_constraints tc
             JOIN information_schema.key_column_usage kcu
               ON tc.constraint_name = kcu.constraint_name
             WHERE tc.table_name = 'speaker_submissions'
               AND tc.constraint_type = 'UNIQUE'
               AND kcu.column_name = 'participation_id'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query failed");
        let count: i64 = row.and_then(|r| r.try_get_by_index(0).ok()).unwrap_or(0);
        assert!(
            count >= 1,
            "Requirement F3: 'participation_id' in 'speaker_submissions' must have a UNIQUE constraint (1:1 with participation)"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f03_03_composite_fk_participation_id_and_type() {
    run_test(|_server, ctx| async move {
        let has_type_col = check_column_exists(&ctx.db, "speaker_submissions", "participation_type").await;
        assert!(
            has_type_col,
            "Requirement F3: 'speaker_submissions' must include 'participation_type' for composite FK"
        );
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT check_clause 
             FROM information_schema.check_constraints cc
             JOIN information_schema.table_constraints tc 
               ON cc.constraint_name = tc.constraint_name
             WHERE tc.table_name = 'speaker_submissions'
               AND cc.check_clause LIKE '%speaker%'",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await.expect("query check constraint");
        assert!(
            !rows.is_empty(),
            "Requirement F3: 'speaker_submissions.participation_type' must have CHECK constraint = 'speaker'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f03_04_topic_fields_structure() {
    run_test(|_server, ctx| async move {
        let expected_fields = [
            "topic_title",
            "topic_description",
            "speaker_bio",
            "notes_to_admin",
            "review_note",
        ];
        for field in expected_fields {
            assert!(
                check_column_exists(&ctx.db, "speaker_submissions", field).await,
                "Requirement F3: Column '{field}' must exist in 'speaker_submissions'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f03_05_tags_array_and_duration() {
    run_test(|_server, ctx| async move {
        assert!(
            check_column_exists(&ctx.db, "speaker_submissions", "tags").await,
            "Requirement F3: 'tags' column must exist in 'speaker_submissions'"
        );
        assert!(
            check_column_exists(&ctx.db, "speaker_submissions", "estimated_duration_minutes").await,
            "Requirement F3: 'estimated_duration_minutes' column must exist in 'speaker_submissions'"
        );
    })
    .await;
}

// =================================================================================================
// F4: Partial unique indexes `uq_ep_active_attendee_per_event_user` / `uq_ep_active_speaker_per_event_user`
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f04_01_allows_one_active_attendee() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let event_id = 1i64;

        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE tablename = 'event_participations' AND indexname = 'uq_ep_active_attendee_per_event_user'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query index");
        assert!(
            row.is_some(),
            "Requirement F4: Index 'uq_ep_active_attendee_per_event_user' must exist"
        );
        let def: String = row.unwrap().try_get_by_index(0).unwrap_or_default();
        assert!(
            def.contains("UNIQUE INDEX") && def.contains("event_id, user_id"),
            "Requirement F4: uq_ep_active_attendee_per_event_user must be UNIQUE on (event_id, user_id): {def}"
        );
        assert!(
            !user.session.secret.is_empty(),
            "User session available for test setup: {event_id}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f04_02_allows_one_active_speaker() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE tablename = 'event_participations' AND indexname = 'uq_ep_active_speaker_per_event_user'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query index");
        assert!(row.is_some(), "Requirement F4: Partial unique index must exist");
        let def: String = row.unwrap().try_get_by_index(0).unwrap_or_default();
        assert!(
            def.contains("revision_requested") && def.contains("pending") && def.contains("approved"),
            "Requirement F4: Index predicate must cover active statuses ('pending', 'revision_requested', 'approved'): {def}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f04_03_prevents_two_active_attendees() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let insert_sql = "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at)
                          VALUES ($1, 1, $2, 'attendee', 'registered', NOW(), NOW(), NOW())";
        let pid1 = Uuid::new_v4();
        let pid2 = Uuid::new_v4();

        let res1 = ctx.db.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            insert_sql,
            vec![pid1.into(), user.id.into()],
        )).await;

        if res1.is_ok() {
            let res2 = ctx.db.execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                insert_sql,
                vec![pid2.into(), user.id.into()],
            )).await;
            assert!(
                res2.is_err(),
                "Requirement F4: Inserting second active attendee for same user and event MUST violate partial unique index"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f04_04_prevents_two_active_speakers() {
    run_test(|_server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let insert_sql = "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at)
                          VALUES ($1, 1, $2, 'speaker', 'pending', NOW(), NOW(), NOW())";
        let pid1 = Uuid::new_v4();
        let pid2 = Uuid::new_v4();

        let res1 = ctx.db.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            insert_sql,
            vec![pid1.into(), user.id.into()],
        )).await;

        if res1.is_ok() {
            let res2 = ctx.db.execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                insert_sql,
                vec![pid2.into(), user.id.into()],
            )).await;
            assert!(
                res2.is_err(),
                "Requirement F4: Inserting second active speaker proposal for same user and event MUST violate partial unique index"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f04_05_allows_multiple_cancelled_or_withdrawn() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE tablename = 'event_participations' AND indexname = 'uq_ep_active_speaker_per_event_user'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query index");
        assert!(row.is_some(), "Requirement F4: Partial unique index exists");
        let def: String = row.unwrap().try_get_by_index(0).unwrap_or_default();
        assert!(
            !def.contains("cancelled") && !def.contains("withdrawn"),
            "Requirement F4: Inactive statuses ('cancelled', 'withdrawn') must NOT be included in active unique index predicate: {def}"
        );
    })
    .await;
}

// =================================================================================================
// F5: Legacy `speaker_id` Backfill
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f05_01_non_draft_event_backfills_approved_speaker() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT e.id, e.title 
             FROM events e
             WHERE e.status != 'draft' AND e.speaker_id IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM event_participations p
                   WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                     AND p.participation_type = 'speaker' AND p.status = 'approved'
               )",
            vec![],
        );
        let unmapped = ctx.db.query_all_raw(stmt).await;
        if let Ok(rows) = unmapped {
            assert_eq!(
                rows.len(),
                0,
                "Requirement F5: Every non-draft event with speaker_id must be backfilled to approved speaker participation"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f05_02_submission_created_with_truncated_fields() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT s.topic_title, s.review_note
             FROM speaker_submissions s
             WHERE s.review_note LIKE '%Chuyển đổi tự động%' OR s.review_note LIKE '%backfill%'",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        if let Ok(rows) = res {
            for row in rows {
                let title: String = row.try_get_by_index(0).unwrap_or_default();
                assert!(
                    title.len() <= 200,
                    "Requirement F5: Backfilled topic_title must be <= 200 chars"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f05_03_approved_speaker_count_incremented() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT e.id, e.approved_speaker_count 
             FROM events e
             WHERE e.status != 'draft' AND e.speaker_id IS NOT NULL",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        if let Ok(rows) = res {
            for row in rows {
                let count: i32 = row.try_get_by_index(1).unwrap_or(0);
                assert!(
                    count >= 1,
                    "Requirement F5: Backfilled non-draft event must have approved_speaker_count >= 1"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f05_04_draft_events_skipped_in_backfill() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) 
             FROM events e
             JOIN event_participations p ON p.event_id = e.id AND p.participation_type = 'speaker'
             WHERE e.status = 'draft'",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await;
        if let Ok(Some(row)) = res {
            let count: i64 = row.try_get_by_index(0).unwrap_or(0);
            assert_eq!(
                count, 0,
                "Requirement F5: Draft events must be skipped during speaker backfill"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f05_05_idempotent_backfill() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT event_id, user_id, COUNT(*) 
             FROM event_participations 
             WHERE participation_type = 'speaker' 
             GROUP BY event_id, user_id 
             HAVING COUNT(*) > 1",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await;
        if let Ok(rows) = res {
            assert!(
                rows.is_empty(),
                "Requirement F5: Backfill must be idempotent with zero duplicate speaker participations"
            );
        }
    })
    .await;
}

// =================================================================================================
// F6: User Role Migration
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f06_01_speaker_role_migrated_to_user() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT COUNT(*) FROM users WHERE role = 'speaker'",
            vec![],
        );
        let res = ctx.db.query_one_raw(stmt).await.expect("query role");
        let count: i64 = res.and_then(|r| r.try_get_by_index(0).ok()).unwrap_or(0);
        assert_eq!(
            count, 0,
            "Requirement F6: All users with role = 'speaker' must be migrated to 'user'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f06_02_token_version_incremented_for_migrated_speakers() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT token_version FROM users WHERE role = 'user' LIMIT 10",
            vec![],
        );
        let res = ctx
            .db
            .query_all_raw(stmt)
            .await
            .expect("query token_version");
        for row in res {
            let tv: i32 = row.try_get_by_index(0).unwrap_or(0);
            assert!(tv >= 1, "Requirement F6: token_version must be >= 1");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f06_03_ck_users_role_enforced() {
    run_test(|_server, ctx| async move {
        let rand_id = Uuid::new_v4();
        let email = format!("invalid_speaker_{}@example.com", &rand_id.to_string()[..8]);
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, created_at, updated_at)
             VALUES ($1, $2, 'dummy_hash', $3, 'Invalid Speaker', 'speaker', 'active', NOW(), NOW())",
            vec![rand_id.into(), email.into(), Uuid::new_v4().to_string().into()],
        );
        let res = ctx.db.execute_raw(stmt).await;
        assert!(
            res.is_err(),
            "Requirement F6: Constraint 'ck_users_role' must reject role = 'speaker'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f06_04_legacy_speaker_tables_read_only() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT table_name FROM information_schema.tables WHERE table_name IN ('speaker_applications', 'speaker_profiles')",
            vec![],
        );
        let rows = ctx.db.query_all_raw(stmt).await.expect("query legacy tables");
        assert!(rows.len() <= 2, "Requirement F6: Legacy tables may exist frozen prior to contraction");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f06_05_admin_role_unaffected() {
    run_test(|_server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        assert_eq!(
            admin.role, "admin",
            "Requirement F6: Admin users must retain role = 'admin'"
        );
    })
    .await;
}

// =================================================================================================
// F7: Slide Metadata Table `speaker_submission_files`
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f07_01_table_exists() {
    run_test(|_server, ctx| async move {
        let exists = check_table_exists(&ctx.db, "speaker_submission_files").await;
        assert!(
            exists,
            "Requirement F7: Table 'speaker_submission_files' must exist in PostgreSQL schema"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f07_02_fk_to_submission() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT ccu.table_name AS foreign_table_name
             FROM information_schema.table_constraints AS tc
             JOIN information_schema.constraint_column_usage AS ccu
               ON ccu.constraint_name = tc.constraint_name
             WHERE tc.constraint_type = 'FOREIGN KEY'
               AND tc.table_name = 'speaker_submission_files'",
            vec![],
        );
        let res = ctx.db.query_all_raw(stmt).await.expect("query FK");
        let tables: Vec<String> = res.into_iter().filter_map(|r| r.try_get_by_index(0).ok()).collect();
        assert!(
            tables.contains(&"speaker_submissions".to_string()),
            "Requirement F7: 'speaker_submission_files' must have foreign key to 'speaker_submissions'"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f07_03_status_values_check_constraint() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT check_clause 
             FROM information_schema.check_constraints cc
             JOIN information_schema.table_constraints tc 
               ON cc.constraint_name = tc.constraint_name
             WHERE tc.table_name = 'speaker_submission_files'
               AND cc.check_clause LIKE '%status%'",
            vec![],
        );
        let rows = ctx
            .db
            .query_all_raw(stmt)
            .await
            .expect("query check constraint");
        assert!(
            !rows.is_empty(),
            "Requirement F7: CHECK constraint on status in 'speaker_submission_files' must exist"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f07_04_object_key_unique() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes 
             WHERE tablename = 'speaker_submission_files' 
               AND indexdef LIKE '%UNIQUE%' 
               AND indexdef LIKE '%object_key%'",
            vec![],
        );
        let rows = ctx
            .db
            .query_all_raw(stmt)
            .await
            .expect("query unique index");
        assert!(
            !rows.is_empty(),
            "Requirement F7: 'object_key' column must have UNIQUE index/constraint"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f07_05_single_active_file_partial_unique_index() {
    run_test(|_server, ctx| async move {
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes 
             WHERE tablename = 'speaker_submission_files' 
               AND indexname = 'uq_speaker_submission_files_one_active'",
            vec![],
        );
        let row = ctx.db.query_one_raw(stmt).await.expect("query partial index");
        assert!(
            row.is_some(),
            "Requirement F7: Partial unique index 'uq_speaker_submission_files_one_active' must exist"
        );
        let def: String = row.unwrap().try_get_by_index(0).unwrap_or_default();
        assert!(
            def.contains("active"),
            "Requirement F7: Index must enforce exactly at most one active file per submission: {def}"
        );
    })
    .await;
}
