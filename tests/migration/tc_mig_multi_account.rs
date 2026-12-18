//! Integration checks for `m20261218_061301_add_account_session_groups` (Multi-account Switch,
//! ADR-multi-account 3.3 and 7.1):
//!
//! 1. Sessions and OAuth transactions that existed before the migration keep working; every old
//!    operation still inserts.
//! 2. `add_account` rows obey `ck_oauth_transactions_target_binding` (MA-T9-05).
//! 3. Member constraints: five slots, one row per user and per session, cascade on group delete,
//!    `session_id` set NULL when the session row is deleted.
//! 4. `account_session_audit_logs.ip_hash` accepts only 32 lowercase hex characters.
//! 5. `event_check_ins.synced_at` stays NULL on existing rows and may not precede `checked_in_at`.
//! 6. Both new admin audit actions insert with their target types.
//! 7. The `multi_account_enabled` flag row is seeded off.
//! 8. up, down, up round trip with schema parity (MA-T1-11).

use event_platform::{
    errors::{db_constraint, db_sqlstate},
    models::user_sessions as session_model,
    services::tokens,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr};
use serial_test::serial;

use super::harness::{
    query_all, query_scalar_bool, query_scalar_i64, query_scalar_string, with_isolated_migration_db,
};

const MIGRATION_NAME: &str = "m20261218_061301_add_account_session_groups";
const ACTIVE_RAW: &str = "mig-multi-account-active-session-token";
const KIOSK_RAW: &str = "mig-multi-account-kiosk-session-token";

const NEW_TABLES_EXIST: &str = "SELECT COUNT(*)::bigint FROM information_schema.tables \
     WHERE table_schema = current_schema() AND table_name IN \
     ('account_session_groups', 'account_session_group_members', 'account_session_audit_logs')";
const SYNCED_AT_EXISTS: &str = "SELECT COUNT(*)::bigint FROM information_schema.columns \
     WHERE table_schema = current_schema() AND table_name = 'event_check_ins' \
     AND column_name = 'synced_at'";
const FLAG_ROWS: &str =
    "SELECT COUNT(*)::bigint FROM system_feature_flags WHERE key = 'multi_account_enabled'";

/// `conname: definition` of every CHECK on the tables the migration widens.
async fn widened_check_defs(db: &DatabaseConnection) -> Vec<String> {
    query_all(
        db,
        "SELECT conrelid::regclass::text || '.' || conname || ': ' || pg_get_constraintdef(oid) AS sig \
         FROM pg_constraint \
         WHERE contype = 'c' AND conrelid IN \
           ('oauth_transactions'::regclass, 'admin_audit_logs'::regclass, 'event_check_ins'::regclass) \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "sig").unwrap())
    .collect()
}

/// Columns, constraints and indexes of the new tables plus `event_check_ins`.
async fn new_schema_sigs(db: &DatabaseConnection) -> Vec<String> {
    let mut sigs: Vec<String> = query_all(
        db,
        "SELECT table_name || '.' || column_name || ':' || data_type || ':' || is_nullable AS sig \
         FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name IN \
           ('account_session_groups', 'account_session_group_members', \
            'account_session_audit_logs', 'event_check_ins') \
         ORDER BY 1",
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "sig").unwrap())
    .collect();
    sigs.extend(
        query_all(
            db,
            "SELECT conrelid::regclass::text || '.' || conname || ': ' || pg_get_constraintdef(oid) AS sig \
             FROM pg_constraint \
             WHERE conrelid IN (SELECT oid FROM pg_class WHERE relname IN \
               ('account_session_groups', 'account_session_group_members', \
                'account_session_audit_logs', 'event_check_ins')) \
             ORDER BY 1",
        )
        .await
        .into_iter()
        .map(|r| r.try_get::<String>("", "sig").unwrap()),
    );
    sigs.extend(
        query_all(
            db,
            "SELECT indexname || ': ' || indexdef AS sig FROM pg_indexes \
             WHERE schemaname = current_schema() AND tablename IN \
               ('account_session_groups', 'account_session_group_members', \
                'account_session_audit_logs') \
             ORDER BY 1",
        )
        .await
        .into_iter()
        .map(|r| r.try_get::<String>("", "sig").unwrap()),
    );
    sigs.extend(widened_check_defs(db).await);
    sigs
}

fn assert_violation(err: &DbErr, sqlstate: &str, constraint: &str) {
    assert_eq!(db_sqlstate(err).as_deref(), Some(sqlstate), "{err}");
    assert_eq!(db_constraint(err).as_deref(), Some(constraint), "{err}");
}

/// An `oauth_transactions` insert with the given operation and optional binding columns.
fn oauth_insert(
    operation: &str,
    target_user: &str,
    target_session: &str,
    step_up_action: &str,
) -> String {
    format!(
        "INSERT INTO oauth_transactions (state_hash, browser_binding_hash, nonce_hash, \
           pkce_verifier_ciphertext, pkce_verifier_nonce, provider, expected_issuer, operation, \
           redirect_after, expires_at, target_user_id, target_session_id, step_up_action) \
         VALUES (encode(sha256(gen_random_uuid()::text::bytea), 'hex'), repeat('b', 64), \
           repeat('c', 64), decode(repeat('00', 32), 'hex'), decode(repeat('00', 12), 'hex'), \
           'google', 'https://accounts.google.com', '{operation}', '/', now() + interval '10 minutes', \
           {target_user}, {target_session}, {step_up_action})"
    )
}

async fn insert_group(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "INSERT INTO account_session_groups (id, pid, token_hash, expires_at) \
         VALUES ({id}, gen_random_uuid(), encode(sha256('group-{id}'::bytea), 'hex'), \
                 now() + interval '7 days')"
    ))
    .await
    .expect("insert group");
}

async fn insert_member(
    db: &DatabaseConnection,
    group_id: i64,
    user_id: i64,
    session_id: &str,
    slot: i16,
) -> Result<(), DbErr> {
    db.execute_unprepared(&format!(
        "INSERT INTO account_session_group_members (pid, group_id, user_id, session_id, slot) \
         VALUES (gen_random_uuid(), {group_id}, {user_id}, {session_id}, {slot})"
    ))
    .await
    .map(|_| ())
}

async fn seed_before_migration(db: &DatabaseConnection) {
    let active_hash = tokens::hash(ACTIVE_RAW);
    let kiosk_hash = tokens::hash(KIOSK_RAW);
    db.execute_unprepared(&format!(
        r"
        INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
        VALUES
          (1, gen_random_uuid(), 'ma-mig-admin@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-ma-1'),
          (2, gen_random_uuid(), 'ma-mig-2@example.test', 'pw', 'U2', 'user', 'active', now(), 'k-ma-2'),
          (3, gen_random_uuid(), 'ma-mig-3@example.test', 'pw', 'U3', 'user', 'active', now(), 'k-ma-3'),
          (4, gen_random_uuid(), 'ma-mig-4@example.test', 'pw', 'U4', 'user', 'active', now(), 'k-ma-4'),
          (5, gen_random_uuid(), 'ma-mig-5@example.test', 'pw', 'U5', 'user', 'active', now(), 'k-ma-5'),
          (6, gen_random_uuid(), 'ma-mig-6@example.test', 'pw', 'U6', 'user', 'active', now(), 'k-ma-6'),
          (7, gen_random_uuid(), 'ma-mig-7@example.test', 'pw', 'U7', 'user', 'active', now(), 'k-ma-7');

        INSERT INTO events (id, pid, title, description, starts_at, ends_at, location_type, venue_name,
                            capacity, venue_capacity_limit, registered_count, created_by, status, published_at)
        VALUES (10, gen_random_uuid(), 'Mig Event', 'Desc',
                now() - interval '1 hour', now() + interval '2 hours',
                'in_person', 'Hall A', 50, 50, 0, 1, 'published', now() - interval '1 day');

        INSERT INTO user_sessions (id, pid, user_id, token_hash, expires_at, max_expires_at, auth_method)
        VALUES (100, gen_random_uuid(), 2, '{active_hash}', now() + interval '1 day', now() + interval '7 days', 'password');
        INSERT INTO user_sessions (id, pid, user_id, token_hash, expires_at, max_expires_at, auth_method,
                                   revoked_at, revoked_reason)
        VALUES (101, gen_random_uuid(), 3, repeat('d', 64), now() + interval '1 day', now() + interval '7 days',
                'password', now(), 'logout');
        INSERT INTO user_sessions (id, pid, user_id, token_hash, expires_at, max_expires_at, auth_method,
                                   kiosk_locked_event_id)
        VALUES (102, gen_random_uuid(), 1, '{kiosk_hash}', now() + interval '1 day', now() + interval '7 days',
                'password', 10);
        INSERT INTO user_sessions (id, pid, user_id, token_hash, expires_at, max_expires_at, auth_method)
        VALUES
          (103, gen_random_uuid(), 3, repeat('e', 64), now() + interval '1 day', now() + interval '7 days', 'password'),
          (104, gen_random_uuid(), 4, repeat('f', 64), now() + interval '1 day', now() + interval '7 days', 'password'),
          (105, gen_random_uuid(), 5, repeat('1', 64), now() + interval '1 day', now() + interval '7 days', 'password'),
          (106, gen_random_uuid(), 6, repeat('2', 64), now() + interval '1 day', now() + interval '7 days', 'password'),
          (107, gen_random_uuid(), 7, repeat('3', 64), now() + interval '1 day', now() + interval '7 days', 'password');

        INSERT INTO event_participations (id, pid, event_id, user_id, status, participation_type)
        VALUES (20, gen_random_uuid(), 10, 2, 'registered', 'attendee');
        INSERT INTO event_tickets (id, pid, participation_id, ticket_code)
        VALUES (30, gen_random_uuid(), 20, 'ABCDEF0123456789ABCD');
        INSERT INTO event_check_ins (id, pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method)
        VALUES (40, gen_random_uuid(), 30, 10, 2, 1, now() - interval '30 minutes', 'manual');
        "
    ))
    .await
    .expect("seed users, sessions, a kiosk-locked session and a check-in before the migration");

    for sql in [
        oauth_insert("login", "NULL", "NULL", "NULL"),
        oauth_insert("register", "NULL", "NULL", "NULL"),
        oauth_insert("link", "2", "100", "NULL"),
        oauth_insert("step_up", "2", "100", "'password.change'"),
    ] {
        db.execute_unprepared(&sql)
            .await
            .expect("old OAuth operations insert before the migration");
    }
}

#[tokio::test]
#[serial]
async fn ma_t1_11_ma_t9_05_multi_account_migration_constraints_and_round_trip() {
    with_isolated_migration_db(|db, _db_url, _admin_url| async move {
        let pending = Migrator::get_pending_migrations(&db)
            .await
            .expect("list pending migrations");
        let idx = pending
            .iter()
            .position(|m| m.name() == MIGRATION_NAME)
            .expect("multi-account migration registered");
        Migrator::up(&db, Some(u32::try_from(idx).expect("index fits u32")))
            .await
            .expect("migrate up to just before the multi-account migration");
        assert_eq!(query_scalar_i64(&db, NEW_TABLES_EXIST).await, 0);

        seed_before_migration(&db).await;
        let checks_before = widened_check_defs(&db).await;

        Migrator::up(&db, Some(1))
            .await
            .expect("apply the multi-account migration");
        assert_eq!(query_scalar_i64(&db, NEW_TABLES_EXIST).await, 3);

        // 1. Existing sessions still resolve; the revoked one still does not.
        let active = session_model::find_active_with_user_by_token_hash(&db, &tokens::hash(ACTIVE_RAW))
            .await
            .expect("resolve the active session");
        assert_eq!(active.map(|(s, u)| (s.id, u.id)), Some((100, 2)));
        let kiosk = session_model::find_active_with_user_by_token_hash(&db, &tokens::hash(KIOSK_RAW))
            .await
            .expect("resolve the kiosk-locked session")
            .expect("kiosk-locked session stays valid");
        assert_eq!(kiosk.0.kiosk_locked_event_id, Some(10));
        assert!(
            session_model::find_active_with_user_by_token_hash(&db, &"d".repeat(64))
                .await
                .unwrap()
                .is_none()
        );

        // Old operations still insert after the migration.
        for sql in [
            oauth_insert("login", "NULL", "NULL", "NULL"),
            oauth_insert("register", "NULL", "NULL", "NULL"),
            oauth_insert("link", "2", "100", "NULL"),
            oauth_insert("step_up", "2", "100", "'password.change'"),
        ] {
            db.execute_unprepared(&sql)
                .await
                .expect("old OAuth operations insert after the migration");
        }

        // 2. MA-T9-05: `add_account` binding.
        db.execute_unprepared(&oauth_insert("add_account", "NULL", "NULL", "NULL"))
            .await
            .expect("plain add_account row");
        db.execute_unprepared(&oauth_insert("add_account", "2", "NULL", "NULL"))
            .await
            .expect("add_account re-auth row with the expected account");
        for (operation, user, session, action) in [
            ("add_account", "NULL", "100", "NULL"),
            ("add_account", "NULL", "NULL", "'password.change'"),
            ("add_account", "2", "100", "'password.change'"),
            ("login", "2", "NULL", "NULL"),
        ] {
            let err = db
                .execute_unprepared(&oauth_insert(operation, user, session, action))
                .await
                .expect_err("binding violation must be rejected");
            assert_violation(&err, "23514", "ck_oauth_transactions_target_binding");
        }
        let err = db
            .execute_unprepared(&oauth_insert("switch", "NULL", "NULL", "NULL"))
            .await
            .expect_err("unknown operation");
        assert_violation(&err, "23514", "ck_oauth_transactions_operation");

        // 3. Members.
        insert_group(&db, 1).await;
        for (user, session, slot) in [(2, 100, 1), (3, 103, 2), (4, 104, 3), (5, 105, 4), (6, 106, 5)] {
            insert_member(&db, 1, user, &session.to_string(), slot)
                .await
                .expect("five members fit");
        }
        let err = insert_member(&db, 1, 7, "107", 6)
            .await
            .expect_err("sixth slot");
        assert_violation(&err, "23514", "ck_account_session_group_members_slot");
        let err = insert_member(&db, 1, 7, "107", 0)
            .await
            .expect_err("slot zero");
        assert_violation(&err, "23514", "ck_account_session_group_members_slot");
        let err = insert_member(&db, 1, 7, "107", 3)
            .await
            .expect_err("taken slot");
        assert_violation(&err, "23505", "uq_account_session_group_members_group_slot");
        insert_group(&db, 2).await;
        let err = insert_member(&db, 2, 7, "100", 1)
            .await
            .expect_err("session already in a group");
        assert_violation(&err, "23505", "uq_account_session_group_members_session");
        insert_member(&db, 2, 2, "NULL", 1)
            .await
            .expect("the same user may be in another group");
        let err = insert_member(&db, 2, 2, "107", 2)
            .await
            .expect_err("user twice in one group");
        assert_violation(&err, "23505", "uq_account_session_group_members_group_user");

        let err = db
            .execute_unprepared(
                "INSERT INTO account_session_groups (pid, token_hash, expires_at) \
                 VALUES (gen_random_uuid(), repeat('A', 64), now() + interval '1 day')",
            )
            .await
            .expect_err("uppercase token hash");
        assert_violation(&err, "23514", "ck_account_session_groups_token_hash");

        db.execute_unprepared("DELETE FROM user_sessions WHERE id = 106")
            .await
            .expect("delete a member's session row");
        assert!(
            query_scalar_bool(
                &db,
                "SELECT session_id IS NULL FROM account_session_group_members \
                 WHERE group_id = 1 AND user_id = 6",
            )
            .await,
            "deleting the session row sets the member's session_id to NULL"
        );
        db.execute_unprepared("DELETE FROM account_session_groups WHERE id = 1")
            .await
            .expect("delete a group");
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT COUNT(*)::bigint FROM account_session_group_members WHERE group_id = 1",
            )
            .await,
            0,
            "members cascade with their group"
        );

        // 4. Audit `ip_hash`.
        let audit = |ip: &str| {
            format!(
                "INSERT INTO account_session_audit_logs (event_type, outcome, ip_hash) \
                 VALUES ('login', 'success', {ip})"
            )
        };
        db.execute_unprepared(&audit("repeat('a', 32)"))
            .await
            .expect("32 lowercase hex characters");
        db.execute_unprepared(&audit("NULL"))
            .await
            .expect("no ip hash");
        for bad in [
            "repeat('A', 32)",
            "repeat('a', 31)",
            "'203.0.113.7'",
            "'2001:db8::1'",
            "repeat('g', 32)",
        ] {
            let err = db
                .execute_unprepared(&audit(bad))
                .await
                .expect_err("ip_hash must be 32 lowercase hex characters");
            assert_violation(&err, "23514", "ck_account_session_audit_logs_ip_hash");
        }
        let err = db
            .execute_unprepared(
                "INSERT INTO account_session_audit_logs (event_type, outcome, reason) \
                 VALUES ('login', 'success', 'Not-A-Code')",
            )
            .await
            .expect_err("reason code");
        assert_violation(&err, "23514", "ck_account_session_audit_logs_reason");

        // 5. `synced_at`.
        assert!(
            query_scalar_bool(&db, "SELECT synced_at IS NULL FROM event_check_ins WHERE id = 40")
                .await
        );
        let err = db
            .execute_unprepared(
                "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, \
                   checked_in_at, method, synced_at) \
                 SELECT gen_random_uuid(), 30, 10, 3, 1, now(), 'qr', now() - interval '1 minute'",
            )
            .await
            .expect_err("synced before scanned");
        assert_violation(&err, "23514", "ck_event_check_ins_synced_after_scan");

        // 6. New admin audit actions.
        let admin_audit = |action: &str, target: &str| {
            format!(
                "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid) \
                 VALUES (gen_random_uuid(), 1, '{action}', '{target}', gen_random_uuid())"
            )
        };
        db.execute_unprepared(&admin_audit("policy.multi_account_updated", "policy"))
            .await
            .expect("policy.multi_account_updated targets a policy");
        db.execute_unprepared(&admin_audit("check_in.offline_discarded", "event"))
            .await
            .expect("check_in.offline_discarded targets an event");
        for (action, target) in [
            ("policy.multi_account_updated", "event"),
            ("check_in.offline_discarded", "policy"),
        ] {
            let err = db
                .execute_unprepared(&admin_audit(action, target))
                .await
                .expect_err("wrong target type");
            assert_violation(&err, "23514", "ck_admin_audit_logs_action_target_pair");
        }

        // 7. Flag row.
        assert_eq!(
            query_scalar_string(
                &db,
                "SELECT enabled::text FROM system_feature_flags WHERE key = 'multi_account_enabled'",
            )
            .await,
            "false"
        );

        // 8. MA-T1-11: down restores the previous schema; up again matches the first up.
        let after_up = new_schema_sigs(&db).await;
        Migrator::down(&db, Some(1))
            .await
            .expect("roll back the multi-account migration");
        assert_eq!(query_scalar_i64(&db, NEW_TABLES_EXIST).await, 0);
        assert_eq!(query_scalar_i64(&db, SYNCED_AT_EXISTS).await, 0);
        assert_eq!(query_scalar_i64(&db, FLAG_ROWS).await, 0);
        assert_eq!(widened_check_defs(&db).await, checks_before);
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT COUNT(*)::bigint FROM oauth_transactions WHERE operation = 'add_account'",
            )
            .await,
            0
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT COUNT(*)::bigint FROM event_check_ins WHERE id = 40",
            )
            .await,
            1,
            "rolling back keeps existing check-ins"
        );

        Migrator::up(&db, Some(1))
            .await
            .expect("re-apply the multi-account migration");
        assert_eq!(new_schema_sigs(&db).await, after_up);
        assert_eq!(query_scalar_i64(&db, FLAG_ROWS).await, 1);
    })
    .await;
}
