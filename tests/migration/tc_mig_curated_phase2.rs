//! Curated registration, Phase 2 migration (`m20261122_141653_curated_registration_phase2_contract`,
//! plan gate 10.D): the live-legacy-row guard, the irreversible drop of the waitlist / extra-slot /
//! speaker-fallback schema, the restated constraints and the preserved historical allowlists.
//!
//! Every test is `#[serial]`: they share one isolated database name.

use event_platform::app::App;
use loco_rs::app::Hooks;
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    boot_for_db, migrate_to_pre_phase2 as harness_migrate_to_pre_phase2, query_all,
    query_scalar_bool, query_scalar_i64, query_scalar_string, with_isolated_migration_db,
};

const PHASE2: &str = "m20261122_141653_curated_registration_phase2_contract";

const DROPPED_TABLES: [&str; 4] = [
    "speaker_submission_fallbacks",
    "event_extra_slot_allocations",
    "attendee_approval_priority_audits",
    "event_capacity_audits",
];

const DROPPED_COLUMNS: [(&str, &str); 17] = [
    ("events", "general_registered_count"),
    ("events", "extra_registered_count"),
    ("events", "allocated_extra_count"),
    ("events", "cancellation_deadline"),
    ("event_participations", "capacity_source"),
    ("attendee_applications", "source_type"),
    ("attendee_applications", "source_speaker_submission_id"),
    ("attendee_applications", "waitlisted_at"),
    ("attendee_applications", "promoted_at"),
    ("attendee_applications", "promoted_by"),
    ("attendee_applications", "promotion_override_reason"),
    ("attendee_applications", "promotion_mode"),
    ("attendee_applications", "original_waitlist_position"),
    ("attendee_applications", "approval_priority_overridden"),
    ("attendee_applications", "approval_override_reason"),
    (
        "attendee_applications",
        "approval_skipped_head_participation_id",
    ),
    (
        "attendee_applications",
        "approval_priority_rank_at_decision",
    ),
];

const DROPPED_CONSTRAINTS: [&str; 15] = [
    "ck_events_registered_count_total",
    "ck_events_general_registered_nonneg",
    "ck_events_extra_registered_nonneg",
    "ck_events_allocated_extra_nonneg",
    "ck_event_participations_capacity_source",
    "ck_attendee_applications_source_type",
    "ck_attendee_applications_source_pair",
    "ck_attendee_applications_promoted_by",
    "ck_attendee_applications_promotion_pair",
    "ck_attendee_applications_override_reason",
    "ck_aa_promotion_mode",
    "ck_aa_approval_override_consistency",
    "ck_aa_approval_rank_positive",
    "uq_attendee_applications_source_submission",
    "ix_event_participations_waitlist_fifo",
];

const CURRENT_CONSTRAINTS: [&str; 16] = [
    "ck_events_registered_count_nonneg",
    "ck_events_approved_speaker_count_nonneg",
    "ck_events_venue_capacity_limit",
    "ck_events_venue_capacity_limit_range",
    "ck_events_registration_window",
    "ck_events_speaker_deadline_order",
    "ck_events_selection_criteria_note",
    "ck_events_finalized_pair",
    "ck_events_deadlines",
    "ck_event_participations_status",
    "ck_event_participations_cancel_log_status",
    "ck_event_participations_cancelled_by",
    "ck_event_participations_cancelled_from_status",
    "ck_attendee_applications_reason",
    "ck_attendee_applications_review",
    "ck_speaker_submissions_private_notes",
];

async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    query_scalar_i64(db, &format!("SELECT count(*)::bigint FROM {table}")).await
}

async fn exists_relation(db: &DatabaseConnection, name: &str) -> bool {
    query_scalar_bool(
        db,
        &format!(
            "SELECT EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
              WHERE n.nspname = 'public' AND c.relname = '{name}') \
             OR EXISTS (SELECT 1 FROM pg_constraint WHERE conname = '{name}')"
        ),
    )
    .await
}

async fn exists_column(db: &DatabaseConnection, table: &str, column: &str) -> bool {
    query_scalar_bool(
        db,
        &format!(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = '{table}' AND column_name = '{column}')"
        ),
    )
    .await
}

async fn rejected(db: &DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
        .to_string()
}

async fn migrate_to_pre_phase2(db: &DatabaseConnection) {
    harness_migrate_to_pre_phase2(db)
        .await
        .expect("apply every migration before Phase 2");
}

async fn phase2_recorded(db: &DatabaseConnection) -> bool {
    query_scalar_bool(
        db,
        &format!("SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{PHASE2}')"),
    )
    .await
}

/// Users 1..=4, one published event (id 10) with one registered attendee.
async fn seed_pre_phase2(db: &DatabaseConnection) {
    db.execute_unprepared(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (1, gen_random_uuid(), 'p2-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-1'),
          (2, gen_random_uuid(), 'p2-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-2'),
          (3, gen_random_uuid(), 'p2-u3@example.test',  'pw', 'U3',    'user',  'active', now(), 'k-3'),
          (4, gen_random_uuid(), 'p2-u4@example.test',  'pw', 'U4',    'user',  'active', now(), 'k-4');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, registered_count, general_registered_count, venue_capacity_limit,
                            created_by, status, published_at)
        VALUES (10, gen_random_uuid(), 'Keep me', 'Desc', now() + interval '3 days',
                now() + interval '3 days 2 hours', 'in_person', 'Hall', 10, 1, 1, 50, 1, 'published',
                now() - interval '1 day');

        INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, capacity_source)
        VALUES (20, gen_random_uuid(), 10, 2, 'attendee', 'registered', 'general');

        INSERT INTO attendee_applications (pid, participation_id, participation_type, reason)
        VALUES (gen_random_uuid(), 20, 'attendee', 'A reason that is long enough');
        ",
    )
    .await
    .expect("seed the pre-Phase-2 schema");
}

async fn insert_waitlisted(db: &DatabaseConnection) {
    db.execute_unprepared(
        r"
        INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status)
        VALUES (21, gen_random_uuid(), 10, 3, 'attendee', 'waitlisted');
        INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, waitlisted_at)
        VALUES (gen_random_uuid(), 21, 'attendee', 'Waiting for a seat, please', now());
        ",
    )
    .await
    .expect("insert a waitlisted attendee");
}

#[tokio::test]
#[serial]
async fn tc_phase2_refuses_to_run_while_a_waitlisted_row_exists_and_changes_nothing() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_phase2(&db).await;
        seed_pre_phase2(&db).await;
        insert_waitlisted(&db).await;

        let err = Migrator::up(&db, Some(1))
            .await
            .expect_err("a live waitlisted row must block the irreversible drop")
            .to_string();
        assert!(err.contains("refuses to run"), "{err}");
        assert!(err.contains("1 waitlisted event_participations"), "{err}");

        // Nothing was dropped or recorded and no row was deleted.
        assert!(!phase2_recorded(&db).await);
        for table in DROPPED_TABLES {
            assert!(exists_relation(&db, table).await, "{table} must still exist");
        }
        for (table, column) in DROPPED_COLUMNS {
            assert!(exists_column(&db, table, column).await, "{table}.{column}");
        }
        assert_eq!(count(&db, "event_participations").await, 2);
        assert_eq!(count(&db, "attendee_applications").await, 2);

        // Resolving the waitlist (the operator's job) lets the migration run.
        db.execute_unprepared(
            "UPDATE event_participations SET status = 'rejected', cancelled_at = NULL WHERE id = 21",
        )
        .await
        .expect("reject the waitlisted attendee");
        Migrator::up(&db, Some(1))
            .await
            .expect("Phase 2 runs once no live legacy row remains");
        assert!(phase2_recorded(&db).await);
        assert_eq!(count(&db, "event_participations").await, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_phase2_refuses_live_extra_slot_allocations_and_requested_fallbacks() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_phase2(&db).await;
        seed_pre_phase2(&db).await;

        // A pending attendee with a live (allocated) extra-slot allocation.
        db.execute_unprepared(
            r"
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status)
            VALUES (22, gen_random_uuid(), 10, 4, 'attendee', 'pending');
            INSERT INTO attendee_applications (id, pid, participation_id, participation_type, reason)
            VALUES (500, gen_random_uuid(), 22, 'attendee', 'Needs one of the extra seats');
            INSERT INTO event_extra_slot_allocations
              (pid, event_id, participation_id, application_id, beneficiary_user_id, status,
               granted_by, grant_reason)
            VALUES (gen_random_uuid(), 10, 22, 500, 4, 'allocated', 1, 'Special guest');
            ",
        )
        .await
        .expect("seed a live extra-slot allocation");
        let err = Migrator::up(&db, Some(1))
            .await
            .expect_err("a live extra-slot allocation must block the drop")
            .to_string();
        assert!(err.contains("refuses to run"), "{err}");
        assert!(
            err.contains("1 live (allocated/consumed) event_extra_slot_allocations"),
            "{err}"
        );
        assert!(!phase2_recorded(&db).await);
        assert_eq!(count(&db, "event_extra_slot_allocations").await, 1);

        // Resolved allocations (released) no longer block; a requested fallback intent does.
        db.execute_unprepared(
            r"
            UPDATE event_extra_slot_allocations
               SET status = 'released_withdrawn', released_at = now();
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status)
            VALUES (23, gen_random_uuid(), 10, 3, 'speaker', 'pending');
            INSERT INTO speaker_submissions (id, pid, participation_id, participation_type, topic_title, tags)
            VALUES (600, gen_random_uuid(), 23, 'speaker', 'A talk', '{}');
            INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason, intent_status)
            VALUES (gen_random_uuid(), 600, 'I would attend instead', 'requested');
            ",
        )
        .await
        .expect("seed a requested fallback");
        let err = Migrator::up(&db, Some(1))
            .await
            .expect_err("a requested fallback must block the drop")
            .to_string();
        assert!(err.contains("1 requested speaker_submission_fallbacks"), "{err}");
        assert!(
            !err.contains("event_extra_slot_allocations"),
            "released allocations are not live: {err}"
        );
        assert!(!phase2_recorded(&db).await);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_phase2_keeps_registered_rows_counters_and_historical_allowlists() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_phase2(&db).await;
        seed_pre_phase2(&db).await;
        // Historical e-mail / outbox rows written by the old waitlist flow.
        db.execute_unprepared(
            r"
            INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key)
            VALUES ('waitlist.promoted', 'registration', 20, 'phase2-hist-outbox');
            INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key)
            VALUES (gen_random_uuid(), 'waitlist_promoted', 2, 10, 'p2-u2@example.test', 'phase2-hist-mail');
            INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid)
            VALUES (gen_random_uuid(), 1, 'waitlist.promoted', 'registration', gen_random_uuid());
            ",
        )
        .await
        .expect("seed historical waitlist outbox, e-mail and audit rows");

        Migrator::up(&db, Some(1)).await.expect("Phase 2 migrates");

        assert_eq!(count(&db, "event_participations").await, 1);
        assert_eq!(count(&db, "attendee_applications").await, 1);
        assert_eq!(
            query_scalar_i64(&db, "SELECT registered_count::bigint FROM events WHERE id = 10").await,
            1
        );
        assert_eq!(count(&db, "outbox_events").await, 1);
        assert_eq!(count(&db, "email_notifications").await, 1);
        assert_eq!(count(&db, "admin_audit_logs").await, 1);
        // The restated checks still validate every existing row.
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM pg_constraint WHERE NOT convalidated")
                .await,
            0
        );
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_phase2_fresh_database_has_the_curated_schema_and_invariants() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        Migrator::up(&db, None).await.expect("fresh database migrates fully");
        assert!(phase2_recorded(&db).await);

        // Dropped objects are gone, current ones are present.
        for table in DROPPED_TABLES {
            assert!(!exists_relation(&db, table).await, "{table} must be dropped");
        }
        for (table, column) in DROPPED_COLUMNS {
            assert!(!exists_column(&db, table, column).await, "{table}.{column} must be dropped");
        }
        for name in DROPPED_CONSTRAINTS {
            assert!(!exists_relation(&db, name).await, "{name} must be dropped");
        }
        for name in CURRENT_CONSTRAINTS {
            assert!(exists_relation(&db, name).await, "{name} must exist");
        }
        assert!(exists_column(&db, "attendee_applications", "rejection_notified_at").await);
        for index in [
            "uq_ep_active_attendee_per_event_user",
            "uq_ep_active_speaker_per_event_user",
            "ix_event_participations_pending_queue",
        ] {
            assert!(exists_relation(&db, index).await, "{index} must exist");
        }
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM pg_constraint WHERE NOT convalidated")
                .await,
            0
        );

        // No remaining constraint (other than the historical allowlists) mentions waitlisted.
        let mentioning: Vec<String> = query_all(
            &db,
            "SELECT conname FROM pg_constraint WHERE pg_get_constraintdef(oid) ILIKE '%waitlist%' \
             ORDER BY conname",
        )
        .await
        .iter()
        .map(|r| r.try_get_by_index::<String>(0).unwrap())
        .collect();
        assert_eq!(
            mentioning,
            [
                "ck_admin_audit_logs_action",
                "ck_admin_audit_logs_action_target_pair",
                "ck_email_notifications_type",
                "ck_outbox_events_type"
            ],
            "only the append-only history allowlists may still name waitlist values"
        );

        // Fixture rows.
        db.execute_unprepared(
            r"
            INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
            VALUES (1, gen_random_uuid(), 'fresh-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-1'),
                   (2, gen_random_uuid(), 'fresh-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-2');
            ",
        )
        .await
        .unwrap();
        let event = |extra_cols: &str, extra_vals: &str| {
            format!(
                "INSERT INTO events (pid, title, description, starts_at, ends_at, location_type, venue_name, \
                 capacity, venue_capacity_limit, created_by, status{extra_cols}) \
                 VALUES (gen_random_uuid(), 'E', 'D', now() + interval '3 days', now() + interval '3 days 2 hours', \
                 'in_person', 'V', 10, 20, 1, 'draft'{extra_vals})"
            )
        };
        db.execute_unprepared(&event("", "")).await.expect("plain event insert");
        // capacity stays advisory: registered_count above capacity is not a database error.
        db.execute_unprepared(&event(", registered_count", ", 11"))
            .await
            .expect("registered_count above the advisory capacity");
        let err = rejected(&db, &event(", registered_count", ", -1")).await;
        assert!(err.contains("ck_events_registered_count_nonneg"), "{err}");
        // The restated deadline check no longer knows cancellation_deadline but still guards the rest.
        let err = rejected(&db, &event(", registration_closes_at", ", now() + interval '4 days'")).await;
        assert!(err.contains("ck_events_deadlines"), "{err}");
        let err = rejected(&db, &event(", speaker_materials_closes_at", ", now() + interval '4 days'")).await;
        assert!(err.contains("ck_events_deadlines"), "{err}");
        let err = rejected(&db, &event(", cancellation_deadline", ", now()")).await;
        assert!(err.contains("cancellation_deadline"), "{err}");

        // The participation status check rejects waitlisted and accepts the curated statuses.
        let event_id = query_scalar_i64(&db, "SELECT min(id)::bigint FROM events").await;
        let participation = |ptype: &str, status: &str, user: i64| {
            format!(
                "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status) \
                 VALUES (gen_random_uuid(), {event_id}, {user}, '{ptype}', '{status}')"
            )
        };
        let err = rejected(&db, &participation("attendee", "waitlisted", 2)).await;
        assert!(err.contains("ck_event_participations_status"), "{err}");
        let err = rejected(&db, &participation("speaker", "waitlisted", 2)).await;
        assert!(err.contains("ck_event_participations_status"), "{err}");
        let err = rejected(&db, &participation("attendee", "approved", 2)).await;
        assert!(err.contains("ck_event_participations_status"), "{err}");
        db.execute_unprepared(&participation("attendee", "pending", 2))
            .await
            .expect("pending attendee");
        // One active attendee row per event and user (per-type partial unique index).
        let err = rejected(&db, &participation("attendee", "registered", 2)).await;
        assert!(err.contains("uq_ep_active_attendee_per_event_user"), "{err}");
        // An attendee and a speaker row of the same user coexist (independent per-type activity).
        db.execute_unprepared(&participation("speaker", "pending", 2))
            .await
            .expect("speaker row next to the attendee row");
        let err = rejected(&db, &participation("speaker", "approved", 2)).await;
        assert!(err.contains("uq_ep_active_speaker_per_event_user"), "{err}");

        // Historical allowlists keep accepting the legacy values.
        db.execute_unprepared(
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key) \
             VALUES ('waitlist.promoted', 'registration', 1, 'phase2-fresh-outbox')",
        )
        .await
        .expect("legacy outbox type stays valid");
        let def = query_scalar_string(
            &db,
            "SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conname = 'ck_email_notifications_type'",
        )
        .await;
        for legacy in ["waitlist_joined", "waitlist_promoted", "extra_slot_allocated", "speaker_fallback_unavailable"] {
            assert!(def.contains(legacy), "ck_email_notifications_type lost `{legacy}`");
        }
        for current in ["attendee_registration_revoked", "admin_finalize_reminder"] {
            assert!(def.contains(current), "ck_email_notifications_type lost `{current}`");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_phase2_is_forward_only() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        Migrator::up(&db, None)
            .await
            .expect("fresh database migrates fully");
        Migrator::down(&db, Some(2))
            .await
            .expect("user_sessions and add_attendee_revoked_status must roll back cleanly");
        let err = Migrator::down(&db, Some(1))
            .await
            .expect_err("Phase 2 must refuse to roll back")
            .to_string();
        assert!(err.contains("forward-only"), "{err}");
        assert!(phase2_recorded(&db).await);
        assert!(!exists_relation(&db, "event_extra_slot_allocations").await);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_phase2_app_truncate_clears_the_final_schema() {
    with_isolated_migration_db(|db, db_url, _admin_url| async move {
        Migrator::up(&db, None).await.expect("fresh database migrates fully");
        db.execute_unprepared(
            r"
            INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
            VALUES (1, gen_random_uuid(), 'trunc-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-1'),
                   (2, gen_random_uuid(), 'trunc-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-2');
            INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                                capacity, registered_count, venue_capacity_limit, created_by, status)
            VALUES (10, gen_random_uuid(), 'T', 'D', now() + interval '3 days', now() + interval '3 days 2 hours',
                    'in_person', 'V', 10, 0, 20, 1, 'draft');
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status)
            VALUES (20, gen_random_uuid(), 10, 2, 'attendee', 'pending');
            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason)
            VALUES (gen_random_uuid(), 20, 'attendee', 'Truncate must clear this application');
            ",
        )
        .await
        .expect("seed the final schema");

        let boot = boot_for_db(&db_url).await;
        App::truncate(&boot.app_context)
            .await
            .expect("App::truncate matches the Phase 2 schema (no dropped tables)");
        for table in ["attendee_applications", "event_participations", "events", "users"] {
            assert_eq!(count(&db, table).await, 0, "{table} not truncated");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_add_attendee_revoked_status_backfills_admin_revokes() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list migrations");
        let steps = pending
            .iter()
            .position(|m| m.name().contains("add_attendee_revoked_status"))
            .expect("add_attendee_revoked_status migration must be present");
        Migrator::up(&db, Some(u32::try_from(steps).unwrap()))
            .await
            .expect("apply migrations prior to add_attendee_revoked_status");

        db.execute_unprepared(
            r"
            INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
            VALUES
              (1, gen_random_uuid(), 'rev-mig-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-m1'),
              (2, gen_random_uuid(), 'rev-mig-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-m2'),
              (3, gen_random_uuid(), 'rev-mig-u3@example.test',  'pw', 'U3',    'user',  'active', now(), 'k-m3');

            INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                                capacity, registered_count, venue_capacity_limit, created_by, status, published_at)
            VALUES (10, gen_random_uuid(), 'Mig', 'Desc', now() + interval '3 days',
                    now() + interval '3 days 2 hours', 'in_person', 'Hall', 10, 0, 50, 1, 'published', now() - interval '1 day');

            -- Legacy admin-revoked row stored as status='rejected' with cancel audit fields:
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status,
                                              cancelled_at, cancelled_from_status, cancelled_by, cancel_reason)
            VALUES (20, gen_random_uuid(), 10, 2, 'attendee', 'rejected', now(), 'registered', 'admin', 'Revoked seat');

            -- Ordinary application rejection stored with NULL cancel audit fields:
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status)
            VALUES (21, gen_random_uuid(), 10, 3, 'attendee', 'rejected');
            ",
        )
        .await
        .expect("seed pre-revoked-split rows");

        Migrator::up(&db, None)
            .await
            .expect("add_attendee_revoked_status applies and validates");

        let rev_status = query_scalar_string(
            &db,
            "SELECT status FROM event_participations WHERE id = 20",
        )
        .await;
        let rej_status = query_scalar_string(
            &db,
            "SELECT status FROM event_participations WHERE id = 21",
        )
        .await;
        assert_eq!(rev_status, "revoked");
        assert_eq!(rej_status, "rejected");
    })
    .await;
}
