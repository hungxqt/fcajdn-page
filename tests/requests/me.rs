//! Endpoints #8 to #10 (design 8.4).

use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_user, login, plant_reset_token, reload, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn me(request: &TestServer, token: &str) -> (u16, Value) {
    let response = request.get("/api/v1/me").authorization_bearer(token).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

#[tokio::test]
#[serial]
async fn get_me_returns_the_public_view() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "me@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "me@example.com", TEST_PASSWORD).await;
        let (status, body) = me(&request, &token).await;
        assert_eq!(status, 200);
        assert_eq!(body["id"], user.pid.to_string());
        assert_eq!(body["email"], "me@example.com");
        assert_eq!(body["name"], "Test User");
        assert_eq!(body["role"], "user");
        assert_eq!(body["status"], "active");
        assert_eq!(body["email_verified"], true);
        assert!(body["created_at"].as_str().unwrap().ends_with('Z'));
        for secret in ["password", "api_key", "token_version", "locked_until"] {
            assert!(body.get(secret).is_none(), "{secret} leaked: {body}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn get_me_of_a_suspended_user_is_403_even_with_a_current_token() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "frozen@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "frozen@example.com", TEST_PASSWORD).await;
        // Suspended by SQL without bumping token_version: the status check alone must stop it.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET status = 'suspended', status_reason = 'abuse' WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();
        let (status, body) = me(&request, &token).await;
        assert_eq!(status, 403);
        assert_eq!(body["error"], "account_suspended");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_me_updates_and_trims_the_name() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "rename@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "rename@example.com", TEST_PASSWORD).await;

        let response = request
            .patch("/api/v1/me")
            .authorization_bearer(&token)
            .json(&json!({"name": "  Trần Minh  "}))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(json_body(&response.text())["name"], "Trần Minh");
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.name, "Trần Minh");
        assert!(after.updated_at > user.updated_at);

        // No name: unchanged.
        let response = request
            .patch("/api/v1/me")
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(json_body(&response.text())["name"], "Trần Minh");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_me_rejects_invalid_names_and_anonymous_callers() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "badname@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "badname@example.com", TEST_PASSWORD).await;

        for name in ["x", "   ", &"n".repeat(101)] {
            let response = request
                .patch("/api/v1/me")
                .authorization_bearer(&token)
                .json(&json!({"name": name}))
                .await;
            assert_eq!(response.status_code(), 400, "name {name:?}");
            let body = json_body(&response.text());
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["name"][0]["code"], "length");
        }

        let response = request
            .patch("/api/v1/me")
            .json(&json!({"name": "Valid"}))
            .await;
        assert_eq!(response.status_code(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn change_password_returns_a_new_session_and_revokes_the_old_one() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "change@example.com", TEST_PASSWORD, true).await;
        let old_token = login(&request, "change@example.com", TEST_PASSWORD).await;
        plant_reset_token(&ctx, &user, 1).await;
        let new_password = "the new long passphrase";

        let response = request
            .post("/api/v1/me/password")
            .authorization_bearer(&old_token)
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": new_password}))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["token_type"], "Bearer");
        assert_eq!(body["user"]["email"], "change@example.com");
        let new_token = body["access_token"].as_str().unwrap().to_string();

        let after = reload(&ctx, user.id).await;
        assert_eq!(after.token_version, user.token_version + 1);
        assert_eq!(
            after.password_reset_generation,
            user.password_reset_generation + 1
        );
        assert!(after.reset_token.is_none() && after.reset_sent_at.is_none());

        assert_eq!(
            me(&request, &old_token).await.0,
            401,
            "other sessions are revoked"
        );
        assert_eq!(
            me(&request, &new_token).await.0,
            200,
            "the current session continues"
        );

        login(&request, "change@example.com", new_password).await;
        let old_password = request
            .post("/api/v1/auth/login")
            .json(&json!({"email": "change@example.com", "password": TEST_PASSWORD}))
            .await;
        assert_eq!(old_password.status_code(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn change_password_rejects_wrong_current_same_and_weak_passwords() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "guard@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "guard@example.com", TEST_PASSWORD).await;
        let send = |body: Value| {
            let request = &request;
            let token = token.clone();
            async move {
                request
                    .post("/api/v1/me/password")
                    .authorization_bearer(&token)
                    .json(&body)
                    .await
            }
        };

        let wrong = send(json!({"current_password": "not my password", "new_password": "a long new passphrase"})).await;
        assert_eq!(wrong.status_code(), 401);
        assert_eq!(json_body(&wrong.text())["error"], "invalid_credentials");

        let same = send(json!({"current_password": TEST_PASSWORD, "new_password": TEST_PASSWORD})).await;
        assert_eq!(same.status_code(), 400);
        let body = json_body(&same.text());
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["new_password"][0]["code"], "same_as_current");

        let weak = send(json!({"current_password": TEST_PASSWORD, "new_password": "short"})).await;
        assert_eq!(weak.status_code(), 400);
        assert_eq!(json_body(&weak.text())["error"], "validation_failed");

        // None of the rejected attempts revoked anything or changed the password.
        let after = reload(&ctx, user.id).await;
        assert_eq!(after.token_version, user.token_version);
        assert_eq!(after.password, user.password);
        assert_eq!(me(&request, &token).await.0, 200);

        let anonymous = request
            .post("/api/v1/me/password")
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": "a long new passphrase"}))
            .await;
        assert_eq!(anonymous.status_code(), 401);
    })
    .await;
}
