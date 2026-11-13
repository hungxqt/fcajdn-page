//! `speaker_applications` / `speaker_profiles` schema and model hooks (design 6.4, 6.5, 19.2).

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
    models::{
        _entities::{speaker_applications, speaker_profiles},
        speaker_applications::{ApplicationStatus, Model as ApplicationModel},
        speaker_profiles::Model as ProfileModel,
        users::Model as UserModel,
    },
};
use loco_rs::{app::Hooks, testing::prelude::*};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    IntoActiveModel, TransactionTrait,
};
use serial_test::serial;

use crate::support::{create_user, TEST_PASSWORD};

const BIO: &str = "A bio that is comfortably longer than fifty characters in total.";

/// Insert an application row by raw SQL. `tail` sets status, reviewed_by, reviewed_at, review_note.
fn insert_sql(user_id: i64, bio: &str, expertise: &str, links: &str, tail: &str) -> String {
    format!(
        "INSERT INTO speaker_applications \
         (pid, user_id, headline, bio, expertise, links, status, reviewed_by, reviewed_at, review_note) \
         VALUES (gen_random_uuid(), {user_id}, 'Headline', '{bio}', {expertise}, '{links}'::jsonb, {tail})"
    )
}

fn pending(user_id: i64) -> String {
    insert_sql(
        user_id,
        BIO,
        "ARRAY['rust']",
        "[]",
        "'pending', NULL, NULL, NULL",
    )
}

fn reviewed(user_id: i64, reviewer: i64, status: &str, note: &str) -> String {
    insert_sql(
        user_id,
        BIO,
        "ARRAY['rust']",
        "[]",
        &format!("'{status}', {reviewer}, now(), {note}"),
    )
}

async fn db_error(db: &DatabaseConnection, sql: &str) -> DbErr {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
}

async fn expect_constraint(db: &DatabaseConnection, sql: &str, sqlstate: &str, name: &str) {
    let err = db_error(db, sql).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some(sqlstate), "{err}");
    assert_eq!(db_constraint(&err).as_deref(), Some(name), "{err}");
}

#[tokio::test]
#[serial]
async fn check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let user = create_user(ctx, "applicant@example.test", TEST_PASSWORD, true).await;
    let admin = create_user(ctx, "admin@example.test", TEST_PASSWORD, true).await;
    let u = user.id;
    let a = admin.id;
    let pend = "'pending', NULL, NULL, NULL";

    // ck_speaker_applications_status
    expect_constraint(
        db,
        // Review columns are filled so that only the status check can fire (Postgres reports
        // the first failing CHECK in name order).
        &insert_sql(
            u,
            BIO,
            "ARRAY['rust']",
            "[]",
            &format!("'weird', {a}, now(), NULL"),
        ),
        "23514",
        "ck_speaker_applications_status",
    )
    .await;

    // ck_speaker_applications_review: pending must not carry review data ...
    expect_constraint(
        db,
        &insert_sql(
            u,
            BIO,
            "ARRAY['rust']",
            "[]",
            &format!("'pending', {a}, now(), NULL"),
        ),
        "23514",
        "ck_speaker_applications_review",
    )
    .await;
    // ... and a decided application must carry both reviewed_by and reviewed_at.
    expect_constraint(
        db,
        &insert_sql(
            u,
            BIO,
            "ARRAY['rust']",
            "[]",
            "'approved', NULL, NULL, NULL",
        ),
        "23514",
        "ck_speaker_applications_review",
    )
    .await;
    expect_constraint(
        db,
        &insert_sql(
            u,
            BIO,
            "ARRAY['rust']",
            "[]",
            &format!("'approved', {a}, NULL, NULL"),
        ),
        "23514",
        "ck_speaker_applications_review",
    )
    .await;

    // ck_speaker_applications_rejection_note
    expect_constraint(
        db,
        &reviewed(u, a, "rejected", "NULL"),
        "23514",
        "ck_speaker_applications_rejection_note",
    )
    .await;

    // ck_speaker_applications_lengths: bio, expertise count, links type
    expect_constraint(
        db,
        &insert_sql(u, "too short", "ARRAY['rust']", "[]", pend),
        "23514",
        "ck_speaker_applications_lengths",
    )
    .await;
    expect_constraint(
        db,
        &insert_sql(u, &"x".repeat(5001), "ARRAY['rust']", "[]", pend),
        "23514",
        "ck_speaker_applications_lengths",
    )
    .await;
    expect_constraint(
        db,
        &insert_sql(u, BIO, "'{}'::text[]", "[]", pend),
        "23514",
        "ck_speaker_applications_lengths",
    )
    .await;
    expect_constraint(
        db,
        &insert_sql(
            u,
            BIO,
            "ARRAY['a','b','c','d','e','f','g','h','i','j','k']",
            "[]",
            pend,
        ),
        "23514",
        "ck_speaker_applications_lengths",
    )
    .await;
    expect_constraint(
        db,
        &insert_sql(u, BIO, "ARRAY['rust']", "{}", pend),
        "23514",
        "ck_speaker_applications_lengths",
    )
    .await;

    // Boundary values are accepted: 50-char bio, 10 expertise items.
    db.execute_unprepared(&insert_sql(
        u,
        &"b".repeat(50),
        "ARRAY['a','b','c','d','e','f','g','h','i','j']",
        r#"[{"label":"x","url":"https://example.test"}]"#,
        pend,
    ))
    .await
    .expect("boundary row is valid");
    db.execute_unprepared(&reviewed(u, a, "rejected", "'not now'"))
        .await
        .expect("rejected row with a note is valid");
}

#[tokio::test]
#[serial]
async fn partial_unique_index_allows_one_pending_per_user() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let user = create_user(ctx, "one@example.test", TEST_PASSWORD, true).await;
    let other = create_user(ctx, "two@example.test", TEST_PASSWORD, true).await;
    let admin = create_user(ctx, "admin@example.test", TEST_PASSWORD, true).await;

    db.execute_unprepared(&pending(user.id)).await.unwrap();
    expect_constraint(
        db,
        &pending(user.id),
        "23505",
        "uq_speaker_applications_one_pending",
    )
    .await;

    // Another user may have their own pending application.
    db.execute_unprepared(&pending(other.id)).await.unwrap();

    // Decided applications do not count: several coexist with the pending one.
    db.execute_unprepared(&reviewed(user.id, admin.id, "rejected", "'r1'"))
        .await
        .unwrap();
    db.execute_unprepared(&reviewed(user.id, admin.id, "rejected", "'r2'"))
        .await
        .unwrap();
    db.execute_unprepared(&reviewed(user.id, admin.id, "approved", "NULL"))
        .await
        .unwrap();

    let rows = speaker_applications::Entity::find().all(db).await.unwrap();
    assert_eq!(rows.iter().filter(|r| r.user_id == user.id).count(), 4);
    assert_eq!(
        rows.iter()
            .filter(|r| r.user_id == user.id && r.status == "pending")
            .count(),
        1
    );
}

#[tokio::test]
#[serial]
async fn index_violation_maps_to_application_already_pending() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "map@example.test", TEST_PASSWORD, true).await;
    ctx.db.execute_unprepared(&pending(user.id)).await.unwrap();

    let err = db_error(&ctx.db, &pending(user.id)).await;
    assert!(
        matches!(AppError::from(err), AppError::ApplicationAlreadyPending),
        "unique-index violation must map through CONSTRAINT_ERRORS"
    );

    // The same through the ActiveModel path the service will use.
    let dup = speaker_applications::ActiveModel {
        user_id: Set(user.id),
        headline: Set("Headline".into()),
        bio: Set(BIO.into()),
        expertise: Set(vec!["rust".into()]),
        links: Set(serde_json::json!([])),
        status: Set("pending".into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect_err("second pending must fail");
    assert!(matches!(
        AppError::from(dup),
        AppError::ApplicationAlreadyPending
    ));
}

#[tokio::test]
#[serial]
async fn profile_is_unique_per_user_and_keeps_source_on_delete() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;
    let user = create_user(ctx, "profile@example.test", TEST_PASSWORD, true).await;
    let admin = create_user(ctx, "admin@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&reviewed(user.id, admin.id, "approved", "NULL"))
        .await
        .unwrap();
    let application = speaker_applications::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap();

    let insert_profile = |source: &str| {
        format!(
            "INSERT INTO speaker_profiles (user_id, headline, bio, source_application_id) \
             VALUES ({}, 'H', 'B', {source})",
            user.id
        )
    };
    db.execute_unprepared(&insert_profile(&application.id.to_string()))
        .await
        .unwrap();
    expect_constraint(
        db,
        &insert_profile("NULL"),
        "23505",
        "uq_speaker_profiles_user",
    )
    .await;

    // Defaults: empty expertise array and empty links array.
    let profile = ProfileModel::find_by_user_id(db, user.id)
        .await
        .unwrap()
        .unwrap();
    assert!(profile.expertise.is_empty());
    assert_eq!(profile.links, serde_json::json!([]));
    assert_eq!(profile.source_application_id, Some(application.id));

    // ON DELETE SET NULL on the source application.
    db.execute_unprepared(&format!(
        "DELETE FROM speaker_applications WHERE id = {}",
        application.id
    ))
    .await
    .unwrap();
    let profile = ProfileModel::find_by_user_id(db, user.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(profile.source_application_id, None);

    // ON DELETE RESTRICT on the owner.
    let err = db_error(db, &format!("DELETE FROM users WHERE id = {}", user.id)).await;
    assert_eq!(db_sqlstate(&err).as_deref(), Some("23503"), "{err}");
}

#[tokio::test]
#[serial]
async fn expertise_and_links_round_trip_through_the_entity() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "types@example.test", TEST_PASSWORD, true).await;
    let links = serde_json::json!([{"label": "Site", "url": "https://example.test/x"}]);

    let saved = speaker_applications::ActiveModel {
        user_id: Set(user.id),
        headline: Set("Headline".into()),
        bio: Set(BIO.into()),
        expertise: Set(vec!["rust".into(), "Phở & cà phê".into()]),
        links: Set(links.clone()),
        motivation: Set(None),
        status: Set(ApplicationStatus::Pending.as_str().into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let loaded = speaker_applications::Entity::find_by_id(saved.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.expertise, vec!["rust", "Phở & cà phê"]);
    assert_eq!(loaded.links, links);
    assert_eq!(loaded.status_enum().unwrap(), ApplicationStatus::Pending);
}

#[tokio::test]
#[serial]
async fn application_hooks_set_pid_and_updated_at() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "hooks@example.test", TEST_PASSWORD, true).await;

    // Whatever pid the caller passes is replaced on insert.
    let caller_pid = uuid::Uuid::nil();
    let created = speaker_applications::ActiveModel {
        pid: Set(caller_pid),
        user_id: Set(user.id),
        headline: Set("Headline".into()),
        bio: Set(BIO.into()),
        expertise: Set(vec!["rust".into()]),
        links: Set(serde_json::json!([])),
        status: Set("pending".into()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();
    assert_ne!(created.pid, caller_pid);
    assert_eq!(created.pid.get_version_num(), 4);

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut am = created.clone().into_active_model();
    am.headline = Set("Changed".into());
    let updated = am.update(&ctx.db).await.unwrap();
    assert_eq!(updated.pid, created.pid, "pid is not touched on update");
    assert!(updated.updated_at > created.updated_at);
    assert_eq!(updated.created_at, created.created_at);
}

#[tokio::test]
#[serial]
async fn profile_hook_sets_updated_at_on_update() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "profhook@example.test", TEST_PASSWORD, true).await;

    let created = speaker_profiles::ActiveModel {
        user_id: Set(user.id),
        headline: Set("Headline".into()),
        bio: Set("Bio".into()),
        expertise: Set(vec!["rust".into()]),
        links: Set(serde_json::json!([])),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut am = created.clone().into_active_model();
    am.headline = Set("Changed".into());
    let updated = am.update(&ctx.db).await.unwrap();
    assert!(updated.updated_at > created.updated_at);
    assert_eq!(updated.created_at, created.created_at);
}

#[tokio::test]
#[serial]
async fn lock_helpers_find_rows_by_pid_and_owner() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "lock@example.test", TEST_PASSWORD, true).await;
    ctx.db.execute_unprepared(&pending(user.id)).await.unwrap();
    let application = speaker_applications::Entity::find()
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    ctx.db
        .execute_unprepared(&format!(
            "INSERT INTO speaker_profiles (user_id, headline, bio) VALUES ({}, 'H', 'B')",
            user.id
        ))
        .await
        .unwrap();

    let tx = ctx.db.begin().await.unwrap();
    let found = ApplicationModel::find_by_pid_for_update(&tx, application.pid)
        .await
        .unwrap();
    assert_eq!(found.map(|m| m.id), Some(application.id));
    assert!(
        ApplicationModel::find_by_pid_for_update(&tx, uuid::Uuid::new_v4())
            .await
            .unwrap()
            .is_none()
    );
    let found = UserModel::find_by_pid_for_update(&tx, user.pid)
        .await
        .unwrap();
    assert_eq!(found.map(|m| m.id), Some(user.id));
    assert!(UserModel::find_by_pid_for_update(&tx, uuid::Uuid::new_v4())
        .await
        .unwrap()
        .is_none());
    let profile = ProfileModel::find_by_user_id_for_update(&tx, user.id)
        .await
        .unwrap();
    assert_eq!(profile.map(|p| p.user_id), Some(user.id));

    // The rows are really locked: a second connection cannot take them with NOWAIT (55P03).
    for sql in [
        format!(
            "SELECT 1 FROM speaker_applications WHERE id = {} FOR UPDATE NOWAIT",
            application.id
        ),
        format!(
            "SELECT 1 FROM users WHERE id = {} FOR UPDATE NOWAIT",
            user.id
        ),
        format!(
            "SELECT 1 FROM speaker_profiles WHERE user_id = {} FOR UPDATE NOWAIT",
            user.id
        ),
    ] {
        // A failed statement aborts its transaction, so each probe gets a fresh one.
        let other = ctx.db.begin().await.unwrap();
        let err = other
            .execute_unprepared(&sql)
            .await
            .expect_err("row must be locked");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"), "{sql}");
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
#[serial]
async fn truncate_hook_clears_speaker_tables_before_users() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "trunc@example.test", TEST_PASSWORD, true).await;
    let admin = create_user(ctx, "trunc-admin@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&reviewed(user.id, admin.id, "approved", "NULL"))
        .await
        .unwrap();
    ctx.db
        .execute_unprepared(&format!(
            "INSERT INTO speaker_profiles (user_id, headline, bio, source_application_id) \
             SELECT {}, 'H', 'B', id FROM speaker_applications",
            user.id
        ))
        .await
        .unwrap();

    App::truncate(ctx)
        .await
        .expect("truncate respects FK order");
    assert!(speaker_profiles::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
    assert!(speaker_applications::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}
