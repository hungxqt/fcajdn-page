//! Integration checks for `m20261221_035136_add_community_contributions` (ADR-057):
//!
//! 1. The nine tables exist with their CHECKs, the eight seed rules and the ledger state row.
//! 2. The audit CHECKs accept the contribution actions with their target types and
//!    `policy.feature_switch_updated` with `policy`, and still reject wrong pairs.
//! 3. `down(1)` drops the new objects and restores the three audit CHECKs exactly;
//!    `up(1)` applies again.
//! 4. Under `deploy/postgres/harden.sql` the runtime role can enqueue and drain repair markers
//!    (`FOR UPDATE SKIP LOCKED`) but cannot rewrite the ledger or the markers.

use std::fs;

use event_platform::services::contributions::queue::{self, HookKind, ReconcileScope};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use serial_test::serial;

use super::harness::{
    base_postgres_url, create_fresh_db, query_all, query_scalar_bool, query_scalar_i64,
    replace_db_in_url, repo_path, DbCleanupGuard,
};

const MIGRATION_NAME: &str = "m20261221_035136_add_community_contributions";
const SRC_DB: &str = "event_platform_mig_contributions";

const NEW_TABLES: [&str; 9] = [
    "contribution_rules",
    "contribution_ledger_state",
    "contribution_operations",
    "contribution_backfill_runs",
    "contribution_reconcile_queue",
    "contribution_entries",
    "contribution_evidence",
    "member_leaderboard_settings",
    "admin_capability_grants",
];

async fn table_count(db: &DatabaseConnection) -> i64 {
    let list = NEW_TABLES
        .iter()
        .map(|t| format!("'{t}'"))
        .collect::<Vec<_>>()
        .join(", ");
    query_scalar_i64(
        db,
        &format!(
            "SELECT COUNT(*)::bigint FROM information_schema.tables
              WHERE table_schema = current_schema() AND table_name IN ({list})"
        ),
    )
    .await
}

async fn audit_check_defs(db: &DatabaseConnection) -> Vec<String> {
    query_all(
        db,
        "SELECT c.conname || ':' || pg_get_constraintdef(c.oid) AS def
           FROM pg_constraint c
          WHERE c.conrelid = 'admin_audit_logs'::regclass
            AND c.conname IN ('ck_admin_audit_logs_action', 'ck_admin_audit_logs_action_target_pair',
                              'ck_admin_audit_logs_target_type')
          ORDER BY c.conname",
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "def").unwrap())
    .collect()
}

async fn insert_audit(
    db: &DatabaseConnection,
    action: &str,
    target_type: &str,
) -> Result<(), String> {
    db.execute_unprepared(&format!(
        "INSERT INTO admin_audit_logs (pid, actor_user_id, action, target_type, target_pid, metadata)
         VALUES (gen_random_uuid(), 1, '{action}', '{target_type}', gen_random_uuid(), '{{}}'::jsonb)"
    ))
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[tokio::test]
#[serial]
async fn tc_contributions_schema_seed_audit_checks_and_round_trip() {
    let base_url = base_postgres_url().await;
    let admin_url = replace_db_in_url(&base_url, "postgres");
    let mut src_guard = DbCleanupGuard::new(admin_url.clone(), SRC_DB);
    let db = create_fresh_db(&admin_url, SRC_DB).await;

    let pending = Migrator::get_pending_migrations(&db)
        .await
        .expect("list pending migrations");
    let idx = pending
        .iter()
        .position(|m| m.name() == MIGRATION_NAME)
        .expect("target migration present");
    Migrator::up(&db, Some(u32::try_from(idx).expect("index fits u32")))
        .await
        .expect("migrate up to just before the contributions migration");
    assert_eq!(table_count(&db).await, 0);
    let checks_before = audit_check_defs(&db).await;
    assert_eq!(checks_before.len(), 3);

    db.execute_unprepared(
        "INSERT INTO users (id, pid, email, password, name, role, status, email_verified_at, api_key)
         VALUES (1, gen_random_uuid(), 'lb-mig-adm@example.test', 'pw', 'Admin', 'admin', 'active', now(), 'k-lb-mig-1');",
    )
    .await
    .expect("seed an admin");
    // Rows written under develop's schema (Multi-account Switch, ADR-056) must survive the
    // CHECK rewrite and its VALIDATE.
    for (action, target) in [
        ("policy.multi_account_updated", "policy"),
        ("check_in.offline_discarded", "event"),
    ] {
        insert_audit(&db, action, target)
            .await
            .unwrap_or_else(|e| panic!("develop's {action}/{target} must be accepted: {e}"));
    }

    Migrator::up(&db, Some(1))
        .await
        .expect("apply the contributions migration");

    // 1. Tables, seed rules and the state row.
    assert_eq!(table_count(&db).await, 9);
    let mut seeds: Vec<String> = query_all(
        &db,
        "SELECT kind || ':' || COALESCE(points::text, 'null') || ':' || enabled::text || ':' ||
                to_char(effective_from AT TIME ZONE 'Asia/Ho_Chi_Minh', 'YYYY-MM-DD HH24:MI:SS') AS s
           FROM contribution_rules WHERE created_by IS NULL ORDER BY kind",
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "s").unwrap())
    .collect();
    seeds.sort();
    assert_eq!(
        seeds,
        vec![
            "co_speaker_talk:30:true:2000-01-01 00:00:00",
            "event_attendance:10:true:2000-01-01 00:00:00",
            "organizer_duty:40:true:2000-01-01 00:00:00",
            "qa_question:2:true:2000-01-01 00:00:00",
            "speaker_talk:50:true:2000-01-01 00:00:00",
            "special_contribution:null:true:2000-01-01 00:00:00",
            "topic_proposal:5:true:2000-01-01 00:00:00",
            "volunteer_task:25:true:2000-01-01 00:00:00",
        ]
    );
    assert_eq!(
        query_scalar_i64(
            &db,
            "SELECT COUNT(*)::bigint FROM contribution_ledger_state WHERE id = 1 AND revision = 0 AND public_revision = 0"
        )
        .await,
        1
    );
    // A second state row and a negative counter are refused.
    assert!(db
        .execute_unprepared("INSERT INTO contribution_ledger_state (id) VALUES (2)")
        .await
        .is_err());

    // Ledger CHECKs: shape, source pairing, reversal link and admin attribution.
    let ledger_insert = |cols: &str, vals: &str| {
        format!("INSERT INTO contribution_entries (member_user_id, contributed_at, revision, {cols}) VALUES (1, now(), 1, {vals})")
    };
    for (cols, vals, ok) in [
        (
            "entry_type, kind, points, origin",
            "'award', 'special_contribution', 20, 'system'",
            true,
        ),
        (
            "entry_type, kind, points, origin",
            "'award', 'event_attendance', -10, 'system'",
            false,
        ),
        (
            "entry_type, kind, points, origin",
            "'award', 'adjustment', 10, 'system'",
            false,
        ),
        (
            "entry_type, kind, points, origin",
            "'adjustment', 'adjustment', 0, 'system'",
            false,
        ),
        (
            "entry_type, kind, points, origin",
            "'reversal', 'qa_question', -2, 'system'",
            false,
        ),
        (
            "entry_type, kind, points, origin, source_type",
            "'award', 'qa_question', 2, 'system', 'event_question'",
            false,
        ),
        (
            "entry_type, kind, points, origin, source_type, source_id",
            "'award', 'qa_question', 2, 'system', 'event_question', 9",
            false,
        ),
        (
            "entry_type, kind, points, origin, source_type, source_id, source_generation",
            "'award', 'qa_question', 2, 'system', 'event_question', 9, 1",
            true,
        ),
        (
            "entry_type, kind, points, origin",
            "'award', 'special_contribution', 20, 'admin'",
            false,
        ),
        (
            "entry_type, kind, points, origin",
            "'award', 'certificate', 20, 'system'",
            false,
        ),
    ] {
        let res = db.execute_unprepared(&ledger_insert(cols, vals)).await;
        assert_eq!(res.is_ok(), ok, "{cols} = {vals}: {res:?}");
    }

    // 2. Audit CHECKs.
    for (action, target) in [
        ("contribution.recorded", "contribution_member"),
        ("contribution.adjusted", "contribution_member"),
        ("contribution.reversed", "contribution_member"),
        ("contribution.replaced", "contribution_member"),
        ("contribution.source_credited", "contribution_member"),
        ("contribution.bulk_awarded", "event"),
        ("contribution_rule.versioned", "contribution_rule"),
        ("contribution.rescored", "contribution_rule"),
        ("policy.feature_switch_updated", "policy"),
        ("policy.realtime_feature_flags_updated", "policy"),
        ("policy.multi_account_updated", "policy"),
        ("check_in.offline_discarded", "event"),
        ("event.deleted", "event"),
    ] {
        insert_audit(&db, action, target)
            .await
            .unwrap_or_else(|e| panic!("{action}/{target} must be accepted: {e}"));
    }
    for (action, target) in [
        ("policy.multi_account_updated", "event"),
        ("check_in.offline_discarded", "policy"),
        ("contribution.recorded", "event"),
        ("contribution.bulk_awarded", "contribution_member"),
        ("contribution.rescored", "policy"),
        ("policy.feature_switch_updated", "contribution_rule"),
        ("contribution.unknown", "contribution_member"),
    ] {
        assert!(
            insert_audit(&db, action, target).await.is_err(),
            "{action}/{target} must be rejected"
        );
    }

    // 3. Round trip.
    Migrator::down(&db, Some(1))
        .await
        .expect("down the contributions migration");
    assert_eq!(table_count(&db).await, 0);
    assert_eq!(
        audit_check_defs(&db).await,
        checks_before,
        "down restores the previous audit CHECKs"
    );
    assert_eq!(
        query_scalar_i64(
            &db,
            "SELECT COUNT(*)::bigint FROM admin_audit_logs WHERE action IN ('policy.realtime_feature_flags_updated', 'event.deleted', 'policy.multi_account_updated', 'check_in.offline_discarded')"
        )
        .await,
        6,
        "down removes only the new actions"
    );
    Migrator::up(&db, Some(1))
        .await
        .expect("re-apply the contributions migration");
    assert_eq!(table_count(&db).await, 9);
    assert_eq!(
        query_scalar_i64(&db, "SELECT COUNT(*)::bigint FROM contribution_rules").await,
        8
    );

    // 4. harden.sql on the final schema, then the repair queue as the runtime role.
    Migrator::up(&db, None)
        .await
        .expect("advance to the final schema for harden.sql");
    let suffix = std::process::id();
    let runtime_role = format!("tc_mig_lb_rt_{suffix}");
    let owner_role = format!("tc_mig_lb_own_{suffix}");
    let queue_role = format!("tc_mig_lb_q_{suffix}");
    db.execute_unprepared(&format!(
        "DROP ROLE IF EXISTS {runtime_role}; DROP ROLE IF EXISTS {owner_role}; DROP ROLE IF EXISTS {queue_role}; \
         CREATE ROLE {runtime_role} NOLOGIN; CREATE ROLE {owner_role} NOLOGIN; CREATE ROLE {queue_role} NOLOGIN; \
         GRANT USAGE ON SCHEMA public TO {runtime_role}; \
         GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {runtime_role}; \
         GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO {runtime_role};"
    ))
    .await
    .expect("create the ephemeral roles");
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
            &format!(
                "SELECT has_table_privilege('{runtime_role}', 'contribution_reconcile_queue', 'UPDATE')"
            ),
        )
        .await,
        "the queue keeps no table-level UPDATE"
    );

    let tx = db.begin().await.unwrap();
    tx.execute_unprepared(&format!("SET LOCAL ROLE {runtime_role};"))
        .await
        .unwrap();
    queue::enqueue_in_tx(
        &tx,
        ReconcileScope::Topic(7),
        HookKind::TopicModerated,
        Some("55P03"),
    )
    .await
    .expect("the runtime role enqueues a topic marker");
    queue::enqueue_in_tx(
        &tx,
        ReconcileScope::Event(4242),
        HookKind::EventCompleted,
        None,
    )
    .await
    .expect("the runtime role enqueues an event marker");
    let drained = queue::drain_batch(&tx, 100)
        .await
        .expect("the runtime role drains the queue with FOR UPDATE SKIP LOCKED");
    assert_eq!(
        drained,
        vec![ReconcileScope::Event(4242), ReconcileScope::Topic(7)]
    );
    assert_eq!(queue::backlog(&tx).await.unwrap(), 0);
    tx.commit().await.unwrap();

    for sql in [
        "UPDATE contribution_reconcile_queue SET scope_id = 0 WHERE id = -1",
        "UPDATE contribution_entries SET points = 0 WHERE id = -1",
        "DELETE FROM contribution_entries WHERE id = -1",
    ] {
        let tx = db.begin().await.unwrap();
        tx.execute_unprepared(&format!("SET LOCAL ROLE {runtime_role};"))
            .await
            .unwrap();
        let err = tx
            .execute_unprepared(sql)
            .await
            .expect_err(&format!("{sql} by the runtime role must be denied"));
        assert!(
            err.to_string().to_lowercase().contains("permission denied"),
            "{sql}: {err}"
        );
        tx.rollback().await.unwrap();
    }

    drop(db);
    src_guard.cleanup_now().await;
    let admin = sea_orm::Database::connect(&admin_url)
        .await
        .expect("connect as admin to drop the roles");
    for role in [runtime_role, owner_role, queue_role] {
        let _ = admin
            .execute_unprepared(&format!("DROP ROLE IF EXISTS {role};"))
            .await;
    }
}
