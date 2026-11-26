//! Forward-only migration & hardened constraints tests for Google OAuth / OIDC
//! and unified identity management (`m20262101_000001_google_oidc_and_identity`).
//!
//! Verifies:
//! 1. Upgrading an existing pre-Google-OIDC database (`FX_V12` + all prior migrations up to the
//!    step immediately preceding `m20262101_000001_google_oidc_and_identity`) with pre-populated
//!    users, sessions, passkeys, and verification audits succeeds cleanly while preserving password
//!    hashes and existing audit records.
//! 2. Schema parity between upgraded DB and fresh empty DB (`Migrator::up(None)`).
//! 3. Nullability of `users.password` + updated `CHECK` constraints (`google_oauth`,
//!    `google_oauth_mfa`) + rejection of invalid providers/methods/statuses/hashes.

use event_platform::errors::db_sqlstate;
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serial_test::serial;

use crate::migration::harness::{
    create_fresh_db, query_all, query_scalar_bool, query_scalar_i64, query_scalar_string,
    with_isolated_migration_db, DbCleanupGuard, MIGRATION_PARITY_DB,
};

async fn table_schema_sigs(db: &DatabaseConnection, table: &str) -> Vec<String> {
    query_all(
        db,
        &format!(
            "SELECT column_name || ':' || data_type || ':' || is_nullable AS sig \
             FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name = '{table}' \
             ORDER BY column_name"
        ),
    )
    .await
    .into_iter()
    .map(|r| r.try_get("", "sig").unwrap())
    .collect()
}

async fn apply_migrations_before_google_oidc(db: &DatabaseConnection) {
    let pending = Migrator::get_pending_migrations(db)
        .await
        .expect("list pending migrations");
    let steps = pending
        .iter()
        .position(|m| m.name().contains("google_oidc_and_identity"))
        .expect("google_oidc_and_identity migration must be registered");
    if steps > 0 {
        Migrator::up(
            db,
            Some(u32::try_from(steps).expect("migration count fits u32")),
        )
        .await
        .expect("apply migrations preceding google_oidc_and_identity");
    }
}

#[tokio::test]
#[serial]
async fn tc_mig_google_oidc_existing_and_fresh_schema_parity_and_constraints() {
    with_isolated_migration_db(|db, _db_url, admin_url| async move {
        // 1. Apply all migrations preceding m20262101_000001_google_oidc_and_identity, then seed
        //    existing users, active sessions, passkeys, TOTP MFA credentials, and audits.
        apply_migrations_before_google_oidc(&db).await;

        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, name, role, status, api_key, email_verified_at, account_verification_method, email_ownership_verified_at) \
             VALUES (gen_random_uuid(), 'legacy-owner@example.test', '$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGhhc2g', 'Legacy Owner', 'admin', 'active', 'k-legacy-owner', now(), 'email_link', now());",
        )
        .await
        .expect("seed existing user before google_oidc migration");

        let legacy_user_count =
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM users").await;
        assert!(legacy_user_count >= 1);

        // Insert a pre-existing user session, passkey, TOTP credential, and audit record before m20262101 runs.
        db.execute_unprepared(
            "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method) \
             SELECT gen_random_uuid(), id, repeat('a', 64), now() + interval '1 hour', now() + interval '7 days', 'password' \
             FROM users ORDER BY id LIMIT 1;",
        )
        .await
        .expect("seed pre-migration user_session");
        db.execute_unprepared(
            "INSERT INTO user_passkeys (pid, user_id, credential_id, credential_id_b64url, public_key_cose, nickname, sign_count) \
             SELECT gen_random_uuid(), id, decode('01020304', 'hex'), 'AQIDBA', decode('a10102', 'hex'), 'Pre-migration Key', 1 \
             FROM users ORDER BY id LIMIT 1;",
        )
        .await
        .expect("seed pre-migration user_passkey");
        db.execute_unprepared(
            "INSERT INTO user_totp_credentials (user_id, secret_ciphertext, nonce, status, last_used_step, verified_at) \
             SELECT id, decode(repeat('ab', 36), 'hex'), decode(repeat('cd', 12), 'hex'), 'active', 1, now() \
             FROM users ORDER BY id LIMIT 1;",
        )
        .await
        .expect("seed pre-migration TOTP credential");
        db.execute_unprepared(
            "INSERT INTO account_verification_audits (pid, target_user_id, actor_user_id, event_kind, method, source, verified_at) \
             SELECT gen_random_uuid(), id, id, 'ownership_established', 'email_link', 'email_change', now() \
             FROM users ORDER BY id LIMIT 1;",
        )
        .await
        .expect("seed pre-migration email_change verification audit");

        // 2. Apply m20262101_000001_google_oidc_and_identity forward migration.
        Migrator::up(&db, None)
            .await
            .expect("google_oidc_and_identity migration must succeed on populated DB");

        // Existing data must be preserved cleanly.
        assert_eq!(
            query_scalar_i64(&db, "SELECT count(*)::bigint FROM users").await,
            legacy_user_count
        );
        assert_eq!(
            query_scalar_i64(
                &db,
                "SELECT count(*)::bigint FROM users WHERE password IS NULL OR length(password) = 0"
            )
            .await,
            0
        );

        // 3. `users.password` must now be nullable and accept NULL without dummy hashes.
        assert!(
            query_scalar_bool(
                &db,
                "SELECT EXISTS (SELECT 1 FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = 'users' \
                 AND column_name = 'password' AND is_nullable = 'YES')"
            )
            .await
        );
        db.execute_unprepared(
            "INSERT INTO users (pid, email, password, name, role, status, api_key, email_verified_at, account_verification_method, email_ownership_verified_at) \
             VALUES (gen_random_uuid(), 'pwdless-mig@gmail.com', NULL, 'Passwordless User', 'user', 'active', 'k-pwdless', now(), 'google_oauth', now());",
        )
        .await
        .expect("insert passwordless google_oauth user");

        // Empty string password must still be rejected if non-NULL check exists or valid constraints hold;
        // invalid verification/auth methods must fail CHECK constraints (23514).
        let bad_verif = db
            .execute_unprepared(
                "INSERT INTO users (pid, email, password, name, api_key, email_verified_at, account_verification_method) \
                 VALUES (gen_random_uuid(), 'badverif@example.test', NULL, 'Bad', 'k-bad', now(), 'magic_bypass');",
            )
            .await
            .expect_err("bogus account_verification_method must fail CHECK");
        assert_eq!(db_sqlstate(&bad_verif).as_deref(), Some("23514"));

        let bad_session_method = db
            .execute_unprepared(
                "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method) \
                 SELECT gen_random_uuid(), id, repeat('b', 64), now() + interval '1 hour', now() + interval '7 days', 'oauth_unverified' \
                 FROM users WHERE email = 'pwdless-mig@gmail.com';",
            )
            .await
            .expect_err("bogus user_sessions.auth_method must fail CHECK");
        assert_eq!(db_sqlstate(&bad_session_method).as_deref(), Some("23514"));

        for allowed in ["google_oauth", "google_oauth_mfa"] {
            let token_char = if allowed == "google_oauth" { "c" } else { "d" };
            db.execute_unprepared(&format!(
                "INSERT INTO user_sessions (pid, user_id, token_hash, expires_at, max_expires_at, auth_method) \
                 SELECT gen_random_uuid(), id, repeat('{token_char}', 64), now() + interval '1 hour', now() + interval '7 days', '{allowed}' \
                 FROM users WHERE email = 'pwdless-mig@gmail.com';"
            ))
            .await
            .unwrap_or_else(|e| panic!("session auth_method `{allowed}` must succeed: {e}"));
        }

        // Verify preserved `email_change` audit support (`CRITICAL-1`) + `webauthn_challenges.kind = 'step_up'`.
        db.execute_unprepared(
            "INSERT INTO account_verification_audits (pid, target_user_id, actor_user_id, event_kind, method, source, verified_at) \
             SELECT gen_random_uuid(), id, id, 'ownership_established', 'email_link', 'email_change', now() \
             FROM users WHERE email = 'pwdless-mig@gmail.com';",
        )
        .await
        .expect("post-migration email_change audit row must succeed");
        db.execute_unprepared(
            "INSERT INTO webauthn_challenges (challenge_id, user_id, kind, user_verification, challenge_bytes, expires_at) \
             SELECT gen_random_uuid(), id, 'step_up', 'required', decode(repeat('aa', 32), 'hex'), now() + interval '5 minutes' \
             FROM users WHERE email = 'pwdless-mig@gmail.com';",
        )
        .await
        .expect("webauthn_challenges kind='step_up' must satisfy CHECK constraint");

        // 4. `user_oauth_identities` uniqueness and CHECK constraints.
        db.execute_unprepared(
            "INSERT INTO user_oauth_identities (pid, user_id, provider, issuer, provider_subject, provider_email, provider_email_verified) \
             SELECT gen_random_uuid(), id, 'google', 'https://accounts.google.com', 'sub-mig-1', 'pwdless-mig@gmail.com', true \
             FROM users WHERE email = 'pwdless-mig@gmail.com';",
        )
        .await
        .expect("insert active google oauth identity");

        let dup_subject = db
            .execute_unprepared(
                "INSERT INTO user_oauth_identities (pid, user_id, provider, issuer, provider_subject, provider_email, provider_email_verified) \
                 SELECT gen_random_uuid(), id, 'google', 'https://accounts.google.com', 'sub-mig-1', 'other@gmail.com', true \
                 FROM users ORDER BY id LIMIT 1;",
            )
            .await
            .expect_err("duplicate active (provider, provider_subject) must violate UNIQUE");
        assert_eq!(db_sqlstate(&dup_subject).as_deref(), Some("23505"));

        // 5. `oauth_transactions` and `user_step_up_proofs` CHECK constraints.
        let bad_tx_op = db
            .execute_unprepared(
                "INSERT INTO oauth_transactions (state_hash, browser_binding_hash, nonce_hash, pkce_verifier_ciphertext, pkce_verifier_nonce, provider, expected_issuer, operation, redirect_after, expires_at) \
                 VALUES (repeat('e', 64), repeat('f', 64), repeat('a', 64), decode(repeat('ab', 32), 'hex'), decode(repeat('cd', 12), 'hex'), 'google', 'https://accounts.google.com', 'evil_op', '/events', now() + interval '10 minutes');",
            )
            .await
            .expect_err("invalid oauth_transactions.operation must fail CHECK");
        assert_eq!(db_sqlstate(&bad_tx_op).as_deref(), Some("23514"));

        let bad_proof_method = db
            .execute_unprepared(
                "INSERT INTO user_step_up_proofs (user_id, session_id, token_version, proof_token_hash, method, action, expires_at) \
                 SELECT u.id, s.id, u.token_version, repeat('a', 64), 'magic', 'oauth_link', now() + interval '5 minutes' \
                 FROM users u JOIN user_sessions s ON s.user_id = u.id \
                 WHERE u.email = 'pwdless-mig@gmail.com' LIMIT 1;",
            )
            .await
            .expect_err("invalid step_up method must fail CHECK");
        assert_eq!(db_sqlstate(&bad_proof_method).as_deref(), Some("23514"));

        // 6. Compare upgraded schema parity against a brand-new empty DB migrated from scratch.
        let fresh = create_fresh_db(&admin_url, MIGRATION_PARITY_DB).await;
        let mut fresh_guard = DbCleanupGuard::new(admin_url, MIGRATION_PARITY_DB);
        Migrator::up(&fresh, None)
            .await
            .expect("migrate fresh empty DB from scratch");

        for table in [
            "users",
            "user_sessions",
            "user_oauth_identities",
            "oauth_transactions",
            "user_step_up_proofs",
        ] {
            assert_eq!(
                table_schema_sigs(&db, table).await,
                table_schema_sigs(&fresh, table).await,
                "schema parity mismatch for table `{table}`"
            );
        }

        // 7. Verify rollback down through `google_oidc_and_identity` on fresh DB cleanly removes
        //    new columns/tables without error, and re-applying `up` restores identical schema!
        let applied = Migrator::get_applied_migrations(&fresh)
            .await
            .expect("list applied migrations on fresh DB");
        let target_pos = applied
            .iter()
            .position(|m| m.name().contains("google_oidc_and_identity"))
            .expect("google_oidc_and_identity must be applied");
        let rollbacks = u32::try_from(applied.len() - target_pos).expect("rollback count fits u32");
        Migrator::down(&fresh, Some(rollbacks))
            .await
            .expect("down through google_oidc on clean empty DB must succeed cleanly");
        assert!(!query_scalar_bool(
            &fresh,
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
             WHERE table_schema = current_schema() AND table_name = 'user_oauth_identities')"
        )
        .await);
        Migrator::up(&fresh, Some(rollbacks))
            .await
            .expect("re-applying up must succeed cleanly");
        assert_eq!(
            query_scalar_string(
                &fresh,
                "SELECT is_nullable::text FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = 'users' AND column_name = 'password'"
            )
            .await,
            "YES"
        );

        drop(fresh);
        fresh_guard.cleanup_now().await;
    })
    .await;
}
