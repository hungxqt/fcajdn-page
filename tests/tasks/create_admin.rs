use event_platform::app::App;
use loco_rs::{boot::run_task, task, testing::prelude::*};
use serial_test::serial;

use crate::support::{by_email, create_user, TEST_PASSWORD};

fn vars(pairs: &[(&str, &str)]) -> task::Vars {
    task::Vars::from_cli_args(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
    )
}

#[tokio::test]
#[serial]
async fn create_admin_grants_the_admin_role() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "boss@example.com", TEST_PASSWORD, true).await;
    assert_eq!(user.role, "user");

    // Case and whitespace are normalised like every other email input.
    run_task::<App>(
        ctx,
        Some(&"create_admin".to_string()),
        &vars(&[("email", " Boss@Example.com ")]),
    )
    .await
    .expect("task succeeds");

    let after = by_email(ctx, "boss@example.com").await;
    assert_eq!(after.role, "admin");
    assert_eq!(
        after.token_version, user.token_version,
        "granting does not revoke sessions"
    );
}

#[tokio::test]
#[serial]
async fn create_admin_fails_for_unknown_users_and_missing_email() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let unknown = run_task::<App>(
        ctx,
        Some(&"create_admin".to_string()),
        &vars(&[("email", "ghost@example.com")]),
    )
    .await;
    assert!(unknown.is_err());

    let missing = run_task::<App>(ctx, Some(&"create_admin".to_string()), &vars(&[])).await;
    assert!(missing.is_err());
}
