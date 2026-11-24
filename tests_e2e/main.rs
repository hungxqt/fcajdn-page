//! E2E test runner root for Event Management Platform.

mod common;
pub mod tier1_features;
pub mod tier2_boundaries;
pub mod tier3_combinations;
pub mod tier4_real_world;

use axum::http::StatusCode;
use common::{
    assert_error_code, assert_status, assert_status_code, create_draft_event, create_test_user,
    parse_json, run_test, send_get, CreateTestEventParams, TestClient,
};
use serde_json::Value;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn smoke_harness_initialization() {
    run_test(|server, ctx| async move {
        // 1. Verify database connectivity
        let ping_result = ctx.db.ping().await;
        assert!(
            ping_result.is_ok(),
            "Database ping failed: {:?}",
            ping_result.err()
        );

        // 2. Verify public endpoint health
        let public_res = send_get(&server, "/api/v1/events", None).await;
        assert_status(&public_res, StatusCode::OK);

        // 3. Verify user creation & HttpOnly session authentication helpers
        let admin = create_test_user(&ctx, "admin").await;
        assert_eq!(admin.role, "admin");
        assert!(!admin.session.secret.is_empty());
        assert!(!admin.cookie_header().is_empty());

        let user = create_test_user(&ctx, "user").await;
        assert_eq!(user.role, "user");
        assert!(!user.session.secret.is_empty());

        // 4. Verify authenticated requests to /api/v1/me using TestClient
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let admin_me = admin_client.get("/api/v1/me").await;
        assert_status_code(&admin_me, 200);

        let parsed_admin: Value = parse_json(&admin_me);
        assert_eq!(parsed_admin["email"], admin.email);

        let user_client = TestClient::new(&server, Some(&user.session));
        let user_me = user_client.get("/api/v1/me").await;
        assert_status_code(&user_me, 200);

        // 5. Verify unauthenticated rejection with ErrorDetail assertion
        let unauth_client = TestClient::new(&server, None);
        let unauth_res = unauth_client.get("/api/v1/me").await;
        assert_status_code(&unauth_res, 401);
        assert_error_code(&unauth_res, "unauthorized");

        // 6. Verify event creation helper
        let event_params = CreateTestEventParams::default()
            .with_title("Harness Smoke Event")
            .with_capacity(75);
        let draft_res = create_draft_event(&server, &admin.session, &event_params).await;
        assert_status_code(&draft_res, 201);
    })
    .await;
}
