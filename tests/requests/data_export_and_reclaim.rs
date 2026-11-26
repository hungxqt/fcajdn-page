//! Integration tests for Finding 38: password-gated personal data export and
//! `SEC-18` stale-unverified account reclaim without disturbing immediate-duplicate behavior.

use event_platform::{app::App, models::_entities::users};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_user, guest_post, login, TestRequestSessionExt, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn data_export_requires_valid_password_and_excludes_secrets() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "export@example.com", TEST_PASSWORD, true).await;
        let session = login(&request, "export@example.com", TEST_PASSWORD).await;

        let bad = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": "wrong password 1234" }))
            .await;
        assert_eq!(bad.status_code(), 401);

        let ok = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(ok.status_code(), 200);
        let disp = ok
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(disp.contains("fcaj-personal-data-export.json"));

        let body = json_body(&ok.text());
        assert_eq!(body["schema_version"], "wave5.v1");
        assert_eq!(body["profile"]["email"], "export@example.com");
        assert_eq!(body["active_sessions"].as_array().unwrap().len(), 1);
        let raw_text = ok.text();
        assert!(!raw_text.contains("token_hash"));
        assert!(!raw_text.contains("$argon2"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn sec18_reclaims_stale_unverified_account_after_ttl() {
    request::<App, _, _>(|request, ctx| async move {
        // Squatter registers email and abandons verification
        let r1 = guest_post(
            &request,
            "/api/v1/auth/register",
            &json!({
                "email": "reclaim@example.com",
                "password": TEST_PASSWORD,
                "name": "Squatter"
            }),
        )
        .await;
        assert_eq!(r1.status_code(), 202);

        let initial = users::Entity::find()
            .filter(users::Column::Email.eq("reclaim@example.com"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(initial.email_verification_generation, 1);
        let initial_pid = initial.pid;

        // Age the unverified account past the 1440-minute TTL
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET email_verification_requested_at = now() - interval '25 hours', created_at = now() - interval '25 hours' WHERE id = {}",
                initial.id
            ))
            .await
            .unwrap();

        // Legitimate owner registers the same address with a new name and password
        let new_pw = "brand new legitimate passphrase";
        let r2 = guest_post(
            &request,
            "/api/v1/auth/register",
            &json!({
                "email": "reclaim@example.com",
                "password": new_pw,
                "name": "Rightful Owner"
            }),
        )
        .await;
        assert_eq!(r2.status_code(), 202);

        let reclaimed = users::Entity::find()
            .filter(users::Column::Email.eq("reclaim@example.com"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(reclaimed.pid, initial_pid);
        assert_eq!(reclaimed.name, "Rightful Owner");
        assert_eq!(reclaimed.email_verification_generation, 2);
        assert!(loco_rs::hash::verify_password(
            new_pw,
            reclaimed.password.as_deref().expect("reclaimed password"),
        ));
    })
    .await;
}
