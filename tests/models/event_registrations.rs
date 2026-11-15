//! `event_registrations` schema, model hooks, upsert and lock helpers (design 6.7, 6.11, 19.2).

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
    models::{
        _entities::{event_participations, events},
        event_participations::{Model as Registration, RegistrationStatus},
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    IntoActiveModel, TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_user, event_insert_sql, registration_insert_sql, TEST_PASSWORD};

async fn db_error(db: &DatabaseConnection, sql: &str) -> DbErr {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
}

async fn expect_violation(db: &DatabaseConnection, sql: &str, state: &str, name: &str) {
    let err = db_error(db, sql).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some(state), "{err}");
    assert_eq!(db_constraint(&err).as_deref(), Some(name), "{err}");
}

/// A draft event (capacity 10) and two users.
async fn fixture(
    ctx: &loco_rs::app::AppContext,
) -> (
    events::Model,
    event_platform::models::users::Model,
    event_platform::models::users::Model,
) {
    let a = create_user(ctx, "a@example.test", TEST_PASSWORD, true).await;
    let b = create_user(ctx, "b@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(a.id, &[]))
        .await
        .unwrap();
    let event = events::Entity::find().one(&ctx.db).await.unwrap().unwrap();
    (event, a, b)
}

#[tokio::test]
#[serial]
async fn check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let (event, a, _) = fixture(ctx).await;
    let c = |o: &[(&str, &str)]| registration_insert_sql(event.id, a.id, o);

    // A bad status also violates ck_event_participations_cancel, which Postgres evaluates first
    // (CHECKs run in name order). To prove ck_event_participations_status on its own, drop the
    // other check inside a transaction that is rolled back.
    let tx = db.begin().await.unwrap();
    tx.execute_unprepared(
        "ALTER TABLE event_participations DROP CONSTRAINT ck_event_participations_cancel",
    )
    .await
    .unwrap();
    let err = tx
        .execute_unprepared(&c(&[("status", "'waitlisted'")]))
        .await
        .expect_err("bad status must be rejected");
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));
    assert_eq!(
        db_constraint(&err).as_deref(),
        Some("ck_event_participations_status")
    );
    tx.rollback().await.unwrap();
    // And on the real table a bad status is rejected as a check violation.
    let err = db_error(db, &c(&[("status", "'waitlisted'")])).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));
    // ck_event_participations_cancel, both branches.
    expect_violation(
        db,
        &c(&[("cancelled_at", "now()")]),
        "23514",
        "ck_event_participations_cancel",
    )
    .await;
    expect_violation(
        db,
        &c(&[("status", "'cancelled'")]),
        "23514",
        "ck_event_participations_cancel",
    )
    .await;
    assert!(event_participations::Entity::find()
        .all(db)
        .await
        .unwrap()
        .is_empty());

    // Valid rows of both statuses insert.
    db.execute_unprepared(&c(&[])).await.unwrap();
    let b = create_user(ctx, "b2@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&registration_insert_sql(
        event.id,
        b.id,
        &[("status", "'cancelled'"), ("cancelled_at", "now()")],
    ))
    .await
    .unwrap();
    let rows = event_participations::Entity::find().all(db).await.unwrap();
    assert_eq!(rows.len(), 2);
    for r in &rows {
        assert!(r.status.parse::<RegistrationStatus>().is_ok());
    }
}

#[tokio::test]
#[serial]
async fn unique_constraints_map_to_domain_errors() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let (event, a, b) = fixture(ctx).await;
    db.execute_unprepared(&registration_insert_sql(event.id, a.id, &[]))
        .await
        .unwrap();

    // Same (event, user): 23505 on the active partial unique index -> ParticipationConflict.
    let err = db_error(db, &registration_insert_sql(event.id, a.id, &[])).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23505"));
    assert_eq!(
        db_constraint(&err).as_deref(),
        Some("uq_event_participations_active")
    );
    assert!(matches!(
        AppError::from(err),
        AppError::ParticipationConflict
    ));

    // The same through the ActiveModel path the service uses.
    let dup = event_participations::ActiveModel {
        event_id: Set(event.id),
        user_id: Set(a.id),
        participation_type: Set("attendee".into()),
        status: Set("registered".into()),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect_err("duplicate must fail");
    assert!(matches!(
        AppError::from(dup),
        AppError::ParticipationConflict
    ));

    // A different user, and the same user on another event, are fine.
    db.execute_unprepared(&registration_insert_sql(event.id, b.id, &[]))
        .await
        .unwrap();
    db.execute_unprepared(&event_insert_sql(a.id, &[]))
        .await
        .unwrap();
    let other = events::Entity::find()
        .all(db)
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.id != event.id)
        .unwrap();
    db.execute_unprepared(&registration_insert_sql(other.id, a.id, &[]))
        .await
        .unwrap();

    // uq_event_participations_pid is a unique violation too, but not a known domain mapping.
    let pid: Uuid = event_participations::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .pid;
    let pid_sql = format!("'{pid}'");
    let c = create_user(ctx, "c@example.test", TEST_PASSWORD, true).await;
    let err = db_error(
        db,
        &registration_insert_sql(event.id, c.id, &[("pid", pid_sql.as_str())]),
    )
    .await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23505"));
    assert_eq!(
        db_constraint(&err).as_deref(),
        Some("uq_event_participations_pid")
    );
    assert!(matches!(AppError::from(err), AppError::Internal(_)));
}

#[tokio::test]
#[serial]
async fn counter_bump_past_capacity_maps_to_event_full() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let user = create_user(ctx, "cap@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        user.id,
        &[("capacity", "2"), ("registered_count", "2")],
    ))
    .await
    .unwrap();
    let err = db_error(
        db,
        "UPDATE events SET registered_count = registered_count + 1",
    )
    .await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));
    assert_eq!(
        db_constraint(&err).as_deref(),
        Some("ck_events_registered_count_range")
    );
    assert!(matches!(AppError::from(err), AppError::EventFull));

    // Going below zero violates the same constraint; that is the same domain mapping.
    db.execute_unprepared("UPDATE events SET registered_count = 0")
        .await
        .unwrap();
    let err = db_error(
        db,
        "UPDATE events SET registered_count = registered_count - 1",
    )
    .await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));
    assert!(matches!(AppError::from(err), AppError::EventFull));
}

#[tokio::test]
#[serial]
async fn registration_hooks_set_pid_and_updated_at() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let (event, a, _) = fixture(ctx).await;
    let now = chrono::Utc::now().fixed_offset();
    let caller_pid = Uuid::nil();
    let created = event_participations::ActiveModel {
        pid: Set(caller_pid),
        event_id: Set(event.id),
        user_id: Set(a.id),
        participation_type: Set("attendee".into()),
        status: Set("registered".into()),
        registered_at: Set(now),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();
    assert_ne!(created.pid, caller_pid);
    assert_eq!(created.pid.get_version_num(), 4);

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut active = created.clone().into_active_model();
    active.status = Set("cancelled".into());
    active.cancelled_at = Set(Some(chrono::Utc::now().fixed_offset()));
    let updated = active.update(&ctx.db).await.unwrap();
    assert_eq!(updated.pid, created.pid, "pid is not touched on update");
    assert!(updated.updated_at > created.updated_at);
    assert_eq!(
        updated.status_enum().unwrap(),
        RegistrationStatus::Cancelled
    );
}

#[tokio::test]
#[serial]
async fn upsert_inserts_reactivates_and_refuses_a_registered_row() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let (event, a, b) = fixture(ctx).await;

    // 1. No row yet: inserted, registered, fresh pid, no cancelled_at.
    let tx = ctx.db.begin().await.unwrap();
    let first = Registration::upsert_registered(&tx, event.id, a.id)
        .await
        .unwrap()
        .expect("a new row is returned");
    tx.commit().await.unwrap();
    assert_eq!(first.status, "registered");
    assert_eq!(first.event_id, event.id);
    assert_eq!(first.user_id, a.id);
    assert!(first.cancelled_at.is_none());
    assert_eq!(first.pid.get_version_num(), 4);

    // 2. Already registered: the WHERE filters the row out, nothing is returned or changed.
    let tx = ctx.db.begin().await.unwrap();
    let again = Registration::upsert_registered(&tx, event.id, a.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(again.is_none());
    let stored = event_participations::Entity::find_by_id(first.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored, first, "a registered row must not change");

    // 3. Cancelled: reactivated, same id and pid, registered_at moves, cancelled_at cleared.
    ctx.db
        .execute_unprepared(&format!(
            "UPDATE event_participations SET status = 'cancelled', cancelled_at = now(), \
             registered_at = now() - interval '1 day' WHERE id = {}",
            first.id
        ))
        .await
        .unwrap();
    let cancelled = event_participations::Entity::find_by_id(first.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let tx = ctx.db.begin().await.unwrap();
    let revived = Registration::upsert_registered(&tx, event.id, a.id)
        .await
        .unwrap()
        .expect("a cancelled row is reactivated");
    tx.commit().await.unwrap();
    assert_eq!(revived.id, first.id);
    assert_eq!(revived.pid, first.pid, "reactivation keeps the pid");
    assert_eq!(revived.status, "registered");
    assert!(revived.cancelled_at.is_none());
    assert!(revived.registered_at > cancelled.registered_at);
    assert!(revived.updated_at > cancelled.updated_at);
    assert_eq!(revived.created_at, first.created_at);
    assert_eq!(
        event_participations::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap()
            .len(),
        1
    );

    // 4. Another user on the same event gets its own row.
    let tx = ctx.db.begin().await.unwrap();
    let other = Registration::upsert_registered(&tx, event.id, b.id)
        .await
        .unwrap()
        .expect("second user inserts");
    tx.commit().await.unwrap();
    assert_ne!(other.id, first.id);
    assert_ne!(other.pid, first.pid);
}

#[tokio::test]
#[serial]
async fn find_own_by_pid_is_scoped_to_the_owner() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let (event, a, b) = fixture(ctx).await;
    ctx.db
        .execute_unprepared(&registration_insert_sql(event.id, a.id, &[]))
        .await
        .unwrap();
    let reg = event_participations::Entity::find()
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();

    let own = Registration::find_own_by_pid(&ctx.db, reg.pid, a.id)
        .await
        .unwrap();
    assert_eq!(own.map(|r| r.id), Some(reg.id));
    assert!(Registration::find_own_by_pid(&ctx.db, reg.pid, b.id)
        .await
        .unwrap()
        .is_none());
    assert!(Registration::find_own_by_pid(&ctx.db, Uuid::new_v4(), a.id)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
#[serial]
async fn lock_helpers_really_lock() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let (event, a, b) = fixture(ctx).await;
    ctx.db
        .execute_unprepared(&registration_insert_sql(event.id, a.id, &[]))
        .await
        .unwrap();
    let reg = event_participations::Entity::find()
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();

    // Each helper locks in its own transaction, and a second transaction probes the row with
    // FOR UPDATE NOWAIT (55P03 while locked), so neither helper can pass on the other's lock.
    let tx = ctx.db.begin().await.unwrap();
    let by_pair = Registration::find_for_update(&tx, event.id, a.id)
        .await
        .unwrap();
    assert_eq!(by_pair.map(|r| r.id), Some(reg.id));
    assert_eq!(
        probe(ctx, reg.id).await.as_deref(),
        Some("55P03"),
        "find_for_update locks the row"
    );
    assert!(Registration::find_for_update(&tx, event.id, b.id)
        .await
        .unwrap()
        .is_none());
    tx.commit().await.unwrap();
    assert_eq!(probe(ctx, reg.id).await, None, "released after commit");

    let tx = ctx.db.begin().await.unwrap();
    let by_pid = Registration::find_by_pid_for_update(&tx, reg.pid)
        .await
        .unwrap();
    assert_eq!(by_pid.map(|r| r.id), Some(reg.id));
    assert_eq!(
        probe(ctx, reg.id).await.as_deref(),
        Some("55P03"),
        "find_by_pid_for_update locks the row"
    );
    assert!(Registration::find_by_pid_for_update(&tx, Uuid::new_v4())
        .await
        .unwrap()
        .is_none());
    tx.commit().await.unwrap();
    assert_eq!(probe(ctx, reg.id).await, None, "released after commit");
}

/// `FOR UPDATE NOWAIT` on a registration row from its own transaction, rolled back explicitly:
/// the SQLSTATE of the failure, or `None` when the lock was free.
async fn probe(ctx: &AppContext, id: i64) -> Option<String> {
    let tx = ctx.db.begin().await.unwrap();
    let result = tx
        .execute_unprepared(&format!(
            "SELECT 1 FROM event_participations WHERE id = {id} FOR UPDATE NOWAIT"
        ))
        .await;
    tx.rollback().await.unwrap();
    result.err().and_then(|e| db_sqlstate(&e))
}

#[tokio::test]
#[serial]
async fn truncate_hook_clears_registrations_before_events_and_users() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let (event, a, _) = fixture(ctx).await;
    ctx.db
        .execute_unprepared(&registration_insert_sql(event.id, a.id, &[]))
        .await
        .unwrap();
    App::truncate(ctx)
        .await
        .expect("truncate respects FK order");
    assert!(event_participations::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
    assert!(events::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
#[serial]
async fn counter_reconciliation_reports_only_broken_events() {
    use event_platform::models::events::Model as EventModel;
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let (event, a, b) = fixture(ctx).await;

    // No registrations, counter 0: clean.
    assert!(EventModel::registration_counter_mismatches(db)
        .await
        .unwrap()
        .is_empty());

    // Two registered rows plus one cancelled row, counter 2: clean.
    let c = create_user(ctx, "c@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&registration_insert_sql(event.id, a.id, &[]))
        .await
        .unwrap();
    db.execute_unprepared(&registration_insert_sql(event.id, b.id, &[]))
        .await
        .unwrap();
    db.execute_unprepared(&registration_insert_sql(
        event.id,
        c.id,
        &[("status", "'cancelled'"), ("cancelled_at", "now()")],
    ))
    .await
    .unwrap();
    db.execute_unprepared("UPDATE events SET registered_count = 2")
        .await
        .unwrap();
    assert!(EventModel::registration_counter_mismatches(db)
        .await
        .unwrap()
        .is_empty());

    // Break the counter: reported with the stored and the actual value.
    db.execute_unprepared("UPDATE events SET registered_count = 3")
        .await
        .unwrap();
    assert_eq!(
        EventModel::registration_counter_mismatches(db)
            .await
            .unwrap(),
        vec![(event.pid, 3, 2)]
    );
}
