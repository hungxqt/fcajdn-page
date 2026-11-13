use event_platform::app::App;
use loco_rs::{boot::run_task, task, testing::prelude::*};
use sea_orm::ConnectionTrait;
use serial_test::serial;

use crate::support::{create_user, event_insert_sql, registration_insert_sql, TEST_PASSWORD};

async fn run(ctx: &loco_rs::app::AppContext) -> loco_rs::Result<()> {
    run_task::<App>(
        ctx,
        Some(&"check_registration_counters".to_string()),
        &task::Vars::default(),
    )
    .await
}

#[tokio::test]
#[serial]
async fn clean_database_succeeds() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    run(ctx).await.expect("no events: nothing to report");

    let user = create_user(ctx, "u@example.test", TEST_PASSWORD, true).await;
    ctx.db
        .execute_unprepared(&event_insert_sql(user.id, &[("registered_count", "1")]))
        .await
        .unwrap();
    let event_id: i64 = {
        use sea_orm::EntityTrait;
        event_platform::models::_entities::events::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };
    ctx.db
        .execute_unprepared(&registration_insert_sql(event_id, user.id, &[]))
        .await
        .unwrap();
    run(ctx).await.expect("counter matches the registered row");
}

#[tokio::test]
#[serial]
async fn a_broken_counter_makes_the_task_fail() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "u@example.test", TEST_PASSWORD, true).await;
    // registered_count 1 with no registered row.
    ctx.db
        .execute_unprepared(&event_insert_sql(user.id, &[("registered_count", "1")]))
        .await
        .unwrap();
    let err = run(ctx).await.expect_err("mismatch must fail the task");
    let text = err.to_string();
    assert!(text.contains("registration counter mismatch"), "{text}");
    assert!(
        !text.contains("example.test"),
        "no personal data in the error: {text}"
    );
}
