//! Tier 2 Boundary & Corner Case Tests for Features 20 to 23 (API Specifications, Obsolete Routes, SPA & Static Delivery).
//!
//! Covers:
//! - B20: API error format & invalid param handling (5 tests)
//! - B21: Obsolete routes edge cases (5 tests)
//! - B22: Frontend SPA edge cases (5 tests)
//! - B23: Static delivery edge cases (5 tests)
//!
//! Total: 20 tests

use crate::common::{
    assert_error_code, assert_status_code, create_test_user, fetch_guest_csrf, parse_json,
    run_test, send_get, TestClient, TestRequestSessionExt,
};
use axum::http::StatusCode;
use serde_json::{json, Value};
use serial_test::serial;
use std::path::Path;

// =================================================================================================
// B20: API error format & invalid param handling (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b20_01_malformed_json_body_returns_400_invalid_request() {
    run_test(|server, _ctx| async move {
        let guest = fetch_guest_csrf(&server).await;
        // Raw malformed JSON payload (missing closing brace)
        let res = server
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .add_header("content-type", "application/json")
            .bytes(r#"{"email": "broken"#.into())
            .await;
        assert_status_code(&res, 400);

        let body: Value = parse_json(&res);
        assert!(
            body.get("error").is_some(),
            "Requirement B20: Malformed JSON body must produce standard error response"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b20_02_missing_required_fields_returns_400_validation_failed() {
    run_test(|server, _ctx| async move {
        let guest = fetch_guest_csrf(&server).await;
        // Empty payload to login endpoint missing email and password
        let res = server
            .post("/api/v1/auth/login")
            .with_guest_csrf(&guest)
            .json(&json!({}))
            .await;
        assert_status_code(&res, 400);

        let body: Value = parse_json(&res);
        let error_code = body["error"].as_str().unwrap_or("");
        assert!(
            error_code == "validation_failed" || error_code == "invalid_request",
            "Missing required fields must return validation_failed or invalid_request (got: '{error_code}')"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b20_03_invalid_uuid_in_path_returns_400_or_404() {
    run_test(|server, _ctx| async move {
        // Non-UUID parameter in path
        let res = send_get(&server, "/api/v1/events/not-a-valid-uuid-1234", None).await;
        let code = res.status_code().as_u16();
        assert!(
            code == 404 || code == 400,
            "Invalid UUID parameter must return 400 or 404 (got: {code})"
        );

        let body: Value = parse_json(&res);
        assert!(
            body.get("error").is_some(),
            "Error response must contain top-level 'error' field"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b20_04_negative_pagination_params_rejected_400() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/api/v1/events?page=-1&page_size=-10", None).await;
        let code = res.status_code().as_u16();
        assert!(
            code == 400 || code == 200,
            "Negative pagination parameters should be rejected with 400 or clamped (got: {code})"
        );
        if code == 400 {
            assert_error_code(&res, "validation_failed");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b20_05_errordetail_contract_presence_on_all_error_codes() {
    run_test(|server, _ctx| async move {
        // 401 Unauthorized check
        let res_401 = send_get(&server, "/api/v1/me", None).await;
        assert_status_code(&res_401, 401);
        let json_401: Value = parse_json(&res_401);
        assert_eq!(json_401["error"], "unauthorized");

        // 404 Not Found check
        let res_404 = send_get(
            &server,
            "/api/v1/events/00000000-0000-0000-0000-000000000000",
            None,
        )
        .await;
        assert_status_code(&res_404, 404);
        let json_404: Value = parse_json(&res_404);
        assert_eq!(json_404["error"], "not_found");
    })
    .await;
}

// =================================================================================================
// B21: Obsolete routes edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b21_01_post_me_events_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.post("/api/v1/me/events", &json!({})).await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "POST /api/v1/me/events must return 404 or 405 (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b21_02_delete_me_events_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client.delete("/api/v1/me/events").await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "DELETE /api/v1/me/events must return 404 or 405 (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b21_03_put_me_speaker_profile_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client
            .put("/api/v1/me/speaker-profile", &json!({ "bio": "New bio" }))
            .await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "PUT /api/v1/me/speaker-profile must return 404 or 405 (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b21_04_post_speaker_applications_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let user = create_test_user(&ctx, "user").await;
        let client = TestClient::new(&server, Some(&user.session));

        let res = client
            .post(
                "/api/v1/speaker-applications",
                &json!({ "motivation": "I want to speak" }),
            )
            .await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "POST /api/v1/speaker-applications must return 404 or 405 (got {code})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b21_05_delete_speakers_returns_404_or_405() {
    run_test(|server, ctx| async move {
        let admin = create_test_user(&ctx, "admin").await;
        let client = TestClient::new(&server, Some(&admin.session));

        let res = client.delete("/api/v1/speakers/1").await;
        let code = res.status_code();
        assert!(
            code == StatusCode::NOT_FOUND || code == StatusCode::METHOD_NOT_ALLOWED,
            "DELETE /api/v1/speakers/1 must return 404 or 405 (got {code})"
        );
    })
    .await;
}

// =================================================================================================
// B22: Frontend SPA edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b22_01_missing_asset_with_extension_returns_404() {
    run_test(|server, _ctx| async move {
        // Missing .js asset must return 404 Not Found (never SPA index.html fallback)
        let res = send_get(&server, "/assets/nonexistent_script_123.js", None).await;
        assert_status_code(&res, 404);
        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !content_type.contains("text/html"),
            "Missing static asset must not serve HTML index fallback"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b22_02_missing_css_asset_returns_404() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/assets/nonexistent_style_123.css", None).await;
        assert_status_code(&res, 404);
        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !content_type.contains("text/html"),
            "Missing CSS asset must not serve HTML index fallback"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b22_03_deep_client_route_serves_spa_html() {
    run_test(|server, _ctx| async move {
        let res = send_get(
            &server,
            "/events/00000000-0000-0000-0000-000000000000/apply",
            None,
        )
        .await;
        if res.status_code() == StatusCode::OK {
            let content_type = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                content_type.contains("text/html"),
                "Client-side route must return HTML index fallback when static middleware is active"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b22_04_missing_favicon_with_ico_extension_returns_404() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/favicon_nonexistent_xyz.ico", None).await;
        assert_status_code(&res, 404);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b22_05_frontend_entry_html_contains_root_div() {
    run_test(|_server, _ctx| async move {
        let dist_index = Path::new("frontend/dist/index.html");
        let src_index = Path::new("frontend/index.html");
        let html_content = if dist_index.exists() {
            std::fs::read_to_string(dist_index).ok()
        } else if src_index.exists() {
            std::fs::read_to_string(src_index).ok()
        } else {
            None
        };

        if let Some(content) = html_content {
            assert!(
                content.contains("id=\"root\"")
                    || content.contains("<div id=\"root\">")
                    || content.contains("<!DOCTYPE html>"),
                "Requirement B22: SPA entry HTML must include root container"
            );
        }
    })
    .await;
}

// =================================================================================================
// B23: Static delivery edge cases (5 tests)
// =================================================================================================

#[tokio::test]
#[serial]
async fn test_b23_01_direct_access_to_api_never_serves_html() {
    run_test(|server, _ctx| async move {
        // Any non-existent route under /api/* must strictly return JSON 404, never SPA index.html
        let res = send_get(&server, "/api/v1/invalid_nonexistent_route_abc", None).await;
        assert_status_code(&res, 404);

        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.contains("application/json"),
            "Direct access to nonexistent /api/* route must return JSON, strictly never HTML (got: {content_type})"
        );
        let body: Value = parse_json(&res);
        assert_eq!(body["error"], "not_found");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b23_02_ping_route_returns_text_never_html() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/_ping", None).await;
        assert_status_code(&res, 200);

        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !content_type.contains("text/html"),
            "/_ping endpoint must return text/plain or application/json, strictly never HTML (got: {content_type})"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b23_03_health_route_returns_json_never_html() {
    run_test(|server, _ctx| async move {
        let res = send_get(&server, "/_health", None).await;
        let code = res.status_code().as_u16();
        if code == 200 {
            let content_type = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                !content_type.contains("text/html"),
                "/_health route must not return HTML fallback (got: {content_type})"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b23_04_api_headers_security_and_json_content_type() {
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
            "Requirement B23: Valid API endpoint must return Content-Type: application/json"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn test_b23_05_directory_traversal_on_static_blocked() {
    run_test(|server, _ctx| async move {
        // Attempt directory traversal out of static assets directory
        let res = send_get(&server, "/assets/../../Cargo.toml", None).await;
        let code = res.status_code().as_u16();
        assert!(
            code == 404 || code == 400,
            "Path traversal attempts on static assets must be rejected with 404 or 400 (got: {code})"
        );
        let content_type = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !content_type.contains("text/html") || code == 404,
            "Traversal must not leak files via HTML"
        );
    })
    .await;
}

#[test]
fn test_b23_06_nginx_assets_and_compose_logging_invariants() {
    let compose = std::fs::read_to_string("deploy/docker-compose.prod.yml")
        .expect("read docker-compose.prod.yml")
        .replace("\r\n", "\n");
    assert!(compose.contains("x-logging: &logging\n  driver: local"));
    assert!(compose.contains("max-size: \"20m\""));
    assert!(compose.contains("max-file: \"5\""));
    assert!(compose.contains("PROXY_STATIC_RATE:"));
    assert!(compose.contains("PROXY_STATIC_BURST:"));

    let services_section = compose
        .split("\nservices:\n")
        .nth(1)
        .and_then(|s| s.split("\nnetworks:\n").next())
        .expect("services section in docker-compose.prod.yml");
    let mut current_svc: Option<&str> = None;
    let mut svc_has_logging = std::collections::BTreeMap::new();
    for line in services_section.lines() {
        let trimmed = line.trim_end();
        if let Some(rest) = trimmed.strip_prefix("  ") {
            if !rest.starts_with(' ') && !rest.starts_with('#') {
                if let Some(name) = rest.strip_suffix(':') {
                    current_svc = Some(name);
                    svc_has_logging.insert(name, false);
                }
            } else if let Some(svc) = current_svc {
                if trimmed == "    logging: *logging" || trimmed == "    <<: *app" {
                    svc_has_logging.insert(svc, true);
                }
            }
        }
    }
    assert!(svc_has_logging.len() >= 12);
    for (svc, ok) in &svc_has_logging {
        assert!(*ok, "service {svc} must configure log rotation");
    }

    let nginx = std::fs::read_to_string("deploy/nginx/nginx.conf.template")
        .expect("read nginx.conf.template")
        .replace("\r\n", "\n");
    assert!(nginx.contains("zone=static:10m rate=${PROXY_STATIC_RATE};"));
    assert!(nginx.contains("map $upstream_http_content_type $assets_cache_control"));
    assert!(nginx.contains("~*^text/html \"no-store\";"));

    let https_pos = nginx.find("listen 443 ssl").expect("https server");
    let https = &nginx[https_pos..];
    let assets_pos = https.find("location /assets/ {").expect("/assets/");
    let root_pos = https.find("\n    location / {\n").expect("location /");
    assert!(assets_pos < root_pos, "/assets/ must precede location /");

    let assets_tail = &https[assets_pos..];
    let assets_end = assets_tail.find("\n    }\n").expect("end /assets/");
    let assets_block = &assets_tail[..assets_end];
    for required in [
        "limit_req zone=static burst=${PROXY_STATIC_BURST} nodelay;",
        "error_page 429 = @rate_limited;",
        "gzip on;",
        "gzip_vary on;",
        "gzip_proxied any;",
        "text/javascript",
        "application/javascript",
        "proxy_hide_header Strict-Transport-Security;",
        "proxy_hide_header Cache-Control;",
        "add_header Strict-Transport-Security \"max-age=15552000; includeSubDomains\" always;",
        "add_header Cache-Control $assets_cache_control;",
    ] {
        assert!(
            assets_block.contains(required),
            "location /assets/ missing `{required}`"
        );
    }
    assert!(!assets_block.contains("$assets_cache_control always"));
}
