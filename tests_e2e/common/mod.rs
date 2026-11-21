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

/// Test user details including authentication token.
#[derive(Debug, Clone)]
pub struct TestUser {
    pub id: i64,
    pub pid: Uuid,
    pub email: String,
    pub role: String,
    pub token: String,
}

impl TestUser {
    /// Returns the Authorization header string: `Bearer <token>`
    #[must_use]
    pub fn auth_header(&self) -> String {
        auth_header(&self.token)
    }
}

/// Formats an Authorization header value.
#[must_use]
pub fn auth_header(token: &str) -> String {
    format!("Bearer {token}")
}

/// Boots the test application and runs the given test callback.
pub async fn run_test<F, Fut>(test_fn: F)
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    request::<App, _, _>(test_fn).await;
}

/// Creates a test user directly in the database with the requested platform role (`user` or `admin`)
/// and generates a valid JWT token.
pub async fn create_user(ctx: &AppContext, role: &str) -> (UserModel, String) {
    let rand_id = Uuid::new_v4();
    let email = format!("test_{}@example.com", &rand_id.to_string()[..8]);
    let name = format!("Test User {}", &rand_id.to_string()[..8]);
    let now = Utc::now().fixed_offset();

    let active_user = UserActiveModel {
        email: Set(email),
        name: Set(name),
        password: Set(TEST_PASSWORD_HASH.to_string()),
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

    let auth_config = ctx
        .config
        .auth
        .as_ref()
        .expect("missing auth config in test context");
    let jwt = auth_config
        .jwt
        .as_ref()
        .expect("missing jwt config in auth config");
    let token = user
        .generate_jwt(&jwt.secret, jwt.expiration)
        .expect("failed to generate JWT for test user");

    (user, token)
}

/// Creates a test user and returns a structured [`TestUser`].
pub async fn create_test_user(ctx: &AppContext, role: &str) -> TestUser {
    let (user, token) = create_user(ctx, role).await;
    TestUser {
        id: user.id,
        pid: user.pid,
        email: user.email,
        role: user.role,
        token,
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
    pub cancellation_deadline: Option<String>,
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
            cancellation_deadline: Some((starts - chrono::Duration::hours(24)).to_rfc3339()),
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
        cancellation_deadline: Option<String>,
        speaker_application_closes_at: Option<String>,
        speaker_materials_closes_at: Option<String>,
    ) -> Self {
        self.registration_closes_at = registration_closes_at;
        self.cancellation_deadline = cancellation_deadline;
        self.speaker_application_closes_at = speaker_application_closes_at;
        self.speaker_materials_closes_at = speaker_materials_closes_at;
        self
    }
}

/// Creates a draft event using the admin API.
/// Attempts the v1.3 endpoint `/api/v1/admin/events` first; falls back to `/api/v1/events` if not mounted.
pub async fn create_draft_event(
    server: &TestServer,
    admin_token: &str,
    params: &CreateTestEventParams,
) -> TestResponse {
    let res = server
        .post("/api/v1/admin/events")
        .authorization_bearer(admin_token)
        .json(params)
        .await;

    if res.status_code() == StatusCode::NOT_FOUND
        || res.status_code() == StatusCode::METHOD_NOT_ALLOWED
    {
        server
            .post("/api/v1/events")
            .authorization_bearer(admin_token)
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
    admin_token: &str,
    event_pid: &str,
) -> TestResponse {
    let admin_url = format!("/api/v1/admin/events/{event_pid}/publish");
    let res = server
        .post(&admin_url)
        .authorization_bearer(admin_token)
        .await;

    if res.status_code() == StatusCode::NOT_FOUND
        || res.status_code() == StatusCode::METHOD_NOT_ALLOWED
    {
        let legacy_url = format!("/api/v1/events/{event_pid}/publish");
        server
            .post(&legacy_url)
            .authorization_bearer(admin_token)
            .await
    } else {
        res
    }
}

/// Creates a published event and returns its UUID string along with the publish response.
pub async fn create_published_event(
    server: &TestServer,
    admin_token: &str,
    params: &CreateTestEventParams,
) -> (String, TestResponse) {
    let draft_res = create_draft_event(server, admin_token, params).await;
    assert_status_code(&draft_res, 201);

    let draft_json: Value = draft_res.json();
    let event_pid = draft_json["id"]
        .as_str()
        .expect("missing id in event create response")
        .to_string();

    let publish_res = publish_event(server, admin_token, &event_pid).await;
    (event_pid, publish_res)
}

// ---------------------------------------------------------------------------------------------
// Request Helpers
// ---------------------------------------------------------------------------------------------

/// Sends a GET request to the test server with an optional bearer token.
pub async fn send_get(server: &TestServer, path: &str, token: Option<&str>) -> TestResponse {
    let mut req = server.get(path);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await
}

/// Sends a POST request to the test server with a JSON body and an optional bearer token.
pub async fn send_post<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    token: Option<&str>,
) -> TestResponse {
    let mut req = server.post(path).json(body);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await
}

/// Sends a PATCH request to the test server with a JSON body and an optional bearer token.
pub async fn send_patch<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    token: Option<&str>,
) -> TestResponse {
    let mut req = server.patch(path).json(body);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await
}

/// Sends a PUT request to the test server with a JSON body and an optional bearer token.
pub async fn send_put<T: Serialize>(
    server: &TestServer,
    path: &str,
    body: &T,
    token: Option<&str>,
) -> TestResponse {
    let mut req = server.put(path).json(body);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await
}

/// Sends a DELETE request to the test server with an optional bearer token.
pub async fn send_delete(server: &TestServer, path: &str, token: Option<&str>) -> TestResponse {
    let mut req = server.delete(path);
    if let Some(t) = token {
        req = req.authorization_bearer(t);
    }
    req.await
}

/// Ergonomic test client holding an optional auth token for repeated requests.
pub struct TestClient<'a> {
    server: &'a TestServer,
    token: Option<String>,
}

impl<'a> TestClient<'a> {
    #[must_use]
    pub fn new(server: &'a TestServer, token: Option<&str>) -> Self {
        Self {
            server,
            token: token.map(ToString::to_string),
        }
    }

    pub async fn get(&self, path: &str) -> TestResponse {
        send_get(self.server, path, self.token.as_deref()).await
    }

    pub async fn post<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_post(self.server, path, body, self.token.as_deref()).await
    }

    pub async fn patch<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_patch(self.server, path, body, self.token.as_deref()).await
    }

    pub async fn put<T: Serialize>(&self, path: &str, body: &T) -> TestResponse {
        send_put(self.server, path, body, self.token.as_deref()).await
    }

    pub async fn delete(&self, path: &str) -> TestResponse {
        send_delete(self.server, path, self.token.as_deref()).await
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
pub async fn apply_registration(server: &TestServer, event_pid: &str, token: &str) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/events/{event_pid}/registrations"),
        &apply_body(),
        Some(token),
    )
    .await
}

/// Withdraws a `pending` application or cancels a `registered` one (API-20).
pub async fn cancel_registration(
    server: &TestServer,
    registration_id: &str,
    token: &str,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/me/registrations/{registration_id}/cancel"),
        &json!({}),
        Some(token),
    )
    .await
}

/// Approves an application as an Admin (API-50). The Admin must not be the applicant.
pub async fn approve_registration(
    server: &TestServer,
    registration_id: &str,
    admin_token: &str,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/approve"),
        &json!({}),
        Some(admin_token),
    )
    .await
}

/// Rejects an application as an Admin (API-51) with a mandatory `review_note`.
pub async fn reject_registration(
    server: &TestServer,
    registration_id: &str,
    admin_token: &str,
    review_note: &str,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/reject"),
        &json!({ "review_note": review_note }),
        Some(admin_token),
    )
    .await
}

/// Applies (asserting `201 pending`) and returns the registration id.
/// Approves a pending application past the `N` target or room limit (API-50 with
/// `confirm_over_limit`).
pub async fn approve_registration_confirmed(
    server: &TestServer,
    registration_id: &str,
    admin_token: &str,
) -> TestResponse {
    send_post(
        server,
        &format!("/api/v1/admin/registrations/{registration_id}/approve"),
        &json!({ "confirm_over_limit": true }),
        Some(admin_token),
    )
    .await
}

pub async fn apply_pending(server: &TestServer, event_pid: &str, token: &str) -> String {
    let res = apply_registration(server, event_pid, token).await;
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

/// Applies and has `admin_token` approve it (asserting `201 pending` then `200 registered`);
/// returns the registration id. `admin_token` must belong to an Admin other than the applicant.
pub async fn apply_and_approve(
    server: &TestServer,
    event_pid: &str,
    user_token: &str,
    admin_token: &str,
) -> String {
    let id = apply_pending(server, event_pid, user_token).await;
    let res = approve_registration(server, &id, admin_token).await;
    assert_status_code(&res, 200);
    let body: Value = res.json();
    assert_eq!(body["status"], "registered", "API-50 confirms the seat");
    id
}

/// Reads the internal event counter directly because public API-15 deliberately masks it.
pub async fn registered_count(ctx: &AppContext, event_pid: &str) -> i64 {
    let stmt = Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "SELECT registered_count::bigint, general_registered_count::bigint FROM events WHERE pid = $1",
        vec![Uuid::parse_str(event_pid).expect("event pid is a UUID").into()],
    );
    let row = ctx
        .db
        .query_one_raw(stmt)
        .await
        .expect("read event registration counters")
        .expect("event exists");
    let registered: i64 = row.try_get_by_index(0).expect("registered_count column");
    let general_registered: i64 = row
        .try_get_by_index(1)
        .expect("general_registered_count column");
    assert_eq!(
        registered, general_registered,
        "event counters stay in sync"
    );
    registered
}
