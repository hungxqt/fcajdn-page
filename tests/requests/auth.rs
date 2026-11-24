//! Endpoints #1 to #7 (design 8.3) and TC-AUTH-01..05.

use chrono::Utc;
use event_platform::{
    app::App,
    models::{_entities::account_verification_audits, account_verification_audits::EventKind},
    services::tokens,
};
use loco_rs::{testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    by_email, create_legacy_verified_user, create_manual_verified_user, create_session_for_user,
    create_user, guest_post, login, plant_ownership_token, plant_reset_token,
    plant_verification_token, reload, request_was_accepted_seconds_ago, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn post(request: &TestServer, path: &str, body: Value) -> (u16, String) {
    let response = guest_post(request, path, &body).await;
    (response.status_code().as_u16(), response.text())
}

fn assert_error(status_body: &(u16, String), status: u16, error: &str) {
    assert_eq!(status_body.0, status, "body: {}", status_body.1);
    let body = json_body(&status_body.1);
    assert_eq!(body["error"], error, "body: {}", status_body.1);
    assert!(
        body["description"].is_string(),
        "ErrorDetail needs a description: {}",
        status_body.1
    );
}

// ---- #1 register -------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn register_creates_an_unverified_user_and_returns_202() {
    request::<App, _, _>(|request, ctx| async move {
        let (status, text) = post(
            &request,
            "/api/v1/auth/register",
            json!({
                "email": "  Lan.Nguyen@Example.COM ",
                "password": TEST_PASSWORD,
                "name": "  Nguyễn Lan  ",
                "subscribe_event_announcements": true
            }),
        )
        .await;
        assert_eq!(status, 202, "{text}");
        assert!(json_body(&text)["message"].is_string());

        let user = by_email(&ctx, "lan.nguyen@example.com").await;
        assert_eq!(user.name, "Nguyễn Lan");
        assert_eq!(user.role, "user");
        assert_eq!(user.status, "active");
        assert!(user.email_verified_at.is_none());
        assert_eq!(user.email_verification_generation, 1);
        assert_eq!(
            user.email_verification_purpose.as_deref(),
            Some("account_verification")
        );
        assert!(user.email_ownership_request_tv.is_none());
        assert!(user.email_verification_requested_at.is_some());
        // ForegroundBlocking runs the worker inline: it has issued the first token (hash only).
        assert_eq!(
            user.email_verification_token.as_deref().map(str::len),
            Some(64)
        );
        assert!(user.password.starts_with("$argon2id$"));
        assert_ne!(user.password, TEST_PASSWORD);
        assert!(user.api_key.starts_with("lo-"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn register_validation_failures_use_the_error_detail_shape() {
    request::<App, _, _>(|request, ctx| async move {
        let short = "short-pw";
        let result = post(
            &request,
            "/api/v1/auth/register",
            json!({"email": "a@example.com", "password": short, "name": "A"}),
        )
        .await;
        assert_error(&result, 400, "validation_failed");
        let body = json_body(&result.1);
        let errors = body["errors"].as_object().expect("errors object");
        assert_eq!(errors["password"][0]["code"], "length");
        assert!(errors["password"][0]["message"].is_string());
        assert_eq!(errors["name"][0]["code"], "length");
        assert!(
            !result.1.contains(short),
            "the submitted password must not be echoed: {}",
            result.1
        );
        assert!(
            errors["password"][0].get("params").is_none()
                && errors["password"][0].get("value").is_none()
        );

        let result = post(
            &request,
            "/api/v1/auth/register",
            json!({"email": "not-an-email", "password": TEST_PASSWORD, "name": "Valid Name"}),
        )
        .await;
        assert_error(&result, 400, "validation_failed");
        assert_eq!(json_body(&result.1)["errors"]["email"][0]["code"], "email");

        let result = post(
            &request,
            "/api/v1/auth/register",
            json!({"email": "ok@example.com", "password": "x".repeat(129), "name": "Valid Name"}),
        )
        .await;
        assert_error(&result, 400, "validation_failed");

        // A missing field is a malformed request, not a validation failure.
        let result = post(
            &request,
            "/api/v1/auth/register",
            json!({"email": "ok@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_error(&result, 400, "invalid_request");

        let count = users_count(&ctx).await;
        assert_eq!(count, 0, "nothing may be persisted by rejected requests");
    })
    .await;
}

async fn users_count(ctx: &loco_rs::app::AppContext) -> i64 {
    use sea_orm::{EntityTrait, PaginatorTrait};
    i64::try_from(
        event_platform::models::_entities::users::Entity::find()
            .count(&ctx.db)
            .await
            .unwrap(),
    )
    .unwrap()
}

/// TC-AUTH-05 (register): an existing email gets the same status and body as a new one.
#[tokio::test]
#[serial]
async fn tc_auth_05_register_response_is_identical_for_existing_email() {
    request::<App, _, _>(|request, ctx| async move {
        let body =
            json!({"email": "same@example.com", "password": TEST_PASSWORD, "name": "Same Person"});
        let first = post(&request, "/api/v1/auth/register", body.clone()).await;
        let before = by_email(&ctx, "same@example.com").await;

        let second = post(&request, "/api/v1/auth/register", body).await;
        assert_eq!(first, second, "status and body bytes must match");
        assert_eq!(first.0, 202);

        assert_eq!(users_count(&ctx).await, 1);
        let after = by_email(&ctx, "same@example.com").await;
        assert_eq!(
            after.email_verification_generation, 1,
            "no new request accepted"
        );
        assert_eq!(
            after.password, before.password,
            "existing password untouched"
        );
    })
    .await;
}

// ---- #2 verify-email, TC-AUTH-04 -------------------------------------------------------------

/// TC-AUTH-04: a verification token issued 25 hours ago is expired.
#[tokio::test]
#[serial]
async fn tc_auth_04_expired_verification_token_is_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "late@example.com", TEST_PASSWORD, false).await;
        let raw = plant_verification_token(&ctx, &user, 25).await;

        let result = post(&request, "/api/v1/auth/verify-email", json!({"token": raw})).await;
        assert_error(&result, 400, "invalid_token");
        assert!(reload(&ctx, user.id).await.email_verified_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn verify_email_succeeds_once_and_clears_the_token() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "verify@example.com", TEST_PASSWORD, false).await;
        let raw = plant_verification_token(&ctx, &user, 23).await;

        let result = post(&request, "/api/v1/auth/verify-email", json!({"token": raw})).await;
        assert_eq!(result.0, 200, "{}", result.1);
        assert_eq!(json_body(&result.1)["message"], "email_verified");

        let after = reload(&ctx, user.id).await;
        assert!(after.email_verified_at.is_some());
        assert_eq!(
            after.account_verification_method.as_deref(),
            Some("email_link")
        );
        assert_eq!(after.email_ownership_verified_at, after.email_verified_at);
        assert!(
            after.email_verification_token.is_none(),
            "token is single use"
        );
        assert!(after.email_verification_sent_at.is_none());
        assert!(after.email_verification_purpose.is_none());
        assert!(after.email_ownership_request_tv.is_none());

        let audits = account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(user.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(audits.len(), 2);
        let acct = audits
            .iter()
            .find(|a| a.event_kind == EventKind::AccountVerified.as_str())
            .expect("account_verified audit");
        let own = audits
            .iter()
            .find(|a| a.event_kind == EventKind::OwnershipEstablished.as_str())
            .expect("ownership_established audit");
        assert_eq!(
            (
                acct.actor_user_id,
                acct.method.as_str(),
                acct.source.as_str()
            ),
            (None, "email_link", "verify_email")
        );
        assert_eq!(
            (own.actor_user_id, own.method.as_str(), own.source.as_str()),
            (None, "email_link", "verify_email")
        );
        assert_eq!(Some(acct.verified_at), after.email_verified_at);
        assert_eq!(Some(own.verified_at), after.email_ownership_verified_at);

        let again = post(&request, "/api/v1/auth/verify-email", json!({"token": raw})).await;
        assert_error(&again, 400, "invalid_token");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn verify_email_rejects_unknown_and_replaced_tokens() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "replaced@example.com", TEST_PASSWORD, false).await;
        let old = plant_verification_token(&ctx, &user, 0).await;
        // A newer token replaces the old one.
        let newer = plant_verification_token(&ctx, &user, 0).await;

        let unknown = post(
            &request,
            "/api/v1/auth/verify-email",
            json!({"token": "not-a-real-token"}),
        )
        .await;
        assert_error(&unknown, 400, "invalid_token");

        let stale = post(&request, "/api/v1/auth/verify-email", json!({"token": old})).await;
        assert_error(&stale, 400, "invalid_token");

        let ok = post(
            &request,
            "/api/v1/auth/verify-email",
            json!({"token": newer}),
        )
        .await;
        assert_eq!(ok.0, 200);

        let empty = post(&request, "/api/v1/auth/verify-email", json!({"token": ""})).await;
        assert_error(&empty, 400, "validation_failed");
    })
    .await;
}

// ---- #3 / #5 resend and forgot, TC-AUTH-05 -----------------------------------------------------

/// TC-AUTH-05 (forgot-password and resend-verification): unknown, known, verified and
/// suspended accounts all get the same status and body.
#[tokio::test]
#[serial]
async fn tc_auth_05_forgot_and_resend_responses_are_identical() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "unverified@example.com", TEST_PASSWORD, false).await;
        create_user(&ctx, "verified@example.com", TEST_PASSWORD, true).await;

        for path in [
            "/api/v1/auth/forgot-password",
            "/api/v1/auth/resend-verification",
        ] {
            let unknown = post(&request, path, json!({"email": "ghost@example.com"})).await;
            let unverified = post(&request, path, json!({"email": "unverified@example.com"})).await;
            let verified = post(&request, path, json!({"email": "VERIFIED@example.com "})).await;
            assert_eq!(unknown.0, 202, "{path}: {}", unknown.1);
            assert_eq!(unknown, unverified, "{path}");
            assert_eq!(unknown, verified, "{path}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn forgot_password_bumps_generation_clears_token_and_honours_cooldown() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "forgot@example.com", TEST_PASSWORD, true).await;
        let planted = tokens::hash(&plant_reset_token(&ctx, &user, 1).await);

        let first = post(
            &request,
            "/api/v1/auth/forgot-password",
            json!({"email": "forgot@example.com"}),
        )
        .await;
        assert_eq!(first.0, 202);
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.password_reset_generation, 1);
        // The request revoked the planted link; the inline worker then issued a new token.
        assert_ne!(
            after.reset_token.as_deref(),
            Some(planted.as_str()),
            "a new request revokes the old link"
        );
        assert!(after.reset_requested_at.is_some());

        // Inside the 60 s cooldown: same 202, nothing changes.
        let second = post(
            &request,
            "/api/v1/auth/forgot-password",
            json!({"email": "forgot@example.com"}),
        )
        .await;
        assert_eq!(second, first);
        assert_eq!(reload(&ctx, user.id).await.password_reset_generation, 1);

        // After the cooldown a new generation is accepted.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET reset_requested_at = now() - interval '61 seconds' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        post(
            &request,
            "/api/v1/auth/forgot-password",
            json!({"email": "forgot@example.com"}),
        )
        .await;
        assert_eq!(reload(&ctx, user.id).await.password_reset_generation, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn forgot_password_ignores_suspended_accounts() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "banned@example.com", TEST_PASSWORD, true).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        let result = post(
            &request,
            "/api/v1/auth/forgot-password",
            json!({"email": "banned@example.com"}),
        )
        .await;
        assert_eq!(result.0, 202);
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.password_reset_generation, 0);
        assert!(after.reset_requested_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn resend_verification_bumps_generation_clears_token_and_honours_cooldown() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "resend@example.com", TEST_PASSWORD, false).await;
        let planted = tokens::hash(&plant_verification_token(&ctx, &user, 1).await);

        let path = "/api/v1/auth/resend-verification";
        post(&request, path, json!({"email": "resend@example.com"})).await;
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.email_verification_generation, 1);
        assert_eq!(
            after.email_verification_purpose.as_deref(),
            Some("account_verification")
        );
        // The request revoked the planted link; the inline worker then issued a new token.
        assert_ne!(after.email_verification_token.as_deref(), Some(planted.as_str()));
        assert!(after.email_verification_requested_at.is_some());

        post(&request, path, json!({"email": "resend@example.com"})).await;
        assert_eq!(
            reload(&ctx, user.id).await.email_verification_generation,
            1,
            "cooldown: no new generation"
        );

        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET email_verification_requested_at = now() - interval '61 seconds' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        post(&request, path, json!({"email": "resend@example.com"})).await;
        assert_eq!(reload(&ctx, user.id).await.email_verification_generation, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn resend_verification_is_a_no_op_for_verified_users() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "done@example.com", TEST_PASSWORD, true).await;
        post(
            &request,
            "/api/v1/auth/resend-verification",
            json!({"email": "done@example.com"}),
        )
        .await;
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.email_verification_generation, 0);
        assert!(after.email_verification_requested_at.is_none());
    })
    .await;
}

// ---- #4 login, TC-AUTH-01, TC-AUTH-02 -------------------------------------------------------

/// TC-AUTH-01: correct password but unverified email.
#[tokio::test]
#[serial]
async fn tc_auth_01_login_with_unverified_email_is_403() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "new@example.com", TEST_PASSWORD, false).await;
        let result = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "new@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_error(&result, 403, "email_not_verified");

        // A wrong password on the same account stays a 401: it must not reveal the status.
        let wrong = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "new@example.com", "password": "definitely the wrong one"}),
        )
        .await;
        assert_error(&wrong, 401, "invalid_credentials");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn login_returns_csrf_cookie_and_public_user_view() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "ok@example.com", TEST_PASSWORD, true).await;
        let result = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": " OK@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_eq!(result.0, 200, "{}", result.1);
        let body = json_body(&result.1);
        assert!(body.get("access_token").is_none());
        assert!(body.get("refresh_token").is_none());
        assert!(body["csrf_token"]
            .as_str()
            .is_some_and(|s| s.starts_with("a.")));
        assert_eq!(body["expires_in"], 86400);
        let view = body["user"].as_object().unwrap();
        assert_eq!(view["id"], user.pid.to_string());
        assert_eq!(view["email"], "ok@example.com");
        assert_eq!(view["role"], "user");
        assert_eq!(view["status"], "active");
        assert_eq!(view["email_verified"], true);
        assert_eq!(view["avatar_version"], "0");
        assert!(view["avatar"].is_null());
        assert_eq!(view["verification"]["status"], "verified");
        assert_eq!(view["verification"]["method"], "email_link");
        assert!(view["verification"]["verified_at"]
            .as_str()
            .unwrap()
            .ends_with('Z'));
        assert_eq!(view["email_ownership"]["status"], "proven");
        assert!(view["email_ownership"]["verified_at"]
            .as_str()
            .unwrap()
            .ends_with('Z'));
        let created = view["created_at"].as_str().unwrap();
        assert!(created.ends_with('Z') && created.len() == 20, "{created}");
        let mut keys: Vec<&str> = view.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "avatar",
                "avatar_version",
                "created_at",
                "default_speaker_bio",
                "email",
                "email_ownership",
                "email_verified",
                "github_url",
                "headline",
                "id",
                "linkedin_url",
                "mfa_enabled",
                "mfa_enabled_at",
                "name",
                "pending_email_change",
                "profile",
                "role",
                "status",
                "verification",
                "website_url",
            ],
            "no password, api_key, numeric id or counters in the view"
        );
        assert!(reload(&ctx, user.id).await.last_login_at.is_some());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn login_failures_are_indistinguishable() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "known@example.com", TEST_PASSWORD, true).await;
        let wrong_password = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "known@example.com", "password": "not the right password"}),
        )
        .await;
        let unknown_email = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "ghost@example.com", "password": "not the right password"}),
        )
        .await;
        assert_error(&wrong_password, 401, "invalid_credentials");
        assert_eq!(wrong_password, unknown_email);
    })
    .await;
}

/// TC-AUTH-02: five wrong passwords lock the account for 15 minutes.
#[tokio::test]
#[serial]
async fn tc_auth_02_five_failures_lock_the_account() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "lock@example.com", TEST_PASSWORD, true).await;
        let bad = json!({"email": "lock@example.com", "password": "wrong password here"});
        let good = json!({"email": "lock@example.com", "password": TEST_PASSWORD});

        for attempt in 1..=4 {
            let result = post(&request, "/api/v1/auth/login", bad.clone()).await;
            assert_error(&result, 401, "invalid_credentials");
            assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, attempt);
        }
        let fifth = post(&request, "/api/v1/auth/login", bad).await;
        assert_error(&fifth, 401, "invalid_credentials");
        let locked = reload(&ctx, user.id).await;
        assert_eq!(
            locked.failed_login_attempts, 0,
            "counter resets when the lock engages"
        );
        let until = locked.locked_until.expect("locked_until set");
        let remaining = until.signed_duration_since(Utc::now());
        assert!(
            remaining > chrono::Duration::minutes(14) && remaining <= chrono::Duration::minutes(15),
            "lock lasts about 15 minutes, got {remaining}"
        );

        // The correct password is refused while locked, with the same error.
        let while_locked = post(&request, "/api/v1/auth/login", good.clone()).await;
        assert_error(&while_locked, 401, "invalid_credentials");

        // Once locked_until is in the past, login works and clears the state.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET locked_until = now() - interval '1 minute' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        let after = post(&request, "/api/v1/auth/login", good).await;
        assert_eq!(after.0, 200, "{}", after.1);
        let cleared = reload(&ctx, user.id).await;
        assert!(cleared.locked_until.is_none());
        assert_eq!(cleared.failed_login_attempts, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn successful_login_resets_the_failure_counter() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "reset-counter@example.com", TEST_PASSWORD, true).await;
        for _ in 0..3 {
            post(
                &request,
                "/api/v1/auth/login",
                json!({"email": "reset-counter@example.com", "password": "wrong password here"}),
            )
            .await;
        }
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 3);
        login(&request, "reset-counter@example.com", TEST_PASSWORD).await;
        assert_eq!(reload(&ctx, user.id).await.failed_login_attempts, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn login_of_a_suspended_user_is_403() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "suspended@example.com", TEST_PASSWORD, true).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        let result = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "suspended@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_error(&result, 403, "account_suspended");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn login_validation_rejects_missing_and_oversized_fields() {
    request::<App, _, _>(|request, _ctx| async move {
        let missing = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "a@example.com"}),
        )
        .await;
        assert_error(&missing, 400, "invalid_request");
        let empty = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "a@example.com", "password": ""}),
        )
        .await;
        assert_error(&empty, 400, "validation_failed");
        let huge = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "a@example.com", "password": "x".repeat(129)}),
        )
        .await;
        assert_error(&huge, 400, "validation_failed");
    })
    .await;
}

// ---- #6 reset-password, TC-AUTH-03 --------------------------------------------------------

/// TC-AUTH-03: a token issued before a password reset stops working.
#[tokio::test]
#[serial]
async fn tc_auth_03_old_token_is_revoked_by_password_reset() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "victim@example.com", TEST_PASSWORD, true).await;
        let old_token = login(&request, "victim@example.com", TEST_PASSWORD).await;
        let me = request.get("/api/v1/me").with_session(&old_token).await;
        assert_eq!(me.status_code(), 200);

        let raw = plant_reset_token(&ctx, &user, 5).await;
        let new_password = "a brand new passphrase";
        let result = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": raw, "password": new_password}),
        )
        .await;
        assert_eq!(result.0, 200, "{}", result.1);
        assert_eq!(json_body(&result.1)["message"], "password_reset");

        let me = request.get("/api/v1/me").with_session(&old_token).await;
        assert_eq!(me.status_code(), 401);
        assert_eq!(json_body(&me.text())["error"], "unauthorized");

        login(&request, "victim@example.com", new_password).await;
        let old_password = post(
            &request,
            "/api/v1/auth/login",
            json!({"email": "victim@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_error(&old_password, 401, "invalid_credentials");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reset_password_updates_counters_clears_state_and_is_single_use() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "state@example.com", TEST_PASSWORD, true).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET failed_login_attempts = 3, locked_until = now() + interval '10 minutes' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        let raw = plant_reset_token(&ctx, &user, 10).await;

        let result = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": raw, "password": "another long passphrase"}),
        )
        .await;
        assert_eq!(result.0, 200, "{}", result.1);

        let after = reload(&ctx, user.id).await;
        assert_eq!(after.token_version, user.token_version + 1);
        assert_eq!(after.password_reset_generation, user.password_reset_generation + 1);
        assert!(after.reset_token.is_none() && after.reset_sent_at.is_none());
        assert_eq!(after.failed_login_attempts, 0);
        assert!(after.locked_until.is_none());
        assert_eq!(after.email_verified_at, user.email_verified_at);
        assert_eq!(after.account_verification_method, user.account_verification_method);
        assert_eq!(after.email_ownership_verified_at, user.email_ownership_verified_at);
        assert!(after.updated_at > user.updated_at);

        let again = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": raw, "password": "yet another long passphrase"}),
        )
        .await;
        assert_error(&again, 400, "invalid_token");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reset_password_rejects_expired_unknown_and_weak_requests() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "expired@example.com", TEST_PASSWORD, true).await;
        let expired = plant_reset_token(&ctx, &user, 31).await;
        let result = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": expired, "password": "a long enough passphrase"}),
        )
        .await;
        assert_error(&result, 400, "invalid_token");

        let unknown = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": "nope", "password": "a long enough passphrase"}),
        )
        .await;
        assert_error(&unknown, 400, "invalid_token");

        let fresh = plant_reset_token(&ctx, &user, 1).await;
        let weak = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": fresh, "password": "short"}),
        )
        .await;
        assert_error(&weak, 400, "validation_failed");
        // A rejected request must not burn the token.
        let ok = post(
            &request,
            "/api/v1/auth/reset-password",
            json!({"token": fresh, "password": "a long enough passphrase"}),
        )
        .await;
        assert_eq!(ok.0, 200);
    })
    .await;
}

// ---- #7 logout-all -----------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn logout_all_revokes_every_token() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "everywhere@example.com", TEST_PASSWORD, true).await;
        let first = login(&request, "everywhere@example.com", TEST_PASSWORD).await;
        let second = login(&request, "everywhere@example.com", TEST_PASSWORD).await;

        let response = request
            .post("/api/v1/auth/logout-all")
            .with_session(&first)
            .await;
        assert_eq!(response.status_code(), 204);
        assert!(response.text().is_empty());
        assert_eq!(
            reload(&ctx, user.id).await.token_version,
            user.token_version + 1
        );

        for session in [&first, &second] {
            let me = request.get("/api/v1/me").with_session(session).await;
            assert_eq!(me.status_code(), 401);
        }
        let fresh = login(&request, "everywhere@example.com", TEST_PASSWORD).await;
        let me = request.get("/api/v1/me").with_session(&fresh).await;
        assert_eq!(me.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn logout_all_requires_authentication() {
    request::<App, _, _>(|request, _ctx| async move {
        let guest = crate::support::fetch_guest_csrf(&request).await;
        let response = request
            .post("/api/v1/auth/logout-all")
            .with_guest_csrf(&guest)
            .await;
        assert_eq!(response.status_code(), 401);
        assert_eq!(json_body(&response.text())["error"], "unauthorized");
    })
    .await;
}

// ---- starter routes are gone ----------------------------------------------------------------

#[tokio::test]
#[serial]
async fn starter_and_magic_link_routes_are_removed() {
    request::<App, _, _>(|request, _ctx| async move {
        let guest = crate::support::fetch_guest_csrf(&request).await;
        for (method, path) in [
            ("POST", "/api/auth/register"),
            ("POST", "/api/auth/login"),
            ("GET", "/api/auth/current"),
            ("GET", "/api/auth/verify/sometoken"),
            ("POST", "/api/auth/magic-link"),
            ("GET", "/api/auth/magic-link/sometoken"),
            ("POST", "/api/v1/auth/magic-link"),
            ("GET", "/api/v1/auth/magic-link/sometoken"),
            ("POST", "/api/auth/resend-verification-mail"),
        ] {
            let response = if method == "GET" {
                request.get(path).await
            } else {
                request
                    .post(path)
                    .with_guest_csrf(&guest)
                    .json(&json!({}))
                    .await
            };
            assert_eq!(response.status_code(), 404, "{method} {path}");
        }
    })
    .await;
}

// ---- 401 shapes ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn invalid_tokens_get_the_error_detail_shape() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "shape@example.com", TEST_PASSWORD, true).await;

        let missing = request.get("/api/v1/me").await;
        assert_eq!(missing.status_code(), 401);
        let body = json_body(&missing.text());
        assert_eq!(body["error"], "unauthorized");
        assert!(body["description"].is_string());

        let garbage = request
            .get("/api/v1/me")
            .authorization_bearer("not.a.jwt")
            .await;
        assert_eq!(garbage.status_code(), 401);
        assert_eq!(json_body(&garbage.text())["error"], "unauthorized");

        // Unknown / tampered session cookie is not accepted.
        let bad_cookie = request
            .get("/api/v1/me")
            .add_header("cookie", "eh_session=not-a-valid-opaque-secret")
            .await;
        assert_eq!(bad_cookie.status_code(), 401);
        assert_eq!(json_body(&bad_cookie.text())["error"], "unauthorized");

        // Valid DB session cookie works; once revoked directly it is 401.
        let direct_sess = create_session_for_user(&ctx, &user).await;
        let ok = request.get("/api/v1/me").with_session(&direct_sess).await;
        assert_eq!(ok.status_code(), 200);
        event_platform::models::user_sessions::revoke_all_for_user(&ctx.db, user.id, "test")
            .await
            .unwrap();
        let after = request.get("/api/v1/me").with_session(&direct_sess).await;
        assert_eq!(after.status_code(), 401);
    })
    .await;
}

// ---- v1.5 purpose isolation & fail-closed password reset --------------------------------

#[tokio::test]
#[serial]
async fn verify_email_rejects_email_ownership_challenge_tokens() {
    request::<App, _, _>(|request, ctx| async move {
        let manual =
            create_manual_verified_user(&ctx, "manual-no-api02@example.com", TEST_PASSWORD).await;
        let ownership_tok = plant_ownership_token(&ctx, &manual, 0).await;

        let res = post(
            &request,
            "/api/v1/auth/verify-email",
            json!({"token": ownership_tok}),
        )
        .await;
        assert_error(&res, 400, "invalid_token");

        let after = reload(&ctx, manual.id).await;
        assert!(after.email_ownership_verified_at.is_none());
        assert_eq!(
            after.account_verification_method.as_deref(),
            Some("admin_manual")
        );
        assert!(after.email_verification_token.is_some());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn forgot_and_reset_password_require_proven_email_ownership() {
    use event_platform::workers::auth_email::AuthEmailKind;

    request::<App, _, _>(|request, ctx| async move {
        let unverified = create_user(&ctx, "unv-reset@example.com", TEST_PASSWORD, false).await;
        let manual =
            create_manual_verified_user(&ctx, "man-reset@example.com", TEST_PASSWORD).await;
        let legacy =
            create_legacy_verified_user(&ctx, "leg-reset@example.com", TEST_PASSWORD).await;
        let suspended = create_user(&ctx, "sus-reset@example.com", TEST_PASSWORD, true).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = {}",
                suspended.id
            ))
            .await
            .unwrap();

        for target in [&unverified, &manual, &legacy, &suspended] {
            request_was_accepted_seconds_ago(&ctx, target.id, AuthEmailKind::PasswordReset, 3600)
                .await;
            let gen_before = reload(&ctx, target.id).await.password_reset_generation;

            let forgot = post(
                &request,
                "/api/v1/auth/forgot-password",
                json!({"email": target.email}),
            )
            .await;
            assert_eq!(forgot.0, 202, "{}", forgot.1);

            let after_forgot = reload(&ctx, target.id).await;
            assert_eq!(
                after_forgot.password_reset_generation, gen_before,
                "ineligible user {} must not mint or rotate reset generation",
                target.email
            );
            assert!(after_forgot.reset_token.is_none());

            // Even if a reset token existed in DB (e.g., race/pre-cutover), redeem must fail closed.
            let planted = plant_reset_token(&ctx, target, 1).await;
            let reset = post(
                &request,
                "/api/v1/auth/reset-password",
                json!({"token": planted, "password": "brand new passphrase 99"}),
            )
            .await;
            assert_error(&reset, 400, "invalid_token");

            let after_reset = reload(&ctx, target.id).await;
            assert_eq!(after_reset.password, target.password);
            assert_eq!(after_reset.email_verified_at, target.email_verified_at);
            assert_eq!(
                after_reset.email_ownership_verified_at,
                target.email_ownership_verified_at
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn resend_verification_sets_purpose_and_is_noop_for_manual_and_legacy_accounts() {
    use event_platform::{services::identity, workers::auth_email::AuthEmailKind};

    request::<App, _, _>(|request, ctx| async move {
        let manual =
            create_manual_verified_user(&ctx, "manual-resend@example.com", TEST_PASSWORD).await;
        let legacy =
            create_legacy_verified_user(&ctx, "legacy-resend@example.com", TEST_PASSWORD).await;

        for target in [&manual, &legacy] {
            request_was_accepted_seconds_ago(&ctx, target.id, AuthEmailKind::Verification, 3600)
                .await;
            let res = post(
                &request,
                "/api/v1/auth/resend-verification",
                json!({"email": target.email}),
            )
            .await;
            assert_eq!(res.0, 202, "{}", res.1);

            let after = reload(&ctx, target.id).await;
            assert_eq!(
                after.email_verification_generation,
                target.email_verification_generation
            );
            assert!(after.email_verification_token.is_none());
            assert!(after.email_verification_purpose.is_none());
        }

        // `grant_admin` (`create_admin` task) must keep method=NULL and ownership=NULL.
        let unv_admin =
            create_user(&ctx, "bootstrap-admin@example.com", TEST_PASSWORD, false).await;
        let promoted = identity::grant_admin(&ctx, "bootstrap-admin@example.com")
            .await
            .unwrap();
        assert_eq!(promoted.role, "admin");
        assert!(promoted.account_verification_method.is_none());
        assert!(promoted.email_ownership_verified_at.is_none());
        assert_eq!(promoted.email_verified_at, unv_admin.email_verified_at);
    })
    .await;
}
