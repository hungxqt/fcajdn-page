// Exercise the private importer against a disposable database. No CLI bypass.
#[path = "../../src/tasks/seed_d04/fixtures.rs"]
mod fixtures;

use event_platform::app::App;
use fixtures::{inspect_or_install, Report, EVENT_A};
use loco_rs::{boot::run_task, task::Vars, testing::prelude::*, Result};
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseConnection, DbBackend, IsolationLevel, Statement,
    TransactionTrait,
};
use serial_test::serial;

use super::dev_seed::{self, Mode};

async fn run(db: &DatabaseConnection, mode: Mode) -> Result<Report> {
    let access = if mode == Mode::Apply {
        AccessMode::ReadWrite
    } else {
        AccessMode::ReadOnly
    };
    let tx = db
        .begin_with_config(Some(IsolationLevel::ReadCommitted), Some(access))
        .await?;
    match inspect_or_install(&tx, mode).await {
        Ok(report) => {
            tx.commit().await?;
            Ok(report)
        }
        Err(err) => {
            tx.rollback().await?;
            Err(err)
        }
    }
}

async fn snapshot(db: &DatabaseConnection) -> serde_json::Value {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, r"
SELECT jsonb_build_object(
    'users', (SELECT count(*) FROM users),
    'events', (SELECT count(*) FROM events),
    'people', (SELECT count(*) FROM event_participations),
    'tickets', (SELECT count(*) FROM event_tickets),
    'check_ins', (SELECT count(*) FROM event_check_ins),
    'scan_ids', (SELECT md5(string_agg(pid::text || id || updated_at, ',' ORDER BY pid)) FROM event_check_ins),
    'outbox', (SELECT count(*) FROM outbox_events),
    'emails', (SELECT count(*) FROM email_notifications),
    'inbox', (SELECT count(*) FROM user_notifications),
    'chatops', (SELECT count(*) FROM chatops_deliveries)
) AS state")).await.unwrap().unwrap().try_get("", "state").unwrap()
}

#[tokio::test]
#[serial]
async fn cli_and_connected_database_guards_fail_closed() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let before = snapshot(&ctx.db).await;
    let tx = ctx.db.begin().await.unwrap();
    assert!(dev_seed::check_database(&tx).await.is_err());
    tx.rollback().await.unwrap();
    assert!(
        dev_seed::begin(ctx, &Vars::default(), "ENABLE_D04_DEV_SEED")
            .await
            .is_err()
    );
    for args in [
        vec![],
        vec!["dry_run:true"],
        vec!["verify_only:true"],
        vec!["dry_run:false", "confirm:dev-page"],
        vec![
            "dry_run:false",
            "confirm:dev-page",
            "ENABLE_D04_DEV_SEED:true",
        ],
        vec![
            "dry_run:false",
            "confirm:dev-page",
            "database:event_platform_dev",
        ],
    ] {
        let vars = Vars::from_args(args.into_iter().map(str::to_owned).collect());
        let err = run_task::<App>(ctx, Some(&"seed_d04".to_owned()), &vars)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("guard refused"), "{err}");
    }
    assert_eq!(snapshot(&ctx.db).await, before);
}

#[tokio::test]
#[serial]
async fn read_only_and_concurrent_imports_preserve_overlap_and_edits() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let before = snapshot(db).await;
    let preview = run(db, Mode::DryRun).await.unwrap();
    assert_eq!(preview.missing, 261);
    assert!(!run(db, Mode::Verify).await.unwrap().complete());
    assert_eq!(snapshot(db).await, before);

    let (a, b) = tokio::join!(run(db, Mode::Apply), run(db, Mode::Apply));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(a.complete() && b.complete());
    assert_eq!(a.created + b.created, 261);
    assert_eq!(a.existing + b.existing, 261);

    let inserted = snapshot(db).await;
    assert_eq!(inserted["users"], 32);
    assert_eq!(inserted["tickets"], 58);
    assert_eq!(inserted["check_ins"], 52);
    for key in ["outbox", "emails", "inbox", "chatops"] {
        assert_eq!(inserted[key], before[key]);
    }
    let report = run(db, Mode::Verify).await.unwrap();
    report.print(Mode::Verify).unwrap();
    assert!(report.complete());
    assert_eq!(
        report.observed["checked_in"],
        serde_json::json!({"a_total":26,"b_total":24,"both":21,"a_only":5,"b_only":3})
    );
    assert_eq!(
        report.observed["registered"],
        serde_json::json!({"a_total":27,"b_total":26,"both":23,"a_only":4,"b_only":3})
    );
    assert_eq!(snapshot(db).await, inserted);
    run_task::<App>(
        ctx,
        Some(&"check_registration_counters".to_owned()),
        &Vars::default(),
    )
    .await
    .unwrap();
    let row = db.query_one_raw(Statement::from_string(DbBackend::Postgres,r"
SELECT
    NOT EXISTS (SELECT FROM users WHERE email NOT LIKE '%@example.test' OR password IS NOT NULL OR role <> 'user') AS safe_users,
    (SELECT count(*) FROM users WHERE name = 'Nguyễn Minh An') = 2 AS duplicate_names,
    (SELECT count(*) FROM event_check_ins c
      JOIN event_tickets t ON t.id = c.ticket_id
      JOIN event_participations p ON p.id = t.participation_id
      JOIN events e ON e.id = p.event_id
      WHERE t.status = 'active' AND t.issued_at >= p.registered_at AND t.issued_at <= c.checked_in_at
        AND p.user_id = c.user_id AND e.id = c.event_id
        AND c.checked_in_at BETWEEN e.starts_at AND e.ends_at) = 52 AS valid_scans,
    (SELECT count(*) FROM event_participations WHERE participation_type = 'speaker' AND status = 'approved') = 2 AS speakers,
    (SELECT count(*) FROM event_participations WHERE status = 'revoked') = 1 AS revoked,
    (SELECT count(*) FROM (SELECT event_id,user_id FROM event_participations GROUP BY event_id,user_id
        HAVING count(*) = 2 AND bool_or(status = 'registered') AND bool_or(status = 'cancelled')) r) = 1 AS reapply
")).await.unwrap().unwrap();
    for field in [
        "safe_users",
        "duplicate_names",
        "valid_scans",
        "speakers",
        "revoked",
        "reapply",
    ] {
        assert!(row.try_get::<bool>("", field).unwrap(), "{field}");
    }

    // Deliberate QA edits remain intact even when apply is run again.
    let tx = db.begin().await.unwrap();
    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE events SET title = 'Edited by QA' WHERE pid = $1",
        [EVENT_A.into()],
    ))
    .await
    .unwrap();
    tx.execute_unprepared(
        "DELETE FROM event_check_ins WHERE id = (SELECT min(id) FROM event_check_ins)",
    )
    .await
    .unwrap();
    for mode in [Mode::Verify, Mode::Apply] {
        let drift = inspect_or_install(&tx, mode).await.unwrap();
        assert_eq!(drift.created, 0);
        assert_eq!(drift.missing, 1);
        assert_eq!(drift.drift.len(), 1);
        assert!(!drift.complete());
    }
    tx.rollback().await.unwrap();
}

#[tokio::test]
#[serial]
async fn deterministic_identity_collision_aborts_import() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    db.execute_unprepared("INSERT INTO users (pid, email, name, api_key, created_at, updated_at)
      VALUES (gen_random_uuid(),'d04-31@example.test','Separate record',gen_random_uuid()::text,now(),now())").await.unwrap();
    let before = snapshot(db).await;
    for mode in [Mode::DryRun, Mode::Apply] {
        let err = run(db, mode).await.err().unwrap();
        assert!(err.to_string().contains("collision at users"), "{err}");
    }
    assert_eq!(snapshot(db).await, before);
}
