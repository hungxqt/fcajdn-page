//! Curated registration, Phase 1 migration (`m20261120_123145_curated_registration_phase1`,
//! plan sections 2.1, 2.2, 2.10, `T-01` .. `T-05`):
//! the event-data wipe and its guard, the relaxed capacity constraints, the per-type active
//! unique indexes, the restated allowlists and the new columns.
//!
//! Every test is `#[serial]`: they share one isolated database name and the process environment
//! variable `EVENT_DATA_WIPE_CONFIRM`.

use std::collections::BTreeSet;

use event_platform::models::event_participations::{
    active_statuses_for, ParticipationType, RegistrationStatus, SpeakerParticipationStatus,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    migrate_to_pre_curated, migrate_to_pre_phase2, query_all, query_scalar_bool, query_scalar_i64,
    query_scalar_string, with_isolated_migration_db,
};

const CONFIRM_ENV: &str = "EVENT_DATA_WIPE_CONFIRM";

/// Sets `EVENT_DATA_WIPE_CONFIRM` for the test body and removes it afterwards (also on panic).
struct WipeEnv;

impl WipeEnv {
    fn confirmed() -> Self {
        std::env::set_var(CONFIRM_ENV, "yes");
        Self
    }

    fn unset() -> Self {
        std::env::remove_var(CONFIRM_ENV);
        Self
    }
}

impl Drop for WipeEnv {
    fn drop(&mut self) {
        std::env::remove_var(CONFIRM_ENV);
    }
}

/// Run `sql`, expect a database error and return its text.
async fn rejected(db: &DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
        .to_string()
}

async fn expect_constraint(db: &DatabaseConnection, sql: &str, constraint: &str) {
    let err = rejected(db, sql).await;
    assert!(
        err.contains(constraint),
        "expected `{constraint}`, got: {err}\nsql: {sql}"
    );
}

async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    query_scalar_i64(db, &format!("SELECT count(*)::bigint FROM {table}")).await
}

const WIPED_TABLES: [&str; 16] = [
    "event_check_ins",
    "event_tickets",
    "speaker_session_feedbacks",
    "event_feedbacks",
    "attendee_approval_priority_audits",
    "event_extra_slot_allocations",
    "event_capacity_audits",
    "attendee_applications",
    "speaker_submission_files",
    "speaker_submission_fallbacks",
    "speaker_submissions",
    "event_participations",
    "event_banners",
    "email_notifications",
    "outbox_events",
    "events",
];

/// Seed the pre-curated schema with rows in every wiped table family that can be built from
/// plain SQL, plus rows in kept tables. Includes a `speaker_fallback` application that references
/// a speaker submission (the ordering the Task 0 report corrected: applications before
/// submissions).
async fn seed_pre_curated(db: &DatabaseConnection) {
    db.execute_unprepared(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (100, gen_random_uuid(), 'wipe-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-100'),
          (101, gen_random_uuid(), 'wipe-u1@example.test',  'pw', 'U1',    'user',  'active', now(), 'k-101'),
          (102, gen_random_uuid(), 'wipe-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-102'),
          (103, gen_random_uuid(), 'wipe-u3@example.test',  'pw', 'U3',    'user',  'active', now(), 'k-103');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, registered_count, general_registered_count, venue_capacity_limit,
                            created_by, status, published_at)
        VALUES (200, gen_random_uuid(), 'Wipe me', 'Desc', now() + interval '3 days',
                now() + interval '3 days 2 hours', 'in_person', 'Hall', 10, 1, 1, 50, 100, 'published',
                now() - interval '1 day');

        INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, capacity_source)
        VALUES
          (301, gen_random_uuid(), 200, 101, 'attendee', 'registered', 'general'),
          (302, gen_random_uuid(), 200, 102, 'speaker',  'pending',    NULL),
          (303, gen_random_uuid(), 200, 103, 'attendee', 'pending',    NULL);

        INSERT INTO speaker_submissions (id, pid, participation_id, participation_type, topic_title, tags)
        VALUES (400, gen_random_uuid(), 302, 'speaker', 'A talk to wipe', '{}');

        INSERT INTO attendee_applications (pid, participation_id, participation_type, reason,
                                           source_type, source_speaker_submission_id)
        VALUES
          (gen_random_uuid(), 301, 'attendee', 'Reason 301 valid', 'direct', NULL),
          (gen_random_uuid(), 303, 'attendee', 'Reason 303 valid', 'speaker_fallback', 400);

        INSERT INTO event_banners (pid, event_id, event_pid, uploaded_by, attempt_id, object_key, status,
                                   base_version, content_type, size_bytes, width, height, sha256,
                                   upload_expires_at)
        SELECT gen_random_uuid(), 200, e.pid, 100, gen_random_uuid(), 'event-banners/wipe-test/a.jpg',
               'pending', 0, 'image/webp', 1000, 100, 100, repeat('a', 64), now() + interval '1 hour'
          FROM events e WHERE e.id = 200;

        INSERT INTO speaker_submission_files (pid, submission_id, uploaded_by, object_key, original_filename,
                                              file_kind, content_type, declared_size_bytes, status,
                                              upload_expires_at)
        VALUES (gen_random_uuid(), 400, 102, 'slides/wipe-test/a.pdf', 'a.pdf', 'pdf', 'application/pdf',
                1000, 'pending', now() + interval '1 hour');

        INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound)
        VALUES ('event.published', 'event', 200, 'wipe-test-outbox', 103);

        INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key)
        VALUES (gen_random_uuid(), 'event_published', 101, 200, 'wipe-u1@example.test', 'wipe-test-mail');

        -- Kept tables.
        INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid)
        VALUES (gen_random_uuid(), 100, 'event.published', 'event', gen_random_uuid());
        INSERT INTO notification_preferences (user_id, notification_type, email_enabled)
        VALUES (101, 'event_published', true);
        ",
    )
    .await
    .expect("seed the pre-curated schema");
}

#[tokio::test]
#[serial]
async fn tc_curated_wipe_guard_refuses_a_non_empty_domain_without_confirmation() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_curated(&db).await.expect("pre-curated schema");
        seed_pre_curated(&db).await;

        let _env = WipeEnv::unset();
        let err = Migrator::up(&db, Some(1))
            .await
            .expect_err("the wipe must refuse without EVENT_DATA_WIPE_CONFIRM");
        let text = err.to_string();
        assert!(text.contains(CONFIRM_ENV), "{text}");
        assert!(text.contains("refusing to wipe"), "{text}");

        // Nothing changed: the migration is not recorded and no row was deleted.
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version LIKE '%curated_registration_phase1')"
            )
            .await
        );
        assert_eq!(count(&db, "events").await, 1);
        assert_eq!(count(&db, "event_participations").await, 3);
        assert_eq!(count(&db, "attendee_applications").await, 2);

        // Any value other than exactly `yes` is refused too.
        std::env::set_var(CONFIRM_ENV, "true");
        Migrator::up(&db, Some(1))
            .await
            .expect_err("only `yes` confirms the wipe");
        assert_eq!(count(&db, "events").await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_curated_wipe_with_confirmation_empties_the_event_domain_and_keeps_accounts() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        migrate_to_pre_curated(&db).await.expect("pre-curated schema");
        seed_pre_curated(&db).await;
        for table in WIPED_TABLES {
            if matches!(
                table,
                "event_check_ins"
                    | "event_tickets"
                    | "speaker_session_feedbacks"
                    | "event_feedbacks"
                    | "attendee_approval_priority_audits"
                    | "event_extra_slot_allocations"
                    | "event_capacity_audits"
                    | "speaker_submission_fallbacks"
            ) {
                continue;
            }
            assert!(count(&db, table).await > 0, "{table} was not seeded");
        }

        let _env = WipeEnv::confirmed();
        Migrator::up(&db, Some(1))
            .await
            .expect("the wipe succeeds with EVENT_DATA_WIPE_CONFIRM=yes");

        for table in WIPED_TABLES {
            assert_eq!(count(&db, table).await, 0, "{table} must be empty");
        }
        // Kept tables are untouched.
        assert_eq!(count(&db, "users").await, 4);
        assert_eq!(count(&db, "admin_audit_logs").await, 1);
        assert_eq!(count(&db, "notification_preferences").await, 1);
        assert_eq!(count(&db, "seaql_migrations").await, 35);

        // Foreign keys are intact: every constraint is validated and the new schema applied.
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM pg_constraint WHERE NOT convalidated"
            )
            .await,
            0
        );
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                  WHERE table_name = 'events' AND column_name = 'registration_opens_at')"
            )
            .await
        );
        let fk_to_users = query_scalar_i64(
            &db,
            "SELECT count(*)::bigint FROM pg_constraint c \
               JOIN pg_class t ON t.oid = c.conrelid \
              WHERE c.contype = 'f' AND c.confrelid = 'users'::regclass \
                AND t.relname IN ('events', 'event_participations')",
        )
        .await;
        assert!(fk_to_users >= 3, "fks to users survive the wipe: {fk_to_users}");

        // The new constraints apply cleanly to the now empty tables: an event can be created.
        db.execute_unprepared(
            "INSERT INTO events (pid, title, description, starts_at, ends_at, location_type, venue_name, \
             capacity, venue_capacity_limit, created_by, status) \
             VALUES (gen_random_uuid(), 'After', 'D', now() + interval '2 days', now() + interval '2 days 1 hour', \
             'in_person', 'V', 10, 10, 100, 'draft')",
        )
        .await
        .expect("event insert after the wipe");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_curated_wipe_on_an_empty_database_needs_no_confirmation() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let _env = WipeEnv::unset();
        Migrator::up(&db, None)
            .await
            .expect("fresh databases migrate without EVENT_DATA_WIPE_CONFIRM");
        assert_eq!(
            count(&db, "seaql_migrations").await,
            i64::try_from(Migrator::migrations().len()).expect("migration count fits i64")
        );
        // Accounts alone (a kept table) never trigger the guard.
        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, name, api_key) \
             VALUES (gen_random_uuid(), 'only-user@example.test', 'pw', 'U', 'k-only')",
        )
        .await
        .unwrap();
        assert_eq!(count(&db, "users").await, 1);
    })
    .await;
}

async fn insert_user(db: &DatabaseConnection, id: i64, role: &str) {
    db.execute_unprepared(&format!(
        "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key) \
         VALUES ({id}, gen_random_uuid(), 'curated-{id}@example.test', 'pw', 'U{id}', '{role}', 'active', now(), 'k-{id}')"
    ))
    .await
    .expect("insert user");
}

async fn insert_event(db: &DatabaseConnection, id: i64, extra_cols: &str, extra_vals: &str) {
    db.execute_unprepared(&format!(
        "INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, \
         capacity, venue_capacity_limit, created_by, status{extra_cols}) \
         VALUES ({id}, gen_random_uuid(), 'E{id}', 'D', now() + interval '10 days', \
         now() + interval '10 days 2 hours', 'in_person', 'V', 2, 5, 100, 'draft'{extra_vals})"
    ))
    .await
    .expect("insert event");
}

async fn insert_participation(
    db: &DatabaseConnection,
    id: i64,
    event: i64,
    user: i64,
    kind: &str,
    status: &str,
) {
    let cancelled = if status == "cancelled" || status == "withdrawn" {
        "now()"
    } else {
        "NULL"
    };
    db.execute_unprepared(&format!(
        "INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, cancelled_at) \
         VALUES ({id}, gen_random_uuid(), {event}, {user}, '{kind}', '{status}', {cancelled})"
    ))
    .await
    .unwrap_or_else(|e| panic!("insert participation {kind}/{status}: {e}"));
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_curated_event_constraints_are_advisory_for_capacity_and_strict_for_relations() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let _env = WipeEnv::unset();
        migrate_to_pre_phase2(&db).await.expect("full migration up to Phase 2");
        insert_user(&db, 100, "admin").await;
        insert_event(&db, 200, "", "").await;

        // The dropped CHECKs: over-capacity and over-speaker-limit are NOT rejected any more.
        db.execute_unprepared(
            "UPDATE events SET registered_count = 4, general_registered_count = 4 WHERE id = 200",
        )
        .await
        .expect("registered_count above capacity (4 > 2) is allowed");
        db.execute_unprepared("UPDATE events SET max_speakers = 1, approved_speaker_count = 3 WHERE id = 200")
            .await
            .expect("approved_speaker_count above max_speakers is allowed");
        db.execute_unprepared("UPDATE events SET registered_count = 0, general_registered_count = 0, \
             approved_speaker_count = 0 WHERE id = 200")
            .await
            .unwrap();

        // The non-negativity halves stay.
        expect_constraint(
            &db,
            "UPDATE events SET approved_speaker_count = -1 WHERE id = 200",
            "ck_events_approved_speaker_count_nonneg",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE events SET registered_count = -1, general_registered_count = -1 WHERE id = 200",
            "ck_events_",
        )
        .await;

        // venue_capacity_limit is required and covers the target.
        let err = rejected(
            &db,
            "INSERT INTO events (pid, title, description, starts_at, ends_at, location_type, venue_name, \
             capacity, created_by, status) VALUES (gen_random_uuid(), 'x', 'd', now() + interval '2 days', \
             now() + interval '2 days 1 hour', 'in_person', 'V', 2, 100, 'draft')",
        )
        .await;
        assert!(err.contains("venue_capacity_limit") && err.contains("null"), "{err}");
        expect_constraint(
            &db,
            "UPDATE events SET capacity = 6 WHERE id = 200",
            "ck_events_venue_capacity_limit",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE events SET venue_capacity_limit = 100001, capacity = 3 WHERE id = 200",
            "ck_events_venue_capacity_limit_range",
        )
        .await;
        db.execute_unprepared("UPDATE events SET capacity = 5 WHERE id = 200")
            .await
            .expect("capacity == venue_capacity_limit is allowed");
        db.execute_unprepared("UPDATE events SET capacity = 2 WHERE id = 200")
            .await
            .unwrap();

        // registration_opens_at < registration_closes_at <= starts_at.
        expect_constraint(
            &db,
            "UPDATE events SET registration_opens_at = now() + interval '5 days', \
             registration_closes_at = now() + interval '5 days' WHERE id = 200",
            "ck_events_registration_window",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE events SET registration_closes_at = now() + interval '11 days' WHERE id = 200",
            "ck_events_deadlines",
        )
        .await;
        db.execute_unprepared(
            "UPDATE events SET registration_opens_at = now() + interval '1 day', \
             registration_closes_at = now() + interval '6 days' WHERE id = 200",
        )
        .await
        .expect("a valid window");
        // Speaker deadline <= registration deadline while speakers are enabled.
        expect_constraint(
            &db,
            "UPDATE events SET speaker_application_closes_at = now() + interval '7 days' WHERE id = 200",
            "ck_events_speaker_deadline_order",
        )
        .await;
        db.execute_unprepared(
            "UPDATE events SET speaker_applications_enabled = false, \
             speaker_application_closes_at = now() + interval '7 days' WHERE id = 200",
        )
        .await
        .expect("the relation is not enforced while speakers are disabled");
        db.execute_unprepared(
            "UPDATE events SET speaker_applications_enabled = true, \
             speaker_application_closes_at = now() + interval '5 days' WHERE id = 200",
        )
        .await
        .expect("speaker deadline before the registration deadline");

        // New columns: selection note, finalize pair.
        expect_constraint(
            &db,
            &format!(
                "UPDATE events SET selection_criteria_note = '{}' WHERE id = 200",
                "x".repeat(2001)
            ),
            "ck_events_selection_criteria_note",
        )
        .await;
        db.execute_unprepared(&format!(
            "UPDATE events SET selection_criteria_note = '{}' WHERE id = 200",
            "x".repeat(2000)
        ))
        .await
        .unwrap();
        expect_constraint(
            &db,
            "UPDATE events SET finalized_at = now() WHERE id = 200",
            "ck_events_finalized_pair",
        )
        .await;
        db.execute_unprepared(
            "UPDATE events SET finalized_at = now(), finalized_by = 100, finalize_reminder_sent_at = now() \
             WHERE id = 200",
        )
        .await
        .expect("finalized_at and finalized_by together");

        // The dropped constraints are really gone.
        for gone in ["ck_events_general_registered_range", "ck_events_approved_speaker_count_range"] {
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!("SELECT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = '{gone}')")
                )
                .await,
                "{gone} must be dropped"
            );
        }
    })
    .await;
}

fn quoted_values(def: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = def;
    while let Some(start) = rest.find('\'') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('\'') else { break };
        out.insert(after[..end].to_string());
        rest = &after[end + 1..];
    }
    out
}

#[tokio::test]
#[serial]
async fn tc_curated_active_index_predicates_equal_the_state_machine_active_sets() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let _env = WipeEnv::unset();
        migrate_to_pre_phase2(&db).await.expect("full migration up to Phase 2");
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'uq_event_participations_active')"
            )
            .await,
            "the single active index is replaced"
        );

        for (index, kind) in [
            ("uq_ep_active_attendee_per_event_user", ParticipationType::Attendee),
            ("uq_ep_active_speaker_per_event_user", ParticipationType::Speaker),
        ] {
            let def = query_scalar_string(
                &db,
                &format!("SELECT indexdef FROM pg_indexes WHERE indexname = '{index}'"),
            )
            .await;
            assert!(def.contains("UNIQUE") && def.contains("(event_id, user_id)"), "{def}");
            let predicate = def.split(" WHERE ").nth(1).expect("partial index");
            let mut in_index = quoted_values(predicate);
            // The first literal is the participation type, the rest the status list.
            assert!(in_index.remove(kind.as_str()), "{index} must be scoped to {}", kind.as_str());

            let state_machine: BTreeSet<String> = match kind {
                ParticipationType::Attendee => RegistrationStatus::ALL
                    .iter()
                    .filter(|s| s.is_active())
                    .map(|s| s.as_str().to_string())
                    .collect(),
                ParticipationType::Speaker => SpeakerParticipationStatus::ALL
                    .iter()
                    .filter(|s| s.is_active())
                    .map(|s| s.as_str().to_string())
                    .collect(),
                ParticipationType::CoSpeaker => {
                    unreachable!("co_speaker index is introduced in Wave 5")
                }
            };
            let constants: BTreeSet<String> = active_statuses_for(kind)
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(in_index, state_machine, "{index} vs the state machine");
            assert_eq!(in_index, constants, "{index} vs the constants");
        }
        // The speaker set includes `revision_requested`.
        let speaker_def = query_scalar_string(
            &db,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'uq_ep_active_speaker_per_event_user'",
        )
        .await;
        assert!(speaker_def.contains("revision_requested"), "{speaker_def}");
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_curated_one_active_row_per_type_and_capacity_source_rules() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let _env = WipeEnv::unset();
        migrate_to_pre_phase2(&db).await.expect("full migration up to Phase 2");
        insert_user(&db, 100, "admin").await;
        insert_user(&db, 101, "user").await;
        insert_event(&db, 200, "", "").await;

        // An attendee application and a speaker proposal can be active together.
        insert_participation(&db, 1, 200, 101, "attendee", "pending").await;
        insert_participation(&db, 2, 200, 101, "speaker", "pending").await;

        // A second active row of the same type is rejected by the matching index.
        expect_constraint(
            &db,
            "INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status) \
             VALUES (1001, gen_random_uuid(), 200, 101, 'attendee', 'registered')",
            "uq_ep_active_attendee_per_event_user",
        )
        .await;
        for status in ["pending", "revision_requested", "approved"] {
            expect_constraint(
                &db,
                &format!(
                    "INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status) \
                     VALUES (1002, gen_random_uuid(), 200, 101, 'speaker', '{status}')"
                ),
                "uq_ep_active_speaker_per_event_user",
            )
            .await;
        }
        // Inactive rows never collide.
        insert_participation(&db, 3, 200, 101, "attendee", "rejected").await;
        insert_participation(&db, 4, 200, 101, "attendee", "cancelled").await;
        insert_participation(&db, 5, 200, 101, "speaker", "rejected").await;
        insert_participation(&db, 6, 200, 101, "speaker", "revoked").await;

        // capacity_source (T-01): registered/cancelled attendee NULL or general; others NULL.
        db.execute_unprepared(
            "UPDATE event_participations SET status = 'registered', capacity_source = 'general' WHERE id = 1",
        )
        .await
        .expect("registered + general");
        db.execute_unprepared("UPDATE event_participations SET capacity_source = NULL WHERE id = 1")
            .await
            .expect("registered + NULL");
        expect_constraint(
            &db,
            "UPDATE event_participations SET capacity_source = 'targeted_extra' WHERE id = 1",
            "ck_event_participations_capacity_source",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE event_participations SET capacity_source = 'general' WHERE id = 3",
            "ck_event_participations_capacity_source",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE event_participations SET capacity_source = 'general' WHERE id = 2",
            "ck_event_participations_capacity_source",
        )
        .await;
        db.execute_unprepared("UPDATE event_participations SET capacity_source = 'general' WHERE id = 4")
            .await
            .expect("cancelled attendee may keep general");

        // Cancel log: only on cancelled attendee rows, with allowed values.
        db.execute_unprepared(
            "UPDATE event_participations SET cancelled_from_status = 'registered', cancelled_by = 'user', \
             cancel_reason = 'Bận việc đột xuất' WHERE id = 4",
        )
        .await
        .expect("cancel log on a cancelled attendee");
        expect_constraint(
            &db,
            "UPDATE event_participations SET cancelled_by = 'user' WHERE id = 1",
            "ck_event_participations_cancel_log_status",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE event_participations SET cancelled_by = 'nobody' WHERE id = 4",
            "ck_event_participations_cancelled_by",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE event_participations SET cancelled_from_status = 'rejected' WHERE id = 4",
            "ck_event_participations_cancelled_from_status",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE event_participations SET cancel_reason = '   ' WHERE id = 4",
            "ck_event_participations_cancel_reason",
        )
        .await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_curated_allowlists_columns_and_profile_constraints() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let _env = WipeEnv::unset();
        migrate_to_pre_phase2(&db).await.expect("full migration up to Phase 2");
        insert_user(&db, 100, "admin").await;
        insert_user(&db, 101, "user").await;
        insert_event(&db, 200, "", "").await;
        insert_participation(&db, 1, 200, 101, "attendee", "pending").await;
        insert_participation(&db, 2, 200, 100, "speaker", "pending").await;

        // attendee_applications: admin_added has no speaker submission; unknown sources fail.
        db.execute_unprepared(
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, source_type, \
             rejection_notified_at) VALUES (gen_random_uuid(), 1, 'attendee', 'Manually added by an organizer', \
             'admin_added', now())",
        )
        .await
        .expect("admin_added with a NULL speaker submission");
        db.execute_unprepared(
            "INSERT INTO speaker_submissions (id, pid, participation_id, participation_type, topic_title, tags, private_notes) \
             VALUES (900, gen_random_uuid(), 2, 'speaker', 'A talk', '{}', 'ghi chú riêng')",
        )
        .await
        .expect("private_notes");
        expect_constraint(
            &db,
            &format!("UPDATE speaker_submissions SET private_notes = '{}' WHERE id = 900", "x".repeat(4001)),
            "ck_speaker_submissions_private_notes",
        )
        .await;
        expect_constraint(
            &db,
            "UPDATE attendee_applications SET source_type = 'admin_added', source_speaker_submission_id = 900",
            "ck_attendee_applications_source_pair",
        )
        .await;
        // Both source checks reject an unknown source; PostgreSQL reports the first failing one.
        expect_constraint(
            &db,
            "UPDATE attendee_applications SET source_type = 'bogus'",
            "ck_attendee_applications_source_",
        )
        .await;

        // outbox_events: the FULL restated allowlist, including the speaker revoke/revision types
        // that m20261902 alone would have lost.
        for event_type in [
            "event.published", "event.cancelled", "event.schedule_changed", "event.reminder_24h",
            "attendee_application.received", "attendee_application.reviewed", "waitlist.joined",
            "waitlist.promoted", "speaker_fallback.unavailable", "speaker_submission.received",
            "speaker_submission.reviewed", "extra_slot.allocated", "admin.stalled_pending_alert",
            "speaker_submission.revoked", "speaker_submission.revision_requested",
            "admin.finalize_reminder", "attendee_registration.revoked",
        ] {
            db.execute_unprepared(&format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, fanout_upper_bound) \
                 VALUES ('{event_type}', 'event', 200, 'dk-{event_type}', 101)"
            ))
            .await
            .unwrap_or_else(|e| panic!("outbox type {event_type}: {e}"));
        }
        expect_constraint(
            &db,
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key) \
             VALUES ('bogus.type', 'event', 200, 'dk-bogus')",
            "ck_outbox_events_type",
        )
        .await;
        expect_constraint(
            &db,
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key) \
             VALUES ('admin.finalize_reminder', 'event', 200, 'dk-no-bound')",
            "ck_outbox_events_fanout_bound",
        )
        .await;
        db.execute_unprepared(
            "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key) \
             VALUES ('attendee_registration.revoked', 'attendee_application', 1, 'dk-revoked-unbounded')",
        )
        .await
        .expect("the revoke mail is single-recipient: no fan-out bound");

        // email_notifications: the FULL restated allowlist.
        for notification_type in [
            "event_published", "event_cancelled", "event_schedule_changed", "event_reminder_24h",
            "attendee_application_received", "attendee_application_reviewed", "waitlist_joined",
            "waitlist_promoted", "speaker_fallback_unavailable", "speaker_submission_received",
            "speaker_submission_reviewed", "extra_slot_allocated", "admin_stalled_pending_alert",
            "speaker_submission_revoked", "speaker_submission_revision_requested",
            "admin_finalize_reminder", "attendee_registration_revoked",
        ] {
            db.execute_unprepared(&format!(
                "INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key) \
                 VALUES (gen_random_uuid(), '{notification_type}', 101, 200, 'curated-101@example.test', 'mk-{notification_type}')"
            ))
            .await
            .unwrap_or_else(|e| panic!("email type {notification_type}: {e}"));
        }
        expect_constraint(
            &db,
            "INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key) \
             VALUES (gen_random_uuid(), 'bogus_type', 101, 200, 'x@example.test', 'mk-bogus')",
            "ck_email_notifications_type",
        )
        .await;

        // admin_audit_logs: new actions with their target types, legacy action still allowed.
        for (action, target) in [
            ("event.finalized", "event"),
            ("attendee.manually_added", "registration"),
            ("attendee.revoked", "registration"),
            ("waitlist.promoted", "registration"),
        ] {
            db.execute_unprepared(&format!(
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid) \
                 VALUES (gen_random_uuid(), 100, '{action}', '{target}', gen_random_uuid())"
            ))
            .await
            .unwrap_or_else(|e| panic!("audit {action}: {e}"));
        }
        expect_constraint(
            &db,
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid) \
             VALUES (gen_random_uuid(), 100, 'attendee.revoked', 'user', gen_random_uuid())",
            "ck_admin_audit_logs_action_target_pair",
        )
        .await;
        expect_constraint(
            &db,
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid) \
             VALUES (gen_random_uuid(), 100, 'attendee.deleted', 'registration', gen_random_uuid())",
            "ck_admin_audit_logs_action",
        )
        .await;

        // users profile: nullable columns, value sets and https links enforced.
        db.execute_unprepared(
            "UPDATE users SET occupation_status = 'working', school_name = NULL, cloud_experience_band = '1_3', \
             job_title = 'Cloud engineer', company_name = 'FCAJ', \
             linkedin_url = 'https://www.linkedin.com/in/x', facebook_url = 'HTTPS://facebook.com/x' WHERE id = 101",
        )
        .await
        .expect("valid profile");
        assert!(
            query_scalar_bool(
                &db,
                "SELECT occupation_status IS NULL AND linkedin_url IS NULL FROM users WHERE id = 100"
            )
            .await,
            "profile columns are nullable"
        );
        expect_constraint(&db, "UPDATE users SET occupation_status = 'retired' WHERE id = 101", "ck_users_occupation_status").await;
        expect_constraint(&db, "UPDATE users SET cloud_experience_band = '10' WHERE id = 101", "ck_users_cloud_experience_band").await;
        for bad in ["http://x.test/a", "https://", "https:///p", "https://a b.test", "javascript:alert(1)"] {
            expect_constraint(&db, &format!("UPDATE users SET linkedin_url = '{bad}' WHERE id = 101"), "ck_users_linkedin_url").await;
            expect_constraint(&db, &format!("UPDATE users SET facebook_url = '{bad}' WHERE id = 101"), "ck_users_facebook_url").await;
        }
        let prefix = "https://example.test/";
        let too_long = format!("{prefix}{}", "a".repeat(512 - prefix.len() + 1));
        let err = rejected(&db, &format!("UPDATE users SET linkedin_url = '{too_long}' WHERE id = 101")).await;
        assert!(err.contains("too long"), "{err}");
        let exact = format!("{prefix}{}", "a".repeat(512 - prefix.len()));
        db.execute_unprepared(&format!("UPDATE users SET linkedin_url = '{exact}' WHERE id = 101"))
            .await
            .expect("512 characters fit");

        // Sanity: the migration left the column set the entities will be generated from.
        let cols = query_all(
            &db,
            "SELECT column_name FROM information_schema.columns WHERE table_name = 'users' \
              AND column_name IN ('occupation_status','school_name','cloud_experience_band','job_title',\
              'company_name','linkedin_url','facebook_url')",
        )
        .await;
        assert_eq!(cols.len(), 7);
    })
    .await;
}
