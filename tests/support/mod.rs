//! Helpers shared by the integration tests.
// Not every test file uses every helper.
#![allow(dead_code)]

pub mod fake_smtp;
pub mod log_capture;
pub mod mock_oidc;
pub mod queue_harness;
pub mod testkit;
pub mod ux5_sql_counter;

pub use testkit::{app_server, execute, mock_server, request_was_accepted_seconds_ago};

use axum::http::{HeaderName, HeaderValue};
use chrono::Utc;
use event_platform::{
    models::{_entities::users, users::Model},
    services::tokens,
    views::auth::LoginResponse,
};
use loco_rs::{app::AppContext, hash, TestServer};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel};

pub const TEST_PASSWORD: &str = "correct horse battery staple";

/// Complete applicant profile (`occupation_status = working`) so fixtures can apply as attendee
/// or submit a speaker proposal; use the `*_without_profile` fixtures to test the gate itself.
fn with_complete_profile(mut am: users::ActiveModel) -> users::ActiveModel {
    am.occupation_status = Set(Some("working".to_string()));
    am.cloud_experience_band = Set(Some("1_3".to_string()));
    am.job_title = Set(Some("Cloud Engineer".to_string()));
    am.linkedin_url = Set(Some("https://www.linkedin.com/in/test-user".to_string()));
    am.facebook_url = Set(Some("https://www.facebook.com/test.user".to_string()));
    am
}

pub fn actor_from(
    user: &users::Model,
    role: event_platform::authz::Role,
) -> event_platform::authz::Actor {
    event_platform::authz::Actor {
        id: user.id,
        pid: user.pid,
        role,
        status: event_platform::authz::AccountStatus::Active,
    }
}

/// Insert a user directly (no API, no email) with a complete profile. `verified` sets
/// `email_verified_at`, `account_verification_method = 'email_link'`, and
/// `email_ownership_verified_at`.
pub async fn create_user(
    ctx: &AppContext,
    email: &str,
    password: &str,
    verified: bool,
) -> users::Model {
    insert_user(ctx, email, password, verified, with_complete_profile).await
}

/// Like [`create_user`] but the profile columns stay NULL (as after signup).
pub async fn create_user_without_profile(
    ctx: &AppContext,
    email: &str,
    password: &str,
    verified: bool,
) -> users::Model {
    insert_user(ctx, email, password, verified, |am| am).await
}

async fn insert_user(
    ctx: &AppContext,
    email: &str,
    password: &str,
    verified: bool,
    profile: impl FnOnce(users::ActiveModel) -> users::ActiveModel,
) -> users::Model {
    let now = Utc::now().fixed_offset();
    profile(users::ActiveModel {
        email: Set(email.to_string()),
        password: Set(Some(hash::hash_password(password).expect("hash password"))),
        name: Set("Test User".to_string()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verified_at: Set(verified.then_some(now)),
        account_verification_method: Set(verified.then(|| "email_link".to_string())),
        email_ownership_verified_at: Set(verified.then_some(now)),
        ..Default::default()
    })
    .insert(&ctx.db)
    .await
    .expect("insert user")
}

/// Insert an active user whose account is verified (`admin_manual`) with unproven mailbox ownership.
pub async fn create_manual_verified_user(
    ctx: &AppContext,
    email: &str,
    password: &str,
) -> users::Model {
    let now = Utc::now().fixed_offset();
    with_complete_profile(users::ActiveModel {
        email: Set(email.to_string()),
        password: Set(Some(hash::hash_password(password).expect("hash password"))),
        name: Set("Manual User".to_string()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verified_at: Set(Some(now)),
        account_verification_method: Set(Some("admin_manual".to_string())),
        email_ownership_verified_at: Set(None),
        ..Default::default()
    })
    .insert(&ctx.db)
    .await
    .expect("insert manual-verified user")
}

/// Insert an active legacy-verified user (`method = NULL`, `email_ownership_verified_at = NULL`).
pub async fn create_legacy_verified_user(
    ctx: &AppContext,
    email: &str,
    password: &str,
) -> users::Model {
    let now = Utc::now().fixed_offset();
    with_complete_profile(users::ActiveModel {
        email: Set(email.to_string()),
        password: Set(Some(hash::hash_password(password).expect("hash password"))),
        name: Set("Legacy User".to_string()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verified_at: Set(Some(now)),
        account_verification_method: Set(None),
        email_ownership_verified_at: Set(None),
        ..Default::default()
    })
    .insert(&ctx.db)
    .await
    .expect("insert legacy-verified user")
}

pub const TEST_ORIGIN: &str = "http://localhost:3000";

#[derive(Debug, Clone)]
pub struct GuestCsrf {
    pub cookie_name: String,
    pub pre_id: String,
    pub csrf_token: String,
}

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

pub trait TestRequestSessionExt {
    #[must_use]
    fn with_session(self, session: &TestSession) -> Self;
    #[must_use]
    fn with_guest_csrf(self, guest: &GuestCsrf) -> Self;
    #[must_use]
    fn with_csrf_origin(self) -> Self;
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

    fn with_csrf_origin(self) -> Self {
        self.add_header("origin", TEST_ORIGIN)
    }
}

#[must_use]
pub fn all_set_cookies(response: &axum_test::TestResponse) -> Vec<String> {
    response
        .headers()
        .get_all(axum::http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect()
}

#[must_use]
pub fn find_set_cookie_header<'a>(headers: &'a [String], name: &str) -> Option<&'a str> {
    let prefix = format!("{name}=");
    headers
        .iter()
        .find(|raw| raw.starts_with(&prefix))
        .map(String::as_str)
}

#[must_use]
pub fn extract_cookie_value(headers: &[String], name: &str) -> Option<String> {
    let raw = find_set_cookie_header(headers, name)?;
    let pair = raw.split(';').next()?.trim();
    let (_, value) = pair.split_once('=')?;
    Some(value.to_string())
}

pub async fn fetch_guest_csrf(request: &TestServer) -> GuestCsrf {
    let response = request.get("/api/v1/auth/csrf").await;
    assert_eq!(
        response.status_code(),
        200,
        "GET /api/v1/auth/csrf failed: {}",
        response.text()
    );
    let set_cookies = all_set_cookies(&response);
    let pre_id = extract_cookie_value(&set_cookies, "eh_csrf_pre")
        .expect("missing eh_csrf_pre Set-Cookie from /api/v1/auth/csrf");
    let body: serde_json::Value = serde_json::from_str(&response.text()).expect("csrf json body");
    let csrf_token = body["csrf_token"]
        .as_str()
        .expect("csrf_token in response")
        .to_string();
    GuestCsrf {
        cookie_name: "eh_csrf_pre".to_string(),
        pre_id,
        csrf_token,
    }
}

pub async fn guest_post<B: serde::Serialize>(
    request: &TestServer,
    path: &str,
    body: &B,
) -> axum_test::TestResponse {
    let guest = fetch_guest_csrf(request).await;
    request.post(path).with_guest_csrf(&guest).json(body).await
}

pub fn extract_session_from_login_response(
    response: &axum_test::TestResponse,
    cookie_name: &str,
) -> TestSession {
    let set_cookies = all_set_cookies(response);
    let secret = extract_cookie_value(&set_cookies, cookie_name)
        .unwrap_or_else(|| panic!("missing {cookie_name} Set-Cookie: {set_cookies:?}"));
    let body: LoginResponse = serde_json::from_str(&response.text()).expect("login/session body");
    TestSession {
        cookie_name: cookie_name.to_string(),
        secret,
        csrf_token: body.csrf_token,
    }
}

/// Insert an active server-side session directly in Postgres and issue a matching session CSRF
/// token for tests that seed users without calling HTTP `/login`.
pub async fn create_session_for_user(ctx: &AppContext, user: &users::Model) -> TestSession {
    let settings = event_platform::settings::AppSettings::from_config(&ctx.config)
        .expect("app settings from config");
    let created = event_platform::models::user_sessions::create(
        &ctx.db,
        user.id,
        settings.auth_session.ttl_seconds,
    )
    .await
    .expect("insert test user_session");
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

/// Log in through the API (`GET /auth/csrf` + `POST /auth/login`) and return the HttpOnly session
/// cookie + CSRF token handle.
pub async fn login(request: &TestServer, email: &str, password: &str) -> TestSession {
    let guest = fetch_guest_csrf(request).await;
    let response = request
        .post("/api/v1/auth/login")
        .with_guest_csrf(&guest)
        .json(&serde_json::json!({ "email": email, "password": password }))
        .await;
    assert_eq!(
        response.status_code(),
        200,
        "login failed: {}",
        response.text()
    );
    let raw_json: serde_json::Value =
        serde_json::from_str(&response.text()).expect("login json value");
    assert!(
        raw_json.get("access_token").is_none() && raw_json.get("refresh_token").is_none(),
        "login JSON must not leak tokens: {raw_json}"
    );
    extract_session_from_login_response(&response, "eh_session")
}

pub fn session_cookie_header(session: &TestSession) -> (HeaderName, HeaderValue) {
    (
        HeaderName::from_static("cookie"),
        HeaderValue::from_str(&session.cookie_value()).expect("cookie header value"),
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
    am.email_verification_purpose = Set(Some("account_verification".to_string()));
    am.email_ownership_request_tv = Set(None);
    am.email_verification_token = Set(Some(digest));
    am.email_verification_sent_at = Set(Some(
        (Utc::now() - chrono::Duration::hours(sent_hours_ago)).fixed_offset(),
    ));
    am.update(&ctx.db).await.expect("plant verification token");
    raw.expose().to_string()
}

/// Plant an email ownership challenge token bound to `user.token_version`. Returns the raw token.
pub async fn plant_ownership_token(
    ctx: &AppContext,
    user: &users::Model,
    sent_hours_ago: i64,
) -> String {
    let (raw, digest) = tokens::generate();
    let current = reload(ctx, user.id).await;
    let tv = current.token_version;
    let mut am = current.into_active_model();
    am.email_verification_purpose = Set(Some("email_ownership".to_string()));
    am.email_ownership_request_tv = Set(Some(tv));
    am.email_verification_token = Set(Some(digest));
    am.email_verification_sent_at = Set(Some(
        (Utc::now() - chrono::Duration::hours(sent_hours_ago)).fixed_offset(),
    ));
    am.update(&ctx.db).await.expect("plant ownership token");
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

/// Insert a verified user and set its role by SQL (`"user"` or `"admin"`).
pub async fn create_with_role(ctx: &AppContext, email: &str, role: &str) -> users::Model {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    execute(
        ctx,
        "UPDATE users SET role = $1 WHERE id = $2",
        vec![role.into(), user.id.into()],
    )
    .await;
    reload(ctx, user.id).await
}

pub async fn create_admin(ctx: &AppContext, email: &str) -> users::Model {
    create_with_role(ctx, email, "admin").await
}

/// Build an `INSERT INTO events` statement from sensible defaults (draft, in person, starts
/// tomorrow). `overrides` replaces a column's SQL literal or adds a column, so a test states only
/// what it cares about. Raw SQL on purpose: it bypasses model hooks and API rules.
pub fn event_insert_sql(created_by: i64, overrides: &[(&str, &str)]) -> String {
    build_event_insert_sql(created_by, overrides, true)
}

/// [`event_insert_sql`] without the `venue_capacity_limit` default, for migration suites that run
/// against a schema older than `m20261901` (the column does not exist there yet).
pub fn event_insert_sql_without_venue_limit(created_by: i64, overrides: &[(&str, &str)]) -> String {
    build_event_insert_sql(created_by, overrides, false)
}

fn build_event_insert_sql(
    created_by: i64,
    overrides: &[(&str, &str)],
    default_venue_limit: bool,
) -> String {
    let created = created_by.to_string();
    let mut cols: Vec<(String, String)> = [
        ("pid", "gen_random_uuid()"),
        ("title", "'Rust meetup'"),
        ("description", "'Description'"),
        ("starts_at", "now() + interval '1 day'"),
        ("ends_at", "now() + interval '1 day 2 hours'"),
        ("location_type", "'in_person'"),
        ("venue_name", "'Venue'"),
        ("capacity", "10"),
        ("created_by", created.as_str()),
        ("status", "'draft'"),
    ]
    .iter()
    .map(|(c, v)| ((*c).to_string(), (*v).to_string()))
    .collect();
    for (col, value) in overrides {
        if let Some(entry) = cols.iter_mut().find(|(c, _)| c == col) {
            entry.1 = (*value).to_string();
        } else {
            cols.push(((*col).to_string(), (*value).to_string()));
        }
    }
    // `venue_capacity_limit` is NOT NULL (curated registration). The column maximum keeps the
    // behaviour the old NULL had: the global `max_venue_capacity` setting is the effective limit.
    if default_venue_limit && !cols.iter().any(|(c, _)| c == "venue_capacity_limit") {
        cols.push(("venue_capacity_limit".to_string(), "100000".to_string()));
    }
    let names: Vec<&str> = cols.iter().map(|(c, _)| c.as_str()).collect();
    let values: Vec<&str> = cols.iter().map(|(_, v)| v.as_str()).collect();
    format!(
        "INSERT INTO events ({}) VALUES ({})",
        names.join(", "),
        values.join(", ")
    )
}

/// A body that passes every rule of `POST /events`: an in-person draft a week from now, 2 hours
/// long, capacity 50. Tests change the keys they care about.
pub fn valid_event_body() -> serde_json::Value {
    let starts = Utc::now() + chrono::Duration::days(7);
    let ends = starts + chrono::Duration::hours(2);
    let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    serde_json::json!({
        "title": "Rust in production",
        "description": "Lessons from three years of running Rust services.",
        "starts_at": fmt(starts),
        "ends_at": fmt(ends),
        "timezone": "Asia/Ho_Chi_Minh",
        "location": {
            "type": "in_person",
            "venue_name": "Room 301",
            "venue_address": "123 Main Street"
        },
        "capacity": 50
    })
}

/// An event row by pid (panics when it does not exist).
pub async fn row(ctx: &AppContext, pid: &str) -> event_platform::models::_entities::events::Model {
    use sea_orm::{ColumnTrait, QueryFilter};
    event_platform::models::_entities::events::Entity::find()
        .filter(
            event_platform::models::_entities::events::Column::Pid
                .eq(uuid::Uuid::parse_str(pid).unwrap()),
        )
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("event exists")
}

/// Insert an event by SQL and return its pid. `status` is one of the four states; the columns the
/// state needs are filled in. `extra` overrides or adds columns (SQL literals).
pub async fn insert_event(
    ctx: &AppContext,
    created_by: i64,
    status: &str,
    extra: &[(&str, &str)],
) -> String {
    let status_literal = format!("'{status}'");
    let mut overrides: Vec<(&str, &str)> = vec![("status", status_literal.as_str())];
    match status {
        "published" => overrides.push(("published_at", "now()")),
        "cancelled" => overrides.extend([
            ("published_at", "now()"),
            ("cancelled_at", "now()"),
            ("cancellation_reason", "'was cancelled'"),
        ]),
        "completed" => overrides.extend([
            ("published_at", "now() - interval '4 days'"),
            ("completed_at", "now()"),
            ("starts_at", "now() - interval '3 days'"),
            ("ends_at", "now() - interval '3 days' + interval '2 hours'"),
        ]),
        _ => {}
    }
    overrides.extend_from_slice(extra);
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        event_insert_sql(created_by, &overrides)
    );
    let row = ctx
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            sql,
        ))
        .await
        .expect("insert event")
        .expect("returning row");
    row.try_get::<String>("", "pid").unwrap()
}

/// Build an `INSERT INTO event_participations` statement (type `attendee`, status `registered`).
/// `overrides` replaces a column's SQL literal or adds a column. Raw SQL on purpose: it bypasses
/// model hooks, the service rules and the `events.registered_count` / `approved_speaker_count` bump.
pub fn registration_insert_sql(event_id: i64, user_id: i64, overrides: &[(&str, &str)]) -> String {
    let event = event_id.to_string();
    let user = user_id.to_string();
    let mut cols: Vec<(String, String)> = [
        ("pid", "gen_random_uuid()"),
        ("event_id", event.as_str()),
        ("user_id", user.as_str()),
        ("participation_type", "'attendee'"),
        ("status", "'registered'"),
    ]
    .iter()
    .map(|(c, v)| ((*c).to_string(), (*v).to_string()))
    .collect();
    for (col, value) in overrides {
        if let Some(entry) = cols.iter_mut().find(|(c, _)| c == col) {
            entry.1 = (*value).to_string();
        } else {
            cols.push(((*col).to_string(), (*value).to_string()));
        }
    }
    let names: Vec<&str> = cols.iter().map(|(c, _)| c.as_str()).collect();
    let values: Vec<&str> = cols.iter().map(|(_, v)| v.as_str()).collect();
    format!(
        "INSERT INTO event_participations ({}) VALUES ({})",
        names.join(", "),
        values.join(", ")
    )
}

/// Build an `INSERT` for `table` from `defaults`, with `overrides` replacing a column's SQL
/// literal or adding a column. Raw SQL on purpose: it bypasses model hooks and services.
fn insert_sql(table: &str, defaults: &[(&str, &str)], overrides: &[(&str, &str)]) -> String {
    let mut cols: Vec<(String, String)> = defaults
        .iter()
        .map(|(c, v)| ((*c).to_string(), (*v).to_string()))
        .collect();
    for (col, value) in overrides {
        if let Some(entry) = cols.iter_mut().find(|(c, _)| c == col) {
            entry.1 = (*value).to_string();
        } else {
            cols.push(((*col).to_string(), (*value).to_string()));
        }
    }
    let names: Vec<&str> = cols.iter().map(|(c, _)| c.as_str()).collect();
    let values: Vec<&str> = cols.iter().map(|(_, v)| v.as_str()).collect();
    format!(
        "INSERT INTO {table} ({}) VALUES ({})",
        names.join(", "),
        values.join(", ")
    )
}

/// `INSERT INTO notification_preferences` (type `event_published`, enabled).
pub fn preference_insert_sql(user_id: i64, overrides: &[(&str, &str)]) -> String {
    let user = user_id.to_string();
    insert_sql(
        "notification_preferences",
        &[
            ("user_id", user.as_str()),
            ("notification_type", "'event_published'"),
            ("email_enabled", "true"),
            ("consented_at", "now()"),
        ],
        overrides,
    )
}

/// `INSERT INTO outbox_events` (a `pending` `event.published` row with a random dedupe key and
/// `fanout_upper_bound` 1000).
pub fn outbox_insert_sql(aggregate_id: i64, overrides: &[(&str, &str)]) -> String {
    let aggregate = aggregate_id.to_string();
    insert_sql(
        "outbox_events",
        &[
            ("event_type", "'event.published'"),
            ("aggregate_type", "'event'"),
            ("aggregate_id", aggregate.as_str()),
            ("dedupe_key", "gen_random_uuid()::text"),
            ("fanout_upper_bound", "1000"),
        ],
        overrides,
    )
}

/// `INSERT INTO email_notifications` (a `pending` `event_published` row with a random pid and
/// dedupe key). `event_id` is left NULL unless overridden.
pub fn email_notification_insert_sql(user_id: i64, overrides: &[(&str, &str)]) -> String {
    let user = user_id.to_string();
    insert_sql(
        "email_notifications",
        &[
            ("pid", "gen_random_uuid()"),
            ("notification_type", "'event_published'"),
            ("user_id", user.as_str()),
            ("recipient_email", "'recipient@example.test'"),
            ("dedupe_key", "gen_random_uuid()::text"),
        ],
        overrides,
    )
}

/// Decoded inline QR email MIME structure returned by [`extract_inline_qr_mime`].
pub struct ExtractedInlineQrMail {
    pub content_id: String,
    pub text: String,
    pub html: String,
    pub png_bytes: Vec<u8>,
    pub qr_payload: String,
}

/// Decode a QR PNG byte slice via independent `rqrr` grayscale detector.
pub fn decode_qr_png_bytes(png_bytes: &[u8]) -> String {
    assert!(
        png_bytes.len() >= 8 && &png_bytes[..8] == b"\x89PNG\r\n\x1a\n",
        "expected PNG magic header"
    );
    let gray = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .expect("decode PNG image")
        .into_luma8();
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    let grids = prepared.detect_grids();
    assert_eq!(grids.len(), 1, "expected 1 QR code in PNG");
    let (_meta, payload) = grids[0].decode().expect("decode QR code");
    payload
}

/// Parse raw RFC 5322 email bytes into MIME parts, verify `multipart/alternative` ->
/// [`text/plain`, `multipart/related` -> (`text/html`, inline `image/png` with `Content-ID`)],
/// assert `<img src="cid:...">` matches, and decode the QR PNG via `rqrr`.
pub fn extract_inline_qr_mime(raw: &[u8]) -> ExtractedInlineQrMail {
    let parsed = mailparse::parse_mail(raw).expect("parse MIME");
    assert_eq!(
        parsed.ctype.mimetype, "multipart/alternative",
        "expected top-level multipart/alternative, got {}",
        parsed.ctype.mimetype
    );
    assert_eq!(parsed.subparts.len(), 2, "expected text + related parts");
    let plain_part = &parsed.subparts[0];
    assert_eq!(plain_part.ctype.mimetype, "text/plain");
    let text = plain_part.get_body().expect("plain body");

    let related_part = &parsed.subparts[1];
    assert_eq!(related_part.ctype.mimetype, "multipart/related");
    assert_eq!(
        related_part.subparts.len(),
        2,
        "expected html + single inline QR image in multipart/related"
    );
    let html_part = &related_part.subparts[0];
    let img_part = &related_part.subparts[1];
    assert_eq!(html_part.ctype.mimetype, "text/html");
    assert_eq!(img_part.ctype.mimetype, "image/png");
    let html = html_part.get_body().expect("html body");

    let disp = img_part.get_content_disposition();
    assert_eq!(disp.disposition, mailparse::DispositionType::Inline);

    let cid_raw = img_part
        .headers
        .iter()
        .find(|h| h.get_key().eq_ignore_ascii_case("Content-ID"))
        .map(|h| h.get_value())
        .expect("Content-ID header on inline QR image");
    let content_id = cid_raw
        .trim()
        .trim_matches(|c| c == '<' || c == '>')
        .to_string();
    assert!(
        html.contains(&format!("src=\"cid:{content_id}\"")),
        "HTML must reference inline Content-ID cid:{content_id}: {html}"
    );
    assert!(
        !html.contains("data:image/"),
        "HTML must never use data: URI"
    );
    assert!(
        !html.contains("EH1:"),
        "HTML text must never echo raw QR payload"
    );

    let png_bytes = img_part.get_body_raw().expect("inline QR PNG bytes");
    let qr_payload = decode_qr_png_bytes(&png_bytes);
    ExtractedInlineQrMail {
        content_id,
        text,
        html,
        png_bytes,
        qr_payload,
    }
}
