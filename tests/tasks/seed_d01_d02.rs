// Compile the private fixture modules here to exercise imports against the
// isolated test database without providing a runtime guard bypass.
#[path = "../../src/tasks/seed_d01_d02/fixtures.rs"]
mod fixtures;
#[path = "../../src/tasks/seed_d01_d02/guard.rs"]
mod guard;
#[path = "../../src/tasks/seed_d01_d02/report.rs"]
mod report;

use event_platform as seed_d01_d02_app;
use event_platform::{app::App, models::attendee_applications};
use fixtures::{inspect_or_install, MAIN_EVENT};
use guard::Mode;
use loco_rs::{boot::run_task, task::Vars, testing::prelude::*, Result};
use report::Report;
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseConnection, DbBackend, IsolationLevel, Statement,
    TransactionTrait,
};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn registered_task_rejects_cli_bypasses_without_writes() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let snapshot = Statement::from_string(
        DbBackend::Postgres,
        "SELECT count(*)::bigint AS n FROM users",
    );
    let before = ctx
        .db
        .query_one_raw(snapshot.clone())
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64>("", "n")
        .unwrap();
    for args in [
        vec![],
        vec!["dry_run:false", "confirm:dev-page"],
        vec![
            "dry_run:false",
            "confirm:dev-page",
            "ENABLE_D01_D02_DEV_SEED:true",
        ],
        vec![
            "dry_run:false",
            "confirm:dev-page",
            "database:event_platform_dev",
        ],
    ] {
        let vars = Vars::from_args(args.into_iter().map(str::to_owned).collect());
        let err = run_task::<App>(ctx, Some(&"seed_d01_d02".to_owned()), &vars)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("guard refused"), "{err}");
    }
    let after = ctx
        .db
        .query_one_raw(snapshot)
        .await
        .unwrap()
        .unwrap()
        .try_get::<i64>("", "n")
        .unwrap();
    assert_eq!(before, after);
}

async fn run_fixture(db: &DatabaseConnection, mode: Mode) -> Result<Report> {
    let access = if mode == Mode::Apply {
        AccessMode::ReadWrite
    } else {
        AccessMode::ReadOnly
    };
    let tx = db
        .begin_with_config(Some(IsolationLevel::ReadCommitted), Some(access))
        .await?;
    let result = inspect_or_install(&tx, mode).await;
    if result.is_ok() {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    result
}

async fn snapshot(db: &DatabaseConnection) -> serde_json::Value {
    let row = db.query_one_raw(Statement::from_string(DbBackend::Postgres, r#"
SELECT jsonb_build_object(
  'users', (SELECT count(*) FROM users), 'events', (SELECT count(*) FROM events),
  'participations', (SELECT count(*) FROM event_participations), 'applications', (SELECT count(*) FROM attendee_applications),
  'restrictions', (SELECT count(*) FROM event_participation_restrictions),
  'tickets', (SELECT count(*) FROM event_tickets), 'questions', (SELECT count(*) FROM event_intake_questions),
  'answers', (SELECT count(*) FROM attendee_application_answers),
  'public_ids', (SELECT md5(string_agg(pid::text, ',' ORDER BY pid)) FROM (
   SELECT pid FROM users UNION ALL SELECT pid FROM events UNION ALL SELECT pid FROM event_participations
   UNION ALL SELECT pid FROM attendee_applications UNION ALL SELECT pid FROM event_tickets
   UNION ALL SELECT pid FROM event_intake_questions UNION ALL SELECT pid FROM event_participation_restrictions) x),
  'timestamps', (SELECT md5(string_agg(updated_at::text, ',' ORDER BY pid)) FROM event_participations),
  'outbox', (SELECT count(*) FROM outbox_events), 'email', (SELECT count(*) FROM email_notifications),
  'inbox', (SELECT count(*) FROM user_notifications), 'chatops', (SELECT count(*) FROM chatops_deliveries)
) AS state"#)).await.unwrap().unwrap();
    row.try_get("", "state").unwrap()
}

#[tokio::test]
#[serial]
async fn read_only_and_concurrent_apply_preserve_ids_and_qa_edits() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let before = snapshot(db).await;
    let wrong_db = db.begin().await.unwrap();
    assert!(guard::check_database(&wrong_db).await.is_err());
    wrong_db.rollback().await.unwrap();
    let dry = run_fixture(db, Mode::DryRun).await.unwrap();
    dry.print(Mode::DryRun).unwrap();
    assert_eq!(dry.rows["users"].skipped, 52);
    assert!(!run_fixture(db, Mode::Verify).await.unwrap().complete());
    assert_eq!(snapshot(db).await, before);

    let (first, second) = tokio::join!(run_fixture(db, Mode::Apply), run_fixture(db, Mode::Apply));
    let first = first.unwrap();
    let second = second.unwrap();
    assert!(first.complete(), "{:?}", first.drift);
    assert!(second.complete(), "{:?}", second.drift);
    assert_eq!(
        first.rows["event_participations"].created + second.rows["event_participations"].created,
        74
    );
    assert_eq!(
        first.rows["event_participations"].existing + second.rows["event_participations"].existing,
        74
    );
    let inserted = snapshot(db).await;
    assert_eq!(inserted["participations"], 74);
    assert_eq!(inserted["applications"], 73);
    assert_eq!(inserted["restrictions"], 7);
    assert_eq!(inserted["tickets"], 47);
    assert_eq!(inserted["answers"], 84);
    for table in ["outbox", "email", "inbox", "chatops"] {
        assert_eq!(inserted[table], before[table]);
    }
    let report = run_fixture(db, Mode::Verify).await.unwrap();
    assert!(report.complete(), "{:?}", report.drift);
    assert_eq!(snapshot(db).await, inserted);
    run_task::<App>(
        ctx,
        Some(&"check_registration_counters".to_owned()),
        &Vars::default(),
    )
    .await
    .unwrap();
    assert!(attendee_applications::Model::reconcile_invariants(db)
        .await
        .unwrap()
        .is_clean());

    let invariants = db.query_one_raw(Statement::from_string(DbBackend::Postgres, r#"
SELECT
  (SELECT count(*) FROM users WHERE role <> 'user' OR password IS NOT NULL) = 0 AS no_privileged_login,
  (SELECT count(*) FROM attendee_applications a WHERE a.reviewed_at < a.submitted_at OR a.approved_at < a.submitted_at) = 0 AS coherent_reviews,
  (SELECT count(*) FROM event_participations p JOIN events e ON e.id = p.event_id WHERE p.created_at < e.published_at OR e.created_at > e.published_at) = 0 AS coherent_events,
  (SELECT count(*) FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id
  WHERE t.issued_at < p.registered_at OR t.invalidated_at < t.issued_at) = 0 AS coherent_tickets,
  (SELECT count(*) FROM event_participations p LEFT JOIN attendee_applications a ON a.participation_id = p.id
  WHERE a.id IS NULL AND p.created_at < (SELECT to_timestamp(applied_at) FROM seaql_migrations
      WHERE version = 'm20261401_000001_attendee_applications')) = 1 AS legacy_has_no_application,
  (SELECT count(*) FROM attendee_application_answers WHERE answer_text = '=1+1') = 12 AS formula_cells,
  (SELECT count(*) FROM attendee_applications WHERE reason LIKE '%' || chr(10) || '%') = 48 AS multiline_reasons,
  (SELECT count(*) FROM (SELECT event_id, user_id FROM event_participations GROUP BY event_id, user_id
 HAVING count(*) = 2 AND bool_or(status = 'registered') AND bool_or(status IN ('cancelled', 'rejected'))
 AND min(created_at) < max(created_at)) events) = 2 AS reapplications
"#)).await.unwrap().unwrap();
    for key in [
        "no_privileged_login",
        "coherent_reviews",
        "coherent_events",
        "coherent_tickets",
        "legacy_has_no_application",
        "formula_cells",
        "multiline_reasons",
        "reapplications",
    ] {
        assert!(invariants.try_get::<bool>("", key).unwrap(), "{key}");
    }

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE events SET title = title || ' QA edit' WHERE pid = $1",
        [MAIN_EVENT.into()],
    ))
    .await
    .unwrap();
    let verified = run_fixture(db, Mode::Verify).await.unwrap();
    assert_eq!(verified.rows["events"].mismatched, 1);
    let rerun = run_fixture(db, Mode::Apply).await.unwrap();
    assert_eq!(rerun.rows["events"].mismatched, 1);
    assert_eq!(rerun.rows["events"].created, 0);
    assert_eq!(snapshot(db).await, inserted);
}

#[tokio::test]
#[serial]
async fn late_collision_rolls_back_entire_install() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    db.execute_unprepared("INSERT INTO users (pid, email, name, api_key, created_at, updated_at) VALUES (gen_random_uuid(), 'd01-attendee-048@example.test', 'Separate test record', gen_random_uuid()::text, now(), now())").await.unwrap();
    let before = snapshot(db).await;
    let err = run_fixture(db, Mode::Apply).await.err().unwrap();
    assert!(err.to_string().contains("collision at users"), "{err}");
    assert_eq!(snapshot(db).await, before);
}
