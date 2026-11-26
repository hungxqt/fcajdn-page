use event_platform::{
    app::App,
    authz::{AccountStatus, Role},
    models::{_entities::users, users::Model},
};
use loco_rs::{model::ModelError, testing::prelude::*};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ConnectionTrait, IntoActiveModel};
use serial_test::serial;

use crate::support::{create_user, reload, TEST_PASSWORD};

const INSERT_PREFIX: &str = "INSERT INTO users (pid, email, password, api_key, name";

/// Run raw SQL and return the error text (panics when the statement succeeds).
async fn expect_db_error(db: &sea_orm::DatabaseConnection, sql: &str) -> String {
    db.execute_unprepared(sql)
        .await
        .expect_err(&format!("statement should be rejected: {sql}"))
        .to_string()
}

#[tokio::test]
#[serial]
async fn check_constraints_reject_bad_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;

    // ck_users_email_lowercase
    let err = expect_db_error(
        db,
        &format!(
            "{INSERT_PREFIX}) VALUES (gen_random_uuid(), 'Upper@Example.com', 'h', 'k1', 'n')"
        ),
    )
    .await;
    assert!(err.contains("ck_users_email_lowercase"), "{err}");

    // ck_users_role
    let err = expect_db_error(
        db,
        &format!("{INSERT_PREFIX}, role) VALUES (gen_random_uuid(), 'a@example.com', 'h', 'k2', 'n', 'root')"),
    )
    .await;
    assert!(err.contains("ck_users_role"), "{err}");

    // ck_users_status
    let err = expect_db_error(
        db,
        &format!("{INSERT_PREFIX}, status) VALUES (gen_random_uuid(), 'b@example.com', 'h', 'k3', 'n', 'gone')"),
    )
    .await;
    assert!(err.contains("ck_users_status"), "{err}");

    // ck_users_status_reason: suspended requires a reason
    let err = expect_db_error(
        db,
        &format!("{INSERT_PREFIX}, status) VALUES (gen_random_uuid(), 'c@example.com', 'h', 'k4', 'n', 'suspended')"),
    )
    .await;
    assert!(err.contains("ck_users_status_reason"), "{err}");

    // ck_users_counters: every counter must be >= 0
    for column in [
        "token_version",
        "failed_login_attempts",
        "email_verification_generation",
        "password_reset_generation",
    ] {
        let err = expect_db_error(
            db,
            &format!("{INSERT_PREFIX}, {column}) VALUES (gen_random_uuid(), 'd@example.com', 'h', 'k5', 'n', -1)"),
        )
        .await;
        assert!(err.contains("ck_users_counters"), "{column}: {err}");
    }

    // an UPDATE is checked too
    let user = create_user(&boot.app_context, "e@example.com", TEST_PASSWORD, true).await;
    let err = expect_db_error(
        db,
        &format!("UPDATE users SET role = 'root' WHERE id = {}", user.id),
    )
    .await;
    assert!(err.contains("ck_users_role"), "{err}");

    // a valid suspended row is accepted
    db.execute_unprepared(&format!(
        "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = {}",
        user.id
    ))
    .await
    .expect("suspended with a reason is valid");
}

#[tokio::test]
#[serial]
async fn pid_is_unique() {
    let boot = boot_test::<App>().await.unwrap();
    let db = &boot.app_context.db;
    db.execute_unprepared(&format!(
        "{INSERT_PREFIX}) VALUES ('11111111-1111-1111-1111-111111111111', 'p1@example.com', 'h', 'ka', 'n')"
    ))
    .await
    .unwrap();
    let err = expect_db_error(
        db,
        &format!("{INSERT_PREFIX}) VALUES ('11111111-1111-1111-1111-111111111111', 'p2@example.com', 'h', 'kb', 'n')"),
    )
    .await;
    assert!(err.contains("uq_users_pid"), "{err}");
}

#[tokio::test]
#[serial]
async fn status_changed_by_is_set_null_when_the_admin_is_deleted() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_user(ctx, "admin@example.com", TEST_PASSWORD, true).await;
    let target = create_user(ctx, "target@example.com", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&format!(
            "UPDATE users SET status = 'suspended', status_reason = 'x', status_changed_by = {} WHERE id = {}",
            admin.id, target.id
        ))
        .await
        .unwrap();
    ctx.db
        .execute_unprepared(&format!("DELETE FROM users WHERE id = {}", admin.id))
        .await
        .unwrap();
    assert_eq!(reload(ctx, target.id).await.status_changed_by, None);
}

#[tokio::test]
#[serial]
async fn new_columns_have_the_documented_defaults() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "defaults@example.com", TEST_PASSWORD, false).await;
    assert_eq!(user.role, "user");
    assert_eq!(user.status, "active");
    assert_eq!(user.token_version, 0);
    assert_eq!(user.failed_login_attempts, 0);
    assert_eq!(user.email_verification_generation, 0);
    assert_eq!(user.password_reset_generation, 0);
    assert!(user.locked_until.is_none());
    assert!(user.email_verified_at.is_none());
    assert_eq!(user.role().unwrap(), Role::User);
    assert_eq!(user.account_status().unwrap(), AccountStatus::Active);
    let actor = user.to_actor().unwrap();
    assert_eq!((actor.id, actor.pid), (user.id, user.pid));
}

/// V3: nothing in the stack maintains `updated_at` on UPDATE. The model's `before_save` does it
/// for ActiveModel updates; raw SQL leaves it alone (so every raw `UPDATE users` in the code
/// base sets it explicitly).
#[tokio::test]
#[serial]
async fn v3_updated_at_is_maintained_by_before_save_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "v3@example.com", TEST_PASSWORD, true).await;

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let mut am = user.clone().into_active_model();
    am.name = Set("Renamed".to_string());
    let updated = am.update(&ctx.db).await.unwrap();
    assert!(
        updated.updated_at > user.updated_at,
        "ActiveModel update must advance updated_at"
    );
    assert_eq!(updated.created_at, user.created_at);

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    ctx.db
        .execute_unprepared(&format!(
            "UPDATE users SET name = 'Raw' WHERE id = {}",
            user.id
        ))
        .await
        .unwrap();
    assert_eq!(
        reload(ctx, user.id).await.updated_at,
        updated.updated_at,
        "no trigger: a raw UPDATE does not touch updated_at"
    );
}

#[tokio::test]
#[serial]
async fn model_validation_rejects_short_names_and_bad_emails_on_insert() {
    let boot = boot_test::<App>().await.unwrap();
    let invalid = users::ActiveModel {
        name: Set("1".to_string()),
        email: Set("invalid-email".to_string()),
        ..Default::default()
    };
    assert!(invalid.insert(&boot.app_context.db).await.is_err());
}

#[tokio::test]
#[serial]
async fn partial_active_model_update_does_not_panic_validation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "partial@example.com", TEST_PASSWORD, true).await;
    // Only `token_version` is set: name and email are NotSet.
    let am = users::ActiveModel {
        id: sea_orm::ActiveValue::Unchanged(user.id),
        token_version: Set(7),
        ..Default::default()
    };
    let updated = am.update(&ctx.db).await.unwrap();
    assert_eq!(updated.token_version, 7);
}

#[tokio::test]
#[serial]
async fn can_find_by_email_and_pid() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "find@example.com", TEST_PASSWORD, true).await;

    let found = Model::find_by_email(&ctx.db, "find@example.com")
        .await
        .unwrap();
    assert_eq!(found.id, user.id);
    let found = Model::find_by_pid(&ctx.db, &user.pid.to_string())
        .await
        .unwrap();
    assert_eq!(found.id, user.id);

    assert!(matches!(
        Model::find_by_email(&ctx.db, "nobody@example.com").await,
        Err(ModelError::EntityNotFound)
    ));
    assert!(matches!(
        Model::find_by_pid(&ctx.db, "not-a-uuid").await,
        Err(ModelError::EntityNotFound)
    ));
    assert!(matches!(
        Model::find_by_pid(&ctx.db, "23232323-2323-2323-2323-232323232323").await,
        Err(ModelError::EntityNotFound)
    ));
}

#[tokio::test]
#[serial]
async fn password_is_stored_hashed_and_verifies() {
    let boot = boot_test::<App>().await.unwrap();
    let user = create_user(&boot.app_context, "pw@example.com", TEST_PASSWORD, true).await;
    let pw_hash = user.password.as_deref().expect("password hash");
    assert_ne!(pw_hash, TEST_PASSWORD);
    assert!(pw_hash.starts_with("$argon2id$"));
    assert!(user.verify_password(TEST_PASSWORD));
    assert!(!user.verify_password("wrong password value"));
}

#[tokio::test]
#[serial]
async fn user_sessions_store_sha256_hash_and_enforce_revocation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "session-model@example.com", TEST_PASSWORD, true).await;
    let created = event_platform::models::user_sessions::create(&ctx.db, user.id, 3600)
        .await
        .unwrap();
    let digest = event_platform::services::tokens::hash(created.raw_token.expose());
    assert_eq!(created.session.user_id, user.id);
    assert_eq!(created.session.token_hash, digest);
    assert_ne!(created.session.token_hash, created.raw_token.expose());
    assert!(created.session.revoked_at.is_none());

    let found = event_platform::models::user_sessions::find_active_with_user_by_token_hash(
        &ctx.db, &digest,
    )
    .await
    .unwrap();
    assert!(found.is_some());

    let revoked = event_platform::models::user_sessions::revoke_by_token_hash(
        &ctx.db,
        &digest,
        "test_revoke",
    )
    .await
    .unwrap();
    assert!(revoked > 0);

    let after = event_platform::models::user_sessions::find_active_with_user_by_token_hash(
        &ctx.db, &digest,
    )
    .await
    .unwrap();
    assert!(
        after.is_none(),
        "revoked session must not resolve as active"
    );
}
