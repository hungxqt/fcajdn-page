use std::{fs, net::SocketAddr, time::Instant};

use event_platform::{
    app::App,
    models::{attendee_applications, email_ownership_policies},
};
use loco_rs::{app::Hooks, auth::jwt::JWT, boot::run_task, task, TestServer};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::{Map, Value};
use serial_test::serial;

use crate::migration::harness::migrate_to_pre_curated;
use crate::migration::harness::{
    boot_for_db, create_fresh_db, query_all, query_one, query_scalar_bool, query_scalar_i64,
    query_scalar_string, replace_db_in_url, repo_path, seed_v12_fixture,
    with_isolated_migration_db, DbCleanupGuard, MIGRATION_PARITY_DB,
};

fn tv_claims(tv: i32) -> Map<String, Value> {
    let mut claims = Map::new();
    claims.insert("tv".to_string(), serde_json::json!(tv));
    claims
}

fn split_sql_statements(sql: &str) -> Vec<String> {
    let without_comments: String = sql
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("--") && !trimmed.starts_with('\\')
        })
        .collect::<Vec<_>>()
        .join("\n");
    without_comments
        .split(';')
        .map(str::trim)
        .filter(|stmt| !stmt.is_empty())
        .map(ToString::to_string)
        .collect()
}

#[tokio::test]
#[serial]
async fn tc_mig_01_m1_rename_preserves_registrations_and_constraints() {
    with_isolated_migration_db(|db, db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;

        let before_count =
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_registrations").await;
        assert_eq!(before_count, 5);

        let before_checksum = query_scalar_string(
            &db,
            "SELECT md5(string_agg(id::text || ':' || pid::text || ':' || event_id::text || ':' || \
             user_id::text || ':' || status || ':' || registered_at::text || ':' || \
             COALESCE(cancelled_at::text, '') || ':' || created_at::text, ',' ORDER BY id)) \
             FROM event_registrations",
        )
        .await;
        let max_old_id =
            query_scalar_i64(&db, "SELECT COALESCE(MAX(id), 0)::bigint FROM event_registrations")
                .await;
        let before_event_counts: Vec<(i64, i32)> = query_all(
            &db,
            "SELECT id, registered_count FROM events ORDER BY id",
        )
        .await
        .into_iter()
        .map(|r| (r.try_get("", "id").unwrap(), r.try_get("", "registered_count").unwrap()))
        .collect();

        // Apply M1 (`m20261301_000001_event_participations`).
        Migrator::up(&db, Some(1)).await.expect("M1 migration succeeds");

        // Old `event_registrations` table must not exist.
        assert!(!query_scalar_bool(
            &db,
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
             WHERE table_schema = current_schema() AND table_name = 'event_registrations')"
        )
        .await);

        // `event_participations` preserves count, checksum, `participation_type = 'attendee'`, and event counters.
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_participations").await,
            before_count
        );
        let after_checksum = query_scalar_string(
            &db,
            "SELECT md5(string_agg(id::text || ':' || pid::text || ':' || event_id::text || ':' || \
             user_id::text || ':' || status || ':' || registered_at::text || ':' || \
             COALESCE(cancelled_at::text, '') || ':' || created_at::text, ',' ORDER BY id)) \
             FROM event_participations",
        )
        .await;
        assert_eq!(after_checksum, before_checksum);
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM event_participations WHERE participation_type <> 'attendee'"
            )
            .await,
            0
        );

        let after_event_counts: Vec<(i64, i32)> = query_all(
            &db,
            "SELECT id, registered_count FROM events ORDER BY id",
        )
        .await
        .into_iter()
        .map(|r| (r.try_get("", "id").unwrap(), r.try_get("", "registered_count").unwrap()))
        .collect();
        assert_eq!(after_event_counts, before_event_counts);

        // Run `check_registration_counters` task against migrated DB.
        let boot = boot_for_db(&db_url).await;
        run_task::<App>(
            &boot.app_context,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("check_registration_counters succeeds after M1");

        // Sequence continues past `max_old_id`.
        let next_id = query_scalar_i64(
            &db,
            "INSERT INTO event_participations \
             (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), 1, 9, 'attendee', 'registered', now(), now(), now()) \
             RETURNING id",
        )
        .await;
        assert!(
            next_id > max_old_id,
            "expected new id ({next_id}) > old max ({max_old_id})"
        );
        db.execute_unprepared(&format!("DELETE FROM event_participations WHERE id = {next_id}"))
            .await
            .unwrap();

        // Required constraints & indexes exist; legacy ones are gone.
        for name in [
            "uq_event_participations_pid",
            "ck_event_participations_type",
            "ck_event_participations_status",
            "ck_event_participations_cancel",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_constraint c \
                         JOIN pg_class t ON t.oid = c.conrelid \
                         WHERE t.relname = 'event_participations' AND c.conname = '{name}')"
                    ),
                )
                .await,
                "missing constraint {name}"
            );
        }
        for idx in [
            "uq_event_participations_active",
            "ix_event_participations_event_type_status",
            "ix_event_participations_user_registered",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes \
                         WHERE schemaname = current_schema() \
                           AND tablename = 'event_participations' AND indexname = '{idx}')"
                    ),
                )
                .await,
                "missing index {idx}"
            );
        }
        for dropped in ["uq_event_registrations_event_user", "ix_event_registrations_event_status"] {
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes \
                         WHERE schemaname = current_schema() AND indexname = '{dropped}')"
                    ),
                )
                .await,
                "legacy index `{dropped}` should be gone"
            );
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = '{dropped}')"
                    ),
                )
                .await,
                "legacy constraint `{dropped}` should be gone"
            );
        }
        assert!(!query_scalar_bool(
            &db,
            "SELECT EXISTS (SELECT 1 FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             WHERE t.relname = 'events' AND c.conname = 'ck_events_speaker_required')"
        )
        .await);

        // `events` has the 5 new v1.3 columns with expected defaults; `speaker_submissions` exists and is empty.
        for col in [
            "speaker_applications_enabled",
            "speaker_application_closes_at",
            "speaker_materials_closes_at",
            "max_speakers",
            "approved_speaker_count",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                         WHERE table_schema = current_schema() \
                           AND table_name = 'events' AND column_name = '{col}')"
                    ),
                )
                .await,
                "missing events column `{col}`"
            );
        }
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM events \
                 WHERE speaker_applications_enabled = true AND approved_speaker_count = 0"
            )
            .await,
            5
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM speaker_submissions").await,
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_02_m2_backfill_collision_and_non_replay() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        // Apply M1 and M2 sequentially.
        Migrator::up(&db, Some(1)).await.expect("M1 succeeds");
        Migrator::up(&db, Some(1)).await.expect("M2 succeeds");

        // E1 (published, speaker_sa id=2 with profile): backfilled into speaker participation + submission.
        let e1 = query_one(
            &db,
            "SELECT approved_speaker_count, registered_count, speaker_id, published_at FROM events WHERE id = 1",
        )
        .await;
        assert_eq!(e1.try_get::<i32>("", "approved_speaker_count").unwrap(), 1);
        assert_eq!(e1.try_get::<i32>("", "registered_count").unwrap(), 1);
        assert_eq!(e1.try_get::<Option<i64>>("", "speaker_id").unwrap(), Some(2));

        let e1_sub = query_one(
            &db,
            "SELECT p.status, p.participation_type, p.registered_at = e.published_at AS ts_match, \
                    s.topic_title, s.speaker_bio, s.reviewed_by, s.reviewed_at IS NOT NULL AS has_rev_at, \
                    s.review_note \
             FROM event_participations p \
             JOIN events e ON e.id = p.event_id \
             JOIN speaker_submissions s ON s.participation_id = p.id \
             WHERE p.event_id = 1 AND p.user_id = 2 AND p.participation_type = 'speaker'",
        )
        .await;
        assert_eq!(e1_sub.try_get::<String>("", "status").unwrap(), "approved");
        assert!(e1_sub.try_get::<bool>("", "ts_match").unwrap());
        assert_eq!(e1_sub.try_get::<String>("", "topic_title").unwrap(), "Published Event E1");
        assert_eq!(
            e1_sub.try_get::<Option<String>>("", "speaker_bio").unwrap().as_deref(),
            Some("Speaker SA profile biography for M2 backfill.")
        );
        assert_eq!(e1_sub.try_get::<Option<i64>>("", "reviewed_by").unwrap(), None);
        assert!(e1_sub.try_get::<bool>("", "has_rev_at").unwrap());
        assert!(!e1_sub.try_get::<Option<String>>("", "review_note").unwrap().unwrap_or_default().trim().is_empty());

        // E2 (completed, speaker_sb id=3 WITHOUT profile): backfilled with NULL speaker_bio.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT approved_speaker_count::bigint FROM events WHERE id = 2"
            )
            .await,
            1
        );
        let e2_bio = query_one(
            &db,
            "SELECT s.speaker_bio FROM speaker_submissions s \
             JOIN event_participations p ON p.id = s.participation_id \
             WHERE p.event_id = 2 AND p.user_id = 3",
        )
        .await
        .try_get::<Option<String>>("", "speaker_bio")
        .unwrap();
        assert_eq!(e2_bio, None);

        // E3 (published, speaker_sd id=5 already registered as attendee): collision skipped cleanly!
        let e3 = query_one(
            &db,
            "SELECT approved_speaker_count, registered_count FROM events WHERE id = 3",
        )
        .await;
        assert_eq!(e3.try_get::<i32>("", "approved_speaker_count").unwrap(), 0);
        assert_eq!(e3.try_get::<i32>("", "registered_count").unwrap(), 2);
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM event_participations WHERE event_id = 3 AND participation_type = 'speaker'"
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT status FROM event_participations WHERE event_id = 3 AND user_id = 5 AND participation_type = 'attendee'"
            )
            .await,
            "registered"
        );

        // E4 (draft with speaker_id = 2): draft skipped cleanly!
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM event_participations WHERE event_id = 4 AND participation_type = 'speaker'"
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT approved_speaker_count::bigint FROM events WHERE id = 4"
            )
            .await,
            0
        );

        // M5 precheck reconciliation invariant: every non-draft event with `speaker_id` has either
        // a `speaker` participation or an `attendee` `registered` participation for `speaker_id`.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM events e \
                 WHERE e.speaker_id IS NOT NULL AND e.status <> 'draft' \
                   AND NOT EXISTS (SELECT 1 FROM event_participations p WHERE p.event_id = e.id AND p.participation_type = 'speaker') \
                   AND NOT EXISTS (SELECT 1 FROM event_participations p WHERE p.event_id = e.id AND p.user_id = e.speaker_id AND p.participation_type = 'attendee' AND p.status = 'registered')"
            )
            .await,
            0
        );

        // Forward-only non-replay invariant (`seaql_migrations`):
        // Simulate speaker withdrawal + re-approval of speaker SC on E1 (`max_speakers = 1`),
        // then ensure M2 is recorded in `seaql_migrations` and subsequent `Migrator::up` never replays M2.
        assert!(query_scalar_bool(
            &db,
            "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = 'm20261302_000001_backfill_speakers')"
        )
        .await);
        db.execute_unprepared(
            "UPDATE events SET max_speakers = 1 WHERE id = 1; \
             UPDATE event_participations SET status = 'withdrawn', cancelled_at = now() \
               WHERE event_id = 1 AND user_id = 2 AND participation_type = 'speaker'; \
             INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
               VALUES (gen_random_uuid(), 1, 4, 'speaker', 'approved', now(), now(), now());",
        )
        .await
        .unwrap();

        migrate_to_pre_curated(&db).await.expect("remaining M3..M6 migrations succeed");
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM event_participations \
                 WHERE event_id = 1 AND participation_type = 'speaker' AND status = 'approved'"
            )
            .await,
            1,
            "M2 must not replay and create a duplicate approved speaker"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_03_m3_roles_token_version_and_jwt_revocation() {
    with_isolated_migration_db(|db, db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        // Apply M1 and M2.
        Migrator::up(&db, Some(2)).await.expect("M1..M2 succeed");

        let sa_pid = query_scalar_string(&db, "SELECT pid::text FROM users WHERE id = 2").await;
        let aa_pid = query_scalar_string(&db, "SELECT pid::text FROM users WHERE id = 8").await;

        let boot_pre = boot_for_db(&db_url).await;
        let jwt_secret = boot_pre
            .app_context
            .config
            .get_jwt_config()
            .unwrap()
            .secret
            .clone();
        drop(boot_pre);

        // Mint tokens BEFORE M3 (`speaker_sa` has tv=1, `attendee_a` has tv=4).
        let sa_pre_m3_token = JWT::new(&jwt_secret)
            .generate_token(86_400, sa_pid.clone(), tv_claims(1))
            .unwrap();
        let aa_pre_m3_token = JWT::new(&jwt_secret)
            .generate_token(86_400, aa_pid.clone(), tv_claims(4))
            .unwrap();

        // Apply M3 (`m20261303_000001_transition_user_roles`).
        Migrator::up(&db, Some(1)).await.expect("M3 succeeds");

        // All legacy `speaker` users now have role='user' and `token_version = old + 1`.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM users WHERE role NOT IN ('user', 'admin')"
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 2").await,
            2
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 3").await,
            6
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 5").await,
            2
        );
        // `admin` and `user` (including v1.2 speaker applicants stored with role='user') kept their exact `token_version` and role.
        assert_eq!(
            query_scalar_string(&db, "SELECT role FROM users WHERE id = 1").await,
            "admin"
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 1").await,
            2
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 6").await,
            3
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT token_version::bigint FROM users WHERE id = 8").await,
            4
        );

        // Legacy tables remain untouched (frozen).
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM speaker_applications").await,
            6
        );
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM speaker_profiles").await,
            3
        );

        // Apply every remaining migration (the app now needs the curated columns on `users`;
        // the wipe keeps users, which is all this part of the test uses).
        std::env::set_var("EVENT_DATA_WIPE_CONFIRM", "yes");
        let applied = Migrator::up(&db, None).await;
        std::env::remove_var("EVENT_DATA_WIPE_CONFIRM");
        applied.expect("remaining migrations succeed");

        let boot = boot_for_db(&db_url).await;
        let routes = boot.router.expect("router present");
        let server = TestServer::new(routes.into_make_service_with_connect_info::<SocketAddr>())
            .expect("create TestServer");

        // Pre-M3 token of former `speaker` MUST now fail with 401 unauthorized.
        let stale_resp = server
            .get("/api/v1/me")
            .authorization_bearer(&sa_pre_m3_token)
            .await;
        assert_eq!(stale_resp.status_code(), 401, "{}", stale_resp.text());

        // Fresh token with post-M3 `token_version` succeeds and exposes `role = "user"`.
        let sa_post_m3_token = JWT::new(&jwt_secret)
            .generate_token(86_400, sa_pid, tv_claims(2))
            .unwrap();
        let fresh_resp = server
            .get("/api/v1/me")
            .authorization_bearer(&sa_post_m3_token)
            .await;
        assert_eq!(fresh_resp.status_code(), 200, "{}", fresh_resp.text());
        let fresh_body: Value = serde_json::from_str(&fresh_resp.text()).unwrap();
        assert_eq!(fresh_body["role"], "user");

        // Unchanged `user` account's pre-M3 token remains valid (`200`).
        let attendee_resp = server
            .get("/api/v1/me")
            .authorization_bearer(&aa_pre_m3_token)
            .await;
        assert_eq!(attendee_resp.status_code(), 200, "{}", attendee_resp.text());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_04_m4_speaker_submission_files_and_m6_index() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        Migrator::up(&db, Some(3)).await.expect("M1..M3 succeed");
        Migrator::up(&db, Some(1)).await.expect("M4 succeeds");

        for con in [
            "uq_speaker_submission_files_pid",
            "uq_speaker_submission_files_object_key",
            "ck_speaker_submission_files_kind",
            "ck_speaker_submission_files_content_type",
            "ck_speaker_submission_files_status",
            "ck_speaker_submission_files_sizes",
            "ck_speaker_submission_files_active",
            "ck_speaker_submission_files_ended",
            "ck_speaker_submission_files_rejection",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_constraint c \
                         JOIN pg_class t ON t.oid = c.conrelid \
                         WHERE t.relname = 'speaker_submission_files' AND c.conname = '{con}')"
                    ),
                )
                .await,
                "missing constraint {con}"
            );
        }

        for idx in [
            "uq_speaker_submission_files_one_active",
            "uq_speaker_submission_files_one_pending",
            "ix_speaker_submission_files_pending_expiry",
            "ix_speaker_submission_files_submission_created",
            "ix_speaker_submission_files_cleanup",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM pg_indexes \
                         WHERE schemaname = current_schema() \
                           AND tablename = 'speaker_submission_files' AND indexname = '{idx}')"
                    ),
                )
                .await,
                "missing index {idx}"
            );
        }

        // Enforce active slot partial unique index and check constraints.
        let sub_id = query_scalar_i64(
            &db,
            "SELECT s.id FROM speaker_submissions s \
             JOIN event_participations p ON p.id = s.participation_id \
             WHERE p.event_id = 1 AND p.user_id = 2",
        )
        .await;
        let pid1 = "50000000-0000-4000-8000-000000000001";
        let pid2 = "50000000-0000-4000-8000-000000000002";
        db.execute_unprepared(&format!(
            "INSERT INTO speaker_submission_files \
             (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, \
              declared_size_bytes, size_bytes, status, upload_expires_at, completed_at) \
             VALUES ('{pid1}', {sub_id}, 2, 'submission-files/{pid1}', 'slides.pdf', 'pdf', 'application/pdf', \
                     1024, 1024, 'active', now() + interval '1 hour', now())"
        ))
        .await
        .unwrap();

        let dup_active = db
            .execute_unprepared(&format!(
                "INSERT INTO speaker_submission_files \
                 (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, \
                  declared_size_bytes, size_bytes, status, upload_expires_at, completed_at) \
                 VALUES ('{pid2}', {sub_id}, 2, 'submission-files/{pid2}', 'slides2.pdf', 'pdf', 'application/pdf', \
                         1024, 1024, 'active', now() + interval '1 hour', now())"
            ))
            .await;
        assert!(dup_active.is_err(), "uq_speaker_submission_files_one_active must block second active file in same submission");

        // Apply M5 and M6 (`m20261306_000001_add_participation_user_event_index`).
        migrate_to_pre_curated(&db).await.expect("M5..M6 succeed");
        let idx_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes \
             WHERE schemaname = current_schema() \
               AND tablename = 'event_participations' \
               AND indexname = 'ix_event_participations_user_event'",
        )
        .await;
        assert!(
            idx_def.contains("(user_id, event_id, participation_type)"),
            "unexpected M6 index definition: {idx_def}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_05_m5_precheck_and_non_destructive_state() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        Migrator::up(&db, Some(4)).await.expect("M1..M4 succeed");

        // Record immutable M5 manifest checksum SQL (§19.3.4) before status mutations.
        let manifest_sql = "SELECT count(*)::bigint || ':' || COALESCE(md5(string_agg(\
            id::text || ':' || pid::text || ':' || speaker_id::text, ',' ORDER BY id)), md5('')) \
            FROM events WHERE speaker_id IS NOT NULL";
        let manifest_before = query_scalar_string(&db, manifest_sql).await;

        // Mutable status mutation on an assigned event MUST NOT change immutable manifest checksum.
        db.execute_unprepared(
            "UPDATE events SET status = 'published', published_at = now() WHERE id = 4",
        )
        .await
        .unwrap();
        let manifest_after_status = query_scalar_string(&db, manifest_sql).await;
        assert_eq!(manifest_after_status, manifest_before);

        // TC-MIG-05 (i): Because E4 is now `published` with `speaker_id = 2` and NO speaker/attendee participation,
        // M5 precheck (`m20261305`) MUST fail closed and keep M5 unapplied!
        let m5_fail = Migrator::up(&db, Some(1)).await;
        assert!(
            m5_fail.is_err(),
            "M5 precheck must fail when a non-draft event has speaker_id without backfill or attendee"
        );
        assert!(!query_scalar_bool(
            &db,
            "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = 'm20261305_000001_contract_legacy_speaker')"
        )
        .await);

        // Resolve E4 cleanly back to `draft` and re-run M5 + M6 -> succeeds!
        db.execute_unprepared(
            "UPDATE events SET status = 'draft', published_at = NULL WHERE id = 4",
        )
        .await
        .unwrap();
        migrate_to_pre_curated(&db).await.expect("M5..M6 succeed once reconciliation passes");

        // Q50 / V50 Non-Destructive Invariant: legacy columns & tables stay physically intact.
        assert!(query_scalar_bool(
            &db,
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name = 'events' AND column_name = 'speaker_id')"
        )
        .await);
        for tbl in ["speaker_applications", "speaker_profiles"] {
            assert!(query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
                     WHERE table_schema = current_schema() AND table_name = '{tbl}')"
                ),
            )
            .await);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_06_fresh_vs_migrated_schema_parity_and_truncate() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        seed_v12_fixture(&db).await;
        migrate_to_pre_curated(&db).await.expect("v1.2 + M1..M6 succeed");

        let mut parity_guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        migrate_to_pre_curated(&parity_db)
            .await
            .expect("fresh empty M0..M6 succeed");

        let cols_sql = "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable AS sig \
                        FROM information_schema.columns \
                        WHERE table_schema = current_schema() \
                        ORDER BY table_name, column_name";
        let idx_sql = "SELECT tablename || '.' || indexname || ':' || indexdef AS sig \
                       FROM pg_indexes WHERE schemaname = current_schema() \
                       ORDER BY tablename, indexname";

        let cols_mig: Vec<String> = query_all(&db, cols_sql)
            .await
            .into_iter()
            .map(|r| r.try_get("", "sig").unwrap())
            .collect();
        let cols_fresh: Vec<String> = query_all(&parity_db, cols_sql)
            .await
            .into_iter()
            .map(|r| r.try_get("", "sig").unwrap())
            .collect();
        assert_eq!(cols_mig, cols_fresh, "column parity mismatch between v1.2->v1.3 and fresh schema");

        let idx_mig: Vec<String> = query_all(&db, idx_sql)
            .await
            .into_iter()
            .map(|r| r.try_get("", "sig").unwrap())
            .collect();
        let idx_fresh: Vec<String> = query_all(&parity_db, idx_sql)
            .await
            .into_iter()
            .map(|r| r.try_get("", "sig").unwrap())
            .collect();
        assert_eq!(idx_mig, idx_fresh, "index parity mismatch between v1.2->v1.3 and fresh schema");

        // Upgrade `parity_db` to head and verify `App::truncate` cleans all domain tables cleanly
        // in child -> parent FK order.
        Migrator::up(&parity_db, None)
            .await
            .expect("fresh parity db upgrades through all head migrations");

        let u_adm = query_scalar_i64(
            &parity_db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'trunc-adm@mig.test', 'x', gen_random_uuid()::text, 'Adm', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let u_att = query_scalar_i64(
            &parity_db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'trunc-att@mig.test', 'x', gen_random_uuid()::text, 'Att', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;
        let ev_id = query_scalar_i64(
            &parity_db,
            &format!(
                "{} RETURNING id",
                crate::support::event_insert_sql(
                    u_adm,
                    &[("status", "'published'"), ("published_at", "now()")],
                )
            ),
        )
        .await;
        let spk_part_id = query_scalar_i64(
            &parity_db,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
                 VALUES (gen_random_uuid(), {ev_id}, {u_adm}, 'speaker', 'approved', now(), now(), now()) \
                 RETURNING id"
            ),
        )
        .await;
        let sub_id = query_scalar_i64(
            &parity_db,
            &format!(
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title) \
                 VALUES (gen_random_uuid(), {spk_part_id}, 'Truncate Talk') \
                 RETURNING id"
            ),
        )
        .await;
        let pid = "60000000-0000-4000-8000-000000000001";
        parity_db
            .execute_unprepared(&format!(
                "INSERT INTO speaker_submission_files \
                 (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, \
                  declared_size_bytes, status, upload_expires_at) \
                 VALUES ('{pid}', {sub_id}, {u_adm}, 'submission-files/{pid}', 'talk.pdf', 'pdf', 'application/pdf', \
                         512, 'pending', now() + interval '1 hour')"
            ))
            .await
            .unwrap();

        let att_part_id = query_scalar_i64(
            &parity_db,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
                 VALUES (gen_random_uuid(), {ev_id}, {u_att}, 'attendee', 'pending', now(), now(), now()) \
                 RETURNING id"
            ),
        )
        .await;
        parity_db
            .execute_unprepared(&format!(
                "INSERT INTO attendee_applications (pid, participation_id, reason) \
                 VALUES (gen_random_uuid(), {att_part_id}, 'Testing truncate FK ordering on attendee_applications')"
            ))
            .await
            .unwrap();

        let parity_url = replace_db_in_url(&admin_url, MIGRATION_PARITY_DB);
        let boot = boot_for_db(&parity_url).await;
        App::truncate(&boot.app_context)
            .await
            .expect("App::truncate cleans all tables including attendee_applications and speaker_submission_files");

        for tbl in [
            "speaker_submission_files",
            "speaker_submissions",
            "attendee_applications",
            "event_participations",
            "email_notifications",
            "outbox_events",
            "notification_preferences",
            "events",
            "speaker_profiles",
            "speaker_applications",
            "users",
        ] {
            assert_eq!(
                query_scalar_i64(&parity_db, &format!("SELECT count(*)::bigint FROM {tbl}")).await,
                0,
                "table `{tbl}` not truncated"
            );
        }

        drop(boot);
        drop(parity_db);
        parity_guard.cleanup_now().await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_07_and_08_monitoring_queries_and_ops_tasks() {
    with_isolated_migration_db(|db, db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        // The monitoring queries target the final schema (curated Phase 2): migrate fully. Phase 1
        // wipes the seeded event domain (accounts are kept), so event-domain baselines start empty.
        std::env::set_var("EVENT_DATA_WIPE_CONFIRM", "yes");
        let migrated = Migrator::up(&db, None).await;
        std::env::remove_var("EVENT_DATA_WIPE_CONFIRM");
        migrated.expect("all migrations succeed");

        let boot = boot_for_db(&db_url).await;
        run_task::<App>(
            &boot.app_context,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("check_registration_counters succeeds");

        run_task::<App>(
            &boot.app_context,
            Some(&"ops_report".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("ops_report succeeds");

        // Every monitoring query in `deploy/monitoring/queries.sql` parses and executes cleanly on PG 17.
        let queries_sql = fs::read_to_string(repo_path("deploy/monitoring/queries.sql"))
            .expect("read deploy/monitoring/queries.sql");
        if queries_sql.contains("loco_queue") {
            db.execute_unprepared("CREATE SCHEMA IF NOT EXISTS loco_queue;")
                .await
                .unwrap();
            let q_url = if db_url.contains('?') {
                format!("{db_url}&options=-c%20search_path%3Dloco_queue")
            } else {
                format!("{db_url}?options=-c%20search_path%3Dloco_queue")
            };
            let qcfg: loco_rs::config::PostgresQueueConfig =
                serde_json::from_value(serde_json::json!({ "uri": q_url })).unwrap();
            let q = loco_rs::bgworker::pg::create_provider(&qcfg)
                .await
                .unwrap();
            q.setup().await.unwrap();
            let _ = q.shutdown();
        }
        let stmts = split_sql_statements(&queries_sql);
        assert_eq!(
            stmts.len(),
            18,
            "expected 18 monitoring queries, found {}",
            stmts.len()
        );
        let tx = db.begin().await.unwrap();
        tx.execute_unprepared("SET LOCAL search_path TO public, loco_queue;")
            .await
            .unwrap();
        let mut results = Vec::with_capacity(stmts.len());
        for (idx, stmt) in stmts.iter().enumerate() {
            let rows = tx
                .query_all_raw(Statement::from_string(DbBackend::Postgres, stmt.clone()))
                .await
                .unwrap_or_else(|e| panic!("monitoring query #{} failed ({e}): {stmt}", idx + 1));
            results.push(rows);
        }
        tx.commit().await.unwrap();

        // Query 16 (curated Phase 2 contraction: no legacy tables or columns) is clean on the migrated DB.
        let q16 = &results[15][0];
        for col in ["legacy_tables_present", "legacy_columns_present"] {
            assert_eq!(q16.try_get::<i64>("", col).unwrap(), 0, "query 16 {col}");
        }

        // Query 17 (v1.9 Wave 1 lifecycle, agenda, reminder & feedback invariants) is clean on the migrated DB.
        let q17 = &results[16][0];
        for col in [
            "cancelled_without_outbox",
            "out_of_bounds_approved_sessions",
            "approved_slide_share_without_active_file",
            "missing_reminder_24h_outbox",
            "invalid_event_feedback_rows",
            "invalid_or_self_rated_session_feedback_rows",
        ] {
            assert_eq!(q17.try_get::<i64>("", col).unwrap(), 0, "query 17 {col}");
        }

        // Query 18 (curated ticket gating) is clean on the migrated DB.
        let q18 = &results[17][0];
        assert_eq!(
            q18.try_get::<i64>("", "premature_tickets_on_unconfirmed_rows")
                .unwrap(),
            0,
            "query 18 premature_tickets_on_unconfirmed_rows"
        );

        // Assert baseline values across all monitoring Queries 1–8 on migrated FX-V12 DB:
        let q1 = &results[0][0];
        assert_eq!(q1.try_get::<i64>("", "outbox_pending").unwrap(), 0);
        assert_eq!(q1.try_get::<i64>("", "outbox_processing").unwrap(), 0);
        assert_eq!(q1.try_get::<i64>("", "outbox_processed").unwrap(), 0);
        assert_eq!(q1.try_get::<i64>("", "outbox_failed").unwrap(), 0);
        assert_eq!(q1.try_get::<i64>("", "oldest_unfinished_age_secs").unwrap(), 0);

        let q2 = &results[1][0];
        assert_eq!(q2.try_get::<i64>("", "email_pending").unwrap(), 0);
        assert_eq!(q2.try_get::<i64>("", "email_sending").unwrap(), 0);
        assert_eq!(q2.try_get::<i64>("", "pending_older_than_1h").unwrap(), 0);
        assert_eq!(q2.try_get::<i64>("", "outcome_unknown_last_1h").unwrap(), 0);

        let q3 = &results[2][0];
        assert_eq!(q3.try_get::<i64>("", "queue_queued").unwrap(), 0);
        assert_eq!(q3.try_get::<i64>("", "queue_processing").unwrap(), 0);
        assert_eq!(q3.try_get::<i64>("", "queue_completed").unwrap(), 0);
        assert_eq!(q3.try_get::<i64>("", "queue_failed_1h").unwrap(), 0);
        assert_eq!(q3.try_get::<i64>("", "queue_failed_total").unwrap(), 0);
        assert_eq!(q3.try_get::<i64>("", "backlog_older_than_5m").unwrap(), 0);

        let q4 = &results[3][0];
        assert_eq!(q4.try_get::<i64>("", "expired_outbox_leases_5m").unwrap(), 0);
        assert_eq!(q4.try_get::<i64>("", "expired_email_leases_5m").unwrap(), 0);

        assert!(results[4].is_empty(), "Query 5: expected 0 active processing outbox rows");

        let q6 = &results[5][0];
        assert_eq!(q6.try_get::<i64>("", "registration_counter_drift").unwrap(), 0);
        assert_eq!(q6.try_get::<i64>("", "published_without_outbox").unwrap(), 0);
        assert_eq!(q6.try_get::<i64>("", "approved_speaker_count_drift").unwrap(), 0);

        assert!(results[6].is_empty(), "Query 7: expected 0 missing email fan-out rows on FX-V12");

        let q8_init = &results[7][0];
        assert_eq!(q8_init.try_get::<i64>("", "stale_pending_uploads").unwrap(), 0);
        assert_eq!(q8_init.try_get::<i64>("", "unpurged_ended_files_1h").unwrap(), 0);
        assert_eq!(q8_init.try_get::<i64>("", "unpurged_ended_files_24h").unwrap(), 0);
        assert_eq!(q8_init.try_get::<i64>("", "file_ownership_or_key_violation").unwrap(), 0);
        assert_eq!(q8_init.try_get::<i64>("", "overdue_retention_active_files").unwrap(), 0);

        // BL-05 Query 8 verification:
        // 1) `completed` event (>31d ago) + `pending` participation + `active` file -> overdue = 1.
        // 2) `expired` file whose `ended_at` > 24h ago but `upload_expires_at + 3600s` is still inside 24h -> unpurged_24h = 0.
        // 3) Once `upload_expires_at` > 25h ago -> unpurged_24h = 1.
        let q8 = &stmts[7];

        // Queries 9-11 (§19.3.6 v1.4 invariants & queue metrics) on migrated FX-V12 DB:
        let q9 = &results[8][0];
        assert_eq!(
            q9.try_get::<i64>("", "attendee_without_application").unwrap(),
            0
        );
        assert_eq!(
            q9.try_get::<i64>("", "attendee_decision_mismatch").unwrap(),
            0
        );
        assert_eq!(q9.try_get::<i64>("", "attendee_self_review").unwrap(), 0);
        assert_eq!(
            q9.try_get::<i64>("", "active_participation_duplicates")
                .unwrap(),
            0
        );

        let q10 = &results[9][0];
        assert_eq!(
            q10.try_get::<i64>("", "pending_application_count").unwrap(),
            0
        );
        assert_eq!(q10.try_get::<i64>("", "pending_oldest_age_secs").unwrap(), 0);
        assert!(results[10].is_empty(), "Query 11: expected 0 over-limit rows on FX-V12");

        // Queries 12-14 (§19.6 / NFR-AV-03 v1.5 invariants & verification breakdown) on migrated FX-V12 DB:
        let q12 = &results[11][0];
        assert_eq!(q12.try_get::<i64>("", "duplicate_active_avatars").unwrap(), 0);
        assert_eq!(q12.try_get::<i64>("", "duplicate_pending_avatars").unwrap(), 0);
        assert_eq!(
            q12.try_get::<i64>("", "active_missing_activated_or_marked_deleted")
                .unwrap(),
            0
        );
        assert_eq!(q12.try_get::<i64>("", "retired_missing_purge_after").unwrap(), 0);
        assert_eq!(
            q12.try_get::<i64>("", "avatar_key_or_prefix_violation")
                .unwrap(),
            0
        );
        assert_eq!(q12.try_get::<i64>("", "stale_pending_avatars").unwrap(), 0);
        assert_eq!(
            q12.try_get::<i64>("", "retired_unpurged_avatars_1h")
                .unwrap(),
            0
        );

        let q13 = &results[12][0];
        assert_eq!(q13.try_get::<i64>("", "method_without_verified_at").unwrap(), 0);
        assert_eq!(
            q13.try_get::<i64>("", "ownership_without_account_verified")
                .unwrap(),
            0
        );
        assert_eq!(
            q13.try_get::<i64>("", "missing_account_verified_audit")
                .unwrap(),
            0
        );
        assert_eq!(
            q13.try_get::<i64>("", "missing_ownership_established_audit")
                .unwrap(),
            0
        );
        assert_eq!(q13.try_get::<i64>("", "audit_parity_mismatch").unwrap(), 0);
        assert_eq!(
            q13.try_get::<i64>("", "completed_verification_leftover_tokens")
                .unwrap(),
            0
        );

        let q14 = &results[13][0];
        let total_users = q14.try_get::<i64>("", "total_users").unwrap();
        let unverified_accounts = q14.try_get::<i64>("", "unverified_accounts").unwrap();
        let verified_legacy = q14
            .try_get::<i64>("", "verified_legacy_unknown_method")
            .unwrap();
        let verified_manual = q14.try_get::<i64>("", "verified_admin_manual").unwrap();
        let verified_email_link = q14.try_get::<i64>("", "verified_email_link").unwrap();
        let without_ownership = q14
            .try_get::<i64>("", "verified_without_ownership_proof")
            .unwrap();
        assert!(total_users >= 1, "expected seeded users in FX-V12");
        assert_eq!(verified_manual, 0);
        assert_eq!(verified_email_link, 0);
        assert_eq!(total_users, unverified_accounts + verified_legacy);
        assert_eq!(without_ownership, verified_legacy);
        assert!(q14
            .try_get::<bool>("", "require_email_ownership_for_password_reset")
            .unwrap());
        assert!(q14
            .try_get::<bool>("", "require_email_ownership_for_event_emails")
            .unwrap());

        let q15 = &results[14][0];
        assert_eq!(
            q15.try_get::<i64>("", "policy_non_singleton_rows").unwrap(),
            0
        );
        assert_eq!(
            q15.try_get::<i64>("", "policy_noop_audit_rows").unwrap(),
            0
        );

        db.execute_unprepared(
            "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, \
                                 capacity, venue_capacity_limit, created_by, status, published_at, completed_at) \
               VALUES (2, '70000000-0000-4000-8000-000000000089', 'Completed', 'D', now() - interval '33 days', \
                       now() - interval '32 days 22 hours', 'in_person', 'V', 10, 10, \
                       (SELECT min(id) FROM users), 'completed', now() - interval '40 days', now() - interval '32 days'); \
             INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
               VALUES (90, '70000000-0000-4000-8000-000000000090', 2, 4, 'speaker', 'pending', now() - interval '35 days', now() - interval '35 days', now() - interval '35 days'); \
             INSERT INTO speaker_submissions (id, pid, participation_id, participation_type, topic_title, submitted_at, created_at, updated_at) \
               VALUES (90, '70000000-0000-4000-8000-000000000091', 90, 'speaker', 'Completed Pending Talk', now() - interval '35 days', now() - interval '35 days', now() - interval '35 days'); \
             INSERT INTO speaker_submission_files (id, pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, declared_size_bytes, size_bytes, status, upload_expires_at, completed_at, ended_at) \
               VALUES \
                 (90, '70000000-0000-4000-8000-000000000092', 90, 4, 'submission-files/70000000-0000-4000-8000-000000000092', 'deck.pdf', 'pdf', 'application/pdf', 100, 100, 'active', now() - interval '35 days', now() - interval '35 days', NULL), \
                 (91, '70000000-0000-4000-8000-000000000093', 90, 4, 'submission-files/70000000-0000-4000-8000-000000000093', 'exp.pdf', 'pdf', 'application/pdf', 100, NULL, 'expired', now() - interval '2 hours', NULL, now() - interval '25 hours');"
        )
        .await
        .unwrap();

        let q8_row = query_one(&db, q8).await;
        assert_eq!(
            q8_row
                .try_get::<i64>("", "overdue_retention_active_files")
                .unwrap(),
            1,
            "completed + pending >31d active file must trigger overdue_retention_active_files"
        );
        assert_eq!(
            q8_row
                .try_get::<i64>("", "unpurged_ended_files_24h")
                .unwrap(),
            0,
            "expired file within upload_expires_at + 3600s grace must not trigger unpurged_ended_files_24h"
        );

        db.execute_unprepared(
            "UPDATE speaker_submission_files SET upload_expires_at = now() - interval '26 hours' WHERE id = 91"
        )
        .await
        .unwrap();
        let q8_row_after = query_one(&db, q8).await;
        assert_eq!(
            q8_row_after
                .try_get::<i64>("", "unpurged_ended_files_24h")
                .unwrap(),
            1,
            "expired file past greatest(ended_at, upload_expires_at + 3600s) < now() - 24h must trigger"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_10_v14_additive_migration_preserves_data_and_measures_v54() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        // Seed v1.2 (6 migrations + FX-V12) then apply M1..M6 (6 migrations) to reach v1.3 schema.
        seed_v12_fixture(&db).await;
        Migrator::up(&db, Some(6)).await.expect("M1..M6 succeed");

        let before_count =
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_participations").await;
        let before_checksum = query_scalar_string(
            &db,
            "SELECT md5(string_agg(id::text || ':' || pid::text || ':' || event_id::text || ':' || \
             user_id::text || ':' || participation_type || ':' || status || ':' || registered_at::text || ':' || \
             COALESCE(cancelled_at::text, '') || ':' || created_at::text, ',' ORDER BY id)) \
             FROM event_participations",
        )
        .await;
        let before_event_counts: Vec<(i64, i32)> = query_all(
            &db,
            "SELECT id, registered_count FROM events ORDER BY id",
        )
        .await
        .into_iter()
        .map(|r| (r.try_get("", "id").unwrap(), r.try_get("", "registered_count").unwrap()))
        .collect();

        // Apply v1.4 R1 migration (`m20261401_000001_attendee_applications`) and time it for V54.
        let started = Instant::now();
        Migrator::up(&db, Some(1))
            .await
            .expect("m20261401_000001_attendee_applications succeeds");
        let elapsed = started.elapsed();
        println!(
            "V54: m20261401_000001_attendee_applications (DROP + ADD NOT VALID + VALIDATE + CREATE TABLE + INDEX) elapsed_ms={}",
            elapsed.as_millis()
        );

        // Existing rows, checksums, and event counters remain completely unchanged.
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_participations").await,
            before_count
        );
        let after_checksum = query_scalar_string(
            &db,
            "SELECT md5(string_agg(id::text || ':' || pid::text || ':' || event_id::text || ':' || \
             user_id::text || ':' || participation_type || ':' || status || ':' || registered_at::text || ':' || \
             COALESCE(cancelled_at::text, '') || ':' || created_at::text, ',' ORDER BY id)) \
             FROM event_participations",
        )
        .await;
        assert_eq!(after_checksum, before_checksum);
        let after_event_counts: Vec<(i64, i32)> = query_all(
            &db,
            "SELECT id, registered_count FROM events ORDER BY id",
        )
        .await
        .into_iter()
        .map(|r| (r.try_get("", "id").unwrap(), r.try_get("", "registered_count").unwrap()))
        .collect();
        assert_eq!(after_event_counts, before_event_counts);

        // `attendee_applications` exists and is empty (no backfill / no fabricated rows).
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM attendee_applications").await,
            0
        );

        // V54: `ck_event_participations_status` is validated (`convalidated = true`) and accepts `pending`/`rejected`.
        let status_check = query_one(
            &db,
            "SELECT c.convalidated, pg_get_constraintdef(c.oid) AS def \
             FROM pg_constraint c \
             JOIN pg_class t ON t.oid = c.conrelid \
             WHERE t.relname = 'event_participations' AND c.conname = 'ck_event_participations_status'",
        )
        .await;
        assert!(status_check.try_get::<bool>("", "convalidated").unwrap());
        let def: String = status_check.try_get("", "def").unwrap();
        assert!(def.contains("pending") && def.contains("rejected"), "{def}");

        // `uq_event_participations_active` remains unchanged and `ix_event_participations_pending_queue` exists.
        let active_idx_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes \
             WHERE schemaname = current_schema() \
               AND tablename = 'event_participations' AND indexname = 'uq_event_participations_active'",
        )
        .await;
        assert!(
            active_idx_def.contains("registered")
                && active_idx_def.contains("pending")
                && active_idx_def.contains("approved"),
            "{active_idx_def}"
        );
        let queue_idx_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes \
             WHERE schemaname = current_schema() \
               AND tablename = 'event_participations' AND indexname = 'ix_event_participations_pending_queue'",
        )
        .await;
        assert!(
            queue_idx_def.contains("(registered_at, id)")
                && queue_idx_def.contains("participation_type")
                && queue_idx_def.contains("'attendee'")
                && queue_idx_def.contains("status")
                && queue_idx_def.contains("'pending'"),
            "{queue_idx_def}"
        );

        // Verify CHECK accepts `pending`/`rejected` for `attendee` and rejects `waitlisted` (in rolled-back tx).
        let tx = db.begin().await.unwrap();
        tx.execute_unprepared(
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
             VALUES (gen_random_uuid(), 1, 6, 'attendee', 'pending', now()), \
                    (gen_random_uuid(), 1, 7, 'attendee', 'rejected', now())",
        )
        .await
        .expect("new attendee statuses pending and rejected must be valid");
        let bad = tx
            .execute_unprepared(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), 1, 9, 'attendee', 'waitlisted', now())",
            )
            .await;
        assert!(bad.is_err(), "unknown attendee status must still be rejected");
        tx.rollback().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_11_pre_v14_data_compatibility_and_reconciliation_v60() {
    with_isolated_migration_db(|db, db_url, _admin_url| async move {
        // Seed v1.2 + M1..M6 (v1.3), plus an extra pre-cutover legacy registration backdated by 1 hour
        // (simulating pre-maintenance window activity before `m20261401` cutover).
        seed_v12_fixture(&db).await;
        Migrator::up(&db, Some(6)).await.expect("M1..M6 succeed");
        db.execute_unprepared(
            "INSERT INTO event_participations \
             (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), 1, 6, 'attendee', 'registered', now() - interval '1 hour', now() - interval '1 hour', now() - interval '1 hour'); \
             UPDATE events SET registered_count = registered_count + 1 WHERE id = 1;",
        )
        .await
        .unwrap();

        // Apply `m20261401_000001_attendee_applications`.
        migrate_to_pre_curated(&db)
            .await
            .expect("m20261401 succeeds");

        // Legacy attendee rows have no fabricated `attendee_applications`.
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM attendee_applications").await,
            0
        );

        let boot = boot_for_db(&db_url).await;

        // V60: §19.3.6 and `check_registration_counters` + `ops_report` treat legacy pre-cutover rows as clean.
        run_task::<App>(
            &boot.app_context,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("check_registration_counters passes with legacy pre-cutover attendee rows");
        let inv_before = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert!(inv_before.is_clean(), "{inv_before:?}");

        // Cancelling a legacy `registered` attendee row decrements `registered_count` once and stays clean.
        db.execute_unprepared(
            "UPDATE event_participations \
                SET status = 'cancelled', cancelled_at = now(), updated_at = now() \
              WHERE event_id = 1 AND user_id = 6 AND participation_type = 'attendee'; \
             UPDATE events SET registered_count = registered_count - 1, general_registered_count = general_registered_count - 1 WHERE id = 1;",
        )
        .await
        .unwrap();
        run_task::<App>(
            &boot.app_context,
            Some(&"check_registration_counters".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("cancelling legacy registration preserves counter and 19.3.6 invariants");

        // Insert a valid post-v1.4 pending application, then approve it -> still clean under §19.3.6.
        let post_pid_id = query_scalar_i64(
            &db,
            "INSERT INTO event_participations \
             (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), 1, 7, 'attendee', 'pending', now(), now(), now()) \
             RETURNING id",
        )
        .await;
        db.execute_unprepared(&format!(
            "INSERT INTO attendee_applications (pid, participation_id, reason, submitted_at) \
             VALUES (gen_random_uuid(), {post_pid_id}, 'Post-v1.4 application reason text', now())"
        ))
        .await
        .unwrap();
        let inv_pending = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert!(inv_pending.is_clean(), "{inv_pending:?}");
        let metrics_pending = attendee_applications::Model::pending_queue_metrics(&db)
            .await
            .unwrap();
        assert_eq!(metrics_pending.pending_application_count, 1);

        db.execute_unprepared(&format!(
            "UPDATE event_participations SET status = 'registered', capacity_source = 'general', updated_at = now() WHERE id = {post_pid_id}; \
             UPDATE attendee_applications SET reviewed_by = 1, reviewed_at = now(), review_note = 'Welcome', updated_at = now() \
              WHERE participation_id = {post_pid_id}; \
             UPDATE events SET registered_count = registered_count + 1, general_registered_count = general_registered_count + 1 WHERE id = 1;"
        ))
        .await
        .unwrap();
        let inv_approved = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert!(inv_approved.is_clean(), "{inv_approved:?}");
        let metrics_approved = attendee_applications::Model::pending_queue_metrics(&db)
            .await
            .unwrap();
        assert_eq!(metrics_approved.pending_application_count, 0);

        // Post-cutover attendee participation WITHOUT an `attendee_applications` row IS caught by §19.3.6 (1).
        db.execute_unprepared(
            "INSERT INTO event_participations \
             (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at) \
             VALUES (gen_random_uuid(), 1, 9, 'attendee', 'pending', now(), now() + interval '1 second', now())",
        )
        .await
        .unwrap();
        let report = attendee_applications::Model::reconcile_invariants(&db)
            .await
            .unwrap();
        assert_eq!(report.attendee_without_application, 1);
        assert!(
            run_task::<App>(
                &boot.app_context,
                Some(&"check_registration_counters".to_string()),
                &task::Vars::default(),
            )
            .await
            .is_err(),
            "check_registration_counters must fail when post-cutover attendee lacks attendee_applications"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_mig_12_schema_parity_harden_delete_revoke_and_forward_only() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        // Path A: v1.2 -> M1..M6 -> v1.4 (m20261401, m20261402)
        seed_v12_fixture(&db).await;
        migrate_to_pre_curated(&db)
            .await
            .expect("v1.2 + v1.3 + v1.4 migrations succeed");

        // Path B: fresh empty DB -> full Migrator::up(None)
        let mut parity_guard = DbCleanupGuard::new(admin_url.clone(), MIGRATION_PARITY_DB);
        let parity_db = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        migrate_to_pre_curated(&parity_db)
            .await
            .expect("fresh empty M0..v1.4 migrations succeed");

        let cols_sql = "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable AS sig \
                        FROM information_schema.columns \
                        WHERE table_schema = current_schema() \
                        ORDER BY table_name, column_name";
        let idx_sql = "SELECT tablename || '.' || indexname || ':' || indexdef AS sig \
                       FROM pg_indexes WHERE schemaname = current_schema() \
                       ORDER BY tablename, indexname";
        let cons_sql = "SELECT t.relname || '.' || c.conname || ':' || c.contype::text || ':' || c.convalidated::text || ':' || pg_get_constraintdef(c.oid) AS sig \
                        FROM pg_constraint c \
                        JOIN pg_class t ON t.oid = c.conrelid \
                        JOIN pg_namespace n ON n.oid = t.relnamespace \
                        WHERE n.nspname = current_schema() \
                        ORDER BY t.relname, c.conname";

        for (label, sql) in [
            ("columns", cols_sql),
            ("indexes", idx_sql),
            ("constraints", cons_sql),
        ] {
            let mig_sig: Vec<String> = query_all(&db, sql)
                .await
                .into_iter()
                .map(|r| r.try_get("", "sig").unwrap())
                .collect();
            let fresh_sig: Vec<String> = query_all(&parity_db, sql)
                .await
                .into_iter()
                .map(|r| r.try_get("", "sig").unwrap())
                .collect();
            assert_eq!(mig_sig, fresh_sig, "{label} parity mismatch between v1.3->v1.4 and fresh DB");
        }

        // Forward-only invariant: all 34 pre-curated versions recorded in `seaql_migrations`, none modified or duplicated.
        let expected_versions = [
            "m20220101_000001_users",
            "m20261201_000001_extend_users",
            "m20261215_000001_speakers",
            "m20261220_000001_events",
            "m20261225_000001_event_registrations",
            "m20261230_000001_notifications",
            "m20261301_000001_event_participations",
            "m20261302_000001_backfill_speakers",
            "m20261303_000001_transition_user_roles",
            "m20261304_000001_speaker_submission_files",
            "m20261305_000001_contract_legacy_speaker",
            "m20261306_000001_add_participation_user_event_index",
            "m20261401_000001_attendee_applications",
            "m20261402_000001_attendee_notification_types",
            "m20261501_000001_account_verification_and_ownership",
            "m20261502_000001_user_avatars",
            "m20261601_000001_email_ownership_policies",
            "m20261701_000001_waitlist_and_speaker_fallback",
            "m20261702_000001_waitlist_fallback_notification_types",
            "m20261117_150421_add_event_tickets_and_check_ins",
            "m20261801_000001_speaker_and_event_lifecycle_notifications",
            "m20261802_000001_event_agenda_and_slide_sharing",
            "m20261803_000001_event_reminder_notifications",
            "m20261804_000001_add_event_check_ins_user_index",
            "m20261805_000001_add_post_event_feedback",
            "m20261901_000001_unified_capacity_priority_and_extra_slots",
            "m20261902_000001_extra_slot_and_stalled_alert_notifications",
            "m20261117_000001_add_admin_audit_logs",
            "m20261118_000001_add_event_banners",
            "m20261118_140000_add_vietnamese_trgm_search",
            "m20261118_150000_add_etag_to_speaker_submission_files",
            "m20261119_000001_add_email_change_and_account_deactivation",
            "m20261119_000001_speaker_revocation_and_revision_controls",
            "m20261120_000001_enable_full_event_removal",
        ];
        let applied_versions: Vec<String> = query_all(
            &db,
            "SELECT version FROM seaql_migrations ORDER BY version",
        )
        .await
        .into_iter()
        .map(|r| r.try_get("", "version").unwrap())
        .collect();
        let mut sorted_expected: Vec<String> =
            expected_versions.iter().map(|s| (*s).to_string()).collect();
        sorted_expected.sort();
        assert_eq!(applied_versions, sorted_expected);

        // Advance `parity_db` (empty event domain) to the full final schema so `harden.sql`
        // and the curated+Wave 3/4 `f_hard_delete_event` function match production.
        let parity_db = parity_db;
        Migrator::up(&parity_db, None)
            .await
            .expect("advance parity_db to full final schema for harden.sql & f_hard_delete_event");
        let db = parity_db;

        // Apply `deploy/postgres/harden.sql` using an ephemeral runtime role and verify `DELETE` is revoked
        // while `INSERT`/`UPDATE`/`SELECT` remain permitted on `attendee_applications`.
        let suffix = std::process::id();
        let runtime_role = format!("tc_mig_12_runtime_{suffix}");
        let owner_role = format!("tc_mig_12_owner_{suffix}");
        let queue_role = format!("tc_mig_12_queue_{suffix}");
        let cleanup_roles = {
            let roles = [runtime_role.clone(), owner_role.clone(), queue_role.clone()];
            |admin_url: String| async move {
                if let Ok(adb) = sea_orm::Database::connect(&admin_url).await {
                    for role in &roles {
                        let _ = adb
                            .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
                            .await;
                    }
                }
            }
        };

        db.execute_unprepared(&format!(
            "DROP ROLE IF EXISTS {runtime_role}; DROP ROLE IF EXISTS {owner_role}; DROP ROLE IF EXISTS {queue_role}; \
             CREATE ROLE {runtime_role} NOLOGIN; CREATE ROLE {owner_role} NOLOGIN; CREATE ROLE {queue_role} NOLOGIN; \
             GRANT USAGE ON SCHEMA public TO {runtime_role}; \
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {runtime_role}; \
             GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO {runtime_role};"
        ))
        .await
        .unwrap();

        let harden_sql: String = fs::read_to_string(repo_path("deploy/postgres/harden.sql"))
            .expect("read deploy/postgres/harden.sql")
            .lines()
            .filter(|line| !line.trim_start().starts_with('\\'))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("app_runtime", &runtime_role)
            .replace("app_owner", &owner_role)
            .replace("app_queue", &queue_role);
        db.execute_unprepared(&harden_sql)
            .await
            .expect("apply harden.sql");

        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'attendee_applications', 'DELETE')"),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on attendee_applications"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'attendee_applications', 'INSERT')"),
            )
            .await,
            "app_runtime must retain INSERT privilege on attendee_applications"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'attendee_applications', 'UPDATE')"),
            )
            .await,
            "app_runtime must retain UPDATE privilege on attendee_applications"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'account_verification_audits', 'UPDATE')"),
            )
            .await,
            "app_runtime must NOT have UPDATE privilege on account_verification_audits"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'account_verification_audits', 'DELETE')"),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on account_verification_audits"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'account_verification_audits', 'INSERT')"),
            )
            .await,
            "app_runtime must retain INSERT privilege on account_verification_audits"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'user_avatars', 'DELETE')"),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on user_avatars"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'user_avatars', 'INSERT')"),
            )
            .await && query_scalar_bool(
                &db,
                &format!("SELECT has_table_privilege('{runtime_role}', 'user_avatars', 'UPDATE')"),
            )
            .await,
            "app_runtime must retain INSERT and UPDATE privileges on user_avatars"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policies', 'DELETE')"
                ),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on email_ownership_policies"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policies', 'INSERT')"
                ),
            )
            .await && query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policies', 'UPDATE')"
                ),
            )
            .await,
            "app_runtime must retain INSERT and UPDATE privileges on email_ownership_policies"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policy_audits', 'UPDATE')"
                ),
            )
            .await,
            "app_runtime must NOT have UPDATE privilege on email_ownership_policy_audits"
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policy_audits', 'DELETE')"
                ),
            )
            .await,
            "app_runtime must NOT have DELETE privilege on email_ownership_policy_audits"
        );
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{runtime_role}', 'email_ownership_policy_audits', 'INSERT')"
                ),
            )
            .await,
            "app_runtime must retain INSERT privilege on email_ownership_policy_audits"
        );

        for sql in [
            "DELETE FROM attendee_applications WHERE id = -1",
            "UPDATE account_verification_audits SET reason = 'tamper' WHERE id = -1",
            "DELETE FROM account_verification_audits WHERE id = -1",
            "DELETE FROM user_avatars WHERE id = -1",
            "DELETE FROM email_ownership_policies WHERE id = -1",
            "UPDATE email_ownership_policy_audits SET new_value = false WHERE id = -1",
            "DELETE FROM email_ownership_policy_audits WHERE id = -1",
            "DELETE FROM event_feedbacks WHERE id = -1",
            "DELETE FROM speaker_session_feedbacks WHERE id = -1",
        ] {
            let tx = db.begin().await.unwrap();
            tx.execute_unprepared(&format!("SET LOCAL ROLE {runtime_role};"))
                .await
                .unwrap();
            let err = tx
                .execute_unprepared(sql)
                .await
                .expect_err(&format!("{sql} by runtime role must be denied"));
            assert!(
                err.to_string().to_lowercase().contains("permission denied"),
                "{sql}: {err}"
            );
            tx.rollback().await.unwrap();
        }

        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_function_privilege('{runtime_role}', 'public.f_hard_delete_event(bigint)', 'EXECUTE')"
                ),
            )
            .await,
            "app_runtime must have EXECUTE privilege on public.f_hard_delete_event(bigint)"
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT has_function_privilege('public', 'public.f_hard_delete_event(bigint)', 'EXECUTE')",
            )
            .await,
            "PUBLIC must NOT have EXECUTE privilege on public.f_hard_delete_event(bigint)"
        );

        let fn_admin_id = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'tc-mig-12-adm@mig.test', 'x', gen_random_uuid()::text, 'Adm', 'admin', 'active', now()) \
             RETURNING id",
        )
        .await;
        let fn_att_id = query_scalar_i64(
            &db,
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'tc-mig-12-att@mig.test', 'x', gen_random_uuid()::text, 'Att', 'user', 'active', now()) \
             RETURNING id",
        )
        .await;
        db.execute_unprepared(&crate::support::event_insert_sql(
            fn_admin_id,
            &[
                ("status", "'completed'"),
                ("published_at", "now() - interval '3 days'"),
                ("completed_at", "now() - interval '1 day'"),
                ("starts_at", "now() - interval '2 days'"),
                ("ends_at", "now() - interval '2 days' + interval '2 hours'"),
                ("registered_count", "1"),
            ],
        ))
        .await
        .unwrap();
        let fn_event_id = query_scalar_i64(&db, "SELECT id FROM events ORDER BY id DESC LIMIT 1").await;
        let _fn_event_pid = query_scalar_string(
            &db,
            &format!("SELECT pid::text FROM events WHERE id = {fn_event_id}"),
        )
        .await;
        let fn_part_id = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {fn_event_id}, {fn_att_id}, 'attendee', 'registered', now() - interval '2 days') \
                 RETURNING id"
            ),
        )
        .await;
        let fn_ann_id = query_scalar_i64(
            &db,
            &format!(
                "INSERT INTO event_announcements (pid, event_id, author_user_id, audience, subject, body_markdown) \
                 VALUES (gen_random_uuid(), {fn_event_id}, {fn_admin_id}, 'all_confirmed', 'Event announcement', 'Doors open 30 minutes before start.') \
                 RETURNING id"
            ),
        )
        .await;
        db.execute_unprepared(&format!(
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason) \
             VALUES (gen_random_uuid(), {fn_part_id}, 'attendee', 'Valid application reason text'); \
             INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, comment) \
             VALUES (gen_random_uuid(), {fn_event_id}, {fn_part_id}, {fn_att_id}, 5, 'Great'); \
             INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound) \
             VALUES ('event.published', 'event', {fn_event_id}, 'tc-mig-12:' || {fn_event_id}::text, 10), \
                    ('event.announcement', 'event_announcement', {fn_ann_id}, 'tc-mig-12-ann:' || {fn_ann_id}::text, 1); \
             INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key) \
             VALUES (gen_random_uuid(), 'event_published', {fn_att_id}, {fn_event_id}, 'tc-mig-12-att@mig.test', 'tc-mig-12-email:' || {fn_event_id}::text);"
        ))
        .await
        .unwrap();

        {
            let tx = db.begin().await.unwrap();
            tx.execute_unprepared(&format!("SET LOCAL ROLE {runtime_role};"))
                .await
                .unwrap();
            tx.execute_unprepared(&format!(
                "SELECT * FROM public.f_hard_delete_event({fn_event_id});"
            ))
            .await
            .expect("app_runtime must be able to execute public.f_hard_delete_event");
            tx.commit().await.unwrap();
        }
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM events WHERE id = {fn_event_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM event_announcements WHERE event_id = {fn_event_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM outbox_events WHERE aggregate_type = 'event_announcement' AND aggregate_id = {fn_ann_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM event_participations WHERE event_id = {fn_event_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM event_feedbacks WHERE event_id = {fn_event_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM outbox_events WHERE aggregate_type = 'event' AND aggregate_id = {fn_event_id}")
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                &format!("SELECT count(*)::bigint FROM email_notifications WHERE event_id = {fn_event_id}")
            )
            .await,
            0
        );
        db.execute_unprepared(&format!(
            "REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM {runtime_role}; \
             REVOKE ALL PRIVILEGES ON ALL FUNCTIONS IN SCHEMA public FROM {runtime_role}; \
             REVOKE ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public FROM {runtime_role}; \
             REVOKE USAGE ON SCHEMA public FROM {runtime_role};"
        ))
        .await
        .unwrap();
        drop(db);
        parity_guard.cleanup_now().await;
        cleanup_roles(admin_url).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_v15_mig_01_cutover_constraints_audits_and_avatars() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        seed_v12_fixture(&db).await;
        // M1..M6 + v1.4 (m20261401..m20261402) = 8 migrations, stopping right before v1.5 N1/N2.
        Migrator::up(&db, Some(8))
            .await
            .expect("M1..v1.4 migrations succeed");

        // Plant legacy users with unredeemed verification & reset tokens prior to v1.5 cutover.
        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, api_key, name, role, status, \
                                email_verified_at, email_verification_token, email_verification_sent_at, \
                                email_verification_generation, password_reset_generation) \
             VALUES \
               (gen_random_uuid(), 'v15-unv@mig.test', 'x', gen_random_uuid()::text, 'Unv', 'user', 'active', \
                NULL, repeat('a', 64), now(), 2, 1), \
               (gen_random_uuid(), 'v15-leg@mig.test', 'x', gen_random_uuid()::text, 'Leg', 'user', 'active', \
                now(), NULL, NULL, 1, 4)",
        )
        .await
        .unwrap();
        db.execute_unprepared(&format!(
            "UPDATE users SET reset_token = '{}', reset_sent_at = now() WHERE email = 'v15-leg@mig.test'",
            "b".repeat(64)
        ))
        .await
        .unwrap();

        migrate_to_pre_curated(&db)
            .await
            .expect("v1.5 N1 and N2 migrations succeed");

        // Pre-cutover cleanup verified: old tokens cleared, generations incremented, Q65 legacy ownership stays NULL.
        let unv_row = query_one(
            &db,
            "SELECT email_verified_at IS NOT NULL AS has_ver, \
                    account_verification_method, \
                    email_ownership_verified_at IS NOT NULL AS has_own, \
                    email_verification_token IS NOT NULL AS has_vtok, \
                    email_verification_sent_at IS NOT NULL AS has_vsent, \
                    email_verification_purpose, \
                    email_verification_generation, \
                    password_reset_generation \
               FROM users WHERE email = 'v15-unv@mig.test'",
        )
        .await;
        assert!(!unv_row.try_get::<bool>("", "has_ver").unwrap());
        assert!(unv_row
            .try_get::<Option<String>>("", "account_verification_method")
            .unwrap()
            .is_none());
        assert!(!unv_row.try_get::<bool>("", "has_own").unwrap());
        assert!(!unv_row.try_get::<bool>("", "has_vtok").unwrap());
        assert!(!unv_row.try_get::<bool>("", "has_vsent").unwrap());
        assert!(unv_row
            .try_get::<Option<String>>("", "email_verification_purpose")
            .unwrap()
            .is_none());
        assert_eq!(
            unv_row
                .try_get::<i32>("", "email_verification_generation")
                .unwrap(),
            3
        );
        assert_eq!(
            unv_row
                .try_get::<i32>("", "password_reset_generation")
                .unwrap(),
            1
        );

        let leg_row = query_one(
            &db,
            "SELECT id, email_verified_at IS NOT NULL AS has_ver, \
                    account_verification_method, \
                    email_ownership_verified_at IS NOT NULL AS has_own, \
                    reset_token IS NOT NULL AS has_rtok, \
                    reset_sent_at IS NOT NULL AS has_rsent, \
                    password_reset_generation, \
                    avatar_version \
               FROM users WHERE email = 'v15-leg@mig.test'",
        )
        .await;
        let leg_id: i64 = leg_row.try_get("", "id").unwrap();
        assert!(leg_row.try_get::<bool>("", "has_ver").unwrap());
        assert!(leg_row
            .try_get::<Option<String>>("", "account_verification_method")
            .unwrap()
            .is_none());
        assert!(!leg_row.try_get::<bool>("", "has_own").unwrap());
        assert!(!leg_row.try_get::<bool>("", "has_rtok").unwrap());
        assert!(!leg_row.try_get::<bool>("", "has_rsent").unwrap());
        assert_eq!(
            leg_row
                .try_get::<i32>("", "password_reset_generation")
                .unwrap(),
            5
        );
        assert_eq!(leg_row.try_get::<i64>("", "avatar_version").unwrap(), 0);

        // N1 users CHECK constraints fail closed.
        for bad_sql in [
            format!("UPDATE users SET avatar_version = -1 WHERE id = {leg_id}"),
            format!("UPDATE users SET account_verification_method = 'cli' WHERE id = {leg_id}"),
            "UPDATE users SET email_ownership_verified_at = now() WHERE email = 'v15-unv@mig.test'".to_string(),
            format!("UPDATE users SET email_verification_purpose = 'reset' WHERE id = {leg_id}"),
            format!("UPDATE users SET email_ownership_request_tv = 0 WHERE id = {leg_id}"),
            format!("UPDATE users SET email_verification_token = repeat('c', 64) WHERE id = {leg_id}"),
        ] {
            assert!(
                db.execute_unprepared(&bad_sql).await.is_err(),
                "constraint should reject: {bad_sql}"
            );
        }

        // N1 account_verification_audits CHECK & unique constraints.
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO account_verification_audits \
                 (pid, target_user_id, event_kind, method, source, verified_at) \
                 VALUES (gen_random_uuid(), {leg_id}, 'account_verified', 'admin_manual', 'verify_email', now())"
            ))
            .await
            .is_err());
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO account_verification_audits \
                 (pid, target_user_id, event_kind, actor_user_id, method, source, verified_at) \
                 VALUES (gen_random_uuid(), {leg_id}, 'ownership_established', {leg_id}, 'admin_manual', 'establish_email_ownership', now())"
            ))
            .await
            .is_err());
        db.execute_unprepared(&format!(
            "INSERT INTO account_verification_audits \
             (pid, target_user_id, event_kind, method, source, verified_at) \
             VALUES (gen_random_uuid(), {leg_id}, 'account_verified', 'email_link', 'verify_email', now())"
        ))
        .await
        .expect("valid account_verification_audits row succeeds");
        // Duplicate (target_user_id, event_kind) must fail uq_account_verification_audits_target_kind.
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO account_verification_audits \
                 (pid, target_user_id, event_kind, method, source, verified_at) \
                 VALUES (gen_random_uuid(), {leg_id}, 'account_verified', 'email_link', 'verify_email', now())"
            ))
            .await
            .is_err());

        // N2 user_avatars partial unique indexes & lifecycle/tombstone checks.
        db.execute_unprepared(&format!(
            "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, content_type, size_bytes, width, height, sha256, status, base_version, upload_expires_at, activated_at) \
             VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'avatars/a/1.webp', 'image/webp', 100, 64, 64, repeat('a', 64), 'active', 0, now() + interval '5 minutes', now())"
        ))
        .await
        .unwrap();
        // Second active avatar for same user rejected by uq_user_avatars_one_active.
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, content_type, size_bytes, width, height, sha256, status, base_version, upload_expires_at, activated_at) \
                 VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'avatars/a/2.webp', 'image/webp', 100, 64, 64, repeat('b', 64), 'active', 1, now() + interval '5 minutes', now())"
            ))
            .await
            .is_err());
        // Second pending avatar rejected by uq_user_avatars_one_pending.
        db.execute_unprepared(&format!(
            "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, content_type, size_bytes, width, height, sha256, status, base_version, upload_expires_at) \
             VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'avatars/a/p1.webp', 'image/webp', 100, 64, 64, repeat('c', 64), 'pending', 1, now() + interval '5 minutes')"
        ))
        .await
        .unwrap();
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, content_type, size_bytes, width, height, sha256, status, base_version, upload_expires_at) \
                 VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'avatars/a/p2.webp', 'image/webp', 100, 64, 64, repeat('d', 64), 'pending', 1, now() + interval '5 minutes')"
            ))
            .await
            .is_err());
        // Retired tombstone (object_key NULL) requires retired_at + purge_after >= retired_at and object_deleted_at NULL.
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO user_avatars (pid, user_id, attempt_id, status, retired_reason, base_version, retired_at, purge_after, object_deleted_at) \
                 VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'retired', 'abandoned', 1, now(), now() + interval '1 hour', now())"
            ))
            .await
            .is_err());
        assert!(db
            .execute_unprepared(&format!(
                "INSERT INTO user_avatars (pid, user_id, attempt_id, status, retired_reason, base_version, retired_at, purge_after) \
                 VALUES (gen_random_uuid(), {leg_id}, gen_random_uuid(), 'retired', 'abandoned', 1, now(), now() + interval '1 hour')"
            ))
            .await
            .is_ok());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_v16_mig_01_email_ownership_policies_schema_and_constraints() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        Migrator::up(&db, None)
            .await
            .expect("all v1.6 migrations succeed");

        // 1. Singleton table starts empty and effective policy resolves cleanly to (true, true).
        let row_count = query_scalar_i64(&db, "SELECT count(*) FROM email_ownership_policies").await;
        assert_eq!(row_count, 0);
        let eff = email_ownership_policies::Model::load_effective(&db)
            .await
            .expect("load_effective with absent singleton row");
        assert!(eff.require_email_ownership_for_password_reset);
        assert!(eff.require_email_ownership_for_event_emails);

        // Seed an admin actor row for FK checks.
        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, api_key, name, role, status, email_verified_at) \
             VALUES (gen_random_uuid(), 'v16-adm@mig.test', 'x', gen_random_uuid()::text, 'Adm', 'admin', 'active', now())",
        )
        .await
        .unwrap();
        let adm_id = query_scalar_i64(&db, "SELECT id FROM users WHERE email = 'v16-adm@mig.test'").await;

        // 2. Singleton and updated_pair CHECK constraints fail closed.
        for bad_sql in [
            "INSERT INTO email_ownership_policies (id) VALUES (0)".to_string(),
            "INSERT INTO email_ownership_policies (id) VALUES (2)".to_string(),
            format!("INSERT INTO email_ownership_policies (id, updated_by_user_id) VALUES (1, {adm_id})"),
            "INSERT INTO email_ownership_policies (id, updated_at) VALUES (1, now())".to_string(),
        ] {
            assert!(
                db.execute_unprepared(&bad_sql).await.is_err(),
                "constraint must reject: {bad_sql}"
            );
        }

        // Valid singleton row succeeds.
        db.execute_unprepared(&format!(
            "INSERT INTO email_ownership_policies \
             (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails, updated_by_user_id, updated_at) \
             VALUES (1, false, true, {adm_id}, now())"
        ))
        .await
        .unwrap();
        let eff2 = email_ownership_policies::Model::load_effective(&db)
            .await
            .unwrap();
        assert!(!eff2.require_email_ownership_for_password_reset);
        assert!(eff2.require_email_ownership_for_event_emails);

        // 3. Audit CHECK constraints fail closed on invalid key or no-op values.
        for bad_sql in [
            format!(
                "INSERT INTO email_ownership_policy_audits \
                 (pid, actor_user_id, setting_key, old_value, new_value) \
                 VALUES (gen_random_uuid(), {adm_id}, 'unknown_setting', true, false)"
            ),
            format!(
                "INSERT INTO email_ownership_policy_audits \
                 (pid, actor_user_id, setting_key, old_value, new_value) \
                 VALUES (gen_random_uuid(), {adm_id}, 'require_email_ownership_for_password_reset', true, true)"
            ),
            format!(
                "INSERT INTO email_ownership_policy_audits \
                 (pid, actor_user_id, setting_key, old_value, new_value) \
                 VALUES (gen_random_uuid(), {adm_id}, 'require_email_ownership_for_event_emails', false, false)"
            ),
        ] {
            assert!(
                db.execute_unprepared(&bad_sql).await.is_err(),
                "audit constraint must reject: {bad_sql}"
            );
        }

        db.execute_unprepared(&format!(
            "INSERT INTO email_ownership_policy_audits \
             (pid, actor_user_id, setting_key, old_value, new_value) \
             VALUES (gen_random_uuid(), {adm_id}, 'require_email_ownership_for_password_reset', true, false)"
        ))
        .await
        .unwrap();

        // 4. ON DELETE RESTRICT prevents deleting a user referenced by policies/audits.
        assert!(
            db.execute_unprepared(&format!("DELETE FROM users WHERE id = {adm_id}"))
                .await
                .is_err(),
            "ON DELETE RESTRICT must block user deletion when referenced by policy/audit"
        );
    })
    .await;
}
