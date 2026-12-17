//! Endpoints #8 to #10 (design 8.4).

use event_platform::{app::App, models::_entities::user_avatars};
use loco_rs::{testing::prelude::*, TestServer};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ConnectionTrait};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_legacy_verified_user, create_manual_verified_user, create_user,
    create_user_without_profile, extract_session_from_login_response, fetch_guest_csrf, guest_post,
    login, plant_reset_token, reload, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn me(request: &TestServer, session: &TestSession) -> (u16, Value) {
    let response = request.get("/api/v1/me").with_session(session).await;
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
        assert_eq!(body["avatar_version"], "0");
        assert!(body["avatar"].is_null());
        assert_eq!(body["verification"]["status"], "verified");
        assert_eq!(body["verification"]["method"], "email_link");
        assert!(body["verification"]["verified_at"].as_str().is_some());
        assert_eq!(body["email_ownership"]["status"], "proven");
        assert!(body["email_ownership"]["verified_at"].as_str().is_some());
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
            .with_session(&token)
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
            .with_session(&token)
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
                .with_session(&token)
                .json(&json!({"name": name}))
                .await;
            assert_eq!(response.status_code(), 400, "name {name:?}");
            let body = json_body(&response.text());
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["name"][0]["code"], "length");
        }

        let guest = fetch_guest_csrf(&request).await;
        let response = request
            .patch("/api/v1/me")
            .with_guest_csrf(&guest)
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
            .with_session(&old_token)
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": new_password}))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert!(body.get("access_token").is_none());
        assert!(body["csrf_token"]
            .as_str()
            .is_some_and(|s| s.starts_with("a.")));
        assert_eq!(body["user"]["email"], "change@example.com");
        let new_token = extract_session_from_login_response(&response, "eh_session");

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
        let old_password = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({"email": "change@example.com", "password": TEST_PASSWORD}),
        )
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
                    .with_session(&token)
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

        let guest = fetch_guest_csrf(&request).await;
        let anonymous = request
            .post("/api/v1/me/password")
            .with_guest_csrf(&guest)
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": "a long new passphrase"}))
            .await;
        assert_eq!(anonymous.status_code(), 401);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn me_login_and_password_change_include_active_avatar_and_verification_badges() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "avatar-me@example.com", TEST_PASSWORD, true).await;
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET avatar_version = 3 WHERE id = {}",
                user.id
            ))
            .await
            .unwrap();

        let retired_pid = Uuid::new_v4();
        let now = chrono::Utc::now().fixed_offset();
        user_avatars::ActiveModel {
            pid: Set(retired_pid),
            user_id: Set(user.id),
            attempt_id: Set(Uuid::new_v4()),
            status: Set("retired".to_string()),
            retired_reason: Set(Some("abandoned".to_string())),
            base_version: Set(0),
            retired_at: Set(Some(now)),
            purge_after: Set(Some(now + chrono::Duration::hours(1))),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();

        let active_pid = Uuid::new_v4();
        user_avatars::ActiveModel {
            pid: Set(active_pid),
            user_id: Set(user.id),
            attempt_id: Set(Uuid::new_v4()),
            object_key: Set(Some(format!("avatars/{}/{}.webp", user.pid, active_pid))),
            content_type: Set(Some("image/webp".to_string())),
            size_bytes: Set(Some(1024)),
            width: Set(Some(256)),
            height: Set(Some(256)),
            sha256: Set(Some("0".repeat(64))),
            status: Set("active".to_string()),
            base_version: Set(2),
            upload_expires_at: Set(Some(now + chrono::Duration::minutes(5))),
            activated_at: Set(Some(now)),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();

        let login_res = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({"email": "avatar-me@example.com", "password": TEST_PASSWORD}),
        )
        .await;
        assert_eq!(login_res.status_code(), 200, "{}", login_res.text());
        let login_body = json_body(&login_res.text());
        let token = extract_session_from_login_response(&login_res, "eh_session");

        let expected_url = format!("/api/v1/users/{}/avatar/{}", user.pid, active_pid);
        let assert_avatar = |view: &Value| {
            assert_eq!(view["avatar_version"], "3");
            let av = view["avatar"].as_object().expect("active avatar");
            assert_eq!(av["id"], active_pid.to_string());
            assert_eq!(av["url"], expected_url);
            assert_eq!(av["content_type"], "image/webp");
            assert_eq!(av["width"], 256);
            assert_eq!(av["height"], 256);
            assert_eq!(av["size_bytes"], 1024);
            assert!(av["updated_at"].as_str().unwrap().ends_with('Z'));
            assert!(!av.contains_key("object_key"));
            assert!(!av.contains_key("sha256"));
        };
        assert_avatar(&login_body["user"]);

        let (me_status, me_body) = me(&request, &token).await;
        assert_eq!(me_status, 200);
        assert_avatar(&me_body);

        let patch_res = request
            .patch("/api/v1/me")
            .with_session(&token)
            .json(&json!({"name": "Updated Name"}))
            .await;
        assert_eq!(patch_res.status_code(), 200);
        assert_avatar(&json_body(&patch_res.text()));

        let pw_res = request
            .post("/api/v1/me/password")
            .with_session(&token)
            .json(&json!({"current_password": TEST_PASSWORD, "new_password": "new long passphrase 42"}))
            .await;
        assert_eq!(pw_res.status_code(), 200);
        assert_avatar(&json_body(&pw_res.text())["user"]);

        // Manual & legacy users show verified account gate + unproven ownership.
        let manual =
            create_manual_verified_user(&ctx, "manual-view@example.com", TEST_PASSWORD).await;
        let manual_token = login(&request, "manual-view@example.com", TEST_PASSWORD).await;
        let (_, manual_me) = me(&request, &manual_token).await;
        assert_eq!(manual_me["id"], manual.pid.to_string());
        assert_eq!(manual_me["email_verified"], true);
        assert_eq!(manual_me["verification"]["status"], "verified");
        assert_eq!(manual_me["verification"]["method"], "admin_manual");
        assert_eq!(manual_me["email_ownership"]["status"], "unproven");
        assert!(manual_me["email_ownership"]["verified_at"].is_null());

        let legacy =
            create_legacy_verified_user(&ctx, "legacy-view@example.com", TEST_PASSWORD).await;
        let legacy_token = login(&request, "legacy-view@example.com", TEST_PASSWORD).await;
        let (_, legacy_me) = me(&request, &legacy_token).await;
        assert_eq!(legacy_me["id"], legacy.pid.to_string());
        assert_eq!(legacy_me["verification"]["status"], "verified");
        assert!(legacy_me["verification"]["method"].is_null());
        assert_eq!(legacy_me["email_ownership"]["status"], "unproven");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_me_updates_clears_and_normalizes_speaker_profile_fields() {
    request::<App, _, _>(|request, ctx| async move {
        let user =
            create_user_without_profile(&ctx, "speaker-profile@example.com", TEST_PASSWORD, true)
                .await;
        let token = login(&request, "speaker-profile@example.com", TEST_PASSWORD).await;

        let (st, initial_me) = me(&request, &token).await;
        assert_eq!(st, 200);
        assert!(initial_me["headline"].is_null());
        assert!(initial_me["default_speaker_bio"].is_null());
        assert!(initial_me["github_url"].is_null());
        assert!(initial_me["linkedin_url"].is_null());
        assert!(initial_me["website_url"].is_null());

        let patched = request
            .patch("/api/v1/me")
            .with_session(&token)
            .json(&json!({
                "headline": "  Principal Engineer \n  ",
                "default_speaker_bio": " Line 1\r\nLine 2 ",
                "github_url": "HTTPS://github.com/rustacean",
                "linkedin_url": "  https://linkedin.com/in/rustacean  ",
                "website_url": "https://rustacean.dev"
            }))
            .await;
        assert_eq!(patched.status_code(), 200, "{}", patched.text());
        let body = json_body(&patched.text());
        assert_eq!(body["headline"], "Principal Engineer");
        assert_eq!(body["default_speaker_bio"], "Line 1\nLine 2");
        assert_eq!(body["github_url"], "https://github.com/rustacean");
        assert_eq!(
            body["linkedin_url"],
            "https://www.linkedin.com/in/rustacean"
        );
        assert_eq!(body["website_url"], "https://rustacean.dev");
        let saved_updated_at = {
            use sea_orm::EntityTrait;
            event_platform::models::_entities::users::Entity::find_by_id(user.id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .updated_at
        };

        // Empty `{}` patch is a true no-op (does not clear fields or bump updated_at).
        let noop = request
            .patch("/api/v1/me")
            .with_session(&token)
            .json(&json!({}))
            .await;
        assert_eq!(noop.status_code(), 200, "{}", noop.text());
        let noop_body = json_body(&noop.text());
        assert_eq!(noop_body["headline"], "Principal Engineer");
        assert_eq!(noop_body["github_url"], "https://github.com/rustacean");
        let after_noop_updated_at = {
            use sea_orm::EntityTrait;
            event_platform::models::_entities::users::Entity::find_by_id(user.id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .updated_at
        };
        assert_eq!(saved_updated_at, after_noop_updated_at);

        // Clearing via explicit null, empty string, and whitespace-only keeps untouched fields intact.
        let cleared = request
            .patch("/api/v1/me")
            .with_session(&token)
            .json(&json!({
                "headline": null,
                "github_url": "",
                "website_url": "   "
            }))
            .await;
        assert_eq!(cleared.status_code(), 200, "{}", cleared.text());
        let cleared_body = json_body(&cleared.text());
        assert!(cleared_body["headline"].is_null());
        assert!(cleared_body["github_url"].is_null());
        assert!(cleared_body["website_url"].is_null());
        assert_eq!(cleared_body["default_speaker_bio"], "Line 1\nLine 2");
        assert_eq!(
            cleared_body["linkedin_url"],
            "https://www.linkedin.com/in/rustacean"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_me_rejects_invalid_speaker_profile_urls_and_lengths() {
    request::<App, _, _>(|request, ctx| async move {
        let _user = create_user(&ctx, "invalid-profile@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "invalid-profile@example.com", TEST_PASSWORD).await;

        let cases = [
            (
                json!({ "github_url": "http://github.com/insecure" }),
                "github_url",
            ),
            (
                json!({ "linkedin_url": "javascript:alert(1)" }),
                "linkedin_url",
            ),
            (json!({ "website_url": "ftp://example.com" }), "website_url"),
            (
                json!({ "website_url": "https://not a valid url" }),
                "website_url",
            ),
            (json!({ "headline": "a".repeat(161) }), "headline"),
            (
                json!({ "default_speaker_bio": "b".repeat(2001) }),
                "default_speaker_bio",
            ),
            (
                json!({ "github_url": format!("https://github.com/{}", "c".repeat(500)) }),
                "github_url",
            ),
        ];

        for (payload, field) in cases {
            let res = request
                .patch("/api/v1/me")
                .with_session(&token)
                .json(&payload)
                .await;
            assert_eq!(res.status_code(), 400, "{payload}: {}", res.text());
            let body = json_body(&res.text());
            assert_eq!(body["error"], "validation_failed", "{body}");
            assert!(
                body["errors"][field].is_array(),
                "expected field error on {field}: {body}"
            );
        }

        // NUL byte rejected with 400.
        let nul = request
            .patch("/api/v1/me")
            .with_session(&token)
            .json(&json!({ "headline": "bad\u{0000}headline" }))
            .await;
        assert_eq!(nul.status_code(), 400, "{}", nul.text());
    })
    .await;
}
