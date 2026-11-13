//! Helpers shared by the integration tests.
// Not every test file uses every helper.
#![allow(dead_code)]

pub mod fake_smtp;
pub mod log_capture;
pub mod queue_harness;
pub mod testkit;

pub use testkit::{app_server, execute, mock_server, request_was_accepted_seconds_ago};

use axum::http::{HeaderName, HeaderValue};
use chrono::Utc;
use event_platform::{
    models::{_entities::users, users::Model},
    services::tokens,
    views::auth::LoginResponse,
};
use loco_rs::{app::AppContext, hash, TestServer};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait, IntoActiveModel};

pub const TEST_PASSWORD: &str = "correct horse battery staple";

/// Insert a user directly (no API, no email). `verified` sets `email_verified_at`.
pub async fn create_user(
    ctx: &AppContext,
    email: &str,
    password: &str,
    verified: bool,
) -> users::Model {
    users::ActiveModel {
        email: Set(email.to_string()),
        password: Set(hash::hash_password(password).expect("hash password")),
        name: Set("Test User".to_string()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verified_at: Set(verified.then(|| Utc::now().fixed_offset())),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert user")
}

/// Log in through the API and return the access token.
pub async fn login(request: &TestServer, email: &str, password: &str) -> String {
    let response = request
        .post("/api/v1/auth/login")
        .json(&serde_json::json!({ "email": email, "password": password }))
        .await;
    assert_eq!(
        response.status_code(),
        200,
        "login failed: {}",
        response.text()
    );
    let body: LoginResponse = serde_json::from_str(&response.text()).expect("login body");
    body.access_token
}

pub fn auth_header(token: &str) -> (HeaderName, HeaderValue) {
    (
        HeaderName::from_static("authorization"),
        HeaderValue::from_str(&format!("Bearer {token}")).expect("header value"),
    )
}

pub async fn reload(ctx: &AppContext, id: i64) -> users::Model {
    users::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("query user")
        .expect("user exists")
}

pub async fn by_email(ctx: &AppContext, email: &str) -> users::Model {
    Model::find_by_email(&ctx.db, email)
        .await
        .expect("user by email")
}

/// Plant an email verification token as the worker would have issued it. Returns the raw token.
pub async fn plant_verification_token(
    ctx: &AppContext,
    user: &users::Model,
    sent_hours_ago: i64,
) -> String {
    let (raw, digest) = tokens::generate();
    let mut am = reload(ctx, user.id).await.into_active_model();
    am.email_verification_token = Set(Some(digest));
    am.email_verification_sent_at = Set(Some(
        (Utc::now() - chrono::Duration::hours(sent_hours_ago)).fixed_offset(),
    ));
    am.update(&ctx.db).await.expect("plant verification token");
    raw.expose().to_string()
}

/// Plant a password reset token as the worker would have issued it. Returns the raw token.
pub async fn plant_reset_token(
    ctx: &AppContext,
    user: &users::Model,
    sent_minutes_ago: i64,
) -> String {
    let (raw, digest) = tokens::generate();
    let mut am = reload(ctx, user.id).await.into_active_model();
    am.reset_token = Set(Some(digest));
    am.reset_sent_at = Set(Some(
        (Utc::now() - chrono::Duration::minutes(sent_minutes_ago)).fixed_offset(),
    ));
    am.update(&ctx.db).await.expect("plant reset token");
    raw.expose().to_string()
}
