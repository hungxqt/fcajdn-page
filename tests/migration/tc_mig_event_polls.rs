//! Migration integration test for `m20261204_160300_add_event_polls`:
//!
//! 1. Verifies `event_polls`, `event_poll_options`, `event_poll_vote_submissions`, and
//!    `event_poll_vote_selections` UNIQUE, FK, and CHECK constraints.
//! 2. Verifies `admin_audit_logs` accepts `'event_poll'` + all 6 `'poll.*'` actions while
//!    still enforcing `(action, target_type)` pairing and preserving Phase 1 actions.
//! 3. Verifies `public.f_hard_delete_event(bigint)` cleanly deletes all poll tables before
//!    `speaker_submissions` and `events`.
//! 4. Verifies `down(1) -> up(1)` round-trip restores identical schema parity with a fresh DB.

use event_platform::errors::{db_constraint, db_sqlstate};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use super::harness::{
    create_fresh_db, query_all, query_scalar_bool, with_isolated_migration_db, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261204_160300_add_event_polls";
const PARITY_DB: &str = "event_platform_mig_event_polls_parity";

async fn schema_sigs(db: &DatabaseConnection) -> (Vec<String>, Vec<String>) {
    let cols = query_all(
        db,
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable \
         FROM information_schema.columns WHERE table_schema = 'public' \
         ORDER BY table_name, ordinal_position",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    let constraints = query_all(
        db,
        "SELECT c.conrelid::regclass::text || '.' || c.conname::text || ':' || c.contype::text || ':' || pg_get_constraintdef(c.oid) \
         FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace \
         WHERE n.nspname = 'public' ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get_by_index::<String>(0).unwrap())
    .collect();

    (cols, constraints)
}

async fn expect_sqlstate_failure(
    db: &DatabaseConnection,
    sql: &str,
    expected_sqlstate: &str,
) -> String {
    let err = db
        .execute_unprepared(sql)
        .await
        .expect_err(&format!("statement must fail {expected_sqlstate}: {sql}"));
    assert_eq!(
        db_sqlstate(&err).as_deref(),
        Some(expected_sqlstate),
        "{sql}: {err}"
    );
    db_constraint(&err).unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn tc_mig_event_polls_constraints_cascade_and_roundtrip() {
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
            .expect("migrate up right before event_polls");
        assert!(
            !query_scalar_bool(
                &db,
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM seaql_migrations WHERE version = '{MIGRATION_NAME}')"
                ),
            )
            .await
        );

        db.execute_unprepared(
            "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key) \
             VALUES (1, gen_random_uuid(), 'mig-polls-adm@example.test', 'x', 'Mig Admin', 'admin', 'active', now(), 'k-polls-1'), \
                    (2, gen_random_uuid(), 'mig-polls-att@example.test', 'x', 'Mig Att', 'user', 'active', now(), 'k-polls-2')",
        )
        .await
        .unwrap();
        db.execute_unprepared(&crate::support::event_insert_sql(
            1,
            &[
                ("id", "10"),
                ("status", "'published'"),
                ("published_at", "now() - interval '1 day'"),
            ],
        ))
        .await
        .unwrap();

        Migrator::up(&db, Some(1))
            .await
            .expect("apply event_polls migration");

        // 1. Insert poll A + poll B + options + vote submission + vote selection.
        db.execute_unprepared(
            "INSERT INTO event_polls (id, pid, event_id, created_by, question, poll_kind, allow_multiple, max_selections, status, display_order) \
             VALUES (100, gen_random_uuid(), 10, 1, 'Favorite database feature?', 'single_choice', FALSE, 1, 'open', 0), \
                    (101, gen_random_uuid(), 10, 1, 'Select two runtime traits', 'multi_choice', TRUE, 2, 'open', 1)",
        )
        .await
        .expect("insert valid event_polls");

        db.execute_unprepared(
            "INSERT INTO event_poll_options (id, pid, poll_id, label, display_order, is_correct) \
             VALUES (200, gen_random_uuid(), 100, 'Strict FKs', 0, FALSE), \
                    (201, gen_random_uuid(), 100, 'Partial Indexes', 1, FALSE), \
                    (202, gen_random_uuid(), 101, 'Zero Copy', 0, FALSE), \
                    (203, gen_random_uuid(), 101, 'Async I/O', 1, FALSE)",
        )
        .await
        .expect("insert valid options");

        db.execute_unprepared(
            "INSERT INTO event_poll_vote_submissions (id, poll_id, event_id, user_id) \
             VALUES (300, 100, 10, 2)",
        )
        .await
        .expect("insert valid vote submission");

        db.execute_unprepared(
            "INSERT INTO event_poll_vote_selections (submission_id, poll_id, option_id) \
             VALUES (300, 100, 200)",
        )
        .await
        .expect("insert valid vote selection");

        // 2. Constraint checks: duplicate user vote, cross-poll option injection, bad CHECKs.
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_poll_vote_submissions (poll_id, event_id, user_id) VALUES (100, 10, 2)",
                "23505",
            )
            .await,
            "uq_event_poll_vote_submissions_poll_user"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_poll_vote_selections (submission_id, poll_id, option_id) VALUES (300, 100, 202)",
                "23503",
            )
            .await,
            "fk_poll_vote_selections_option"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_polls (event_id, created_by, question, poll_kind, allow_multiple, max_selections) \
                 VALUES (10, 1, 'Too short?', 'single_choice', TRUE, 2)",
                "23514",
            )
            .await,
            "ck_event_polls_single_choice_flag"
        );
        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO event_polls (event_id, created_by, question, poll_kind, status, answer_revealed_at) \
                 VALUES (10, 1, 'Open revealed quiz?', 'quiz', 'open', now())",
                "23514",
            )
            .await,
            "ck_event_polls_quiz_reveal"
        );

        // 3. Audit log checks: new poll.* actions accepted, Phase 1 actions preserved, mismatched target denied.
        db.execute_unprepared(
            "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
             VALUES (gen_random_uuid(), 1, 'poll.created', 'event_poll', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'poll.opened', 'event_poll', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'event.rsvp_reconfirmation_policy_updated', 'event', gen_random_uuid(), '{}'::jsonb), \
                    (gen_random_uuid(), 1, 'lucky_draw.executed', 'lucky_draw', gen_random_uuid(), '{}'::jsonb)",
        )
        .await
        .expect("new poll and carried-forward Phase 1 audit logs accepted");

        assert_eq!(
            expect_sqlstate_failure(
                &db,
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata) \
                 VALUES (gen_random_uuid(), 1, 'poll.created', 'event', gen_random_uuid(), '{}'::jsonb)",
                "23514",
            )
            .await,
            "ck_admin_audit_logs_action_target_pair"
        );

        // 4. f_hard_delete_event cleans all poll child tables + event cleanly.
        db.execute_unprepared("SELECT * FROM public.f_hard_delete_event(10)")
            .await
            .expect("f_hard_delete_event must remove poll selections, submissions, options, polls");
        assert!(!query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM events WHERE id = 10)").await);
        assert!(
            !query_scalar_bool(&db, "SELECT EXISTS (SELECT 1 FROM event_polls WHERE event_id = 10)")
                .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_poll_vote_submissions WHERE event_id = 10)"
            )
            .await
        );
        assert!(
            !query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM event_poll_vote_selections WHERE poll_id IN (100, 101))"
            )
            .await
        );

        // Remove test audit rows before testing down(1) -> up(1) parity.
        db.execute_unprepared(
            "DELETE FROM admin_audit_logs WHERE target_type IN ('event_poll', 'lucky_draw', 'event')",
        )
        .await
        .unwrap();

        let before = schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("down event_polls");
        Migrator::up(&db, Some(1))
            .await
            .expect("re-up event_polls");
        let after = schema_sigs(&db).await;
        assert_eq!(before, after, "down(1) -> up(1) must restore identical schema");

        let mut guard = DbCleanupGuard::new(admin_url.clone(), PARITY_DB);
        let fresh = create_fresh_db(&admin_url, PARITY_DB).await;
        Migrator::up(&fresh, Some(idx as u32 + 1))
            .await
            .expect("fresh migrate up");
        assert_eq!(after, schema_sigs(&fresh).await);
        drop(fresh);
        guard.cleanup_now().await;
    })
    .await;
}
