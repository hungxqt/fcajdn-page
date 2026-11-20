//! Schema, constraints, FK actions, model hooks and helpers of `notification_preferences`,
//! `outbox_events` and `email_notifications` (design 6.8-6.10, 19.2).

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
    models::{
        _entities::{email_notifications, events, notification_preferences, outbox_events, users},
        email_notifications::{ApplicationDecision, EmailStatus, Model as EmailNotification},
        notification_preferences::{Model as Preference, NotificationType},
        outbox_events::{Model as OutboxEvent, OutboxStatus},
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    IntoActiveModel, PaginatorTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_user, email_notification_insert_sql, event_insert_sql, outbox_insert_sql,
    preference_insert_sql, TEST_PASSWORD,
};

/// Now, truncated to microseconds (what Postgres stores), so round trips compare equal.
fn db_now() -> chrono::DateTime<chrono::FixedOffset> {
    use chrono::SubsecRound;
    chrono::Utc::now().trunc_subsecs(6).fixed_offset()
}

async fn db_error(db: &DatabaseConnection, sql: &str) -> DbErr {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
}

async fn expect_violation(db: &DatabaseConnection, sql: &str, state: &str, name: &str) {
    let err = db_error(db, sql).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some(state), "{sql}: {err}");
    assert_eq!(db_constraint(&err).as_deref(), Some(name), "{sql}: {err}");
}

async fn user(ctx: &AppContext, email: &str) -> users::Model {
    create_user(ctx, email, TEST_PASSWORD, true).await
}

/// A draft event owned by `creator`.
async fn event(ctx: &AppContext, creator: i64) -> events::Model {
    ctx.db
        .execute_unprepared(&event_insert_sql(creator, &[]))
        .await
        .unwrap();
    events::Entity::find().one(&ctx.db).await.unwrap().unwrap()
}

#[tokio::test]
#[serial]
async fn all_tables_and_indexes_exist_with_design_names() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    let rows = db
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            "SELECT indexname FROM pg_indexes WHERE schemaname = current_schema() \
             AND tablename IN ('notification_preferences','outbox_events','email_notifications')",
        ))
        .await
        .unwrap();
    let names: Vec<String> = rows
        .iter()
        .map(|r| r.try_get::<String>("", "indexname").unwrap())
        .collect();
    for expected in [
        "ix_notification_preferences_recipients",
        "ix_outbox_events_pending_due",
        "ix_outbox_events_lease",
        "ix_email_notifications_pending_due",
        "ix_email_notifications_lease",
        "ix_email_notifications_event_status",
        "ix_email_notifications_failed",
        "ix_email_notifications_user_created",
        "uq_notification_preferences_user_type",
        "uq_outbox_events_dedupe_key",
        "uq_email_notifications_pid",
        "uq_email_notifications_dedupe_key",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "missing index {expected}; have {names:?}"
        );
    }
}

// ---------------------------------------------------------------- notification_preferences

#[tokio::test]
#[serial]
async fn preference_checks_unique_and_cascade() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let a = user(ctx, "a@example.test").await;
    let b = user(ctx, "b@example.test").await;

    expect_violation(
        db,
        &preference_insert_sql(a.id, &[("notification_type", "'newsletter'")]),
        "23514",
        "ck_notification_preferences_type",
    )
    .await;

    db.execute_unprepared(&preference_insert_sql(a.id, &[]))
        .await
        .unwrap();
    expect_violation(
        db,
        &preference_insert_sql(a.id, &[("email_enabled", "false")]),
        "23505",
        "uq_notification_preferences_user_type",
    )
    .await;
    // Another user may have the same type.
    db.execute_unprepared(&preference_insert_sql(b.id, &[]))
        .await
        .unwrap();

    // The FK to users: an unknown user is rejected, naming the constraint.
    expect_violation(
        db,
        &preference_insert_sql(9_999_999, &[]),
        "23503",
        "notification_preferences_user_id_fkey",
    )
    .await;

    // Defaults: email_enabled false, consented_at NULL when neither column is given.
    db.execute_unprepared(&format!(
        "DELETE FROM notification_preferences WHERE user_id = {}",
        b.id
    ))
    .await
    .unwrap();
    db.execute_unprepared(&format!(
        "INSERT INTO notification_preferences (user_id, notification_type) VALUES ({}, 'event_published')",
        b.id
    ))
    .await
    .unwrap();
    let defaulted = Preference::find_for_user(db, b.id).await.unwrap();
    assert_eq!(defaulted.len(), 1);
    assert!(!defaulted[0].email_enabled);
    assert!(defaulted[0].consented_at.is_none());

    // ON DELETE CASCADE: deleting the user removes only its preference rows.
    db.execute_unprepared(&format!("DELETE FROM users WHERE id = {}", a.id))
        .await
        .unwrap();
    let left = notification_preferences::Entity::find()
        .all(db)
        .await
        .unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].user_id, b.id);
}

#[tokio::test]
#[serial]
async fn preference_hooks_and_helpers() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let a = user(ctx, "a@example.test").await;
    let t = NotificationType::EventPublished;

    // No row: not enabled, nothing listed.
    assert!(!Preference::is_enabled(db, a.id, t).await.unwrap());
    assert!(Preference::find_for_user(db, a.id)
        .await
        .unwrap()
        .is_empty());

    // Enabling inserts with consented_at = now().
    let on = Preference::upsert(db, a.id, t, true).await.unwrap();
    assert!(on.email_enabled);
    let consented = on.consented_at.expect("enabling sets consented_at");
    assert!(Preference::is_enabled(db, a.id, t).await.unwrap());

    // Disabling keeps consented_at and moves updated_at.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let off = Preference::upsert(db, a.id, t, false).await.unwrap();
    assert_eq!(off.id, on.id, "same row");
    assert!(!off.email_enabled);
    assert_eq!(off.consented_at, Some(consented));
    assert!(off.updated_at > on.updated_at);
    assert_eq!(off.created_at, on.created_at);
    assert!(!Preference::is_enabled(db, a.id, t).await.unwrap());

    // Re-enabling after a disable (false -> true) moves consented_at forward.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let again = Preference::upsert(db, a.id, t, true).await.unwrap();
    let restamped = again.consented_at.unwrap();
    assert!(restamped > consented);

    // Enabling an already-enabled preference (true -> true) keeps consented_at.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let same = Preference::upsert(db, a.id, t, true).await.unwrap();
    assert!(same.email_enabled);
    assert_eq!(same.consented_at, Some(restamped));

    // Disabling when no row exists inserts a disabled row without consent.
    let b = user(ctx, "b@example.test").await;
    let fresh_off = Preference::upsert(db, b.id, t, false).await.unwrap();
    assert!(!fresh_off.email_enabled);
    assert!(fresh_off.consented_at.is_none());

    assert_eq!(Preference::find_for_user(db, a.id).await.unwrap().len(), 1);
    assert_eq!(
        notification_preferences::Entity::find()
            .count(db)
            .await
            .unwrap(),
        2
    );

    // before_save: updated_at is stamped on ActiveModel updates, untouched on insert.
    let stamp = db_now();
    let c = user(ctx, "c@example.test").await;
    let created = notification_preferences::ActiveModel {
        user_id: Set(c.id),
        notification_type: Set("event_published".into()),
        email_enabled: Set(false),
        created_at: Set(stamp),
        updated_at: Set(stamp),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    assert_eq!(created.updated_at, stamp);
    let mut active = created.clone().into_active_model();
    active.email_enabled = Set(true);
    let updated = active.update(db).await.unwrap();
    assert!(updated.updated_at > stamp);
}

// ---------------------------------------------------------------- outbox_events

#[tokio::test]
#[serial]
async fn outbox_check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let c = |o: &[(&str, &str)]| outbox_insert_sql(7, o);

    let cases: [(&[(&str, &str)], &str); 10] = [
        (&[("status", "'queued'")], "ck_outbox_events_status"),
        (
            &[("event_type", "'event.updated'")],
            "ck_outbox_events_type",
        ),
        (
            &[("fanout_upper_bound", "NULL")],
            "ck_outbox_events_fanout_bound",
        ),
        // The lease CHECK holds in both directions.
        (&[("status", "'processing'")], "ck_outbox_events_lease"),
        (
            &[
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now()"),
            ],
            "ck_outbox_events_lease",
        ),
        (&[("status", "'processed'")], "ck_outbox_events_terminal"),
        (&[("status", "'failed'")], "ck_outbox_events_terminal"),
        (&[("attempts", "-1")], "ck_outbox_events_counters"),
        (&[("fanout_cursor", "-1")], "ck_outbox_events_counters"),
        (&[("recipients_created", "-1")], "ck_outbox_events_counters"),
    ];
    for (overrides, name) in cases {
        expect_violation(db, &c(overrides), "23514", name).await;
    }
    assert_eq!(outbox_events::Entity::find().count(db).await.unwrap(), 0);

    // Valid rows of every status.
    db.execute_unprepared(&c(&[])).await.unwrap();
    db.execute_unprepared(&c(&[
        ("status", "'processing'"),
        ("lease_token", "gen_random_uuid()"),
        ("lease_expires_at", "now() + interval '5 minutes'"),
    ]))
    .await
    .unwrap();
    db.execute_unprepared(&c(&[("status", "'processed'"), ("processed_at", "now()")]))
        .await
        .unwrap();
    db.execute_unprepared(&c(&[("status", "'failed'"), ("failed_at", "now()")]))
        .await
        .unwrap();
    let rows = outbox_events::Entity::find().all(db).await.unwrap();
    assert_eq!(rows.len(), 4);
    for r in &rows {
        let status: OutboxStatus = r.status.parse().unwrap();
        assert_eq!(r.status_enum().unwrap(), status);
    }

    // Column defaults of a minimal row.
    let pending = rows.iter().find(|r| r.status == "pending").unwrap();
    assert_eq!(pending.attempts, 0);
    assert_eq!(pending.fanout_cursor, 0);
    assert_eq!(pending.recipients_created, 0);
    assert_eq!(pending.payload, serde_json::json!({}));
    assert!(pending.lease_token.is_none() && pending.queued_at.is_none());
}

#[tokio::test]
#[serial]
async fn outbox_dedupe_key_is_unique() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    let dup = |agg: i64| outbox_insert_sql(agg, &[("dedupe_key", "'event.published:7'")]);
    db.execute_unprepared(&dup(7)).await.unwrap();
    expect_violation(db, &dup(8), "23505", "uq_outbox_events_dedupe_key").await;

    // The ON CONFLICT form the publish transaction uses inserts nothing the second time.
    let affected = db
        .execute_unprepared(&format!("{} ON CONFLICT (dedupe_key) DO NOTHING", dup(7)))
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(affected, 0);
    assert_eq!(outbox_events::Entity::find().count(db).await.unwrap(), 1);
}

#[tokio::test]
#[serial]
async fn outbox_hooks_set_updated_at() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    let stamp = db_now();
    let created = outbox_events::ActiveModel {
        event_type: Set("event.published".into()),
        aggregate_type: Set("event".into()),
        aggregate_id: Set(1),
        dedupe_key: Set("event.published:1".into()),
        fanout_upper_bound: Set(Some(10)),
        created_at: Set(stamp),
        updated_at: Set(stamp),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    assert_eq!(created.updated_at, stamp);
    assert_eq!(created.status, "pending");

    let mut active = created.clone().into_active_model();
    active.attempts = Set(1);
    let updated = active.update(db).await.unwrap();
    assert!(updated.updated_at > stamp);
    assert_eq!(updated.created_at, created.created_at);

    let found =
        event_platform::models::outbox_events::Model::find_by_dedupe_key(db, "event.published:1")
            .await
            .unwrap()
            .unwrap();
    assert_eq!(found.id, created.id);
}

// ---------------------------------------------------------------- email_notifications

#[tokio::test]
#[serial]
async fn email_check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let u = user(ctx, "u@example.test").await;
    let c = |o: &[(&str, &str)]| email_notification_insert_sql(u.id, o);

    let cases: [(&[(&str, &str)], &str); 10] = [
        (&[("status", "'queued'")], "ck_email_notifications_status"),
        (
            &[("notification_type", "'newsletter'")],
            "ck_email_notifications_type",
        ),
        // The lease CHECK holds in both directions.
        (&[("status", "'sending'")], "ck_email_notifications_lease"),
        (
            &[
                ("lease_token", "gen_random_uuid()"),
                ("lease_expires_at", "now()"),
            ],
            "ck_email_notifications_lease",
        ),
        (&[("status", "'sent'")], "ck_email_notifications_fields"),
        (&[("status", "'failed'")], "ck_email_notifications_fields"),
        (&[("status", "'skipped'")], "ck_email_notifications_fields"),
        (&[("attempts", "-1")], "ck_email_notifications_fields"),
        (
            &[("status", "'sent'"), ("failed_at", "now()")],
            "ck_email_notifications_fields",
        ),
        (
            &[("status", "'skipped'"), ("skipped_reason", "NULL")],
            "ck_email_notifications_fields",
        ),
    ];
    for (overrides, name) in cases {
        expect_violation(db, &c(overrides), "23514", name).await;
    }
    assert_eq!(
        email_notifications::Entity::find().count(db).await.unwrap(),
        0
    );

    // Valid rows of every status.
    db.execute_unprepared(&c(&[])).await.unwrap();
    db.execute_unprepared(&c(&[
        ("status", "'sending'"),
        ("lease_token", "gen_random_uuid()"),
        ("lease_expires_at", "now() + interval '1 minute'"),
    ]))
    .await
    .unwrap();
    db.execute_unprepared(&c(&[("status", "'sent'"), ("sent_at", "now()")]))
        .await
        .unwrap();
    db.execute_unprepared(&c(&[("status", "'failed'"), ("failed_at", "now()")]))
        .await
        .unwrap();
    db.execute_unprepared(&c(&[
        ("status", "'skipped'"),
        ("skipped_reason", "'event_not_published'"),
    ]))
    .await
    .unwrap();
    let rows = email_notifications::Entity::find().all(db).await.unwrap();
    assert_eq!(rows.len(), 5);
    for r in &rows {
        let status: EmailStatus = r.status.parse().unwrap();
        assert_eq!(r.status_enum().unwrap(), status);
    }
    let pending = rows.iter().find(|r| r.status == "pending").unwrap();
    assert_eq!(pending.attempts, 0);
    assert!(pending.event_id.is_none() && pending.outbox_event_id.is_none());
    assert!(pending.queued_at.is_none() && pending.message_id.is_none());
}

#[tokio::test]
#[serial]
async fn email_unique_constraints() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let u = user(ctx, "u@example.test").await;

    db.execute_unprepared(&email_notification_insert_sql(
        u.id,
        &[
            ("dedupe_key", "'event_published:1:2'"),
            ("pid", "'11111111-1111-4111-8111-111111111111'"),
        ],
    ))
    .await
    .unwrap();
    expect_violation(
        db,
        &email_notification_insert_sql(u.id, &[("dedupe_key", "'event_published:1:2'")]),
        "23505",
        "uq_email_notifications_dedupe_key",
    )
    .await;
    expect_violation(
        db,
        &email_notification_insert_sql(u.id, &[("pid", "'11111111-1111-4111-8111-111111111111'")]),
        "23505",
        "uq_email_notifications_pid",
    )
    .await;
    // The fan-out insert uses ON CONFLICT (dedupe_key) DO NOTHING: no row, no error.
    let affected = db
        .execute_unprepared(&format!(
            "{} ON CONFLICT (dedupe_key) DO NOTHING",
            email_notification_insert_sql(u.id, &[("dedupe_key", "'event_published:1:2'")])
        ))
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(affected, 0);
}

#[tokio::test]
#[serial]
async fn email_foreign_key_actions() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let creator = user(ctx, "creator@example.test").await;
    let recipient = user(ctx, "recipient@example.test").await;
    let ev = event(ctx, creator.id).await;

    db.execute_unprepared(&outbox_insert_sql(ev.id, &[]))
        .await
        .unwrap();
    let outbox = outbox_events::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let (ev_id, ob_id) = (ev.id.to_string(), outbox.id.to_string());
    db.execute_unprepared(&email_notification_insert_sql(
        recipient.id,
        &[
            ("event_id", ev_id.as_str()),
            ("outbox_event_id", ob_id.as_str()),
        ],
    ))
    .await
    .unwrap();

    // Unknown references are rejected, naming the constraint.
    expect_violation(
        db,
        &email_notification_insert_sql(9_999_999, &[]),
        "23503",
        "email_notifications_user_id_fkey",
    )
    .await;
    expect_violation(
        db,
        &email_notification_insert_sql(recipient.id, &[("event_id", "9999999")]),
        "23503",
        "email_notifications_event_id_fkey",
    )
    .await;
    expect_violation(
        db,
        &email_notification_insert_sql(recipient.id, &[("outbox_event_id", "9999999")]),
        "23503",
        "email_notifications_outbox_event_id_fkey",
    )
    .await;

    // ON DELETE RESTRICT: the user and the event cannot be deleted while a notification exists.
    expect_violation(
        db,
        &format!("DELETE FROM users WHERE id = {}", recipient.id),
        "23503",
        "email_notifications_user_id_fkey",
    )
    .await;
    expect_violation(
        db,
        &format!("DELETE FROM events WHERE id = {}", ev.id),
        "23503",
        "email_notifications_event_id_fkey",
    )
    .await;

    // ON DELETE SET NULL: deleting the outbox row keeps the notification and clears the link.
    db.execute_unprepared(&format!(
        "DELETE FROM outbox_events WHERE id = {}",
        outbox.id
    ))
    .await
    .unwrap();
    let mail = email_notifications::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap();
    assert!(mail.outbox_event_id.is_none());
    assert_eq!(mail.event_id, Some(ev.id));
    assert_eq!(mail.user_id, recipient.id);
}

#[tokio::test]
#[serial]
async fn email_hooks_set_pid_and_updated_at() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let u = user(ctx, "u@example.test").await;
    let stamp = db_now();
    let caller_pid = Uuid::nil();
    let created = email_notifications::ActiveModel {
        pid: Set(caller_pid),
        notification_type: Set("event_published".into()),
        user_id: Set(u.id),
        recipient_email: Set("u@example.test".into()),
        dedupe_key: Set("event_published:1:1".into()),
        created_at: Set(stamp),
        updated_at: Set(stamp),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();
    assert_ne!(created.pid, caller_pid);
    assert_eq!(created.pid.get_version_num(), 4);
    assert_eq!(created.updated_at, stamp);

    let mut active = created.clone().into_active_model();
    active.attempts = Set(1);
    let updated = active.update(&ctx.db).await.unwrap();
    assert_eq!(updated.pid, created.pid, "pid is not touched on update");
    assert!(updated.updated_at > stamp);

    let by_pid =
        event_platform::models::email_notifications::Model::find_by_pid(&ctx.db, created.pid)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(by_pid.id, created.id);
    assert!(
        event_platform::models::email_notifications::Model::find_by_pid(&ctx.db, Uuid::new_v4())
            .await
            .unwrap()
            .is_none()
    );
}

// ---------------------------------------------------------------- truncate

#[tokio::test]
#[serial]
async fn truncate_hook_clears_notification_tables_first() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let creator = user(ctx, "creator@example.test").await;
    let recipient = user(ctx, "recipient@example.test").await;
    let ev = event(ctx, creator.id).await;
    db.execute_unprepared(&preference_insert_sql(recipient.id, &[]))
        .await
        .unwrap();
    db.execute_unprepared(&outbox_insert_sql(ev.id, &[]))
        .await
        .unwrap();
    let outbox = outbox_events::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let (ev_id, ob_id) = (ev.id.to_string(), outbox.id.to_string());
    db.execute_unprepared(&email_notification_insert_sql(
        recipient.id,
        &[
            ("event_id", ev_id.as_str()),
            ("outbox_event_id", ob_id.as_str()),
        ],
    ))
    .await
    .unwrap();

    App::truncate(ctx)
        .await
        .expect("truncate respects FK order");

    assert_eq!(
        email_notifications::Entity::find().count(db).await.unwrap(),
        0
    );
    assert_eq!(outbox_events::Entity::find().count(db).await.unwrap(), 0);
    assert_eq!(
        notification_preferences::Entity::find()
            .count(db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(users::Entity::find().count(db).await.unwrap(), 0);
}

// ---------------------------------------------------------------- boot wiring

#[tokio::test]
#[serial]
async fn boot_shares_the_rate_limiter_and_validated_settings() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let limiter = event_platform::services::rate_limiter::RateLimiter::get(ctx)
        .expect("after_context stores the limiter");
    assert!(limiter
        .acquire_within(&ctx.db, std::time::Duration::from_secs(1))
        .await
        .expect("rate limit permit"));
    let settings = event_platform::settings::AppSettings::get(ctx).unwrap();
    settings.notifications.validate().unwrap();
    assert_eq!(settings.notifications.max_sends_per_second, 1000);
    assert_eq!(settings.notifications.smtp_burst, 1);
    assert_eq!(settings.notifications.send_timeout_seconds, 2);
}

#[tokio::test]
#[serial]
async fn m20261402_constraints_are_validated_and_enforce_transactional_types() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let u = user(ctx, "noti-constraints@example.com").await;
    let ev = event(ctx, u.id).await;

    // 1. Both expanded CHECK constraints exist and are fully validated (convalidated = true).
    for (table, constraint) in [
        ("outbox_events", "ck_outbox_events_type"),
        ("email_notifications", "ck_email_notifications_type"),
        (
            "notification_preferences",
            "ck_notification_preferences_type",
        ),
    ] {
        let row = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DbBackend::Postgres,
                "SELECT c.convalidated
                   FROM pg_constraint c
                   JOIN pg_class t ON t.oid = c.conrelid
                  WHERE t.relname = $1::text AND c.conname = $2::text",
                vec![table.into(), constraint.into()],
            ))
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("missing constraint {constraint} on {table}"));
        let validated: bool = row.try_get("", "convalidated").unwrap();
        assert!(validated, "{constraint} on {table} must be validated");
    }

    // 2. outbox_events accepts attendee_application.* (with fanout_upper_bound = NULL) and rejects unknown.
    for (idx, event_type) in [
        "attendee_application.received",
        "attendee_application.reviewed",
    ]
    .iter()
    .enumerate()
    {
        let app_id = 100 + idx as i64;
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
                 VALUES ('{event_type}', 'attendee_application', {app_id}, 'test:{event_type}:{app_id}',
                         jsonb_build_object('application_id', {app_id}))"
            ))
            .await
            .unwrap_or_else(|e| panic!("{event_type} should be accepted: {e}"));
    }
    expect_violation(
        &ctx.db,
        "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload)
         VALUES ('attendee_application.unknown', 'attendee_application', 1, 'test:unknown:1', '{}'::jsonb)",
        "23514",
        "ck_outbox_events_type",
    )
    .await;

    // 3. email_notifications accepts attendee_application_* and rejects unknown.
    for (idx, notif_type) in [
        "attendee_application_received",
        "attendee_application_reviewed",
    ]
    .iter()
    .enumerate()
    {
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO email_notifications
                        (pid, notification_type, user_id, event_id, recipient_email, dedupe_key, status, available_at)
                 VALUES (gen_random_uuid(), '{notif_type}', {}, {}, '{}', 'test:{notif_type}:{}', 'pending', now())",
                u.id, ev.id, u.email, idx
            ))
            .await
            .unwrap_or_else(|e| panic!("{notif_type} should be accepted: {e}"));
    }
    expect_violation(
        &ctx.db,
        &format!(
            "INSERT INTO email_notifications
                    (pid, notification_type, user_id, event_id, recipient_email, dedupe_key, status, available_at)
             VALUES (gen_random_uuid(), 'attendee_application_unknown', {}, {}, '{}', 'test:bad:1', 'pending', now())",
            u.id, ev.id, u.email
        ),
        "23514",
        "ck_email_notifications_type",
    )
    .await;

    // 4. notification_preferences STILL rejects transactional attendee types.
    for notif_type in [
        "attendee_application_received",
        "attendee_application_reviewed",
    ] {
        expect_violation(
            &ctx.db,
            &format!(
                "INSERT INTO notification_preferences (user_id, notification_type, email_enabled)
                 VALUES ({}, '{notif_type}', true)",
                u.id
            ),
            "23514",
            "ck_notification_preferences_type",
        )
        .await;
    }
}

#[tokio::test]
#[serial]
async fn outbox_model_inserts_are_idempotent_on_conflict_dedupe_key() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    let event_pid = Uuid::new_v4();

    let ep1 = OutboxEvent::insert_event_published(db, 10, event_pid)
        .await
        .unwrap();
    assert!(ep1.is_some());
    assert!(OutboxEvent::insert_event_published(db, 10, event_pid)
        .await
        .unwrap()
        .is_none());

    let rec1 = OutboxEvent::insert_attendee_application_received(db, 20)
        .await
        .unwrap();
    assert!(rec1.is_some());
    assert!(OutboxEvent::insert_attendee_application_received(db, 20)
        .await
        .unwrap()
        .is_none());

    let rev1 =
        OutboxEvent::insert_attendee_application_reviewed(db, 21, ApplicationDecision::Approved)
            .await
            .unwrap();
    assert!(rev1.is_some());
    assert!(OutboxEvent::insert_attendee_application_reviewed(
        db,
        21,
        ApplicationDecision::Approved
    )
    .await
    .unwrap()
    .is_none());

    let wj1 = OutboxEvent::insert_waitlist_joined(db, 22, "direct")
        .await
        .unwrap();
    assert!(wj1.is_some());
    assert!(OutboxEvent::insert_waitlist_joined(db, 22, "direct")
        .await
        .unwrap()
        .is_none());

    let wp1 = OutboxEvent::insert_waitlist_promoted(db, 23, "auto")
        .await
        .unwrap();
    assert!(wp1.is_some());
    assert!(OutboxEvent::insert_waitlist_promoted(db, 23, "auto")
        .await
        .unwrap()
        .is_none());

    let fb1 = OutboxEvent::insert_speaker_fallback_unavailable(db, 24, "event_full")
        .await
        .unwrap();
    assert!(fb1.is_some());
    assert!(
        OutboxEvent::insert_speaker_fallback_unavailable(db, 24, "event_full")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[serial]
async fn email_notification_reset_failed_for_admin_retry_enforces_state() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let u = user(ctx, "retry-model@example.test").await;
    let ev = event(ctx, u.id).await;
    let ev_id = ev.id.to_string();

    // Unknown PID -> NotFound.
    assert!(matches!(
        EmailNotification::reset_failed_for_admin_retry(db, Uuid::new_v4()).await,
        Err(AppError::NotFound)
    ));

    // Sent row -> InvalidStateTransition { from: "sent", to: "pending" }.
    db.execute_unprepared(&email_notification_insert_sql(
        u.id,
        &[
            ("event_id", ev_id.as_str()),
            ("dedupe_key", "'retry-test:sent'"),
            ("status", "'sent'"),
            ("sent_at", "now()"),
        ],
    ))
    .await
    .unwrap();
    let sent_row = email_notifications::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        EmailNotification::reset_failed_for_admin_retry(db, sent_row.pid).await,
        Err(AppError::InvalidStateTransition { ref from, ref to })
            if from == "sent" && to == "pending"
    ));

    // Pending row -> InvalidStateTransition { from: "pending", to: "pending" }.
    db.execute_unprepared(&email_notification_insert_sql(
        u.id,
        &[
            ("event_id", ev_id.as_str()),
            ("dedupe_key", "'retry-test:pending'"),
            ("status", "'pending'"),
        ],
    ))
    .await
    .unwrap();
    let rows = email_notifications::Entity::find().all(db).await.unwrap();
    let pending_row = rows
        .iter()
        .find(|r| r.dedupe_key == "retry-test:pending")
        .unwrap();
    assert!(matches!(
        EmailNotification::reset_failed_for_admin_retry(db, pending_row.pid).await,
        Err(AppError::InvalidStateTransition { ref from, ref to })
            if from == "pending" && to == "pending"
    ));

    // Failed row -> resets cleanly to pending with cleared error and attempts=0.
    db.execute_unprepared(&email_notification_insert_sql(
        u.id,
        &[
            ("event_id", ev_id.as_str()),
            ("dedupe_key", "'retry-test:failed'"),
            ("status", "'failed'"),
            ("attempts", "5"),
            ("failed_at", "now()"),
            ("last_error_code", "'smtp_550'"),
            ("last_error", "'mailbox unavailable'"),
        ],
    ))
    .await
    .unwrap();
    let rows = email_notifications::Entity::find().all(db).await.unwrap();
    let failed_row = rows
        .iter()
        .find(|r| r.dedupe_key == "retry-test:failed")
        .unwrap();
    let reset = EmailNotification::reset_failed_for_admin_retry(db, failed_row.pid)
        .await
        .expect("failed row resets");
    assert_eq!(reset.status, "pending");
    assert_eq!(reset.attempts, 0);
    assert!(reset.failed_at.is_none());
    assert!(reset.last_error_code.is_none());
    assert!(reset.last_error.is_none());
    assert!(reset.lease_token.is_none());
    assert!(reset.lease_expires_at.is_none());
}
