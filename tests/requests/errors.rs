//! Error bodies on the wire (design 5.7, 8.1, 12.2) and verification item V12: which rejection
//! paths of Loco / axum bypass the `ErrorDetail` shape that `ValidJson` produces.
//!
//! `v12_rejection_paths_table` prints the table recorded in `verification-notes.md`
//! (`cargo test v12_rejection_paths_table -- --nocapture`).

use std::net::SocketAddr;

use axum::{
    http::{header::CONTENT_TYPE, StatusCode},
    routing::{get, post},
    Json, Router,
};
use event_platform::{app::App, extractors::valid_json::ValidQuery};
use loco_rs::{
    app::{AppContext, Hooks},
    boot::StartMode,
    controller::middleware::{catch_panic::CatchPanic, timeout::TimeOut, MiddlewareLayer},
    environment::Environment,
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use serial_test::serial;
use validator::Validate;

use crate::support::{
    create_user, fetch_guest_csrf, mock_server, TestRequestSessionExt, TEST_PASSWORD,
};

const LOGIN: &str = "/api/v1/auth/login";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// One observed response of the table.
struct Observed {
    label: &'static str,
    status: u16,
    content_type: String,
    body: String,
}

impl Observed {
    fn is_error_detail(&self) -> bool {
        serde_json::from_str::<Value>(&self.body)
            .is_ok_and(|v| v["error"].is_string() && v["description"].is_string())
    }
}

/// Await a request and capture status, content type and body.
macro_rules! observe {
    ($label:expr, $request:expr) => {{
        let response = $request;
        Observed {
            label: $label,
            status: response.status_code().as_u16(),
            content_type: response
                .maybe_header(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok().map(str::to_string))
                .unwrap_or_default(),
            body: response.text(),
        }
    }};
}
fn assert_invalid_request(o: &Observed, status: u16) {
    assert_eq!(o.status, status, "{}: {}", o.label, o.body);
    let body = json_body(&o.body);
    assert_eq!(body["error"], "invalid_request", "{}: {}", o.label, o.body);
    assert_eq!(body["description"], "The request could not be completed.");
    assert!(body.get("errors").is_none(), "{}: {}", o.label, o.body);
}

// ---------------------------------------------------------------------------------------------
// ValidJson through the real login route
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn valid_json_reports_every_rejection_as_invalid_request() {
    request::<App, _, _>(|request, _ctx| async move {
        let guest = fetch_guest_csrf(&request).await;
        let malformed = observe!(
            "malformed JSON",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .content_type("application/json")
                .bytes(r#"{"email":"#.into())
                .await
        );
        assert_invalid_request(&malformed, 400);

        let wrong_types = observe!(
            "wrong types",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .json(&json!({"email": 1, "password": ["x"]}))
                .await
        );
        assert_invalid_request(&wrong_types, 400);

        let missing_field = observe!(
            "missing field",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .json(&json!({"email": "a@b.test"}))
                .await
        );
        assert_invalid_request(&missing_field, 400);

        let form_content_type = observe!(
            "form content-type",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .content_type("application/x-www-form-urlencoded")
                .bytes("email=a%40b.test&password=x".into())
                .await
        );
        assert_invalid_request(&form_content_type, 400);

        let plain_text = observe!(
            "text/plain",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .text(r#"{"email":"a@b.test","password":"x"}"#)
                .await
        );
        assert_invalid_request(&plain_text, 400);

        let empty = observe!(
            "empty body",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .content_type("application/json")
                .bytes(Vec::new().into())
                .await
        );
        assert_invalid_request(&empty, 400);

        // The echoed text never contains what the client sent.
        let secret = observe!(
            "secret not echoed",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .json(&json!({"email": "a@b.test", "password": 12345, "extra": "s3cret-value"}))
                .await
        );
        assert_invalid_request(&secret, 400);
        assert!(!secret.body.contains("s3cret-value"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn valid_json_body_over_the_default_limit_is_413_invalid_request() {
    let boot = boot_test::<App>().await.unwrap();
    {
        let request = mock_server(&boot);
        let guest = fetch_guest_csrf(&request).await;
        // test.yaml has no `limit_payload`, so Loco applies its 2 MB default.
        let big = format!(
            r#"{{"email":"a@b.test","password":"{}"}}"#,
            "x".repeat(2_500_000)
        );
        let o = observe!(
            "2.5 MB body, default limit",
            request
                .post(LOGIN)
                .with_guest_csrf(&guest)
                .content_type("application/json")
                .bytes(big.into())
                .await
        );
        assert_invalid_request(&o, 413);
    }
}

#[tokio::test]
#[serial]
async fn validation_failures_use_the_field_error_shape_and_never_echo_values() {
    request::<App, _, _>(|request, _ctx| async move {
        let guest = fetch_guest_csrf(&request).await;
        let o = observe!(
            "register: bad fields",
            request
                .post("/api/v1/auth/register")
                .with_guest_csrf(&guest)
                .json(&json!({"email": "not-an-email", "password": "short-pw", "name": "x"}))
                .await
        );
        assert_eq!(o.status, 400, "{}", o.body);
        let body = json_body(&o.body);
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["description"], "The request could not be completed.");
        for field in ["email", "password", "name"] {
            let items = body["errors"][field].as_array().unwrap_or_else(|| {
                panic!("errors.{field} must be a list: {}", o.body);
            });
            assert!(!items.is_empty());
            for item in items {
                assert!(item["code"].is_string(), "{}", o.body);
                assert!(item["message"].is_string(), "{}", o.body);
                assert!(item.get("params").is_none() && item.get("value").is_none());
            }
        }
        assert!(!o.body.contains("short-pw"));
        assert!(!o.body.contains("not-an-email"));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// ValidQuery (no Phase 1 route uses it): test-only router
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize, Validate)]
struct ListQuery {
    #[validate(range(min = 1, max = 100))]
    page_size: u32,
}

#[tokio::test]
#[serial]
async fn valid_query_rejects_bad_types_and_out_of_range_values() {
    async fn handler(ValidQuery(q): ValidQuery<ListQuery>) -> Json<Value> {
        Json(json!({ "page_size": q.page_size }))
    }
    let server = TestServer::new(Router::new().route("/q", get(handler))).unwrap();

    let ok = server.get("/q").add_query_param("page_size", "5").await;
    assert_eq!(ok.status_code(), 200);

    let wrong_type = observe!(
        "query: wrong type",
        server.get("/q").add_query_param("page_size", "abc").await
    );
    assert_invalid_request(&wrong_type, 400);

    let missing = observe!("query: missing field", server.get("/q").await);
    assert_invalid_request(&missing, 400);

    let range = observe!(
        "query: out of range",
        server.get("/q").add_query_param("page_size", "500").await
    );
    assert_eq!(range.status, 400);
    let body = json_body(&range.body);
    assert_eq!(body["error"], "validation_failed");
    assert_eq!(body["errors"]["page_size"][0]["code"], "range");
}

// ---------------------------------------------------------------------------------------------
// V12: paths that do not go through ValidJson
// ---------------------------------------------------------------------------------------------

/// Boot the app with Loco's limit-payload layer set the way `development.yaml` sets it (1 MB).
async fn server_with_one_megabyte_limit() -> TestServer {
    let mut config = App::load_config(&Environment::Test).await.unwrap();
    config.database.dangerously_recreate = false;
    config.database.auto_migrate = false;
    config.database.dangerously_truncate = false;
    config.server.middlewares = serde_json::from_value(json!({
        "limit_payload": { "body_limit": "1mb" }
    }))
    .unwrap();
    let boot = App::boot(StartMode::ServerOnly, &Environment::Test, config)
        .await
        .unwrap();
    mock_server(&boot)
}

#[tokio::test]
#[serial]
async fn v12_rejection_paths_table() {
    let mut rows: Vec<Observed> = Vec::new();

    // Real app, test config (Loco's default 2 MB body limit).
    let boot = boot_test::<App>().await.unwrap();
    let app_server = TestServer::new(
        boot.router
            .clone()
            .unwrap()
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .unwrap();

    rows.push(observe!(
        "GET unknown route",
        app_server.get("/api/v1/does-not-exist").await
    ));
    rows.push(observe!(
        "GET wrong method on /auth/login",
        app_server.get(LOGIN).await
    ));
    let app_guest = fetch_guest_csrf(&app_server).await;
    rows.push(observe!(
        "POST wrong method on /me",
        app_server
            .post("/api/v1/me")
            .with_guest_csrf(&app_guest)
            .json(&json!({}))
            .await
    ));
    rows.push(observe!("GET /_ping", app_server.get("/_ping").await));

    // Real app with the 1 MB limit of the development config.
    let limited = server_with_one_megabyte_limit().await;
    let limited_guest = fetch_guest_csrf(&limited).await;
    let body_1_5mb = format!(
        r#"{{"email":"a@b.test","password":"{}"}}"#,
        "x".repeat(1_500_000)
    );
    let over_limit = observe!(
        "POST 1.5 MB JSON, limit_payload 1mb",
        limited
            .post(LOGIN)
            .with_guest_csrf(&limited_guest)
            .content_type("application/json")
            .bytes(body_1_5mb.into())
            .await
    );
    assert_invalid_request(&over_limit, 413);
    rows.push(over_limit);

    // Loco's own middlewares around a route that misbehaves on purpose.
    async fn slow() -> &'static str {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        "late"
    }
    async fn boom() -> &'static str {
        panic!("deliberate test panic");
    }
    let router: Router<AppContext> = Router::new().route("/slow", get(slow));
    let router = TimeOut {
        enable: true,
        timeout: 200,
    }
    .apply(router)
    .unwrap();
    let slow_server = TestServer::new(router.with_state(boot.app_context.clone())).unwrap();
    let timed_out = observe!(
        "GET slow route, timeout_request 200ms",
        slow_server.get("/slow").await
    );
    assert_eq!(timed_out.status, 408);
    rows.push(timed_out);

    let router: Router<AppContext> = Router::new().route("/boom", post(boom));
    let router = CatchPanic { enable: true }.apply(router).unwrap();
    let panic_server = TestServer::new(router.with_state(boot.app_context.clone())).unwrap();
    let panicked = observe!(
        "POST panicking handler, catch_panic",
        panic_server.post("/boom").await
    );
    assert_eq!(panicked.status, 500);
    assert_eq!(json_body(&panicked.body)["error"], "internal_server_error");
    rows.push(panicked);

    println!("\nV12 table (request -> status -> content-type -> ErrorDetail? -> body)");
    for r in &rows {
        println!(
            "| {} | {} | {} | {} | {} |",
            r.label,
            r.status,
            if r.content_type.is_empty() {
                "-"
            } else {
                &r.content_type
            },
            if r.is_error_detail() {
                "ErrorDetail"
            } else {
                "not ErrorDetail"
            },
            if r.body.is_empty() {
                "<empty>".to_string()
            } else {
                r.body.chars().take(100).collect()
            }
        );
    }

    // Statuses are the documented ones whatever the body looks like.
    let by_label = |l: &str| rows.iter().find(|r| r.label == l).unwrap();
    assert_eq!(by_label("GET unknown route").status, 404);
    assert_eq!(by_label("GET wrong method on /auth/login").status, 405);
}

// ---------------------------------------------------------------------------------------------
// 503 + Retry-After end to end (real SQLSTATE 55P03)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn lock_timeout_is_503_service_unavailable_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "locked@example.test", TEST_PASSWORD, true).await;

        // Another transaction holds the row lock longer than `lock_timeout` (3 s).
        let holder = ctx.db.begin().await.unwrap();
        holder
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM users WHERE id = $1 FOR UPDATE",
                [user.id.into()],
            ))
            .await
            .unwrap();

        let guest = fetch_guest_csrf(&request).await;
        let started = std::time::Instant::now();
        let response = request
            .post("/api/v1/auth/forgot-password")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "locked@example.test"}))
            .await;
        let waited = started.elapsed();
        let o = observe!("forgot-password while the row is locked", response);
        assert_eq!(o.status, 503, "{}", o.body);
        let body = json_body(&o.body);
        assert_eq!(body["error"], "service_unavailable");
        assert!(body["description"].is_string());
        assert!(
            !o.body.contains("55P03"),
            "no SQLSTATE in the body: {}",
            o.body
        );
        assert!(
            waited >= std::time::Duration::from_millis(2500),
            "waited {waited:?}"
        );

        // The header is added by the `after_routes` layer.
        let again = {
            let r = request
                .post("/api/v1/auth/forgot-password")
                .with_guest_csrf(&guest)
                .json(&json!({"email": "locked@example.test"}))
                .await;
            (
                r.status_code(),
                r.maybe_header("retry-after")
                    .map(|v| v.to_str().unwrap().to_string()),
            )
        };
        assert_eq!(again.0, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(again.1.as_deref(), Some("1"));

        holder.rollback().await.unwrap();
        let after = request
            .post("/api/v1/auth/forgot-password")
            .with_guest_csrf(&guest)
            .json(&json!({"email": "locked@example.test"}))
            .await;
        assert_eq!(after.status_code(), 202);
        assert!(after.maybe_header("retry-after").is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Handlers that return AppError use the same bodies as Loco's own errors
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn error_bodies_match_the_12_2_catalogue() {
    use event_platform::errors::AppError;
    use loco_rs::Result;

    async fn fail(axum::extract::Path(code): axum::extract::Path<String>) -> Result<String> {
        Err(match code.as_str() {
            "invalid_token" => AppError::InvalidToken,
            "invalid_credentials" => AppError::InvalidCredentials,
            "email_not_verified" => AppError::EmailNotVerified,
            "account_suspended" => AppError::AccountSuspended,
            "forbidden" => AppError::Forbidden,
            "not_found" => AppError::NotFound,
            "unauthorized" => AppError::Unauthorized,
            "service_unavailable" => AppError::ServiceUnavailable("x".into()),
            _ => AppError::Internal("sql: select secret".into()),
        }
        .into())
    }
    let server = TestServer::new(Router::new().route("/fail/{code}", get(fail))).unwrap();

    let expected = [
        ("invalid_token", 400),
        ("invalid_credentials", 401),
        ("email_not_verified", 403),
        ("account_suspended", 403),
        ("forbidden", 403),
        ("not_found", 404),
        ("unauthorized", 401),
        ("service_unavailable", 503),
        ("internal_server_error", 500),
    ];
    for (code, status) in expected {
        let o = observe!("catalogue", server.get(&format!("/fail/{code}")).await);
        assert_eq!(o.status, status, "{code}: {}", o.body);
        let body = json_body(&o.body);
        assert_eq!(body["error"], code, "{}", o.body);
        assert!(body["description"].is_string(), "{}", o.body);
        assert!(!o.body.contains("secret"), "{}", o.body);
    }
}

/// Error descriptions on the wire are clean English text (no mis-decoded Vietnamese) and every
/// response keeps its stable machine-readable `error` code.
#[tokio::test]
#[serial]
async fn error_descriptions_are_clean_text_with_stable_codes() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "wire-user@example.com", TEST_PASSWORD, true).await;
        let session = crate::support::login(&request, "wire-user@example.com", TEST_PASSWORD).await;
        let guest = fetch_guest_csrf(&request).await;

        let observed = [
            (
                request.get("/api/v1/does-not-exist").await,
                404,
                "not_found",
            ),
            (request.get("/api/v1/me").await, 401, "unauthorized"),
            (
                request
                    .get("/api/v1/admin/events")
                    .with_session(&session)
                    .await,
                403,
                "forbidden",
            ),
            (
                request
                    .post(LOGIN)
                    .with_guest_csrf(&guest)
                    .json(&json!({ "email": "not-an-email" }))
                    .await,
                400,
                "invalid_request",
            ),
        ];
        for (response, status, code) in observed {
            assert_eq!(
                response.status_code().as_u16(),
                status,
                "{}",
                response.text()
            );
            let body = json_body(&response.text());
            assert_eq!(body["error"], code, "{body}");
            let description = body["description"].as_str().unwrap_or_default();
            assert!(!description.is_empty(), "{body}");
            assert!(description.is_ascii(), "mis-decoded text: {description}");
            assert!(
                !description.contains('\u{fffd}') && !description.contains('Ã'),
                "mojibake: {description}"
            );
        }
    })
    .await;
}
