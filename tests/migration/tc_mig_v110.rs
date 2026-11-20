//! v1.10 Forward-Only Migration Backfill, Schema Constraints & Least-Privilege `harden.sql` Tests
//! (`TC-MIG-17..19`, design `6.20`, `15.14.1` gates `V94`, `V100`, `19.2.9`).
//!
//! Seeds pre-`v1.10` (`Migrator::up(db, Some(25))`) data spanning upcoming `published`, historical
//! `completed`, and `cancelled` events (`registered`, `pending`, `waitlisted`, `rejected`,
//! post-approval `cancelled`, pre-approval `cancelled`, `speaker`, and promotions via `auto_fifo`,
//! `admin_fifo`, `admin_override`), applies `m20261901` + `m20261902`, and verifies:
//! 1. Backfill accuracy of `general_registered_count`, `extra_registered_count`,
//!    `allocated_extra_count`, `capacity_source`, and `promotion_mode`.
//! 2. DB `CHECK` & partial `UNIQUE` constraints on the expanded and newly created tables.
//! 3. `deploy/postgres/roles.sql` + `deploy/postgres/harden.sql` runtime privileges (`app_runtime`
//!    denied `UPDATE`/`DELETE` on `event_capacity_audits` & `attendee_approval_priority_audits`,
//!    and denied `DELETE` on `event_extra_slot_allocations`).

use std::fs;

use event_platform::models::events::Model as EventModel;
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, Database};
use serial_test::serial;

use super::harness::{
    query_one, query_scalar_bool, query_scalar_i64, query_scalar_string, repo_path,
    with_isolated_migration_db,
};
use crate::migration::harness::migrate_to_pre_curated;

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn tc_mig_17_to_19_v110_backfill_constraints_and_runtime_role_hardening() {
    with_isolated_migration_db(|db, db_url, admin_url| async move {
        // 1. Migrate up to step 25 (v1.9 post-event feedback — immediately before m20261901).
        Migrator::up(&db, Some(25))
            .await
            .expect("apply pre-v1.10 migrations (steps 1..=25)");

        // 2. Seed pre-v1.10 historical & live data across `published`, `completed`, and `cancelled` events.
        db.execute_unprepared(
            r"
            INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
            VALUES
              (100, gen_random_uuid(), 'mig110-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-100'),
              (101, gen_random_uuid(), 'mig110-u1@example.test',  'pw', 'U1',    'user',  'active', now(), 'k-101'),
              (102, gen_random_uuid(), 'mig110-u2@example.test',  'pw', 'U2',    'user',  'active', now(), 'k-102'),
              (103, gen_random_uuid(), 'mig110-u3@example.test',  'pw', 'U3',    'user',  'active', now(), 'k-103'),
              (104, gen_random_uuid(), 'mig110-u4@example.test',  'pw', 'U4',    'user',  'active', now(), 'k-104'),
              (105, gen_random_uuid(), 'mig110-u5@example.test',  'pw', 'U5',    'user',  'active', now(), 'k-105'),
              (106, gen_random_uuid(), 'mig110-u6@example.test',  'pw', 'U6',    'user',  'active', now(), 'k-106');

            INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name, capacity, registered_count, created_by, status, published_at, completed_at, cancelled_at, cancellation_reason)
            VALUES
              (200, gen_random_uuid(), 'Upcoming Live',   'Desc', now() + interval '3 days', now() + interval '3 days 2 hours', 'in_person', 'Hall A', 10, 1, 100, 'published', now() - interval '1 day', NULL, NULL, NULL),
              (201, gen_random_uuid(), 'Past Completed',  'Desc', now() - interval '5 days', now() - interval '5 days' + interval '2 hours', 'in_person', 'Hall B', 5, 2, 100, 'completed', now() - interval '10 days', now() - interval '4 days', NULL, NULL),
              (202, gen_random_uuid(), 'Past Cancelled',  'Desc', now() - interval '2 days', now() - interval '2 days' + interval '2 hours', 'in_person', 'Hall C', 5, 1, 100, 'cancelled', now() - interval '6 days', NULL, now() - interval '3 days', 'Weather');

            -- Event 200 (Upcoming):
            --   301: registered attendee
            --   302: pending promoted by auto_fifo (promoted_by IS NULL)
            --   303: pending promoted by admin_fifo (promoted_by = 100, promotion_override_reason IS NULL)
            --   304: pending promoted by admin_override (promoted_by = 100, promotion_override_reason IS NOT NULL)
            --   305: waitlisted attendee (promoted_at IS NULL)
            --   306: approved speaker
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, registered_at)
            VALUES
              (301, gen_random_uuid(), 200, 101, 'attendee', 'registered', now() - interval '20 hours'),
              (302, gen_random_uuid(), 200, 102, 'attendee', 'pending',    now() - interval '19 hours'),
              (303, gen_random_uuid(), 200, 103, 'attendee', 'pending',    now() - interval '18 hours'),
              (304, gen_random_uuid(), 200, 104, 'attendee', 'pending',    now() - interval '17 hours'),
              (305, gen_random_uuid(), 200, 105, 'attendee', 'waitlisted', now() - interval '16 hours'),
              (306, gen_random_uuid(), 200, 106, 'speaker',  'approved',   now() - interval '15 hours');

            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at, waitlisted_at, promoted_at, promoted_by, promotion_override_reason)
            VALUES
              (gen_random_uuid(), 301, 'attendee', 'Reason 301 valid', now() - interval '20 hours', 100,  now() - interval '19 hours', NULL,                        NULL,                        NULL, NULL),
              (gen_random_uuid(), 302, 'attendee', 'Reason 302 valid', now() - interval '19 hours', NULL, NULL,                        now() - interval '19 hours', now() - interval '10 hours', NULL, NULL),
              (gen_random_uuid(), 303, 'attendee', 'Reason 303 valid', now() - interval '18 hours', NULL, NULL,                        now() - interval '18 hours', now() - interval '9 hours',  100,  NULL),
              (gen_random_uuid(), 304, 'attendee', 'Reason 304 valid', now() - interval '17 hours', NULL, NULL,                        now() - interval '17 hours', now() - interval '8 hours',  100,  'Historical VIP override'),
              (gen_random_uuid(), 305, 'attendee', 'Reason 305 valid', now() - interval '16 hours', NULL, NULL,                        now() - interval '16 hours', NULL,                        NULL, NULL);

            INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, tags, submitted_at, reviewed_by, reviewed_at)
            VALUES
              (gen_random_uuid(), 306, 'speaker', 'Historical Talk', '{}', now() - interval '15 hours', 100, now() - interval '14 hours');

            -- Event 201 (Completed):
            --   311, 312: registered attendees (registered_count = 2)
            --   313: cancelled AFTER approval (reviewed_at IS NOT NULL -> must backfill capacity_source = 'general'!)
            --   314: cancelled BEFORE approval (reviewed_at IS NULL -> must keep capacity_source IS NULL!)
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, registered_at, cancelled_at)
            VALUES
              (311, gen_random_uuid(), 201, 101, 'attendee', 'registered', now() - interval '8 days', NULL),
              (312, gen_random_uuid(), 201, 102, 'attendee', 'registered', now() - interval '8 days', NULL),
              (313, gen_random_uuid(), 201, 103, 'attendee', 'cancelled',  now() - interval '8 days', now() - interval '7 days'),
              (314, gen_random_uuid(), 201, 104, 'attendee', 'cancelled',  now() - interval '8 days', now() - interval '7 days');

            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at)
            VALUES
              (gen_random_uuid(), 311, 'attendee', 'Reason 311 valid', now() - interval '9 days', 100,  now() - interval '8 days'),
              (gen_random_uuid(), 312, 'attendee', 'Reason 312 valid', now() - interval '9 days', 100,  now() - interval '8 days'),
              (gen_random_uuid(), 313, 'attendee', 'Reason 313 valid', now() - interval '9 days', 100,  now() - interval '8 days'),
              (gen_random_uuid(), 314, 'attendee', 'Reason 314 valid', now() - interval '9 days', NULL, NULL);

            -- Event 202 (Cancelled): 1 registered attendee
            INSERT INTO event_participations (id, pid, event_id, user_id, participation_type, status, registered_at)
            VALUES
              (321, gen_random_uuid(), 202, 101, 'attendee', 'registered', now() - interval '5 days');
            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at)
            VALUES
              (gen_random_uuid(), 321, 'attendee', 'Reason 321 valid', now() - interval '5 days', 100, now() - interval '4 days');
            ",
        )
        .await
        .expect("seed pre-v1.10 historical rows");

        // 3. Apply `m20261901` + `m20261902` (`migrate_to_pre_curated(&db)`).
        migrate_to_pre_curated(&db)
            .await
            .expect("apply m20261901 and m20261902 cleanly on historical data");

        // 4. Verify `events` two-ledger counter backfill across upcoming, completed, and cancelled events:
        for (ev_id, expected_gen) in [(200_i64, 1_i64), (201, 2), (202, 1)] {
            let r = query_one(
                &db,
                &format!(
                    "SELECT general_registered_count::bigint AS g, \
                            extra_registered_count::bigint AS x, \
                            allocated_extra_count::bigint AS a, \
                            registered_count::bigint AS tot \
                       FROM events WHERE id = {ev_id}"
                ),
            )
            .await;
            assert_eq!(r.try_get::<i64>("", "g").unwrap(), expected_gen);
            assert_eq!(r.try_get::<i64>("", "x").unwrap(), 0);
            assert_eq!(r.try_get::<i64>("", "a").unwrap(), 0);
            assert_eq!(r.try_get::<i64>("", "tot").unwrap(), expected_gen);
        }

        // 5. Verify `event_participations.capacity_source` backfill:
        for part_id in [301_i64, 311, 312, 313, 321] {
            assert_eq!(
                query_scalar_string(
                    &db,
                    &format!("SELECT capacity_source FROM event_participations WHERE id = {part_id}")
                )
                .await,
                "general",
                "part {part_id} must backfill to general"
            );
        }
        for part_id in [302_i64, 303, 304, 305, 306, 314] {
            assert_eq!(
                query_scalar_i64(
                    &db,
                    &format!(
                        "SELECT count(*)::bigint FROM event_participations \
                         WHERE id = {part_id} AND capacity_source IS NULL"
                    )
                )
                .await,
                1,
                "part {part_id} must keep capacity_source NULL"
            );
        }

        // 6. Verify `attendee_applications.promotion_mode` backfill:
        for (part_id, expected_mode) in [
            (302_i64, "auto_fifo"),
            (303, "admin_fifo"),
            (304, "admin_override"),
        ] {
            assert_eq!(
                query_scalar_string(
                    &db,
                    &format!(
                        "SELECT promotion_mode FROM attendee_applications WHERE participation_id = {part_id}"
                    )
                )
                .await,
                expected_mode
            );
        }

        // 7. Verify all 6 §19.3.10 reconciliation checks return 0 drift on the migrated DB!
        let v110 = EventModel::reconcile_v110_invariants(&db)
            .await
            .expect("reconcile_v110_invariants");
        assert!(v110.is_clean(), "migrated DB drift: {v110:?}");

        // 8. Verify DB CHECK & partial UNIQUE constraints reject invalid rows:
        for bad_sql in [
            // `ck_events_registered_count_total`
            "UPDATE events SET registered_count = 99 WHERE id = 200",
            // `ck_event_participations_capacity_source`
            "UPDATE event_participations SET capacity_source = 'general' WHERE id = 302",
            // `ck_extra_slot_self_grant_forbidden`
            "INSERT INTO event_extra_slot_allocations (pid, event_id, participation_id, application_id, beneficiary_user_id, status, granted_by, grant_reason) \
             SELECT gen_random_uuid(), 200, 302, id, 102, 'allocated', 102, 'self grant' FROM attendee_applications WHERE participation_id = 302",
            // `ck_event_capacity_audits_changed` (no-op audit forbidden)
            "INSERT INTO event_capacity_audits (pid, event_id, event_pid, actor_id, source_endpoint, previous_capacity, new_capacity, general_registered_count_snapshot, extra_registered_count_snapshot, allocated_extra_count_snapshot, reason) \
             SELECT gen_random_uuid(), 200, pid, 100, 'capacity_patch', 10, 10, 1, 0, 0, 'noop' FROM events WHERE id = 200",
        ] {
            assert!(
                db.execute_unprepared(bad_sql).await.is_err(),
                "DB constraint must reject: {bad_sql}"
            );
        }

        // 9. Verify `harden.sql` runtime role restrictions on the 3 new v1.10 tables!
        let harden_raw = fs::read_to_string(repo_path("deploy/postgres/harden.sql"))
            .expect("read deploy/postgres/harden.sql");
        let rt_role = "test_mig110_app_runtime";
        let admin_db = Database::connect(&admin_url).await.unwrap();
        let _ = admin_db
            .execute_unprepared(&format!("DROP ROLE IF EXISTS {rt_role};"))
            .await;
        admin_db
            .execute_unprepared(&format!("CREATE ROLE {rt_role} NOLOGIN;"))
            .await
            .unwrap();

        let adapted_harden = harden_raw.replace("app_runtime", rt_role);
        db.execute_unprepared(&format!(
            "GRANT USAGE ON SCHEMA public TO {rt_role}; \
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {rt_role};"
        ))
        .await
        .unwrap();
        // Execute the REVOKE statements targeting the 3 new tables from `harden.sql`:
        for line in adapted_harden.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("REVOKE ")
                && (trimmed.contains("event_capacity_audits")
                    || trimmed.contains("attendee_approval_priority_audits")
                    || trimmed.contains("event_extra_slot_allocations"))
            {
                db.execute_unprepared(trimmed).await.unwrap();
            }
        }

        for audit_tbl in [
            "event_capacity_audits",
            "attendee_approval_priority_audits",
        ] {
            assert!(
                query_scalar_bool(
                    &db,
                    &format!("SELECT has_table_privilege('{rt_role}', '{audit_tbl}', 'INSERT')")
                )
                .await
            );
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!("SELECT has_table_privilege('{rt_role}', '{audit_tbl}', 'UPDATE')")
                )
                .await,
                "{audit_tbl} must deny UPDATE to app_runtime"
            );
            assert!(
                !query_scalar_bool(
                    &db,
                    &format!("SELECT has_table_privilege('{rt_role}', '{audit_tbl}', 'DELETE')")
                )
                .await,
                "{audit_tbl} must deny DELETE to app_runtime"
            );
        }
        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{rt_role}', 'event_extra_slot_allocations', 'UPDATE')"
                )
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT has_table_privilege('{rt_role}', 'event_extra_slot_allocations', 'DELETE')"
                )
            )
            .await,
            "event_extra_slot_allocations must deny DELETE to app_runtime"
        );

        let _ = db_url;
        let _ = db
            .execute_unprepared(&format!("REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM {rt_role}; REVOKE USAGE ON SCHEMA public FROM {rt_role};"))
            .await;
        drop(db);
        let _ = admin_db
            .execute_unprepared(&format!("DROP ROLE IF EXISTS {rt_role};"))
            .await;
    })
    .await;
}
