//! Model & DB tests for `email_ownership_policies` and `email_ownership_policy_audits` (v1.6).

use chrono::Utc;
use event_platform::{
    app::App,
    models::{
        email_ownership_policies::{self, EmailOwnershipPolicy},
        email_ownership_policy_audits::{self, SettingKey},
    },
};
use loco_rs::{app::Hooks, testing::prelude::*};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel,
    TransactionTrait,
};
use serial_test::serial;

use crate::support::{create_admin, TEST_PASSWORD};

#[tokio::test]
#[serial]
async fn singleton_missing_defaults_to_true_true_and_db_error_fails_closed() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    // 1. Fresh DB has no singleton row, yet effective policy defaults to (true, true).
    assert!(email_ownership_policies::Model::find_singleton(&ctx.db)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        email_ownership_policies::Model::load_effective(&ctx.db)
            .await
            .unwrap(),
        EmailOwnershipPolicy {
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
            require_mfa_for_admins: false,
        }
    );

    // 2. When the table is missing / query errors inside a tx, load_effective propagates DbErr (fail closed).
    let tx = ctx.db.begin().await.unwrap();
    tx.execute_unprepared("DROP TABLE email_ownership_policies")
        .await
        .unwrap();
    let err = email_ownership_policies::Model::load_effective(&tx)
        .await
        .expect_err("DB failure must fail closed rather than falling back to defaults");
    assert!(!err.to_string().is_empty());
    tx.rollback().await.unwrap();

    // Verify closed connection pool also fails closed.
    let extra_pool = sea_orm::Database::connect(&ctx.config.database.uri)
        .await
        .unwrap();
    extra_pool.clone().close().await.unwrap();
    assert!(
        email_ownership_policies::Model::load_effective(&extra_pool)
            .await
            .is_err(),
        "closed DB pool must propagate error"
    );
}

#[tokio::test]
#[serial]
async fn policy_audits_are_append_only_in_model_and_truncate_handles_fk_order() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "model-policy-admin@example.test").await;
    let _ = TEST_PASSWORD;

    let tx = ctx.db.begin().await.unwrap();
    let locked = email_ownership_policies::Model::ensure_and_lock_in_tx(&tx)
        .await
        .unwrap();
    let now = Utc::now().fixed_offset();
    let mut am = locked.into_active_model();
    am.require_email_ownership_for_password_reset = Set(false);
    am.updated_by_user_id = Set(Some(admin.id));
    am.updated_at = Set(Some(now));
    am.update(&tx).await.unwrap();

    let audit = email_ownership_policy_audits::Model::record_in_tx(
        &tx,
        email_ownership_policy_audits::NewPolicyAudit {
            actor_user_id: admin.id,
            setting_key: SettingKey::RequireEmailOwnershipForPasswordReset,
            old_value: true,
            new_value: false,
            created_at: now,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Updating an existing audit row via ActiveModel is blocked by before_save.
    let mut audit_am = audit.into_active_model();
    audit_am.new_value = Set(true);
    let err = audit_am
        .update(&ctx.db)
        .await
        .expect_err("audit row updates must be rejected by model hook");
    assert!(
        err.to_string().contains("append-only"),
        "unexpected error: {err}"
    );

    // `Hooks::truncate` cleanly truncates audits & singleton before `users` despite RESTRICT FKs.
    App::truncate(ctx)
        .await
        .expect("truncate succeeds with policy rows");
    assert!(email_ownership_policies::Model::find_singleton(&ctx.db)
        .await
        .unwrap()
        .is_none());
    assert!(email_ownership_policy_audits::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}
