//! Email ownership endpoints API-58 & API-59 (design 7.14, 8.19, TC-OWN-03).

use event_platform::{
    app::App,
    models::{
        _entities::account_verification_audits,
        account_verification_audits::{EventKind, VerificationMethod, VerificationSource},
    },
    workers::auth_email::AuthEmailKind,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_legacy_verified_user, create_manual_verified_user, create_user, login,
    plant_ownership_token, plant_reset_token, reload, request_was_accepted_seconds_ago,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn tc_own_03_api58_and_api59_establish_ownership_for_manual_and_legacy_accounts() {
    request::<App, _, _>(|request, ctx| async move {
        let manual =
            create_manual_verified_user(&ctx, "manual-own@example.com", TEST_PASSWORD).await;
        let tok = login(&request, "manual-own@example.com", TEST_PASSWORD).await;

        // API-58: correct password sets purpose='email_ownership', request_tv=tv, bumps gen.
        let req_res = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&tok)
            .json(&json!({"current_password": TEST_PASSWORD}))
            .await;
        assert_eq!(req_res.status_code(), 202, "{}", req_res.text());
        assert_eq!(
            json_body(&req_res.text())["message"],
            "If the request is valid, verification instructions have been sent to the registered email address."
        );

        let after_req = reload(&ctx, manual.id).await;
        assert_eq!(
            after_req.email_verification_purpose.as_deref(),
            Some("email_ownership")
        );
        assert_eq!(
            after_req.email_ownership_request_tv,
            Some(manual.token_version)
        );
        assert_eq!(
            after_req.email_verification_generation,
            manual.email_verification_generation + 1
        );
        assert!(after_req.email_verification_token.is_some());
        assert!(after_req.email_ownership_verified_at.is_none());

        // Second request within cooldown -> 202 generic no-op, does not rotate generation.
        let cooldown_res = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&tok)
            .json(&json!({"current_password": TEST_PASSWORD}))
            .await;
        assert_eq!(cooldown_res.status_code(), 202);
        let after_cd = reload(&ctx, manual.id).await;
        assert_eq!(
            after_cd.email_verification_generation,
            after_req.email_verification_generation
        );
        assert_eq!(
            after_cd.email_verification_token,
            after_req.email_verification_token
        );

        // API-59: plant known raw token matching bound tv and confirm in same authenticated session.
        let raw_token = plant_ownership_token(&ctx, &after_cd, 0).await;
        let confirm = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&tok)
            .json(&json!({"token": raw_token}))
            .await;
        assert_eq!(confirm.status_code(), 200, "{}", confirm.text());
        let cbody = json_body(&confirm.text());
        assert_eq!(cbody["email_ownership"]["status"], "proven");
        assert!(cbody["email_ownership"]["verified_at"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z')));

        let after_confirm = reload(&ctx, manual.id).await;
        assert!(after_confirm.email_ownership_verified_at.is_some());
        assert_eq!(
            after_confirm.account_verification_method.as_deref(),
            Some("admin_manual"),
            "account gate method remains admin_manual"
        );
        assert_eq!(after_confirm.email_verified_at, manual.email_verified_at);
        assert_eq!(after_confirm.token_version, manual.token_version);
        assert!(after_confirm.email_verification_token.is_none());
        assert!(after_confirm.email_verification_sent_at.is_none());
        assert!(after_confirm.email_verification_purpose.is_none());
        assert!(after_confirm.email_ownership_request_tv.is_none());
        assert_eq!(
            after_confirm.email_verification_generation,
            after_cd.email_verification_generation + 1
        );

        // Audit row ownership_established inserted with actor=target, method=email_link, source=establish_email_ownership.
        let audits = account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(manual.id))
            .filter(
                account_verification_audits::Column::EventKind
                    .eq(EventKind::OwnershipEstablished.as_str()),
            )
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].actor_user_id, Some(manual.id));
        assert_eq!(audits[0].method, VerificationMethod::EmailLink.as_str());
        assert_eq!(
            audits[0].source,
            VerificationSource::EstablishEmailOwnership.as_str()
        );
        assert_eq!(
            Some(audits[0].verified_at),
            after_confirm.email_ownership_verified_at
        );

        // Consumed token replay is rejected (400 invalid_token).
        let replay = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&tok)
            .json(&json!({"token": raw_token}))
            .await;
        assert_eq!(replay.status_code(), 400);
        assert_eq!(json_body(&replay.text())["error"], "invalid_token");

        // Now password reset succeeds and preserves admin_manual account gate method.
        let reset_tok = plant_reset_token(&ctx, &after_confirm, 1).await;
        let reset = request
            .post("/api/v1/auth/reset-password")
            .json(&json!({"token": reset_tok, "password": "brand new passphrase 88"}))
            .await;
        assert_eq!(reset.status_code(), 200, "{}", reset.text());
        let after_reset = reload(&ctx, manual.id).await;
        assert_eq!(
            after_reset.account_verification_method.as_deref(),
            Some("admin_manual")
        );

        // Legacy user (method=NULL, ownership=NULL) can also prove ownership -> already proven API-58 becomes 202 no-op.
        let legacy =
            create_legacy_verified_user(&ctx, "legacy-own@example.com", TEST_PASSWORD).await;
        let leg_tok = login(&request, "legacy-own@example.com", TEST_PASSWORD).await;
        let leg_raw = plant_ownership_token(&ctx, &legacy, 0).await;
        let leg_ok = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&leg_tok)
            .json(&json!({"token": leg_raw}))
            .await;
        assert_eq!(leg_ok.status_code(), 200, "{}", leg_ok.text());
        let leg_after = reload(&ctx, legacy.id).await;
        assert!(leg_after.email_ownership_verified_at.is_some());
        assert!(leg_after.account_verification_method.is_none());

        request_was_accepted_seconds_ago(&ctx, legacy.id, AuthEmailKind::EmailOwnership, 3600)
            .await;
        let proven_noop = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&leg_tok)
            .json(&json!({"current_password": TEST_PASSWORD}))
            .await;
        assert_eq!(proven_noop.status_code(), 202);
        assert_eq!(
            reload(&ctx, legacy.id).await.email_verification_generation,
            leg_after.email_verification_generation
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api58_and_api59_reject_wrong_password_wrong_user_stale_tv_expired_and_unverified() {
    request::<App, _, _>(|request, ctx| async move {
        let alice = create_manual_verified_user(&ctx, "alice-own@example.com", TEST_PASSWORD).await;
        let bob = create_user(&ctx, "bob-own@example.com", TEST_PASSWORD, true).await;
        let alice_tok = login(&request, "alice-own@example.com", TEST_PASSWORD).await;
        let bob_tok = login(&request, "bob-own@example.com", TEST_PASSWORD).await;

        // Wrong password returns 401 invalid_credentials and increments failed_login_attempts.
        let bad_pw = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&alice_tok)
            .json(&json!({"current_password": "wrong password"}))
            .await;
        assert_eq!(bad_pw.status_code(), 401);
        assert_eq!(json_body(&bad_pw.text())["error"], "invalid_credentials");
        assert_eq!(reload(&ctx, alice.id).await.failed_login_attempts, 1);

        // Even for already-proven Bob, wrong current_password returns 401 invalid_credentials.
        let bob_bad_pw = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&bob_tok)
            .json(&json!({"current_password": "wrong password"}))
            .await;
        assert_eq!(bob_bad_pw.status_code(), 401);
        assert_eq!(reload(&ctx, bob.id).await.failed_login_attempts, 1);

        // Missing or empty body / fields -> 400.
        let missing = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&alice_tok)
            .json(&json!({}))
            .await;
        assert_eq!(missing.status_code(), 400);
        let empty_confirm = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&alice_tok)
            .json(&json!({"token": ""}))
            .await;
        assert_eq!(empty_confirm.status_code(), 400);

        // Plant an ownership token for Alice; Bob cannot confirm Alice's token.
        let alice_ownership_raw = plant_ownership_token(&ctx, &alice, 0).await;
        let cross_user = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&bob_tok)
            .json(&json!({"token": alice_ownership_raw}))
            .await;
        assert_eq!(cross_user.status_code(), 400);
        assert_eq!(json_body(&cross_user.text())["error"], "invalid_token");

        // Expired token -> 400 invalid_token.
        let expired_tok = plant_ownership_token(&ctx, &alice, 25).await;
        let expired = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&alice_tok)
            .json(&json!({"token": expired_tok}))
            .await;
        assert_eq!(expired.status_code(), 400);
        assert_eq!(json_body(&expired.text())["error"], "invalid_token");

        // Re-plant fresh token, then change password -> old JWT rejected (401) AND new JWT rejected
        // on that old challenge because request_tv != new token_version (400 invalid_token).
        let bound_tok = plant_ownership_token(&ctx, &alice, 0).await;
        let pw_change = request
            .post("/api/v1/me/password")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_password": "alice new long passphrase"
            }))
            .await;
        assert_eq!(pw_change.status_code(), 200);
        let alice_new_tok = json_body(&pw_change.text())["access_token"]
            .as_str()
            .unwrap()
            .to_string();

        let stale_jwt = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&alice_tok)
            .json(&json!({"token": bound_tok}))
            .await;
        assert_eq!(stale_jwt.status_code(), 401);

        let tv_mismatch = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&alice_new_tok)
            .json(&json!({"token": bound_tok}))
            .await;
        assert_eq!(tv_mismatch.status_code(), 400);
        assert_eq!(json_body(&tv_mismatch.text())["error"], "invalid_token");
        assert!(reload(&ctx, alice.id)
            .await
            .email_ownership_verified_at
            .is_none());

        // Account-unverified user cannot call API-58 or API-59 -> 403 email_not_verified (even with forged active JWT).
        let unverified = create_user(&ctx, "unv-own@example.com", TEST_PASSWORD, false).await;
        let jwt_config = ctx.config.get_jwt_config().unwrap();
        let mut claims = serde_json::Map::new();
        claims.insert("tv".to_string(), json!(unverified.token_version));
        let unv_jwt = loco_rs::auth::jwt::JWT::new(&jwt_config.secret)
            .generate_token(3600, unverified.pid.to_string(), claims)
            .unwrap();
        let unv_req = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&unv_jwt)
            .json(&json!({"current_password": TEST_PASSWORD}))
            .await;
        assert_eq!(unv_req.status_code(), 403);
        assert_eq!(json_body(&unv_req.text())["error"], "email_not_verified");

        // Suspended user blocked by CurrentUser with 403 account_suspended.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET status = 'suspended', status_reason = 'ban' WHERE id = {}",
                alice.id
            ))
            .await
            .unwrap();
        let sus_res = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&alice_new_tok)
            .json(&json!({"token": bound_tok}))
            .await;
        assert_eq!(sus_res.status_code(), 403);
        assert_eq!(json_body(&sus_res.text())["error"], "account_suspended");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn generation_overflow_at_i32_max_returns_503_and_rolls_back() {
    use event_platform::{errors::AppError, services::identity};

    request::<App, _, _>(|request, ctx| async move {
        let admin = crate::support::create_admin(&ctx, "overflow-admin@example.com").await;
        let manual =
            create_manual_verified_user(&ctx, "overflow-man@example.com", TEST_PASSWORD).await;
        let tok = login(&request, "overflow-man@example.com", TEST_PASSWORD).await;

        // 1. API-58 overflow on email_verification_generation == i32::MAX -> 503 service_unavailable.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET email_verification_generation = {} WHERE id = {}",
                i32::MAX,
                manual.id
            ))
            .await
            .unwrap();
        let req_503 = request
            .post("/api/v1/me/email-ownership/requests")
            .authorization_bearer(&tok)
            .json(&json!({"current_password": TEST_PASSWORD}))
            .await;
        assert_eq!(req_503.status_code(), 503, "{}", req_503.text());
        assert_eq!(json_body(&req_503.text())["error"], "service_unavailable");

        // 2. API-59 overflow on email_verification_generation == i32::MAX -> 503 service_unavailable & rollback.
        let own_raw = plant_ownership_token(&ctx, &manual, 0).await;
        let conf_503 = request
            .post("/api/v1/me/email-ownership/confirm")
            .authorization_bearer(&tok)
            .json(&json!({"token": own_raw}))
            .await;
        assert_eq!(conf_503.status_code(), 503, "{}", conf_503.text());
        assert_eq!(json_body(&conf_503.text())["error"], "service_unavailable");
        assert!(reload(&ctx, manual.id)
            .await
            .email_ownership_verified_at
            .is_none());

        // 3. `verify_account_manual` overflow on password_reset_generation == i32::MAX -> 503 & rollback.
        let unv = create_user(&ctx, "overflow-unv@example.com", TEST_PASSWORD, false).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET password_reset_generation = {} WHERE id = {}",
                i32::MAX,
                unv.id
            ))
            .await
            .unwrap();
        let admin_actor = admin.to_actor().unwrap();
        let err = identity::verify_account_manual(
            &ctx,
            &admin_actor,
            admin.token_version,
            unv.pid,
            Some("overflow test"),
        )
        .await
        .expect_err("i32::MAX generation overflow must return 503");
        assert!(matches!(err, AppError::ServiceUnavailable(_)), "{err:?}");
        let after_unv = reload(&ctx, unv.id).await;
        assert!(after_unv.email_verified_at.is_none());
        assert!(after_unv.account_verification_method.is_none());
        assert_eq!(
            account_verification_audits::Entity::find()
                .filter(account_verification_audits::Column::TargetUserId.eq(unv.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );

        // 4. Unverified admin actor cannot verify another account (`EmailNotVerified`).
        let _unv_admin = create_user(&ctx, "unv-admin@example.com", TEST_PASSWORD, false).await;
        let promoted = identity::grant_admin(&ctx, "unv-admin@example.com")
            .await
            .unwrap();
        let unv_admin_actor = promoted.to_actor().unwrap();
        let unv_err = identity::verify_account_manual(
            &ctx,
            &unv_admin_actor,
            promoted.token_version,
            unv.pid,
            None,
        )
        .await
        .expect_err("unverified admin must not manually verify accounts");
        assert!(matches!(unv_err, AppError::EmailNotVerified), "{unv_err:?}");
        assert!(reload(&ctx, unv.id).await.email_verified_at.is_none());
    })
    .await;
}
