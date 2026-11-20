//! Model & schema-invariant tests for Wave 3 Finding 19 TOTP MFA & recovery codes.

use std::{path::PathBuf, time::Duration};

use chrono::{Duration as ChronoDuration, Utc};
use event_platform::{
    app::App,
    models::{
        user_recovery_codes,
        user_totp_credentials::{self, TotpStatus},
        users,
    },
    services::totp_mfa::{
        encrypt_secret, generate_recovery_codes, hash_recovery_code, normalize_recovery_code,
        MfaEncryptionKey, TotpSecret,
    },
};
use loco_rs::{app::Hooks, testing::prelude::*};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DbBackend, EntityTrait, IntoActiveModel,
    Statement, TransactionTrait,
};
use serial_test::serial;

use crate::support::{create_admin, reload};

fn test_mfa_key() -> MfaEncryptionKey {
    MfaEncryptionKey::from_bytes([0x42u8; 32])
}

async fn query_bool<C: ConnectionTrait>(db: &C, sql: &str) -> bool {
    let row = db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .expect("query_bool executes")
        .expect("query_bool row");
    row.try_get_by_index::<bool>(0).expect("bool column")
}

#[tokio::test]
#[serial]
async fn totp_credential_state_machine_and_db_constraints() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "model-totp-state@example.test").await;
    let other_admin = create_admin(ctx, "model-totp-other@example.test").await;

    let key = test_mfa_key();
    let t1 = Utc::now() - ChronoDuration::minutes(10);
    let secret1 = TotpSecret::generate().unwrap();
    let (ct1, nonce1) = encrypt_secret(&key, admin.id, &secret1).unwrap();

    // 1. Insert initial pending credential.
    let tx = ctx.db.begin().await.unwrap();
    let cred1 =
        user_totp_credentials::Model::upsert_pending_in_tx(&tx, admin.id, None, ct1, nonce1, t1)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(cred1.parsed_status(), Some(TotpStatus::Pending));
    assert_eq!(cred1.updated_at.timestamp(), t1.timestamp());
    assert!(cred1.last_used_step.is_none());

    // 2. Re-setup while pending updates in place cleanly (preserving row id, bumping updated_at).
    let t2 = Utc::now() - ChronoDuration::minutes(5);
    let secret2 = TotpSecret::generate().unwrap();
    let (ct2, nonce2) = encrypt_secret(&key, admin.id, &secret2).unwrap();
    let tx = ctx.db.begin().await.unwrap();
    let locked = user_totp_credentials::Model::find_for_user_for_update(&tx, admin.id)
        .await
        .unwrap();
    let cred2 = user_totp_credentials::Model::upsert_pending_in_tx(
        &tx,
        admin.id,
        locked,
        ct2.clone(),
        nonce2.clone(),
        t2,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(cred2.id, cred1.id);
    assert_eq!(cred2.parsed_status(), Some(TotpStatus::Pending));
    assert_eq!(cred2.updated_at.timestamp(), t2.timestamp());
    assert_eq!(cred2.secret_ciphertext.as_deref(), Some(ct2.as_slice()));

    // 3. Activate pending credential and advance monotonic step.
    let t3 = Utc::now() - ChronoDuration::minutes(2);
    let tx = ctx.db.begin().await.unwrap();
    let active = cred2.activate_in_tx(&tx, 1000, t3).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(active.parsed_status(), Some(TotpStatus::Active));
    assert_eq!(active.last_used_step, Some(1000));
    assert!(active.verified_at.is_some());
    assert!(active.disabled_at.is_none());

    // Replaying step <= 1000 is rejected at model boundary.
    let tx = ctx.db.begin().await.unwrap();
    let locked = user_totp_credentials::Model::find_for_user_for_update(&tx, admin.id)
        .await
        .unwrap()
        .unwrap();
    assert!(locked
        .clone()
        .advance_last_used_step_in_tx(&tx, 1000, Utc::now())
        .await
        .is_err());
    let advanced = locked
        .advance_last_used_step_in_tx(&tx, 1001, Utc::now())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(advanced.last_used_step, Some(1001));

    // Also verify `find_active_user_ids_for_share` returns only active MFA users.
    let tx = ctx.db.begin().await.unwrap();
    let active_ids = user_totp_credentials::Model::find_active_user_ids_for_share(
        &tx,
        &[admin.id, other_admin.id],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(active_ids.contains(&admin.id));
    assert!(!active_ids.contains(&other_admin.id));

    // 4. Disable wipes ciphertext, nonce, and step in place.
    let t4 = Utc::now() - ChronoDuration::seconds(30);
    let tx = ctx.db.begin().await.unwrap();
    let disabled = advanced.disable_in_tx(&tx, t4).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(disabled.parsed_status(), Some(TotpStatus::Disabled));
    assert!(disabled.secret_ciphertext.is_none());
    assert!(disabled.nonce.is_none());
    assert!(disabled.last_used_step.is_none());
    assert!(disabled.verified_at.is_none());
    assert!(disabled.disabled_at.is_some());

    // 5. Re-enrolling from disabled reuses the single row and updates `updated_at`.
    let t5 = Utc::now();
    let secret3 = TotpSecret::generate().unwrap();
    let (ct3, nonce3) = encrypt_secret(&key, admin.id, &secret3).unwrap();
    let tx = ctx.db.begin().await.unwrap();
    let reenrolled = user_totp_credentials::Model::upsert_pending_in_tx(
        &tx,
        admin.id,
        Some(disabled),
        ct3,
        nonce3,
        t5,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(reenrolled.id, cred1.id);
    assert_eq!(reenrolled.parsed_status(), Some(TotpStatus::Pending));
    assert!(reenrolled.updated_at >= t5.fixed_offset() - ChronoDuration::seconds(1));

    // 6. DB CHECK constraints reject invalid combinations (`disabled` with ciphertext, negative step, invalid length).
    let tx = ctx.db.begin().await.unwrap();
    let err_disabled_secret = tx
        .execute_unprepared(&format!(
            "UPDATE user_totp_credentials SET status = 'disabled', disabled_at = now(), verified_at = NULL, last_used_step = NULL WHERE id = {}",
            reenrolled.id
        ))
        .await
        .expect_err("disabled row with non-null ciphertext/nonce must violate CHECK");
    assert!(
        err_disabled_secret
            .to_string()
            .contains("ck_user_totp_credentials_state_fields"),
        "unexpected error: {err_disabled_secret}"
    );
    tx.rollback().await.unwrap();

    let tx = ctx.db.begin().await.unwrap();
    let err_neg_step = tx
        .execute_unprepared(&format!(
            "UPDATE user_totp_credentials SET status = 'active', verified_at = now(), last_used_step = -1 WHERE id = {}",
            reenrolled.id
        ))
        .await
        .expect_err("negative last_used_step must violate CHECK");
    assert!(
        err_neg_step
            .to_string()
            .contains("ck_user_totp_credentials_state_fields"),
        "unexpected error: {err_neg_step}"
    );
    tx.rollback().await.unwrap();

    // 7. `ck_users_mfa_challenge_pair` requires hash & expires_at to be both null or both non-null.
    let tx = ctx.db.begin().await.unwrap();
    let err_half_pair = tx
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET mfa_challenge_token_hash = $1, mfa_challenge_expires_at = NULL WHERE id = $2",
            vec!["a".repeat(64).into(), admin.id.into()],
        ))
        .await
        .expect_err("unpaired challenge hash must violate ck_users_mfa_challenge_pair");
    assert!(
        err_half_pair
            .to_string()
            .contains("ck_users_mfa_challenge_pair"),
        "unexpected error: {err_half_pair}"
    );
    tx.rollback().await.unwrap();

    // Setting both challenge columns allows finder + `clear_mfa_challenge`.
    let challenge_hash = "b".repeat(64);
    let mut uam = reload(ctx, admin.id).await.into_active_model();
    uam.mfa_challenge_token_hash = Set(Some(challenge_hash.clone()));
    uam.mfa_challenge_expires_at = Set(Some((Utc::now() + ChronoDuration::minutes(5)).into()));
    uam.update(&ctx.db).await.unwrap();

    let found = users::Model::find_by_mfa_challenge_hash(&ctx.db, &challenge_hash)
        .await
        .unwrap()
        .expect("challenge hash lookup succeeds");
    assert_eq!(found.id, admin.id);

    let mut clear_am = found.into_active_model();
    users::Model::clear_mfa_challenge(&mut clear_am);
    let cleared = clear_am.update(&ctx.db).await.unwrap();
    assert!(cleared.mfa_challenge_token_hash.is_none());
    assert!(cleared.mfa_challenge_expires_at.is_none());
}

#[tokio::test]
#[serial]
async fn recovery_codes_lifecycle_harden_revoke_delete_and_truncate() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "model-recovery@example.test").await;

    let codes = generate_recovery_codes().unwrap();
    let hashes: Vec<String> = codes
        .expose()
        .iter()
        .map(|c| hash_recovery_code(&normalize_recovery_code(c).unwrap()))
        .collect();
    assert_eq!(hashes.len(), 8);

    // 1. Insert batch, check count, lock active rows, consume one, revoke remaining.
    let now = Utc::now();
    let tx = ctx.db.begin().await.unwrap();
    user_recovery_codes::Model::insert_batch_in_tx(&tx, admin.id, &hashes, now)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        user_recovery_codes::Model::count_available_for_user(&ctx.db, admin.id)
            .await
            .unwrap(),
        8
    );

    let tx = ctx.db.begin().await.unwrap();
    let active = user_recovery_codes::Model::find_active_for_user_for_update(&tx, admin.id)
        .await
        .unwrap();
    assert_eq!(active.len(), 8);
    let first = active.into_iter().next().unwrap();
    let first_id = first.id;
    let consumed = first.consume_in_tx(&tx, now).await.unwrap();
    tx.commit().await.unwrap();
    assert!(consumed.used_at.is_some());
    assert!(consumed.revoked_at.is_none());
    assert_eq!(
        user_recovery_codes::Model::count_available_for_user(&ctx.db, admin.id)
            .await
            .unwrap(),
        7
    );

    // Model refuses double consumption.
    let tx = ctx.db.begin().await.unwrap();
    assert!(consumed.consume_in_tx(&tx, Utc::now()).await.is_err());
    tx.rollback().await.unwrap();

    // DB CHECK rejects setting revoked_at on a used code.
    let tx = ctx.db.begin().await.unwrap();
    let err_terminal = tx
        .execute_unprepared(&format!(
            "UPDATE user_recovery_codes SET revoked_at = now() WHERE id = {first_id}"
        ))
        .await
        .expect_err("used+revoked simultaneously must violate CHECK");
    assert!(
        err_terminal
            .to_string()
            .contains("ck_user_recovery_codes_terminal"),
        "unexpected error: {err_terminal}"
    );
    tx.rollback().await.unwrap();

    // Revoke the 7 remaining unused codes.
    let tx = ctx.db.begin().await.unwrap();
    let revoked_count = user_recovery_codes::Model::revoke_unused_in_tx(&tx, admin.id, Utc::now())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(revoked_count, 7);
    assert_eq!(
        user_recovery_codes::Model::count_available_for_user(&ctx.db, admin.id)
            .await
            .unwrap(),
        0
    );

    // 2. Verify `deploy/postgres/harden.sql` revokes `DELETE` on both MFA tables for `app_runtime`.
    let harden_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("deploy")
        .join("postgres")
        .join("harden.sql");
    let harden_sql = std::fs::read_to_string(&harden_path).expect("read harden.sql");
    assert!(
        harden_sql.contains("user_totp_credentials") && harden_sql.contains("user_recovery_codes"),
        "harden.sql must include both MFA tables"
    );

    let rt_role = "test_f19_app_runtime";
    let _ = ctx
        .db
        .execute_unprepared(&format!("DROP ROLE IF EXISTS {rt_role};"))
        .await;
    ctx.db
        .execute_unprepared(&format!("CREATE ROLE {rt_role} NOLOGIN;"))
        .await
        .unwrap();
    ctx.db
        .execute_unprepared(&format!(
            "GRANT USAGE ON SCHEMA public TO {rt_role}; \
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {rt_role};"
        ))
        .await
        .unwrap();
    let adapted_harden = harden_sql.replace("app_runtime", rt_role);
    for line in adapted_harden.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("REVOKE ")
            && (trimmed.contains("user_totp_credentials")
                || trimmed.contains("user_recovery_codes"))
        {
            ctx.db.execute_unprepared(trimmed).await.unwrap();
        }
    }

    for tbl in ["user_totp_credentials", "user_recovery_codes"] {
        assert!(
            !query_bool(
                &ctx.db,
                &format!("SELECT has_table_privilege('{rt_role}', '{tbl}', 'DELETE')")
            )
            .await,
            "{tbl} must deny DELETE to app_runtime"
        );
        assert!(
            query_bool(
                &ctx.db,
                &format!("SELECT has_table_privilege('{rt_role}', '{tbl}', 'INSERT')")
            )
            .await
        );
        assert!(
            query_bool(
                &ctx.db,
                &format!("SELECT has_table_privilege('{rt_role}', '{tbl}', 'UPDATE')")
            )
            .await
        );
    }

    let _ = ctx
        .db
        .execute_unprepared(&format!(
            "REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM {rt_role}; \
             REVOKE USAGE ON SCHEMA public FROM {rt_role};"
        ))
        .await;
    let _ = ctx
        .db
        .execute_unprepared(&format!("DROP ROLE IF EXISTS {rt_role};"))
        .await;

    // 3. `App::truncate` handles child-first ordering cleanly despite `ON DELETE RESTRICT`.
    let key = test_mfa_key();
    let secret = TotpSecret::generate().unwrap();
    let (ct, nonce) = encrypt_secret(&key, admin.id, &secret).unwrap();
    let tx = ctx.db.begin().await.unwrap();
    user_totp_credentials::Model::upsert_pending_in_tx(&tx, admin.id, None, ct, nonce, Utc::now())
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // Give pool a brief moment after DDL/role churn, then run truncate.
    tokio::time::sleep(Duration::from_millis(10)).await;
    App::truncate(ctx)
        .await
        .expect("App::truncate must succeed with MFA credentials and recovery codes present");
    assert!(user_totp_credentials::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
    assert!(user_recovery_codes::Entity::find()
        .all(&ctx.db)
        .await
        .unwrap()
        .is_empty());
}
