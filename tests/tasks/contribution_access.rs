//! `contribution_access` operator task (ADR-056, design 3.5, 4.8).

use event_platform::app::App;
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serial_test::serial;

use crate::support::{create_admin, create_user, execute, TEST_PASSWORD};

fn vars(pairs: &[(&str, &str)]) -> task::Vars {
    task::Vars::from_cli_args(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
    )
}

async fn run(ctx: &AppContext, pairs: &[(&str, &str)]) -> loco_rs::Result<()> {
    run_task::<App>(ctx, Some(&"contribution_access".to_string()), &vars(pairs)).await
}

async fn grants(ctx: &AppContext, user_id: i64) -> Vec<(String, bool, Option<String>)> {
    ctx.db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT capability, revoked_at IS NULL AS active, revoked_via
               FROM admin_capability_grants WHERE user_id = $1 ORDER BY id",
            [user_id.into()],
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.try_get("", "capability").unwrap(),
                r.try_get("", "active").unwrap(),
                r.try_get("", "revoked_via").unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
#[serial]
async fn grant_is_idempotent_and_revoke_and_list_work() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "access-admin@example.test").await;
    let grant = [
        ("action", "grant"),
        ("email", "access-admin@example.test"),
        ("capability", "contributions.manage"),
        ("reason", "Operator onboarding"),
    ];
    run(ctx, &grant).await.expect("grant");
    run(ctx, &grant).await.expect("second grant is a no-op");
    assert_eq!(
        grants(ctx, admin.id).await,
        vec![("contributions.manage".to_string(), true, None)]
    );
    run(ctx, &[("action", "list")]).await.expect("list");

    let revoke = [
        ("action", "revoke"),
        ("email", "access-admin@example.test"),
        ("capability", "contributions.manage"),
        ("reason", "Left the team"),
    ];
    run(ctx, &revoke).await.expect("revoke");
    run(ctx, &revoke).await.expect("revoking again is a no-op");
    assert_eq!(
        grants(ctx, admin.id).await,
        vec![(
            "contributions.manage".to_string(),
            false,
            Some("cli".to_string())
        )]
    );
    // A new grant after a revocation is a new row.
    run(ctx, &grant).await.expect("re-grant");
    assert_eq!(grants(ctx, admin.id).await.len(), 2);
}

#[tokio::test]
#[serial]
async fn invalid_targets_and_vars_exit_non_zero_and_write_nothing() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let user = create_user(ctx, "access-user@example.test", TEST_PASSWORD, true).await;
    let unverified = create_user(ctx, "access-unverified@example.test", TEST_PASSWORD, false).await;
    execute(
        ctx,
        "UPDATE users SET role = 'admin' WHERE id = $1",
        vec![unverified.id.into()],
    )
    .await;
    let suspended = create_admin(ctx, "access-suspended@example.test").await;
    execute(
        ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'test', status_changed_at = now() WHERE id = $1",
        vec![suspended.id.into()],
    )
    .await;

    for email in [
        "access-user@example.test",
        "access-unverified@example.test",
        "access-suspended@example.test",
        "nobody@example.test",
    ] {
        let err = run(
            ctx,
            &[
                ("action", "grant"),
                ("email", email),
                ("capability", "contributions.view"),
                ("reason", "Operator onboarding"),
            ],
        )
        .await
        .expect_err(email);
        assert!(
            err.to_string().contains("could not grant"),
            "{email}: {err}"
        );
    }

    let err = run(
        ctx,
        &[
            ("action", "grant"),
            ("email", "access-user@example.test"),
            ("capability", "contributions.everything"),
            ("reason", "Operator onboarding"),
        ],
    )
    .await
    .expect_err("unknown capability");
    let text = err.to_string();
    assert!(
        text.contains("contributions.view")
            && text.contains("contributions.manage")
            && text.contains("contributions.configure"),
        "{text}"
    );
    let err = run(ctx, &[("action", "promote")])
        .await
        .expect_err("unknown action");
    assert!(err.to_string().contains("grant, revoke, list"), "{err}");
    let err = run(
        ctx,
        &[
            ("action", "grant"),
            ("email", "access-user@example.test"),
            ("capability", "contributions.view"),
        ],
    )
    .await
    .expect_err("reason is required");
    assert!(err.to_string().contains("reason is required"), "{err}");

    let count: i64 = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COUNT(*)::bigint AS n FROM admin_capability_grants",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap();
    assert_eq!(count, 0);
    assert!(grants(ctx, user.id).await.is_empty());
}
