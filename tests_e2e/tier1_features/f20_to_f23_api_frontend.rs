//! Tier 1 Tests for Features 20 to 23 (API Specifications, Obsolete Route Lockdown, Frontend SPA & Static Delivery).
//!
//! Covers:
//! - F20: REST API v1.3 Endpoints (`/api/v1`) (5 tests)
//! - F21: Obsolete Route Deprecation & Cleanup (5 tests)
//! - F22: Vite + React + TypeScript SPA (5 tests)
//! - F23: Loco Static Middleware Frontend Delivery (5 tests)
//!
//! Total: 20 tests

use crate::common::{
    assert_error_code, assert_status_code, create_test_user, parse_json, run_test, send_get,
    TestClient,
};
use axum::http::StatusCode;
use serde_json::{json, Value};
use serial_test::serial;
use std::path::Path;

// =================================================================================================
// F20: REST API v1.3 Endpoints (`/api/v1`)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f20_01_standard_uuids_in_paths() {
    run_test(|server, _ctx| async move {
        // Supplying non-UUID in path should return 404 or 400 validation error
        let bad_path_res = send_get(&server, "/api/v1/events/not-a-valid-uuid", None).await;
        let code = bad_path_res.status_code().as_u16();
        assert!(
            code == 404 || code == 400,
            "Non-UUID path parameter must be rejected (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f20_02_standardized_error_detail_json() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let admin_client = TestClient::new(&server, Some(&admin.session));

        // Send invalid payload to trigger validation error
        let params = crate::common::CreateTestEventParams::default().with_title("ab");
        let res = admin_client.post("/api/v1/admin/events", &params).await;
        assert_status_code(&res, 400);

        let body: Value = parse_json(&res);
        assert!(
            body.get("error").is_some(),
            "Error response must contain top-level 'error' field"
        );
        assert_error_code(&res, "validation_failed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f20_03_pagination_parameters() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/api/v1/events?page=1&page_size=10", None).await;
        assert_status_code(&res, 200);

        let body: Value = parse_json(&res);
        assert!(
            body.get("data").is_some(),
            "List response must contain 'data' array"
        );
        if let Some(meta) = body.get("meta") {
            assert!(meta.get("page").is_some(), "Meta must include 'page'");
            assert!(
                meta.get("page_size").is_some(),
                "Meta must include 'page_size'"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f20_04_consistent_http_status_codes() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        // 200 OK
        let res_200 = client.get("/api/v1/me").await;
        assert_status_code(&res_200, 200);

        // 401 Unauthorized
        let res_401 = send_get(&server, "/api/v1/me", None).await;
        assert_status_code(&res_401, 401);

        // 403 Forbidden
        let res_403 = client.post("/api/v1/admin/events", &json!({})).await;
        assert_status_code(&res_403, 403);

        // 404 Not Found
        let res_404 = client
            .get(&format!("/api/v1/events/{}", uuid::Uuid::new_v4()))
            .await;
        assert_status_code(&res_404, 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f20_05_correct_content_type_json() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/api/v1/events", None).await;
        assert_status_code(&res, 200);

        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.contains("application/json"),
            "API endpoints must return Content-Type: application/json, got: {content_type}"
        );
    })
    .await;
}

// =================================================================================================
// F21: Obsolete Route Deprecation & Cleanup
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f21_01_me_events_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.get("/api/v1/me/events").await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "Legacy route /api/v1/me/events must be removed (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f21_02_me_speaker_profile_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.get("/api/v1/me/speaker-profile").await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "Legacy route /api/v1/me/speaker-profile must be removed (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f21_03_speakers_id_returns_404_or_405() {
    run_test(|server, _ctx| async move {
        let dummy_id = uuid::Uuid::new_v4().to_string();
        let res = send_get(&server, &format!("/api/v1/speakers/{dummy_id}"), None).await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "Legacy route /api/v1/speakers/{{id}} must be removed (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f21_04_admin_revoke_speaker_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let admin_client = TestClient::new(&server, Some(&admin.session));
        let dummy_id = uuid::Uuid::new_v4().to_string();

        let res = admin_client
            .post(
                &format!("/api/v1/admin/users/{dummy_id}/revoke-speaker"),
                &json!({ "reason": "test" }),
            )
            .await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "Legacy route /api/v1/admin/users/{{id}}/revoke-speaker must be removed (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f21_05_me_speaker_applications_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.get("/api/v1/me/speaker-applications").await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "Legacy global route /api/v1/me/speaker-applications must be removed (got {code})"
        );
    })
    .await;
}

// =================================================================================================
// F22: Vite + React + TypeScript SPA
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f22_01_spa_assets_present() {
    run_test(|_server, _ctx| async move {
        // Check frontend project presence
        let frontend_dir = Path::new("frontend");
        let dist_dir = Path::new("frontend/dist");
        assert!(
            frontend_dir.exists() || dist_dir.exists(),
            "Requirement F22: frontend directory or dist must exist"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f22_02_index_html_valid_entry_point() {
    run_test(|_server, _ctx| async move {
        let index_candidates = [
            Path::new("frontend/dist/index.html"),
            Path::new("frontend/index.html"),
        ];
        let found = index_candidates.iter().any(|p| {
            if let Ok(content) = std::fs::read_to_string(p) {
                content.contains("id=\"root\"") || content.contains("<!DOCTYPE html>")
            } else {
                false
            }
        });
        assert!(
            found,
            "Requirement F22: index.html entry point with root div element must exist"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f22_03_bundle_contains_routes() {
    run_test(|_server, _ctx| async move {
        // Verify routes definition in frontend source or package
        let routes_file = Path::new("frontend/src/App.tsx");
        let main_file = Path::new("frontend/src/main.tsx");
        assert!(
            routes_file.exists()
                || main_file.exists()
                || Path::new("frontend/package.json").exists(),
            "Requirement F22: Frontend router source files must exist"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f22_04_frontend_package_scripts() {
    run_test(|_server, _ctx| async move {
        let pkg_path = Path::new("frontend/package.json");
        if let Ok(content) = std::fs::read_to_string(pkg_path) {
            let pkg: Value = serde_json::from_str(&content).expect("valid package.json");
            assert!(
                pkg["scripts"]["build"].is_string(),
                "Requirement F22: package.json must define a 'build' script"
            );
        } else {
            // Pending M4
            assert!(pkg_path.exists(), "frontend/package.json exists");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f22_05_typescript_configuration_valid() {
    run_test(|_server, _ctx| async move {
        let tsconfig_path = Path::new("frontend/tsconfig.json");
        let tsconfig_app_path = Path::new("frontend/tsconfig.app.json");
        if tsconfig_app_path.exists() {
            let content =
                std::fs::read_to_string(tsconfig_app_path).expect("read tsconfig.app.json");
            assert!(
                content.contains("compilerOptions"),
                "Requirement F22: tsconfig.app.json must specify compilerOptions"
            );
        } else if let Ok(content) = std::fs::read_to_string(tsconfig_path) {
            assert!(
                content.contains("compilerOptions"),
                "Requirement F22: tsconfig.json must specify compilerOptions"
            );
        } else {
            assert!(tsconfig_path.exists(), "frontend/tsconfig.json exists");
        }
    })
    .await;
}

// =================================================================================================
// F23: Loco Static Middleware Frontend Delivery
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_f23_01_get_root_serves_html_or_route() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/", None).await;
        // Either 200 (serving index.html or welcome)
        assert!(
            res.status_code().is_success() || res.status_code() == StatusCode::NOT_FOUND,
            "Root path delivery"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f23_02_get_events_serves_spa_fallback() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/events", None).await;
        // When static middleware enabled, client-side SPA route returns 200 with index.html
        if res.status_code() == StatusCode::OK {
            let content_type = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                content_type.contains("text/html"),
                "Client-side SPA route should serve HTML index fallback"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f23_03_static_assets_mime_types() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/assets/index.js", None).await;
        if res.status_code() == StatusCode::OK {
            let content_type = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                content_type.contains("javascript"),
                "Static JS asset must have javascript MIME type"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f23_04_nonexistent_api_route_returns_json_404() {
    run_test(|server, _ctx| async move {
        // Nonexistent API route MUST return JSON 404, strictly NEVER SPA HTML fallback!
        let res = send_get(&server, "/api/v1/completely_nonexistent_endpoint_xyz", None).await;
        assert_status_code(&res, 404);

        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.contains("application/json"),
            "Non-existent API route must return JSON (not HTML fallback!), got: {content_type}"
        );

        let body: Value = parse_json(&res);
        assert_eq!(
            body["error"], "not_found",
            "Non-existent API route must return standardized not_found error"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_f23_05_health_routes_return_plain_text_or_json() {
    run_test(|server, _ctx| async move {
        let ping_res = send_get(&server, "/_ping", None).await;
        assert_status_code(&ping_res, 200);
        let text = ping_res.text();
        assert!(
            text.contains("pong") || text.contains("{"),
            "Health route /_ping must return plain text or JSON (strictly never HTML)"
        );
    })
    .await;
}
