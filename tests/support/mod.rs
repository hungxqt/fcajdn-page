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
        password: Set(hash::hash_password(password).expect("hash password")),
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
        password: Set(hash::hash_password(password).expect("hash password")),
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
        password: Set(hash::hash_password(password).expect("hash password")),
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
    let has_reg = cols.iter().any(|(c, _)| c == "registered_count");
    let has_gen = cols.iter().any(|(c, _)| c == "general_registered_count");
    let has_ext = cols.iter().any(|(c, _)| c == "extra_registered_count");
    if has_reg && !has_gen && !has_ext {
        let reg_val = cols
            .iter()
            .find(|(c, _)| c == "registered_count")
            .unwrap()
            .1
            .clone();
        cols.push(("general_registered_count".to_string(), reg_val));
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
    let ptype = cols
        .iter()
        .find(|(c, _)| c == "participation_type")
        .map(|(_, v)| v.as_str())
        .unwrap_or("'attendee'");
    let pstatus = cols
        .iter()
        .find(|(c, _)| c == "status")
        .map(|(_, v)| v.as_str())
        .unwrap_or("'registered'");
    let has_cap_source = cols.iter().any(|(c, _)| c == "capacity_source");
    if !has_cap_source && ptype == "'attendee'" && pstatus == "'registered'" {
        cols.push(("capacity_source".to_string(), "'general'".to_string()));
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
