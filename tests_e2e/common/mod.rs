#![allow(dead_code, unused_imports)]
//! Reusable opaque-box testing harness and helpers for E2E testing.
//!
//! Provides app bootstrap, user seeding, JWT generation, event creation,
//! request wrappers, and response assertion utilities.

use axum::http::StatusCode;
use axum_test::{TestResponse, TestServer};
use chrono::Utc;
use event_platform::{
    app::App,
    models::users::{ActiveModel as UserActiveModel, Model as UserModel},
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseBackend, Statement};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

/// Fixed pre-computed Argon2id hash for password `password123456`.
/// Used in tests to avoid repeated slow key derivation.
pub const TEST_PASSWORD_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$ETQBx4rTgNAZhSaeYZKOZg$eYTdH26CRT6nUJtacLDEboP0li6xUwUF/q5nSlQ8uuc";

pub const TEST_ORIGIN: &str = "http://localhost:3000";

/// Cookie + CSRF session credentials for an authenticated E2E user.
#[derive(Debug, Clone)]
pub struct TestSession {
    pub cookie_name: String,
    pub secret: String,
    pub csrf_token: String,
}

impl TestSession {
    #[must_use]
    pub fn cookie_value(&self) -> String {
        format!("{}={}", self.cookie_name, self.secret)
    }
}

/// Guest pre-auth CSRF cookie + synchronizer token for unauthenticated state-changing requests.
#[derive(Debug, Clone)]
pub struct GuestCsrf {
    pub cookie_name: String,
    pub pre_id: String,
    pub csrf_token: String,
}

pub trait TestRequestSessionExt {
    #[must_use]
    fn with_session(self, session: &TestSession) -> Self;
    #[must_use]
    fn with_guest_csrf(self, guest: &GuestCsrf) -> Self;
}

impl TestRequestSessionExt for axum_test::TestRequest {
    fn with_session(self, session: &TestSession) -> Self {
        self.add_header("cookie", session.cookie_value())
            .add_header("origin", TEST_ORIGIN)
            .add_header("x-csrf-token", session.csrf_token.clone())
    }

    fn with_guest_csrf(self, guest: &GuestCsrf) -> Self {
        self.add_header("cookie", format!("{}={}", guest.cookie_name, guest.pre_id))
            .add_header("origin", TEST_ORIGIN)
            .add_header("x-csrf-token", guest.csrf_token.clone())
    }
}

/// Test user details including HttpOnly session cookie + CSRF token handle.
#[derive(Debug, Clone)]
pub struct TestUser {
    pub id: i64,
    pub pid: Uuid,
    pub email: String,
    pub role: String,
    pub session: TestSession,
}

impl TestUser {
    /// Returns the `Cookie: <name>=<secret>` header string for raw header assertions.
    #[must_use]
    pub fn cookie_header(&self) -> String {
        self.session.cookie_value()
    }
}

/// Boots the test application and runs the given test callback.
pub async fn run_test<F, Fut>(test_fn: F)
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    request::<App, _, _>(test_fn).await;
}

pub async fn fetch_guest_csrf(server: &TestServer) -> GuestCsrf {
    let response = server.get("/api/v1/auth/csrf").await;
    assert_eq!(
        response.status_code(),
        StatusCode::OK,
        "GET /api/v1/auth/csrf failed: {}",
        response.text()
    );
    let set_cookies: Vec<String> = response
        .headers()
        .get_all(axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect();
    let pre_id = set_cookies
        .iter()
        .find(|raw| raw.starts_with("eh_csrf_pre="))
        .and_then(|raw| raw.split(';').next())
        .and_then(|pair| pair.split_once('='))
        .map(|(_, val)| val.to_string())
        .expect("missing eh_csrf_pre cookie");
    let body: Value = serde_json::from_str(&response.text()).expect("csrf body");
    GuestCsrf {
        cookie_name: "eh_csrf_pre".to_string(),
        pre_id,
        csrf_token: body["csrf_token"].as_str().expect("csrf_token").to_string(),
    }
}

/// Inserts an active server-side session for `user` in Postgres with `ttl_seconds` validity.
pub async fn create_session_for_user(
    ctx: &AppContext,
    user: &UserModel,
    ttl_seconds: u64,
) -> TestSession {
    let settings = event_platform::settings::AppSettings::from_config(&ctx.config)
        .expect("app settings from config");
    let created = event_platform::models::user_sessions::create(&ctx.db, user.id, ttl_seconds)
        .await
        .expect("insert E2E user_session");
    let csrf_token = event_platform::services::csrf::issue_session_token(
        settings.auth_session.csrf_secret.expose(),
        created.session.pid,
    );
    TestSession {
        cookie_name: settings.auth_session.cookie_name,
        secret: created.raw_token.expose().to_string(),
        csrf_token,
    }
}

/// Creates a test user directly in the database with the requested platform role (`user` or `admin`)
/// and creates a valid server-side session + CSRF handle.
pub async fn create_user(ctx: &AppContext, role: &str) -> (UserModel, TestSession) {
    let rand_id = Uuid::new_v4();
    let email = format!("test_{}@example.com", &rand_id.to_string()[..8]);
    let name = format!("Test User {}", &rand_id.to_string()[..8]);
    let now = Utc::now().fixed_offset();

    let active_user = UserActiveModel {
        email: Set(email),
        name: Set(name),
        password: Set(Some(TEST_PASSWORD_HASH.to_string())),
        role: Set(role.to_string()),
        status: Set("active".to_string()),
        email_verified_at: Set(Some(now)),
        // Complete applicant profile: API-17 and API-21 answer 409 profile_incomplete otherwise.
        occupation_status: Set(Some("working".to_string())),
        cloud_experience_band: Set(Some("1_3".to_string())),
        job_title: Set(Some("Cloud Engineer".to_string())),
        linkedin_url: Set(Some("https://www.linkedin.com/in/test-user".to_string())),
        facebook_url: Set(Some("https://www.facebook.com/test.user".to_string())),
        ..Default::default()
    };

    let user = active_user
        .insert(&ctx.db)
        .await
        .expect("failed to insert test user");

    let session = create_session_for_user(ctx, &user, 86_400).await;

    (user, session)
}

/// Creates a test user and returns a structured [`TestUser`].
pub async fn create_test_user(ctx: &AppContext, role: &str) -> TestUser {
    let (user, session) = create_user(ctx, role).await;
    TestUser {
        id: user.id,
        pid: user.pid,
        email: user.email,
        role: user.role,
        session,
    }
}

/// Parameters for creating a test event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTestEventParams {
    pub title: String,
    pub description: String,
    pub starts_at: String,
    pub ends_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    pub location: Value,
    pub capacity: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration_closes_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_application_closes_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_materials_closes_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_speakers: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_applications_enabled: Option<bool>,
}

impl Default for CreateTestEventParams {
    fn default() -> Self {
        let now = Utc::now();
        let starts = now + chrono::Duration::days(7);
        let ends = starts + chrono::Duration::hours(2);
        Self {
            title: "E2E Test Event".to_string(),
            description: "Detailed description for E2E integration test event".to_string(),
            starts_at: starts.to_rfc3339(),
            ends_at: ends.to_rfc3339(),
            timezone: Some("UTC".to_string()),
            location: json!({
                "type": "in_person",
                "venue_name": "Main Test Arena",
                "venue_address": "123 Integration Way"
            }),
            capacity: 50,
            registration_closes_at: Some((starts - chrono::Duration::hours(2)).to_rfc3339()),
            speaker_application_closes_at: Some((starts - chrono::Duration::days(2)).to_rfc3339()),
            speaker_materials_closes_at: Some((starts - chrono::Duration::days(1)).to_rfc3339()),
            max_speakers: Some(5),
            speaker_applications_enabled: Some(true),
        }
    }
}

impl CreateTestEventParams {
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    #[must_use]
    pub fn with_capacity(mut self, capacity: i64) -> Self {
        self.capacity = capacity;
        self
    }

    #[must_use]
    pub fn with_max_speakers(mut self, max_speakers: Option<i32>) -> Self {
        self.max_speakers = max_speakers;
        self
    }

    #[must_use]
    pub fn with_speaker_applications_enabled(mut self, enabled: bool) -> Self {
        self.speaker_applications_enabled = Some(enabled);
        self
    }

    #[must_use]
    pub fn with_deadlines(
        mut self,
        registration_closes_at: Option<String>,
        speaker_application_closes_at: Option<String>,
        speaker_materials_closes_at: Option<String>,
    ) -> Self {
        self.registration_closes_at = registration_closes_at;
        self.speaker_application_closes_at = speaker_application_closes_at;
        self.speaker_materials_closes_at = speaker_materials_closes_at;
        self
    }
}

/// Creates a draft event using the admin API.
/// Attempts the v1.3 endpoint `/api/v1/admin/events` first; falls back to `/api/v1/events` if not mounted.
pub async fn create_draft_event(
    server: &TestServer,
    admin_session: &TestSession,
    params: &CreateTestEventParams,
) -> TestResponse {
    let res = server
        .post("/api/v1/admin/events")
        .with_session(admin_session)
        .json(params)
        .await;

    if res.status_code() == StatusCode::NOT_FOUND
        || res.status_code() == StatusCode::METHOD_NOT_ALLOWED
    {
        server
            .post("/api/v1/events")
            .with_session(admin_session)
            .json(params)
            .await
    } else {
        res
    }
}

/// Publishes an event by PID.
/// Attempts the v1.3 endpoint `/api/v1/admin/events/{event_pid}/publish` first;
/// falls back to `/api/v1/events/{event_pid}/publish` if not mounted.
pub async fn publish_event(
    server: &TestServer,
    admin_session: &TestSession,
    event_pid: &str,
) -> TestResponse {
    let admin_url = format!("/api/v1/admin/events/{event_pid}/publish");
    let res = server.post(&admin_url).with_session(admin_session).await;

    if res.status_code() == StatusCode::NOT_FOUND
        || res.status_code() == StatusCode::METHOD_NOT_ALLOWED
    {
        let legacy_url = format!("/api/v1/events/{event_pid}/publish");
        server.post(&legacy_url).with_session(admin_session).await
    } else {
        res
    }
}

/// Creates a published event and returns its UUID string along with the publish response.
pub async fn create_published_event(
    server: &TestServer,
    admin_session: &TestSession,
    params: &CreateTestEventParams,
) -> (String, TestResponse) {
    let draft_res = create_draft_event(server, admin_session, params).await;
    assert_status_code(&draft_res, 201);

    let draft_json: Value = draft_res.json();
    let event_pid = draft_json["id"]
        .as_str()
        .expect("missing id in event create response")
        .to_string();

    let publish_res = publish_event(server, admin_session, &event_pid).await;
    (event_pid, publish_res)
}

// ---------------------------------------------------------------------------------------------
// Request Helpers
// ---------------------------------------------------------------------------------------------

/// Sends a GET request to the test server with an optional session cookie.
pub async fn send_get(
    server: &TestServer,
    path: &str,
    session: Option<&TestSession>,
) -> TestResponse {
    let mut req = server.get(path);
    if let Some(s) = session {
        req = req.with_session(s);
    }
    req.await
}

/// Sends a POST request to the test server with a JSON body and session/guest CSRF headers.
pub async fn send_post<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    session: Option<&TestSession>,
) -> TestResponse {
    let req = if let Some(s) = session {
        server.post(path).with_session(s)
    } else {
        let guest = fetch_guest_csrf(server).await;
        server.post(path).with_guest_csrf(&guest)
    };
    req.json(body).await
}

/// Sends a PATCH request to the test server with a JSON body and session/guest CSRF headers.
pub async fn send_patch<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    session: Option<&TestSession>,
) -> TestResponse {
    let req = if let Some(s) = session {
        server.patch(path).with_session(s)
    } else {
        let guest = fetch_guest_csrf(server).await;
        server.patch(path).with_guest_csrf(&guest)
    };
    req.json(body).await
}

/// Sends a PUT request to the test server with a JSON body and session/guest CSRF headers.
pub async fn send_put<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    session: Option<&TestSession>,
) -> TestResponse {
    let req = if let Some(s) = session {
        server.put(path).with_session(s)
    } else {
        let guest = fetch_guest_csrf(server).await;
        server.put(path).with_guest_csrf(&guest)
    };
    req.json(body).await
}

/// Sends a DELETE request to the test server with session/guest CSRF headers.
pub async fn send_delete(
    server: &TestServer,
    path: &str,
    session: Option<&TestSession>,
) -> TestResponse {
    let req = if let Some(s) = session {
        server.delete(path).with_session(s)
    } else {
        let guest = fetch_guest_csrf(server).await;
        server.delete(path).with_guest_csrf(&guest)
    };
    req.await
}

/// Ergonomic test client holding an optional HttpOnly session + CSRF handle for repeated requests.
pub struct TestClient<'a> {
    server: &'a TestServer,
    session: Option<TestSession>,
}

impl<'a> TestClient<'a> {
    #[must_use]
    pub fn new(server: &'a TestServer, session: Option<&TestSession>) -> Self {
        Self {
            server,
            session: session.cloned(),
        }
    }

    pub async fn get(&self, path: &str) -> TestResponse {
        send_get(self.server, path, self.session.as_ref()).await
    }

    pub async fn post<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_post(self.server, path, body, self.session.as_ref()).await
    }

    pub async fn patch<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_patch(self.server, path, body, self.session.as_ref()).await
    }

    pub async fn put<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_put(self.server, path, body, self.session.as_ref()).await
    }

    pub async fn delete(&self, path: &str) -> TestResponse {
        send_delete(self.server, path, self.session.as_ref()).await
    }
}

// ---------------------------------------------------------------------------------------------
// Response Assertion Helpers
// ---------------------------------------------------------------------------------------------

/// Structure representing a deserialized `ErrorDetail` response from Loco.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ParsedErrorDetail {
    pub error: Option<String>,
    pub description: Option<String>,
    pub errors: Option<Value>,
}

/// Asserts that a response matches the expected [`StatusCode`].
pub fn assert_status(response: &TestResponse, expected: StatusCode) {
    assert_eq!(
        response.status_code(),
        expected,
        "Expected HTTP status {}, but got {}. Body:\n{}",
        expected,
        response.status_code(),
        response.text()
    );
}

/// Asserts that a response matches the expected numeric status code.
pub fn assert_status_code(response: &TestResponse, expected_code: u16) {
    assert_eq!(
        response.status_code().as_u16(),
        expected_code,
        "Expected HTTP status code {}, but got {}. Body:\n{}",
        expected_code,
        response.status_code().as_u16(),
        response.text()
    );
}

/// Parses the response body as [`ParsedErrorDetail`].
#[must_use]
pub fn parse_error_detail(response: &TestResponse) -> ParsedErrorDetail {
    response.json::<ParsedErrorDetail>()
}

/// Asserts that the response has the given error code in its `ErrorDetail`.
pub fn assert_error_code(response: &TestResponse, expected_code: &str) {
    let detail = parse_error_detail(response);
    assert_eq!(
        detail.error.as_deref(),
        Some(expected_code),
        "Expected error code '{}', but got '{:?}'. Body:\n{}",
        expected_code,
        detail.error,
        response.text()
    );
}

/// Deserializes the JSON body of a response into type `T`.
pub fn parse_json<T: DeserializeOwned>(response: &TestResponse) -> T {
    response.json::<T>()
}

// ---------------------------------------------------------------------------------------------
// v1.4 approval-based attendee registration helpers (API-17, API-20, API-50, API-51)
// ---------------------------------------------------------------------------------------------

/// A valid application `reason` (10..=1000 characters after trim, design 8.7.1).
pub const VALID_REASON: &str = "I would like to attend to learn from the community.";

/// The JSON body of a valid application (API-17).
#[must_use]
pub fn apply_body() -> Value {
    json!({ "reason": VALID_REASON })
}

/// Submits an attendee application (API-17) with a valid `reason`.
pub async fn apply_registration(
    server: &TestServer,
    event_pid: &str,
    session: &TestSession,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/events/{event_pid}/registrations"),
        &apply_body(),
        Some(session),
    )
    .await
}

/// Withdraws a `pending` application or cancels a `registered` one (API-20).
pub async fn cancel_registration(
    server: &TestServer,
    registration_id: &str,
    session: &TestSession,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/me/registrations/{registration_id}/cancel"),
        &json!({}),
        Some(session),
    )
    .await
}

/// Approves an application as an Admin (API-50). The Admin must not be the applicant.
pub async fn approve_registration(
    server: &TestServer,
    registration_id: &str,
    admin_session: &TestSession,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/approve"),
        &json!({}),
        Some(admin_session),
    )
    .await
}

/// Rejects an application as an Admin (API-51) with a mandatory `review_note`.
pub async fn reject_registration(
    server: &TestServer,
    registration_id: &str,
    admin_session: &TestSession,
    review_note: &str,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/reject"),
        &json!({ "review_note": review_note }),
        Some(admin_session),
    )
    .await
}

/// Approves a pending application past the `N` target or room limit (API-50 with
/// `confirm_over_limit`).
pub async fn approve_registration_confirmed(
    server: &TestServer,
    registration_id: &str,
    admin_session: &TestSession,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/approve"),
        &json!({ "confirm_over_limit": true }),
        Some(admin_session),
    )
    .await
}

pub async fn apply_pending(server: &TestServer, event_pid: &str, session: &TestSession) -> String {
    let res = apply_registration(server, event_pid, session).await;
    assert_status_code(&res, 201);
    let body: Value = res.json();
    assert_eq!(
        body["status"], "pending",
        "API-17 creates a pending application"
    );
    body["id"]
        .as_str()
        .expect("registration id in API-17 response")
        .to_string()
}

/// Applies and has `admin_session` approve it (asserting `201 pending` then `200 registered`);
/// returns the registration id. `admin_session` must belong to an Admin other than the applicant.
pub async fn apply_and_approve(
    server: &TestServer,
    event_pid: &str,
    user_session: &TestSession,
    admin_session: &TestSession,
) -> String {
    let id = apply_pending(server, event_pid, user_session).await;
    let res = approve_registration(server, &id, admin_session).await;
    assert_status_code(&res, 200);
    let body: Value = res.json();
    assert_eq!(body["status"], "registered", "API-50 confirms the seat");
    id
}

/// Reads the internal event counter directly because public API-15 deliberately masks it.
pub async fn registered_count(ctx: &AppContext, event_pid: &str) -> i64 {
    let stmt = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "SELECT registered_count::bigint FROM events WHERE pid = $1",
        vec![Uuid::parse_str(event_pid)
            .expect("event pid is a UUID")
            .into()],
    );
    let row = ctx
        .db
        .query_one_raw(stmt)
        .await
        .expect("read event registration counters")
        .expect("event exists");
    let registered: i64 = row.try_get_by_index(0).expect("registered_count column");
    registered
}
