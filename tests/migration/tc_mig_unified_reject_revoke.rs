//! Integration checks for `m20262102_000001_unified_reject_and_revoke_lifecycle`:
//!
//! 1. Backfills active `event_participation_restrictions` ONLY from legacy `attendee/revoked` rows
//!    (deduplicating per `(event_id, user_id)` and NEVER retroactively locking out legacy `speaker/revoked`).
//! 2. Backfills `approved_*`/`reviewed_from_status` on `attendee_applications` & `speaker_submissions`,
//!    plus durable `event_tickets.status = 'invalidated'` on non-active participations.
//! 3. Enforces `uq_event_participation_restrictions_active`, `ck_epr_*`, `ck_event_tickets_*`,
//!    `tr_event_tickets_no_reactivation`, `ck_admin_audit_logs_*`, and `f_hard_delete_event`.
//! 4. Verifies `down(1) -> up(1)` round-trip matches a completely fresh migrate-up schema.

use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, query_scalar_string,
    with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20262102_000001_unified_reject_and_revoke_lifecycle";
const PARITY_DB: &str = "event_platform_mig_unified_rr_parity";

async fn rejected(db: &DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must be rejected: {sql}"))
        .to_string()
}

async fn local_schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>, Vec<String>) {
    let cols = query_all(
        db,
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable \
         FROM information_schema.columns \
         WHERE table_schema = 'public' \
         ORDER BY table_name, ordinal_position",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let constraints = query_all(
        db,
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c \
         JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let triggers = query_all(
        db,
        "SELECT tgrelid::regclass::text || '.' || tgname::text || ':' || tgenabled::text \
         FROM pg_trigger \
         WHERE NOT tgisinternal \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, constraints, triggers)
}

#[tokio::test]
#[serial]
async fn tc_unified_reject_revoke_backfill_constraints_and_roundtrip() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("target migration present");

        Migrator::up(&db, Some(idx as u32))
            .await
            .expect("migrate up to just before unified_reject_and_revoke_lifecycle");

        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        // Seed pre-migration domain rows.
        db.execute_unprepared(
            r"
            INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
            VALUES
              (1, gen_random_uuid(), 'urr-adm@example.test', 'pw', 'Admin',   'admin', 'active', now(), 'k-urr-1'),
              (2, gen_random_uuid(), 'urr-att@example.test', 'pw', 'AttRev',  'user',  'active', now(), 'k-urr-2'),
              (3, gen_random_uuid(), 'urr-spk@example.test', 'pw', 'SpkRev',  'user',  'active', now(), 'k-urr-3'),
              (4, gen_random_uuid(), 'urr-reg@example.test', 'pw', 'AttReg',  'user',  'active', now(), 'k-urr-4'),
              (5, gen_random_uuid(), 'urr-rej@example.test', 'pw', 'AttRej',  'user',  'active', now(), 'k-urr-5');

            INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                                capacity, registered_count, venue_capacity_limit,
                                created_by, status, published_at)
            VALUES (10, gen_random_uuid(), 'Urr Conf', 'Desc', now() + interval '5 days',
                    now() + interval '5 days 3 hours', 'in_person', 'Hall A', 10, 1, 50, 1, 'published',
                    now() - interval '2 days');

            -- Legacy attendee revoked rows for (10, 2): older row (24) and newer row (20).
            INSERT INTO event_participations (
              id, pid, event_id, user_id, participation_type, status,
              cancelled_from_status, cancelled_by, cancelled_at, cancel_reason, created_at, updated_at
            )
            VALUES
              (24, gen_random_uuid(), 10, 2, 'attendee', 'revoked',
               'registered', 'admin', now() - interval '1 day', 'Older revocation',
               now() - interval '2 days', now() - interval '1 day'),
              (20, gen_random_uuid(), 10, 2, 'attendee', 'revoked',
               'registered', 'admin', now() - interval '2 hours', 'Pre-policy attendee abuse',
               now() - interval '5 hours', now() - interval '2 hours');

            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, reviewed_by, reviewed_at, review_note)
            VALUES
              (gen_random_uuid(), 24, 'attendee', 'Old application reason long enough', 1, now() - interval '1 day', 'Older note'),
              (gen_random_uuid(), 20, 'attendee', 'Second application reason long enough', 1, now() - interval '2 hours', 'Legacy attendee review note');

            -- Legacy speaker revoked row (21): must NOT create a restriction backfill.
            INSERT INTO event_participations (
              id, pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at
            )
            VALUES (21, gen_random_uuid(), 10, 3, 'speaker', 'revoked', now() - interval '3 hours', now() - interval '5 hours', now() - interval '1 hour');

            INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, tags, reviewed_by, reviewed_at, review_note)
            VALUES (gen_random_uuid(), 21, 'speaker', 'Legacy Revoked Talk', '{}', 1, now() - interval '1 hour', 'Legacy speaker revocation note');

            -- Registered attendee (22) with active ticket + rejected attendee (23).
            INSERT INTO event_participations (
              id, pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at
            )
            VALUES
              (22, gen_random_uuid(), 10, 4, 'attendee', 'registered', now() - interval '3 hours', now() - interval '4 hours', now() - interval '3 hours'),
              (23, gen_random_uuid(), 10, 5, 'attendee', 'rejected', now() - interval '5 hours', now() - interval '5 hours', now() - interval '4 hours');

            INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, reviewed_by, reviewed_at, review_note)
            VALUES
              (gen_random_uuid(), 22, 'attendee', 'Valid registered attendee reason', 1, now() - interval '3 hours', 'Welcome aboard'),
              (gen_random_uuid(), 23, 'attendee', 'Rejected attendee reason long enough', 1, now() - interval '4 hours', 'Not a fit this time');

            -- Tickets for 20 (revoked attendee), 21 (revoked speaker), 22 (registered attendee).
            INSERT INTO event_tickets (pid, participation_id, ticket_code)
            VALUES
              (gen_random_uuid(), 20, '00000000000000000020'),
              (gen_random_uuid(), 21, '00000000000000000021'),
              (gen_random_uuid(), 22, '00000000000000000022');
            ",
        )
        .await
        .expect("seed pre-migration data");

        // Apply our migration.
        Migrator::up(&db, Some(1))
            .await
            .expect("apply m20262102_000001_unified_reject_and_revoke_lifecycle");

        assert!(
            query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        // 1. Backfill: ONLY 1 active restriction from newest attendee/revoked row (20), NEVER speaker (21).
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_participation_restrictions")
                .await,
            1
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT source_participation_id FROM event_participation_restrictions WHERE event_id = 10 AND user_id = 2",
            )
            .await,
            20
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT source_participation_type || '|' || status || '|' || reason \
                 FROM event_participation_restrictions WHERE event_id = 10 AND user_id = 2",
            )
            .await,
            "attendee|active|Legacy attendee review note"
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM event_participation_restrictions WHERE user_id IN (3, 4, 5)",
            )
            .await,
            0
        );

        // 2. Preserved approval & reviewed_from_status backfill.
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT COALESCE(approved_by::text, 'null') || '|' || COALESCE(approval_note, 'null') || '|' || COALESCE(reviewed_from_status, 'null') \
                 FROM attendee_applications WHERE participation_id = 22",
            )
            .await,
            "1|Welcome aboard|pending"
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT COALESCE(reviewed_from_status, 'null') || '|' || (approved_at IS NOT NULL)::text \
                 FROM attendee_applications WHERE participation_id = 20",
            )
            .await,
            "registered|true"
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT COALESCE(reviewed_from_status, 'null') \
                 FROM attendee_applications WHERE participation_id = 23",
            )
            .await,
            "pending"
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT COALESCE(reviewed_from_status, 'null') || '|' || (approved_at IS NOT NULL)::text \
                 FROM speaker_submissions WHERE participation_id = 21",
            )
            .await,
            "approved|true"
        );

        // 3. Tickets invalidated for non-active participations (20, 21) and active for (22).
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT status || '|' || (invalidated_at IS NOT NULL)::text FROM event_tickets WHERE participation_id = 20",
            )
            .await,
            "invalidated|true"
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT status || '|' || (invalidated_at IS NOT NULL)::text FROM event_tickets WHERE participation_id = 21",
            )
            .await,
            "invalidated|true"
        );
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT status || '|' || (invalidated_at IS NOT NULL)::text FROM event_tickets WHERE participation_id = 22",
            )
            .await,
            "active|false"
        );

        // 4. Ticket trigger prevents reactivation.
        let trigger_err = rejected(
            &db,
            "UPDATE event_tickets SET status = 'active', invalidated_at = NULL WHERE ticket_code = '00000000000000000020'",
        )
        .await;
        assert!(
            trigger_err.contains("ck_event_tickets_no_reactivation")
                || trigger_err.contains("cannot be reactivated"),
            "{trigger_err}"
        );

        // 5. Restriction constraints & partial unique active index.
        let dup_active = rejected(
            &db,
            "INSERT INTO event_participation_restrictions \
             (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by) \
             VALUES (gen_random_uuid(), 10, 2, 24, 'attendee', 'active', 'Duplicate active', 1)",
        )
        .await;
        assert!(
            dup_active.contains("uq_event_participation_restrictions_active")
                || dup_active.contains("duplicate key"),
            "{dup_active}"
        );

        let bad_type = rejected(
            &db,
            "INSERT INTO event_participation_restrictions \
             (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by) \
             VALUES (gen_random_uuid(), 10, 5, 23, 'co_speaker', 'active', 'Invalid type', 1)",
        )
        .await;
        assert!(bad_type.contains("ck_epr_source_type"), "{bad_type}");

        let bad_lift_pair = rejected(
            &db,
            "INSERT INTO event_participation_restrictions \
             (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by) \
             VALUES (gen_random_uuid(), 10, 5, 23, 'attendee', 'lifted', 'Missing lift fields', 1)",
        )
        .await;
        assert!(bad_lift_pair.contains("ck_epr_lift_pair"), "{bad_lift_pair}");

        // Lifting user 2's restriction allows creating a subsequent active restriction row later.
        db.execute_unprepared(
            "UPDATE event_participation_restrictions \
                SET status = 'lifted', lifted_by = 1, lifted_at = now(), lift_reason = 'Second chance', updated_at = now() \
              WHERE event_id = 10 AND user_id = 2 AND status = 'active'",
        )
        .await
        .expect("lift active restriction");

        db.execute_unprepared(
            "INSERT INTO event_participation_restrictions \
             (pid, event_id, user_id, source_participation_id, source_participation_type, status, reason, created_by) \
             VALUES (gen_random_uuid(), 10, 2, 24, 'attendee', 'active', 'Re-revoked after lift', 1)",
        )
        .await
        .expect("new active restriction permitted after prior restriction was lifted");

        // 6. admin_audit_logs expanded action/target pairs + f_hard_delete_event cleans restrictions.
        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES \
               (gen_random_uuid(), 1, 'attendee.rejected', 'registration', gen_random_uuid(), '{}'::jsonb), \
               (gen_random_uuid(), 1, 'speaker.rejected', 'speaker_submission', gen_random_uuid(), '{}'::jsonb), \
               (gen_random_uuid(), 1, 'speaker.revoked', 'speaker_submission', gen_random_uuid(), '{}'::jsonb), \
               (gen_random_uuid(), 1, 'participation_restriction.lifted', 'event', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("insert expanded audit log actions");
        db.execute_unprepared(
            "DELETE FROM admin_audit_logs \
              WHERE action IN ('attendee.rejected', 'speaker.rejected', 'speaker.revoked', 'participation_restriction.lifted')",
        )
        .await
        .expect("clean up synthetic audit rows before down(1)");

        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event removes restrictions cleanly");
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM event_participation_restrictions")
                .await,
            0
        );

        // 7. Down(1) -> Up(1) roundtrip matches fresh migration schema.
        let before = local_schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down unified_reject_and_revoke_lifecycle");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up unified_reject_and_revoke_lifecycle");
        let after = local_schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        // Later migrations change the same constraints, so compare at the same migration step.
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up through unified_reject_and_revoke_lifecycle");
        assert_eq!(
            after,
            local_schema_sigs(&fresh).await,
            "round-trip schema must match fresh migrate-up schema"
        );
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
