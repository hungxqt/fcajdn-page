//! JWT lifetime, signature and revocation, account status checks and the extractor family
//! (design 7.3, 7.4, 7.11). Token-version revocation by reset / change-password / logout-all and
//! the missing or mistyped `tv` claim are covered next to their endpoints in `auth.rs` / `me.rs`.

use std::time::Duration;

use axum::{routing::get, Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use event_platform::{
    app::App,
    extractors::current_user::{CurrentUser, OptionalUser, RequireAdmin},
    models::_entities::users,
    services::{begin_locking_tx, identity},
};
use loco_rs::{app::AppContext, auth::jwt::JWT, testing::prelude::*, TestServer};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait, IntoActiveModel};
use serde_json::{json, Map, Value};
use serial_test::serial;

use crate::support::{create_user, login, plant_reset_token, reload, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn secret(ctx: &AppContext) -> String {
    ctx.config.get_jwt_config().unwrap().secret.clone()
}

fn claims_tv(tv: i32) -> Map<String, Value> {
    let mut claims = Map::new();
    claims.insert("tv".to_string(), json!(tv));
    claims
}

/// Payload of a compact JWT, decoded without verifying anything.
fn payload_of(token: &str) -> Value {
    let part = token.split('.').nth(1).expect("payload part");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).expect("base64url")).expect("json")
}

async fn assert_unauthorized(request: &TestServer, token: &str) {
    let response = request.get("/api/v1/me").authorization_bearer(token).await;
    assert_eq!(response.status_code(), 401, "{}", response.text());
    let body = json_body(&response.text());
    assert_eq!(body["error"], "unauthorized");
    assert!(body["description"].is_string());
}

// ---- lifetime ----------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn login_token_lives_24_hours_and_carries_pid_exp_and_tv() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "ttl@example.test", TEST_PASSWORD, true).await;
        let response = request
            .post("/api/v1/auth/login")
            .json(&json!({"email": "ttl@example.test", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(response.status_code(), 200);
        let body = json_body(&response.text());
        assert_eq!(body["token_type"], "Bearer");
        assert_eq!(body["expires_in"], 86_400);

        let payload = payload_of(body["access_token"].as_str().unwrap());
        assert_eq!(payload["pid"], user.pid.to_string());
        assert_eq!(payload["tv"], user.token_version);
        let exp = payload["exp"].as_i64().unwrap();
        let expected = Utc::now().timestamp() + 86_400;
        assert!((exp - expected).abs() <= 5, "exp {exp} vs {expected}");
        // No role, email or status inside the token (design 7.3).
        for key in ["role", "email", "status", "name"] {
            assert!(payload.get(key).is_none(), "{key} must not be a claim");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn expired_token_is_401_with_the_loco_body() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "expired@example.test", TEST_PASSWORD, true).await;
        let short = JWT::new(&secret(&ctx))
            .generate_token(1, user.pid.to_string(), claims_tv(user.token_version))
            .unwrap();
        // Valid while fresh ...
        let fresh = request.get("/api/v1/me").authorization_bearer(&short).await;
        assert_eq!(fresh.status_code(), 200, "{}", fresh.text());
        // ... and rejected once `exp` has passed.
        tokio::time::sleep(Duration::from_millis(2100)).await;
        assert_unauthorized(&request, &short).await;
    })
    .await;
}

// ---- signature ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn wrong_signature_tampered_payload_and_alg_none_are_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "forged@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "victim@example.test", TEST_PASSWORD, true).await;

        let foreign_key = JWT::new(
            &URL_SAFE_NO_PAD.encode("another-secret-that-the-server-does-not-use-0123456789"),
        )
        .generate_token(3600, user.pid.to_string(), claims_tv(user.token_version))
        .unwrap();
        assert_unauthorized(&request, &foreign_key).await;

        // Swap the pid in a genuine token without re-signing.
        let genuine = JWT::new(&secret(&ctx))
            .generate_token(3600, user.pid.to_string(), claims_tv(user.token_version))
            .unwrap();
        let mut parts: Vec<String> = genuine.split('.').map(str::to_string).collect();
        let mut payload = payload_of(&genuine);
        payload["pid"] = json!(other.pid.to_string());
        parts[1] = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        assert_unauthorized(&request, &parts.join(".")).await;

        // `alg: none` with an empty signature.
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&json!({
                "pid": user.pid.to_string(),
                "exp": Utc::now().timestamp() + 3600,
                "tv": user.token_version
            }))
            .unwrap(),
        );
        assert_unauthorized(&request, &format!("{header}.{payload}.")).await;

        // The genuine token still works, so the failures above are not an artefact.
        let ok = request
            .get("/api/v1/me")
            .authorization_bearer(&genuine)
            .await;
        assert_eq!(ok.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn token_of_a_deleted_user_is_401() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "gone@example.test", TEST_PASSWORD, true).await;
        let token = login(&request, "gone@example.test", TEST_PASSWORD).await;
        users::Entity::delete_by_id(user.id)
            .exec(&ctx.db)
            .await
            .unwrap();
        assert_unauthorized(&request, &token).await;
    })
    .await;
}

// ---- account status ----------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn suspending_through_the_service_revokes_sessions_and_reset_requests() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "suspend@example.test", TEST_PASSWORD, true).await;
        let token = login(&request, "suspend@example.test", TEST_PASSWORD).await;

        // A pending reset request with an issued token.
        let args = identity::request_password_reset_in_tx(&ctx, "suspend@example.test")
            .await
            .unwrap()
            .expect("request accepted");
        let reset_raw = plant_reset_token(&ctx, &user, 1).await;
        let before = reload(&ctx, user.id).await;
        assert_eq!(args.generation, before.password_reset_generation);
        assert!(before.reset_token.is_some());

        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        identity::suspend_in_tx(&tx, user.id, None, "abuse")
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let after = reload(&ctx, user.id).await;
        assert_eq!(after.status, "suspended");
        assert_eq!(after.status_reason.as_deref(), Some("abuse"));
        assert!(after.status_changed_at.is_some());
        assert_eq!(after.token_version, before.token_version + 1);
        assert_eq!(
            after.password_reset_generation,
            before.password_reset_generation + 1
        );
        assert!(after.reset_token.is_none());
        assert!(after.reset_sent_at.is_none());

        // Old session: revoked (401, not 403, because `tv` is checked first).
        assert_unauthorized(&request, &token).await;
        // The reset link no longer works.
        let reset = request
            .post("/api/v1/auth/reset-password")
            .json(&json!({"token": reset_raw, "password": "a brand new passphrase"}))
            .await;
        assert_eq!(reset.status_code(), 400);
        assert_eq!(json_body(&reset.text())["error"], "invalid_token");
        // Login is refused with the dedicated code.
        let login_response = request
            .post("/api/v1/auth/login")
            .json(&json!({"email": "suspend@example.test", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(login_response.status_code(), 403);
        assert_eq!(
            json_body(&login_response.text())["error"],
            "account_suspended"
        );

        // After reactivation the old token stays dead; a new login works.
        let mut am = reload(&ctx, user.id).await.into_active_model();
        am.status = Set("active".to_string());
        am.status_reason = Set(None);
        am.update(&ctx.db).await.unwrap();
        assert_unauthorized(&request, &token).await;
        let fresh = login(&request, "suspend@example.test", TEST_PASSWORD).await;
        let me = request.get("/api/v1/me").authorization_bearer(&fresh).await;
        assert_eq!(me.status_code(), 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspension_set_directly_blocks_a_still_valid_token_with_403() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "direct@example.test", TEST_PASSWORD, true).await;
        let token = login(&request, "direct@example.test", TEST_PASSWORD).await;
        let mut am = reload(&ctx, user.id).await.into_active_model();
        am.status = Set("suspended".to_string());
        am.status_reason = Set(Some("manual".to_string()));
        am.update(&ctx.db).await.unwrap();

        let response = request.get("/api/v1/me").authorization_bearer(&token).await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(json_body(&response.text())["error"], "account_suspended");
    })
    .await;
}

// ---- OptionalUser, RequireAdmin, CurrentUser on a test-only router -------------------------

fn extractor_router(ctx: &AppContext) -> TestServer {
    async fn viewer(OptionalUser(viewer): OptionalUser) -> Json<Value> {
        Json(match viewer {
            None => json!({"guest": true}),
            Some(c) => json!({"guest": false, "pid": c.actor.pid, "role": c.actor.role.as_str()}),
        })
    }
    async fn admin(RequireAdmin(c): RequireAdmin) -> Json<Value> {
        Json(json!({"pid": c.actor.pid, "is_admin": c.actor.is_admin()}))
    }
    async fn member(c: CurrentUser) -> Json<Value> {
        Json(json!({"pid": c.actor.pid, "status": c.actor.status.as_str()}))
    }
    let router = Router::new()
        .route("/viewer", get(viewer))
        .route("/admin", get(admin))
        .route("/member", get(member))
        .with_state(ctx.clone());
    TestServer::new(router).unwrap()
}

fn token_for(ctx: &AppContext, user: &users::Model) -> String {
    let cfg = ctx.config.get_jwt_config().unwrap();
    user.generate_jwt(&cfg.secret, cfg.expiration).unwrap()
}

#[tokio::test]
#[serial]
async fn optional_user_is_a_guest_without_a_header_and_never_downgrades_a_bad_one() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let user = create_user(&ctx, "viewer@example.test", TEST_PASSWORD, true).await;

    let guest = server.get("/viewer").await;
    assert_eq!(guest.status_code(), 200);
    assert_eq!(json_body(&guest.text()), json!({"guest": true}));

    let member = server
        .get("/viewer")
        .authorization_bearer(token_for(&ctx, &user))
        .await;
    assert_eq!(member.status_code(), 200);
    let body = json_body(&member.text());
    assert_eq!(body["guest"], false);
    assert_eq!(body["pid"], user.pid.to_string());
    assert_eq!(body["role"], "user");

    // A header that does not validate is an error, not a guest.
    for bad in ["garbage", "a.b.c"] {
        let response = server.get("/viewer").authorization_bearer(bad).await;
        assert_eq!(response.status_code(), 401, "{bad}");
        assert_eq!(json_body(&response.text())["error"], "unauthorized");
    }
    let not_bearer = server
        .get("/viewer")
        .add_header("authorization", "Basic dXNlcjpwdw==")
        .await;
    assert_eq!(not_bearer.status_code(), 401);

    // Revoked token: also 401 (no downgrade to guest).
    let token = token_for(&ctx, &user);
    let mut am = reload(&ctx, user.id).await.into_active_model();
    am.token_version = Set(user.token_version + 1);
    am.update(&ctx.db).await.unwrap();
    let revoked = server.get("/viewer").authorization_bearer(token).await;
    assert_eq!(revoked.status_code(), 401);

    // Suspended: 403 account_suspended, also not a guest.
    let user = reload(&ctx, user.id).await;
    let token = token_for(&ctx, &user);
    let mut am = user.into_active_model();
    am.status = Set("suspended".to_string());
    am.status_reason = Set(Some("test".to_string()));
    am.update(&ctx.db).await.unwrap();
    let suspended = server.get("/viewer").authorization_bearer(token).await;
    assert_eq!(suspended.status_code(), 403);
    assert_eq!(json_body(&suspended.text())["error"], "account_suspended");
}

#[tokio::test]
#[serial]
async fn require_admin_allows_admins_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let plain = create_user(&ctx, "plain@example.test", TEST_PASSWORD, true).await;
    let admin = create_user(&ctx, "admin@example.test", TEST_PASSWORD, true).await;
    let mut am = admin.into_active_model();
    am.role = Set("admin".to_string());
    let admin = am.update(&ctx.db).await.unwrap();
    let mut am = create_user(&ctx, "speaker@example.test", TEST_PASSWORD, true)
        .await
        .into_active_model();
    am.role = Set("speaker".to_string());
    let speaker = am.update(&ctx.db).await.unwrap();

    let anonymous = server.get("/admin").await;
    assert_eq!(anonymous.status_code(), 401);
    assert_eq!(json_body(&anonymous.text())["error"], "unauthorized");

    for user in [&plain, &speaker] {
        let response = server
            .get("/admin")
            .authorization_bearer(token_for(&ctx, user))
            .await;
        assert_eq!(response.status_code(), 403, "{}", user.role);
        let body = json_body(&response.text());
        assert_eq!(body["error"], "forbidden");
        assert!(body["description"].is_string());
    }

    let ok = server
        .get("/admin")
        .authorization_bearer(token_for(&ctx, &admin))
        .await;
    assert_eq!(ok.status_code(), 200);
    assert_eq!(json_body(&ok.text())["is_admin"], true);

    // Revoking the admin's session removes access even though the role is unchanged.
    let token = token_for(&ctx, &admin);
    let mut am = admin.into_active_model();
    am.token_version = Set(1);
    am.update(&ctx.db).await.unwrap();
    let revoked = server.get("/admin").authorization_bearer(token).await;
    assert_eq!(revoked.status_code(), 401);
}

#[tokio::test]
#[serial]
async fn current_user_builds_the_actor_from_the_stored_role_and_status() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context;
    let server = extractor_router(&ctx);
    let user = create_user(&ctx, "actor@example.test", TEST_PASSWORD, true).await;
    let response = server
        .get("/member")
        .authorization_bearer(token_for(&ctx, &user))
        .await;
    assert_eq!(response.status_code(), 200);
    let body = json_body(&response.text());
    assert_eq!(body["pid"], user.pid.to_string());
    assert_eq!(body["status"], "active");
}
