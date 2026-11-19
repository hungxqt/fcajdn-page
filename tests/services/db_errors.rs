//! `From<DbErr> for AppError` against real PostgreSQL errors (design 5.7).

use event_platform::{
    app::App,
    errors::{db_constraint, db_sqlstate, AppError},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serial_test::serial;

use crate::support::{create_user, TEST_PASSWORD};

#[tokio::test]
#[serial]
async fn unique_and_check_violations_are_internal_errors_without_row_values() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let user = create_user(&ctx, "dup@example.test", TEST_PASSWORD, true).await;

    // 23505: known domain constraint (`users_email_key`) maps to EmailAlreadyExists;
    // unmapped unique constraint (`users_pid_key`) maps to Internal without leaking row values.
    let dup_email = ctx
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO users (email, password, name, pid, api_key) \
             VALUES ($1, 'x', 'Dup', gen_random_uuid(), 'k-dup-email')",
            ["dup@example.test".into()],
        ))
        .await
        .unwrap_err();
    assert!(matches!(
        AppError::from(dup_email),
        AppError::EmailAlreadyExists
    ));

    let duplicate = ctx
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO users (email, password, name, pid, api_key) \
             VALUES ('dup2@example.test', 'x', 'Dup', $1, 'k-dup-pid')",
            [user.pid.into()],
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&duplicate).as_deref(), Some("23505"));
    assert!(db_constraint(&duplicate).is_some());
    let AppError::Internal(detail) = AppError::from(duplicate) else {
        panic!("a unique violation on an unknown constraint is internal");
    };
    assert!(detail.contains("23505"), "{detail}");
    assert!(
        !detail.contains("dup2@example.test") && !detail.contains(&user.pid.to_string()),
        "row value leaked: {detail}"
    );

    // 23514: CHECK constraint.
    let check = ctx
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET role = 'overlord' WHERE id = $1",
            [user.id.into()],
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&check).as_deref(), Some("23514"));
    assert_eq!(db_constraint(&check).as_deref(), Some("ck_users_role"));
    assert!(matches!(AppError::from(check), AppError::Internal(_)));
}

#[tokio::test]
#[serial]
async fn lock_timeout_is_service_unavailable() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let user = create_user(&ctx, "lock@example.test", TEST_PASSWORD, true).await;

    let holder = ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE id = $1 FOR UPDATE",
            [user.id.into()],
        ))
        .await
        .unwrap();

    let waiter = ctx.db.begin().await.unwrap();
    waiter
        .execute_unprepared("SET LOCAL lock_timeout = '100ms'")
        .await
        .unwrap();
    let err = waiter
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE id = $1 FOR UPDATE",
            [user.id.into()],
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"));
    assert!(matches!(
        AppError::from(err),
        AppError::ServiceUnavailable(_)
    ));
    holder.rollback().await.unwrap();
}
