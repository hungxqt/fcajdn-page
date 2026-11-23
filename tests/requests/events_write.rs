//! Endpoints #26 to #30 (design 8.6.3 to 8.6.7, TC-AZ-01..04, 06, TC-PUB-01, 03).

use event_platform::{
    app::App,
    models::{
        _entities::{event_banners, events, users},
        events::Model as EventModel,
    },
    services::ops,
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, QueryFilter, Statement,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, valid_event_body, TEST_PASSWORD,
};

const BASE: &str = "/api/v1/admin/events";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn send(
    request: &TestServer,
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> (u16, Value) {
    let mut builder = match method {
        "POST" => request.post(path),
        "PATCH" => request.patch(path),
        "DELETE" => request.delete(path),
        other => panic!("method {other}"),
    }
    .authorization_bearer(token);
    if let Some(body) = body {
        builder = builder.json(body);
    }
    let response = builder.await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn post(request: &TestServer, token: &str, path: &str, body: &Value) -> (u16, Value) {
    send(request, "POST", path, token, Some(body)).await
}

async fn patch(request: &TestServer, token: &str, id: &str, body: &Value) -> (u16, Value) {
    send(request, "PATCH", &format!("{BASE}/{id}"), token, Some(body)).await
}

async fn publish(request: &TestServer, token: &str, id: &str) -> (u16, Value) {
    send(
        request,
        "POST",
        &format!("{BASE}/{id}/publish"),
        token,
        None,
    )
    .await
}

async fn cancel(request: &TestServer, token: &str, id: &str, reason: &Value) -> (u16, Value) {
    post(request, token, &format!("{BASE}/{id}/cancel"), reason).await
}

/// Error code and the `errors` object of a failed response.
fn code(body: &Value) -> &str {
    body["error"].as_str().unwrap_or_default()
}

/// The first `code` reported under `errors.<field>`.
fn field_code(body: &Value, field: &str) -> String {
    body["errors"][field][0]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("no error for {field}: {body}"))
        .to_string()
}

async fn maybe_row(ctx: &AppContext, pid: &str) -> Option<events::Model> {
    events::Entity::find()
        .filter(events::Column::Pid.eq(uuid::Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
}

async fn event_count(ctx: &AppContext) -> u64 {
    events::Entity::find().count(&ctx.db).await.unwrap()
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

/// Create a draft through the API as `token` and return its id.
async fn create_via_api(request: &TestServer, token: &str, body: &Value) -> String {
    let (status, resp) = post(request, token, BASE, body).await;
    assert_eq!(status, 201, "{resp}");
    resp["id"].as_str().unwrap().to_string()
}

// ---------------------------------------------------------------------------------------------
// create
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn admin_creates_a_draft() {
    request::<App, _, _>(|request, ctx| async move {
        let (user, token) = admin(&request, &ctx, "lan@example.com").await;
        let response = request
            .post(BASE)
            .authorization_bearer(&token)
            .json(&valid_event_body())
            .await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        let body = json_body(&response.text());
        let id = body["id"].as_str().unwrap();
        assert_eq!(
            response.header("location").to_str().unwrap(),
            format!("/api/v1/admin/events/{id}")
        );

        // The v1.10 AdminEventView key set, nulls present, no numeric ids.
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "active_allocated_extra_count",
                "allocated_extra_count",
                "approved_speaker_count",
                "banner",
                "banner_version",
                "cancellation_deadline",
                "cancellation_reason",
                "cancelled_at",
                "capacity",
                "created_at",
                "description",
                "effective_capacity",
                "eligible_general_pending_count",
                "ends_at",
                "extra_registered_count",
                "general_registered_count",
                "has_recap",
                "has_recording",
                "id",
                "intake_questions",
                "location",
                "max_speakers",
                "pending_application_count",
                "published_at",
                "recap_markdown",
                "recording_url",
                "registered_count",
                "registration_closes_at",
                "registration_window",
                "seats_remaining",
                "speaker_application_window",
                "speaker_materials_closes_at",
                "stale_pending_count",
                "stalled_pending_count",
                "starts_at",
                "status",
                "timezone",
                "title",
                "total_registered_count",
                "updated_at",
                "venue_capacity_limit",
                "viewer",
                "waitlisted_count"
            ]
        );
        assert_eq!(body["pending_application_count"], 0);
        assert_eq!(body["registration_window"]["is_open"], false);
        assert!(body["registration_window"]["closes_at"].is_null());
        assert_eq!(body["status"], "draft");
        assert_eq!(body["title"], "Rust in production");
        assert_eq!(body["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(body["capacity"], 50);
        assert_eq!(body["registered_count"], 0);
        assert_eq!(body["seats_remaining"], 50);
        // v1.10 new fields on a fresh draft.
        assert_eq!(body["venue_capacity_limit"], Value::Null);
        assert_eq!(body["general_registered_count"], 0);
        assert_eq!(body["extra_registered_count"], 0);
        assert_eq!(body["total_registered_count"], 0);
        assert_eq!(body["allocated_extra_count"], 0);
        assert_eq!(body["active_allocated_extra_count"], 0);
        assert_eq!(body["effective_capacity"], 50);
        assert_eq!(body["eligible_general_pending_count"], 0);
        assert_eq!(body["stalled_pending_count"], 0);
        assert_eq!(body["stale_pending_count"], 0);
        assert_eq!(body["published_at"], Value::Null);
        assert_eq!(body["registration_closes_at"], Value::Null);
        assert_eq!(body["speaker_materials_closes_at"], Value::Null);
        assert_eq!(body["max_speakers"], Value::Null);
        assert_eq!(body["approved_speaker_count"], 0);
        assert_eq!(
            body["speaker_application_window"],
            json!({"enabled": true, "closes_at": null, "is_open": false})
        );
        assert_eq!(body["location"]["type"], "in_person");
        assert_eq!(body["location"]["venue_name"], "Room 301");
        assert_eq!(body["location"]["online_url"], Value::Null);
        assert_eq!(
            body["viewer"],
            json!({"participation": null, "can_manage": true, "can_join_waitlist": false, "staff_role": null})
        );
        assert!(body["starts_at"].as_str().unwrap().ends_with('Z'));
        assert!(body["created_at"].as_str().unwrap().ends_with('Z'));

        // Row.
        assert_eq!(event_count(&ctx).await, 1);
        let event = row(&ctx, id).await;
        assert_eq!(event.status, "draft");
        assert_eq!(event.created_by, user.id);
        assert_eq!(event.registered_count, 0);
        assert_eq!(event.approved_speaker_count, 0);
        assert_eq!(event.published_at, None);
        assert_eq!(event.timezone, "Asia/Ho_Chi_Minh");
        assert_eq!(event.capacity, 50);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_creates_with_speaker_window_and_limit() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, admin_token) = admin(&request, &ctx, "boss@example.com").await;

        // Defaults: speaker applications enabled, no max_speakers.
        let (status, body) = post(&request, &admin_token, BASE, &valid_event_body()).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(body["speaker_application_window"]["enabled"], true);
        assert_eq!(body["max_speakers"], Value::Null);
        assert_eq!(body["viewer"]["can_manage"], true);
        let event = row(&ctx, body["id"].as_str().unwrap()).await;
        assert!(event.speaker_applications_enabled);
        assert_eq!(event.max_speakers, None);
        assert_eq!(event.created_by, boss.id);

        // Explicit speaker window override and max_speakers.
        let mut with_speakers = valid_event_body();
        with_speakers["speaker_applications_enabled"] = json!(false);
        with_speakers["max_speakers"] = json!(5);
        let (status, body) = post(&request, &admin_token, BASE, &with_speakers).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(body["speaker_application_window"]["enabled"], false);
        assert_eq!(body["max_speakers"], 5);
        let event = row(&ctx, body["id"].as_str().unwrap()).await;
        assert!(!event.speaker_applications_enabled);
        assert_eq!(event.max_speakers, Some(5));
        assert_eq!(event.created_by, boss.id);
        assert_eq!(event_count(&ctx).await, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn create_validation_rules() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "lan@example.com").await;
        let in_days = |d: i64| {
            (chrono::Utc::now() + chrono::Duration::days(d))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        };
        // (mutation, field, code)
        let cases: Vec<(Value, &str, &str)> = vec![
            (json!({"title": "ab"}), "title", "length"),
            (json!({"title": "x".repeat(201)}), "title", "length"),
            (json!({"title": "   "}), "title", "length"),
            (json!({"description": ""}), "description", "length"),
            (
                json!({"description": "d".repeat(20_001)}),
                "description",
                "length",
            ),
            (
                json!({"timezone": "Mars/Base"}),
                "timezone",
                "invalid_timezone",
            ),
            (json!({"timezone": "utc+7"}), "timezone", "invalid_timezone"),
            (
                json!({"starts_at": in_days(-1), "ends_at": in_days(1)}),
                "starts_at",
                "starts_in_past",
            ),
            (
                json!({"ends_at": valid_event_body()["starts_at"].clone()}),
                "ends_at",
                "after_starts_at",
            ),
            (json!({"ends_at": in_days(1)}), "ends_at", "after_starts_at"),
            (
                json!({"registration_closes_at": in_days(8)}),
                "registration_closes_at",
                "deadline_after_start",
            ),
            (
                json!({"cancellation_deadline": in_days(8)}),
                "cancellation_deadline",
                "deadline_after_start",
            ),
            (json!({"capacity": 0}), "capacity", "range"),
            (json!({"capacity": 100_001}), "capacity", "range"),
            (json!({"capacity": -5}), "capacity", "range"),
            (
                json!({"location": {"type": "in_person"}}),
                "venue_name",
                "required_for_location_type",
            ),
            (
                json!({"location": {"type": "in_person", "venue_name": "   "}}),
                "venue_name",
                "required_for_location_type",
            ),
            (
                json!({"location": {"type": "online"}}),
                "online_url",
                "required_for_location_type",
            ),
            (
                json!({"location": {"type": "hybrid", "online_url": "https://x.example"}}),
                "venue_name",
                "required_for_location_type",
            ),
            (
                json!({"location": {"type": "hybrid", "venue_name": "V"}}),
                "online_url",
                "required_for_location_type",
            ),
            (
                json!({"location": {"type": "online", "online_url": "http://meet.example.com/x"}}),
                "online_url",
                "https_required",
            ),
            (
                json!({"location": {"type": "online", "online_url": "not a url"}}),
                "online_url",
                "url",
            ),
            (
                json!({"location": {"type": "online", "online_url":
                    format!("https://example.com/{}", "a".repeat(2048))}}),
                "online_url",
                "length",
            ),
            (
                json!({"location": {"type": "in_person", "venue_name": "v".repeat(201)}}),
                "venue_name",
                "length",
            ),
            (
                json!({"location": {"type": "in_person", "venue_name": "V",
                    "venue_address": "a".repeat(501)}}),
                "venue_address",
                "length",
            ),
            (
                json!({"location": {"type": "outdoor", "venue_name": "V"}}),
                "type",
                "invalid_location_type",
            ),
        ];
        for (mutation, field, expected) in cases {
            let mut body = valid_event_body();
            for (key, value) in mutation.as_object().unwrap() {
                body[key] = value.clone();
            }
            let (status, resp) = post(&request, &token, BASE, &body).await;
            assert_eq!(status, 400, "{mutation}: {resp}");
            assert_eq!(code(&resp), "validation_failed", "{mutation}: {resp}");
            assert_eq!(field_code(&resp, field), expected, "{mutation}: {resp}");
        }
        assert_eq!(event_count(&ctx).await, 0, "no rejected body wrote a row");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn create_missing_null_or_malformed_fields_are_invalid_request() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "lan@example.com").await;
        let removals = [
            "title",
            "description",
            "starts_at",
            "ends_at",
            "location",
            "capacity",
        ];
        for key in removals {
            let mut body = valid_event_body();
            body.as_object_mut().unwrap().remove(key);
            let (status, resp) = post(&request, &token, BASE, &body).await;
            assert_eq!(
                (status, code(&resp)),
                (400, "invalid_request"),
                "missing {key}"
            );
            let mut body = valid_event_body();
            body[key] = Value::Null;
            let (status, resp) = post(&request, &token, BASE, &body).await;
            assert_eq!(
                (status, code(&resp)),
                (400, "invalid_request"),
                "null {key}"
            );
        }
        // Location without its type, a non-RFC 3339 date, a fractional capacity.
        for mutation in [
            json!({"location": {"venue_name": "V"}}),
            json!({"starts_at": "next tuesday"}),
            json!({"capacity": 1.5}),
            json!({"capacity": "10"}),
        ] {
            let mut body = valid_event_body();
            for (key, value) in mutation.as_object().unwrap() {
                body[key] = value.clone();
            }
            let (status, resp) = post(&request, &token, BASE, &body).await;
            assert_eq!(
                (status, code(&resp)),
                (400, "invalid_request"),
                "{mutation}"
            );
        }
        assert_eq!(event_count(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn create_normalizes_location_timezone_and_offsets() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "lan@example.com").await;

        // Offsets are converted to UTC; strings are trimmed; timezone defaults to UTC.
        let mut body = valid_event_body();
        body["title"] = json!("  Padded title  ");
        body["starts_at"] = json!("2099-12-20T09:00:00+07:00");
        body["ends_at"] = json!("2099-12-20T11:30:00+07:00");
        body["registration_closes_at"] = json!("2099-12-20T00:00:00+07:00");
        body["cancellation_deadline"] = json!("2099-12-19T20:00:00-05:00");
        body.as_object_mut().unwrap().remove("timezone");
        body["location"] = json!({
            "type": "in_person",
            "venue_name": "  Room 1  ",
            "venue_address": "   ",
            "online_url": "https://ignored.example.com"
        });
        let (status, resp) = post(&request, &token, BASE, &body).await;
        assert_eq!(status, 201, "{resp}");
        assert_eq!(resp["title"], "Padded title");
        assert_eq!(resp["starts_at"], "2099-12-20T02:00:00Z");
        assert_eq!(resp["ends_at"], "2099-12-20T04:30:00Z");
        assert_eq!(resp["registration_closes_at"], "2099-12-19T17:00:00Z");
        assert_eq!(resp["cancellation_deadline"], "2099-12-20T01:00:00Z");
        assert_eq!(resp["timezone"], "UTC");
        assert_eq!(resp["location"]["venue_name"], "Room 1");
        assert_eq!(resp["location"]["venue_address"], Value::Null);
        assert_eq!(resp["location"]["online_url"], Value::Null);
        let event = row(&ctx, resp["id"].as_str().unwrap()).await;
        assert_eq!(
            event.starts_at.to_utc().to_rfc3339(),
            "2099-12-20T02:00:00+00:00"
        );
        assert_eq!(event.online_url, None);
        assert_eq!(event.venue_address, None);
        assert_eq!(event.timezone, "UTC");

        // Online: venue fields are stored NULL.
        let mut online = valid_event_body();
        online["location"] = json!({
            "type": "online",
            "venue_name": "ignored",
            "venue_address": "ignored too",
            "online_url": "https://meet.example.com/rust"
        });
        let (status, resp) = post(&request, &token, BASE, &online).await;
        assert_eq!(status, 201, "{resp}");
        assert_eq!(resp["location"]["type"], "online");
        assert_eq!(resp["location"]["venue_name"], Value::Null);
        assert_eq!(resp["location"]["venue_address"], Value::Null);
        // The creator manages it, so the online URL is visible to them.
        assert_eq!(
            resp["location"]["online_url"],
            "https://meet.example.com/rust"
        );
        let event = row(&ctx, resp["id"].as_str().unwrap()).await;
        assert_eq!(event.venue_name, None);
        assert_eq!(event.venue_address, None);
        assert_eq!(
            event.online_url.as_deref(),
            Some("https://meet.example.com/rust")
        );

        // Hybrid keeps all three.
        let mut hybrid = valid_event_body();
        hybrid["location"] = json!({
            "type": "hybrid",
            "venue_name": "V",
            "venue_address": "A",
            "online_url": "https://meet.example.com/h"
        });
        let (status, resp) = post(&request, &token, BASE, &hybrid).await;
        assert_eq!(status, 201, "{resp}");
        let event = row(&ctx, resp["id"].as_str().unwrap()).await;
        assert_eq!(
            (event.venue_name.as_deref(), event.venue_address.as_deref()),
            (Some("V"), Some("A"))
        );
        assert_eq!(
            event.online_url.as_deref(),
            Some("https://meet.example.com/h")
        );
        assert_eq!(event_count(&ctx).await, 3);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// authorization (admin-only writes)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn a_plain_user_cannot_write_events() {
    request::<App, _, _>(|request, ctx| async move {
        let (b, _) = admin(&request, &ctx, "b@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let published = insert_event(&ctx, b.id, "published", &[]).await;
        let draft = insert_event(&ctx, b.id, "draft", &[]).await;
        let (status, body) = post(&request, &token, BASE, &valid_event_body()).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = patch(&request, &token, &published, &json!({"title": "Hijack"})).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = publish(&request, &token, &published).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = cancel(&request, &token, &published, &json!({"reason": "x"})).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) =
            send(&request, "DELETE", &format!("{BASE}/{draft}"), &token, None).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        assert_eq!(row(&ctx, &published).await.title, "Rust meetup");
        assert!(maybe_row(&ctx, &draft).await.is_some());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn demoted_admin_loses_event_management_with_existing_token() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, old_token) = admin(&request, &ctx, "boss@example.com").await;
        let id = create_via_api(&request, &old_token, &valid_event_body()).await;

        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![boss.id.into()],
        )
        .await;

        let (status, body) = post(&request, &old_token, BASE, &valid_event_body()).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = patch(&request, &old_token, &id, &json!({"title": "Edit"})).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = publish(&request, &old_token, &id).await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        let (status, body) = send(
            &request,
            "DELETE",
            &format!("{BASE}/{id}"),
            &old_token,
            None,
        )
        .await;
        assert_eq!((status, code(&body)), (403, "forbidden"));
        assert_eq!(event_count(&ctx).await, 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// PATCH
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn patch_draft_accepts_every_field() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = create_via_api(&request, &token, &valid_event_body()).await;
        let body = json!({
            "title": "  New title ",
            "description": "New description",
            "starts_at": "2099-01-10T09:00:00+07:00",
            "ends_at": "2099-01-10T12:00:00+07:00",
            "timezone": "Europe/Berlin",
            "location": {
                "type": "hybrid",
                "venue_name": "Hall",
                "venue_address": "Street 1",
                "online_url": "https://meet.example.com/new"
            },
            "capacity": 7,
            "registration_closes_at": "2099-01-10T00:00:00+07:00",
            "cancellation_deadline": "2099-01-09T00:00:00+07:00"
        });
        let (status, resp) = patch(&request, &token, &id, &body).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["title"], "New title");
        assert_eq!(resp["status"], "draft");
        assert_eq!(resp["starts_at"], "2099-01-10T02:00:00Z");
        assert_eq!(resp["location"]["type"], "hybrid");
        assert_eq!(resp["seats_remaining"], 7);
        let event = row(&ctx, &id).await;
        assert_eq!(event.title, "New title");
        assert_eq!(event.description, "New description");
        assert_eq!(event.timezone, "Europe/Berlin");
        assert_eq!(event.location_type, "hybrid");
        assert_eq!(event.venue_name.as_deref(), Some("Hall"));
        assert_eq!(event.venue_address.as_deref(), Some("Street 1"));
        assert_eq!(
            event.online_url.as_deref(),
            Some("https://meet.example.com/new")
        );
        assert_eq!(event.capacity, 7);
        assert_eq!(
            event.starts_at.to_utc().to_rfc3339(),
            "2099-01-10T02:00:00+00:00"
        );
        assert_eq!(
            event.registration_closes_at.unwrap().to_utc().to_rfc3339(),
            "2099-01-09T17:00:00+00:00"
        );
        assert!(event.cancellation_deadline.is_some());
        assert_eq!(event.status, "draft");
        assert_eq!(event.published_at, None);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_published_allows_content_time_location_capacity_and_deadlines() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(&ctx, lan.id, "published", &[]).await;
        let body = json!({
            "title": "Renamed",
            "description": "Edited",
            "starts_at": "2099-03-01T10:00:00Z",
            "ends_at": "2099-03-01T12:00:00Z",
            "location": {"type": "online", "online_url": "https://meet.example.com/p"},
            "capacity": 20,
            "registration_closes_at": "2099-02-28T10:00:00Z",
            "cancellation_deadline": "2099-02-27T10:00:00Z"
        });
        let (status, resp) = patch(&request, &token, &id, &body).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["status"], "published");
        assert_eq!(resp["location"]["type"], "online");
        assert_eq!(resp["location"]["venue_name"], Value::Null);
        let event = row(&ctx, &id).await;
        assert_eq!(event.status, "published");
        assert!(event.published_at.is_some());
        assert_eq!(event.title, "Renamed");
        assert_eq!(event.capacity, 20);
        assert_eq!(event.location_type, "online");
        assert_eq!(event.venue_name, None);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_updates_and_clears_speaker_window_and_limit() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let draft = insert_event(&ctx, boss.id, "draft", &[]).await;

        let (status, resp) = patch(
            &request,
            &token,
            &draft,
            &json!({
                "speaker_applications_enabled": true,
                "max_speakers": 5
            }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["speaker_application_window"]["enabled"], true);
        assert_eq!(resp["max_speakers"], 5);
        let ev = row(&ctx, &draft).await;
        assert!(ev.speaker_applications_enabled);
        assert_eq!(ev.max_speakers, Some(5));

        // Out-of-range max_speakers fails with 400.
        let (status, resp) = patch(&request, &token, &draft, &json!({"max_speakers": 0})).await;
        assert_eq!(status, 400, "{resp}");
        assert_eq!(row(&ctx, &draft).await.max_speakers, Some(5));

        // Null clears max_speakers.
        let (status, resp) = patch(&request, &token, &draft, &json!({"max_speakers": null})).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["max_speakers"], Value::Null);
        assert_eq!(row(&ctx, &draft).await.max_speakers, None);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_capacity_below_registered_count() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(
            &ctx,
            lan.id,
            "published",
            &[("capacity", "10"), ("registered_count", "5")],
        )
        .await;
        let (status, resp) = patch(&request, &token, &id, &json!({"capacity": 4})).await;
        assert_eq!(
            (status, code(&resp)),
            (409, "capacity_below_registrations"),
            "{resp}"
        );
        assert_eq!(row(&ctx, &id).await.capacity, 10);
        let (status, resp) = patch(&request, &token, &id, &json!({"capacity": 5})).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["seats_remaining"], 0);
        assert_eq!(resp["registered_count"], 5);
        assert_eq!(row(&ctx, &id).await.capacity, 5);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_cancelled_and_completed_events_is_a_conflict() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        for status_name in ["cancelled", "completed"] {
            let id = insert_event(&ctx, lan.id, status_name, &[]).await;
            let (status, resp) = patch(&request, &token, &id, &json!({"title": "Nope"})).await;
            assert_eq!(
                (status, code(&resp)),
                (409, "invalid_state_transition"),
                "{resp}"
            );
            assert_eq!(
                resp["errors"],
                json!({"from": status_name, "to": status_name})
            );
            assert_eq!(row(&ctx, &id).await.title, "Rust meetup");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_validates_the_merged_times() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        // Starts in 1 day, ends 2 h later, registration closes 1 h before the start.
        let id = insert_event(
            &ctx,
            lan.id,
            "draft",
            &[
                (
                    "registration_closes_at",
                    "now() + interval '1 day' - interval '1 hour'",
                ),
                (
                    "cancellation_deadline",
                    "now() + interval '1 day' - interval '1 hour'",
                ),
            ],
        )
        .await;
        let before = row(&ctx, &id).await;
        let in_hours = |h: i64| {
            (chrono::Utc::now() + chrono::Duration::hours(h))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        };
        let cases = [
            // ends_at alone, before the stored starts_at.
            (
                json!({"ends_at": in_hours(2)}),
                "ends_at",
                "after_starts_at",
            ),
            // starts_at alone, after the stored ends_at.
            (
                json!({"starts_at": in_hours(30)}),
                "ends_at",
                "after_starts_at",
            ),
            // starts_at moved before the stored deadlines.
            (
                json!({"starts_at": in_hours(22), "ends_at": in_hours(23)}),
                "registration_closes_at",
                "deadline_after_start",
            ),
            (
                json!({"starts_at": in_hours(22), "ends_at": in_hours(23)}),
                "cancellation_deadline",
                "deadline_after_start",
            ),
            // a new deadline after the stored start.
            (
                json!({"registration_closes_at": in_hours(30)}),
                "registration_closes_at",
                "deadline_after_start",
            ),
            // a start in the past.
            (
                json!({"starts_at": in_hours(-2), "ends_at": in_hours(3)}),
                "starts_at",
                "starts_in_past",
            ),
        ];
        for (body, field, expected) in cases {
            let (status, resp) = patch(&request, &token, &id, &body).await;
            assert_eq!(status, 400, "{body}: {resp}");
            assert_eq!(code(&resp), "validation_failed");
            assert_eq!(field_code(&resp, field), expected, "{body}: {resp}");
        }
        assert_eq!(
            row(&ctx, &id).await,
            before,
            "no rejected patch wrote anything"
        );

        // A merged value that is consistent passes: later start + later end.
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"starts_at": in_hours(48), "ends_at": in_hours(50)}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_absent_versus_null() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(
            &ctx,
            lan.id,
            "draft",
            &[
                (
                    "registration_closes_at",
                    "now() + interval '1 day' - interval '1 hour'",
                ),
                (
                    "cancellation_deadline",
                    "now() + interval '1 day' - interval '2 hours'",
                ),
            ],
        )
        .await;
        let before = row(&ctx, &id).await;

        // Empty body: nothing changes.
        let (status, resp) = patch(&request, &token, &id, &json!({})).await;
        assert_eq!(status, 200, "{resp}");
        let after = row(&ctx, &id).await;
        assert_eq!(after.registration_closes_at, before.registration_closes_at);
        assert_eq!(after.cancellation_deadline, before.cancellation_deadline);
        assert_eq!(after.title, before.title);

        // `null` clears only the named nullable field.
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"registration_closes_at": null}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["registration_closes_at"], Value::Null);
        assert!(resp["cancellation_deadline"].is_string());
        let after = row(&ctx, &id).await;
        assert_eq!(after.registration_closes_at, None);
        assert_eq!(after.cancellation_deadline, before.cancellation_deadline);

        let (status, _) = patch(
            &request,
            &token,
            &id,
            &json!({"cancellation_deadline": null}),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(row(&ctx, &id).await.cancellation_deadline, None);

        // `null` on a field that cannot be cleared: invalid_request, nothing applied.
        for key in [
            "title",
            "description",
            "starts_at",
            "ends_at",
            "timezone",
            "location",
            "capacity",
        ] {
            let (status, resp) = patch(&request, &token, &id, &json!({ key: null })).await;
            assert_eq!((status, code(&resp)), (400, "invalid_request"), "{key}");
        }
        assert_eq!(row(&ctx, &id).await.title, "Rust meetup");

        // Rule violations on present values.
        let (status, resp) = patch(&request, &token, &id, &json!({"title": "ab"})).await;
        assert_eq!((status, code(&resp)), (400, "validation_failed"));
        let (status, resp) =
            patch(&request, &token, &id, &json!({"timezone": "Nowhere/Land"})).await;
        assert_eq!(status, 400);
        assert_eq!(field_code(&resp, "timezone"), "invalid_timezone");
        let (status, resp) = patch(&request, &token, &id, &json!({"capacity": 0})).await;
        assert_eq!((status, code(&resp)), (400, "validation_failed"));
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"location": {"type": "online"}}),
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(
            field_code(&resp, "online_url"),
            "required_for_location_type"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn patch_location_replaces_the_whole_object() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(&ctx, lan.id, "draft", &[("venue_address", "'Old address'")]).await;
        // No partial merge: the old venue_address is gone when the new location omits it.
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"location": {"type": "in_person", "venue_name": "New venue"}}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        let event = row(&ctx, &id).await;
        assert_eq!(event.venue_name.as_deref(), Some("New venue"));
        assert_eq!(event.venue_address, None);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn editing_the_description_of_a_running_published_event_succeeds() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(
            &ctx,
            lan.id,
            "published",
            &[
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
                ("registration_closes_at", "now() - interval '2 hours'"),
            ],
        )
        .await;
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"description": "Updated live"}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(row(&ctx, &id).await.description, "Updated live");
        // Moving the start into the past is still rejected (E8: starts_at is in the patch).
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"starts_at": (chrono::Utc::now() - chrono::Duration::minutes(30))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)}),
        )
        .await;
        assert_eq!(status, 400, "{resp}");
        assert_eq!(field_code(&resp, "starts_at"), "starts_in_past");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// DELETE
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn delete_events_in_all_statuses_and_exclude_from_lists() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;

        let mut body_pub = valid_event_body();
        body_pub["title"] = json!("Published Event To Remove");
        let pub_id = create_via_api(&request, &token, &body_pub).await;
        let (pub_status, _) = publish(&request, &token, &pub_id).await;
        assert_eq!(pub_status, 200);

        let mut body_draft = valid_event_body();
        body_draft["title"] = json!("Draft Event To Remove");
        let draft_id = create_via_api(&request, &token, &body_draft).await;

        let cancelled_id = insert_event(
            &ctx,
            lan.id,
            "cancelled",
            &[("title", "'Cancelled Event To Remove'")],
        )
        .await;
        let completed_id = insert_event(
            &ctx,
            lan.id,
            "completed",
            &[("title", "'Completed Event To Remove'")],
        )
        .await;

        let targets = [
            (draft_id.clone(), "draft", "event.draft_deleted"),
            (pub_id.clone(), "published", "event.deleted"),
            (cancelled_id.clone(), "cancelled", "event.deleted"),
            (completed_id.clone(), "completed", "event.deleted"),
        ];

        let pre_admin_list = request
            .get("/api/v1/admin/events?page_size=50")
            .authorization_bearer(&token)
            .await;
        assert_eq!(pre_admin_list.status_code(), 200);
        let pre_admin_ids: Vec<String> = json_body(&pre_admin_list.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["id"].as_str().map(ToString::to_string))
            .collect();
        for (id, status_name, _) in &targets {
            assert!(
                pre_admin_ids.iter().any(|existing| existing == id),
                "{status_name} must initially appear in admin event list"
            );
        }

        for (id, status_name, expected_audit_action) in &targets {
            let response = request
                .delete(&format!("{BASE}/{id}"))
                .authorization_bearer(&token)
                .await;
            assert_eq!(
                response.status_code(),
                204,
                "{status_name}: {}",
                response.text()
            );
            assert_eq!(response.text(), "", "204 has an empty body");
            assert!(
                maybe_row(&ctx, id).await.is_none(),
                "{status_name} row is gone"
            );

            // Absent from public detail & admin list & public list.
            let pub_get = request.get(&format!("/api/v1/events/{id}")).await;
            assert_eq!(
                pub_get.status_code(),
                404,
                "{status_name} detail must be 404"
            );

            let admin_list = request
                .get("/api/v1/admin/events?page_size=50")
                .authorization_bearer(&token)
                .await;
            assert_eq!(admin_list.status_code(), 200);
            let admin_ids: Vec<String> = json_body(&admin_list.text())["data"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|item| item["id"].as_str().map(ToString::to_string))
                .collect();
            assert!(
                !admin_ids.iter().any(|existing| existing == id),
                "{status_name} must not remain in admin event list"
            );

            // Second DELETE is 404.
            let (status, _) = send(&request, "DELETE", &format!("{BASE}/{id}"), &token, None).await;
            assert_eq!(status, 404);

            // Recorded in admin_audit_logs with target.exists = false.
            let audit_resp = request
                .get(&format!(
                    "/api/v1/admin/audit-logs?action={expected_audit_action}&target_id={id}"
                ))
                .authorization_bearer(&token)
                .await;
            assert_eq!(audit_resp.status_code(), 200, "{}", audit_resp.text());
            let audits = json_body(&audit_resp.text())["data"]
                .as_array()
                .unwrap()
                .clone();
            assert_eq!(audits.len(), 1, "{audits:?}");
            assert_eq!(audits[0]["target"]["exists"], false);
            if *status_name != "draft" {
                assert_eq!(audits[0]["metadata"]["previous_status"], *status_name);
            }
        }

        let public_list = request.get("/api/v1/events?status=all&page_size=50").await;
        assert_eq!(public_list.status_code(), 200);
        let public_ids: Vec<String> = json_body(&public_list.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["id"].as_str().map(ToString::to_string))
            .collect();
        for (id, _, _) in &targets {
            assert!(!public_ids.iter().any(|existing| existing == id));
        }
    })
    .await;
}

async fn count_sql(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index::<i64>(0)
        .unwrap()
}

async fn scalar_i64(ctx: &AppContext, sql: &str) -> i64 {
    count_sql(ctx, sql).await
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn delete_populated_event_cascades_all_relations_retires_banner_and_keeps_ops_clean() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, token) = admin(&request, &ctx, "cascade-admin@example.com").await;
        let att_reg = create_user(&ctx, "att-reg@example.com", TEST_PASSWORD, true).await;
        let att_head = create_user(&ctx, "att-head@example.com", TEST_PASSWORD, true).await;
        let att_extra = create_user(&ctx, "att-extra@example.com", TEST_PASSWORD, true).await;
        let spk_user = create_user(&ctx, "spk-user@example.com", TEST_PASSWORD, true).await;

        let ev_pid_str = insert_event(
            &ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'Populated Event To Remove'"),
                ("capacity", "2"),
                ("venue_capacity_limit", "5"),
                ("registered_count", "1"),
                ("general_registered_count", "1"),
                ("extra_registered_count", "0"),
                ("allocated_extra_count", "1"),
                ("approved_speaker_count", "1"),
                ("starts_at", "now() - interval '2 days'"),
                ("ends_at", "now() - interval '2 days' + interval '2 hours'"),
                ("published_at", "now() - interval '5 days'"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid_str).await;
        let ev_id = ev.id;
        let ev_pid = ev.pid;

        // Participations: registered attendee, pending queue head, pending extra-slot nominee, approved speaker.
        let p_head = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev_id}, {}, 'attendee', 'pending', now() - interval '4 days') RETURNING id",
                att_head.id
            ),
        )
        .await;
        let app_head = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO attendee_applications (pid, participation_id, reason) \
                 VALUES (gen_random_uuid(), {p_head}, 'Head pending attendee reason') RETURNING id"
            ),
        )
        .await;

        let p_reg = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at, capacity_source) \
                 VALUES (gen_random_uuid(), {ev_id}, {}, 'attendee', 'registered', now() - interval '3 days', 'general') RETURNING id",
                att_reg.id
            ),
        )
        .await;
        let app_reg = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO attendee_applications \
                 (pid, participation_id, reason, reviewed_by, reviewed_at, approval_priority_overridden, approval_override_reason, approval_skipped_head_participation_id, approval_priority_rank_at_decision) \
                 VALUES (gen_random_uuid(), {p_reg}, 'Priority attendee reason', {}, now() - interval '3 days', true, 'Priority guest override', {p_head}, 2) RETURNING id",
                admin_user.id
            ),
        )
        .await;

        let p_extra = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev_id}, {}, 'attendee', 'pending', now() - interval '3 days') RETURNING id",
                att_extra.id
            ),
        )
        .await;
        let app_extra = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO attendee_applications (pid, participation_id, reason) \
                 VALUES (gen_random_uuid(), {p_extra}, 'Extra slot attendee reason') RETURNING id"
            ),
        )
        .await;
        let extra_alloc_id = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_extra_slot_allocations \
                 (pid, event_id, participation_id, application_id, beneficiary_user_id, status, granted_by, grant_reason) \
                 VALUES (gen_random_uuid(), {ev_id}, {p_extra}, {app_extra}, {}, 'allocated', {}, 'Partner representative') RETURNING id",
                att_extra.id, admin_user.id
            ),
        )
        .await;

        let p_spk = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_participations \
                 (pid, event_id, user_id, participation_type, status, registered_at) \
                 VALUES (gen_random_uuid(), {ev_id}, {}, 'speaker', 'approved', now() - interval '4 days') RETURNING id",
                spk_user.id
            ),
        )
        .await;
        let sub_id = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO speaker_submissions (pid, participation_id, topic_title, reviewed_by, reviewed_at) \
                 VALUES (gen_random_uuid(), {p_spk}, 'Deep Rust Cascades', {}, now() - interval '4 days') RETURNING id",
                admin_user.id
            ),
        )
        .await;
        let fb_id = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO speaker_submission_fallbacks \
                 (pid, submission_id, attendee_reason, intent_status, outcome_reason, resolved_at) \
                 VALUES (gen_random_uuid(), {sub_id}, 'Join as attendee if rejected', 'superseded_approved', 'speaker_approved', now() - interval '4 days') RETURNING id"
            ),
        )
        .await;
        let file_pid = Uuid::new_v4();
        execute(
            &ctx,
            &format!(
                "INSERT INTO speaker_submission_files \
                 (pid, submission_id, uploaded_by, object_key, original_filename, file_kind, content_type, declared_size_bytes, size_bytes, status, upload_expires_at, completed_at) \
                 VALUES ('{file_pid}', {sub_id}, {}, 'submission-files/{file_pid}', 'slides.pdf', 'pdf', 'application/pdf', 1024, 1024, 'active', now() + interval '1 hour', now())",
                spk_user.id
            ),
            vec![],
        )
        .await;

        // Tickets, check-ins, priority audit, capacity audit, feedback, session feedback, banner, outbox, email.
        let ticket_id = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_tickets (pid, participation_id, ticket_code) \
                 VALUES (gen_random_uuid(), {p_reg}, '0123456789ABCDEF0123') RETURNING id"
            ),
        )
        .await;
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO event_check_ins (pid, event_id, ticket_id, user_id, checked_in_by, method) \
                 VALUES (gen_random_uuid(), {ev_id}, {ticket_id}, {}, {}, 'qr'); \
                 INSERT INTO attendee_approval_priority_audits \
                 (pid, event_id, selected_participation_id, selected_application_id, selected_user_id, selected_registered_at, selected_queue_category, priority_rank, ahead_count, skipped_head_participation_id, skipped_head_user_id, skipped_head_registered_at, general_seats_remaining_before, actor_id, override_reason) \
                 VALUES (gen_random_uuid(), {ev_id}, {p_reg}, {app_reg}, {}, now() - interval '3 days', 'direct_pending', 2, 1, {p_head}, {}, now() - interval '4 days', 1, {}, 'Priority override'); \
                 INSERT INTO event_capacity_audits \
                 (pid, event_id, event_pid, actor_id, source_endpoint, previous_capacity, new_capacity, general_registered_count_snapshot, extra_registered_count_snapshot, allocated_extra_count_snapshot, auto_promoted_count, reason) \
                 VALUES (gen_random_uuid(), {ev_id}, '{ev_pid}', {}, 'event_update', 1, 2, 1, 0, 1, 0, 'Room expanded'); \
                 INSERT INTO event_feedbacks (pid, event_id, participation_id, user_id, overall_rating, comment) \
                 VALUES (gen_random_uuid(), {ev_id}, {p_reg}, {}, 5, 'Excellent event'); \
                 INSERT INTO speaker_session_feedbacks (pid, event_id, submission_id, attendee_participation_id, user_id, rating, comment) \
                 VALUES (gen_random_uuid(), {ev_id}, {sub_id}, {p_reg}, {}, 5, 'Great talk');",
                att_reg.id,
                admin_user.id,
                att_reg.id,
                att_head.id,
                admin_user.id,
                admin_user.id,
                att_reg.id,
                att_reg.id
            ))
            .await
            .unwrap();

        let banner_pid = Uuid::new_v4();
        execute(
            &ctx,
            &format!(
                "INSERT INTO event_banners \
                 (pid, event_id, event_pid, uploaded_by, attempt_id, object_key, status, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at, activated_at) \
                 VALUES ('{banner_pid}', {ev_id}, '{ev_pid}', {}, gen_random_uuid(), 'event-banners/{banner_pid}', 'active', 0, 'image/webp', 512, 640, 360, repeat('a', 64), now() + interval '1 hour', now())",
                admin_user.id
            ),
            vec![],
        )
        .await;

        let ann_id = scalar_i64(
            &ctx,
            &format!(
                "INSERT INTO event_announcements (pid, event_id, author_user_id, audience, subject, body_markdown) \
                 VALUES (gen_random_uuid(), {ev_id}, {}, 'all_confirmed', 'Cascade announcement', 'Doors open 30 minutes early for check-in.') RETURNING id",
                admin_user.id
            ),
        )
        .await;

        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, status, processed_at, fanout_upper_bound) \
                 VALUES ('event.published', 'event', {ev_id}, 'event.published:{ev_id}', 'processed', now(), 10), \
                        ('event.announcement', 'event_announcement', {ann_id}, 'event.announcement:{ann_id}', 'pending', NULL, 1), \
                        ('attendee_application.received', 'attendee_application', {app_head}, 'attendee_application_received:{app_head}', 'pending', NULL, 0), \
                        ('speaker_submission.received', 'speaker_submission', {sub_id}, 'speaker_submission_received:{sub_id}', 'pending', NULL, 0), \
                        ('speaker_fallback.unavailable', 'speaker_submission_fallback', {fb_id}, 'speaker_fallback_unavailable:{fb_id}', 'pending', NULL, 0), \
                        ('extra_slot.allocated', 'extra_slot_allocation', {extra_alloc_id}, 'extra_slot_allocated:{extra_alloc_id}', 'pending', NULL, 0); \
                 INSERT INTO email_notifications (pid, notification_type, user_id, event_id, recipient_email, dedupe_key) \
                 VALUES (gen_random_uuid(), 'event_published', {}, {ev_id}, '{}', 'email:{ev_id}:1');",
                att_reg.id, att_reg.email
            ))
            .await
            .unwrap();

        let response = request
            .delete(&format!("{BASE}/{ev_pid}"))
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 204, "{}", response.text());

        // Event and every owned child/outbox/email row is completely deleted.
        assert_eq!(
            count_sql(&ctx, &format!("SELECT count(*)::bigint FROM events WHERE id = {ev_id}")).await,
            0
        );
        for check_sql in [
            format!("SELECT count(*)::bigint FROM event_participations WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM attendee_applications WHERE id IN ({app_head}, {app_reg}, {app_extra})"),
            format!("SELECT count(*)::bigint FROM speaker_submissions WHERE id = {sub_id}"),
            format!("SELECT count(*)::bigint FROM speaker_submission_files WHERE submission_id = {sub_id}"),
            format!("SELECT count(*)::bigint FROM speaker_submission_fallbacks WHERE id = {fb_id}"),
            format!("SELECT count(*)::bigint FROM event_tickets WHERE id = {ticket_id}"),
            format!("SELECT count(*)::bigint FROM event_check_ins WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM event_feedbacks WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM speaker_session_feedbacks WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM attendee_approval_priority_audits WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM event_extra_slot_allocations WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM event_announcements WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM email_notifications WHERE event_id = {ev_id}"),
            format!("SELECT count(*)::bigint FROM outbox_events WHERE (aggregate_type = 'event' AND aggregate_id = {ev_id}) OR (aggregate_type = 'event_announcement' AND aggregate_id = {ann_id}) OR (aggregate_type = 'attendee_application' AND aggregate_id = {app_head}) OR (aggregate_type = 'speaker_submission' AND aggregate_id = {sub_id}) OR (aggregate_type = 'speaker_submission_fallback' AND aggregate_id = {fb_id}) OR (aggregate_type = 'extra_slot_allocation' AND aggregate_id = {extra_alloc_id})"),
        ] {
            assert_eq!(count_sql(&ctx, &check_sql).await, 0, "expected 0 for: {check_sql}");
        }

        // Banner is retired and unlinked for async cleanup; capacity audit history survives with event_id = NULL.
        let banner = event_banners::Entity::find()
            .filter(event_banners::Column::Pid.eq(banner_pid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(banner.status, "retired");
        assert_eq!(banner.retired_reason.as_deref(), Some("event_deleted"));
        assert!(banner.event_id.is_none());

        assert_eq!(
            count_sql(
                &ctx,
                &format!("SELECT count(*)::bigint FROM event_capacity_audits WHERE event_pid = '{ev_pid}' AND event_id IS NULL")
            )
            .await,
            1
        );

        // Ops invariants remain completely clean after full event removal.
        let snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert_eq!(snap.outbox_failed, 0);
        assert_eq!(snap.registration_counter_drift, 0);
        assert_eq!(snap.approved_speaker_count_drift, 0);
        assert_eq!(snap.published_without_outbox, 0);
        assert!(EventModel::reconcile_v110_invariants(&ctx.db).await.unwrap().is_clean());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// publish
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn publish_draft_and_tc_pub_01_repeated_publish() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = create_via_api(&request, &token, &valid_event_body()).await;
        let (status, resp) = publish(&request, &token, &id).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["status"], "published");
        let published_at = resp["published_at"].as_str().unwrap().to_string();
        assert!(published_at.ends_with('Z'));
        let event = row(&ctx, &id).await;
        assert_eq!(event.status, "published");
        let stored = event.published_at.expect("published_at set");
        assert_eq!(event.created_by, lan.id);

        // TC-PUB-01: two more publishes are 200 no-ops.
        for _ in 0..2 {
            let (status, resp) = publish(&request, &token, &id).await;
            assert_eq!(status, 200, "{resp}");
            assert_eq!(resp["published_at"], published_at);
            let event = row(&ctx, &id).await;
            assert_eq!(event.published_at, Some(stored));
            assert_eq!(event.status, "published");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_pub_03_publishing_a_cancelled_or_completed_event_is_a_conflict() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        for status_name in ["cancelled", "completed"] {
            let id = insert_event(&ctx, lan.id, status_name, &[]).await;
            let (status, resp) = publish(&request, &token, &id).await;
            assert_eq!(
                (status, code(&resp)),
                (409, "invalid_state_transition"),
                "{resp}"
            );
            assert_eq!(
                resp["errors"],
                json!({"from": status_name, "to": "published"})
            );
            assert_eq!(row(&ctx, &id).await.status, status_name);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn publish_rejects_past_starts_and_closed_registration() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let started = insert_event(
            &ctx,
            lan.id,
            "draft",
            &[
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        let (status, resp) = publish(&request, &token, &started).await;
        assert_eq!(status, 400, "{resp}");
        assert_eq!(field_code(&resp, "starts_at"), "starts_in_past");
        assert_eq!(row(&ctx, &started).await.status, "draft");

        let closed = insert_event(
            &ctx,
            lan.id,
            "draft",
            &[("registration_closes_at", "now() - interval '1 hour'")],
        )
        .await;
        let (status, resp) = publish(&request, &token, &closed).await;
        assert_eq!(status, 400, "{resp}");
        assert_eq!(
            field_code(&resp, "registration_closes_at"),
            "registration_closes_in_past"
        );
        assert_eq!(row(&ctx, &closed).await.status, "draft");
        assert_eq!(row(&ctx, &closed).await.published_at, None);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// cancel
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn cancel_rules() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(&ctx, lan.id, "published", &[]).await;

        // Reason rules.
        for body in [json!({}), json!({"reason": null}), json!({"reason": 5})] {
            let (status, resp) = cancel(&request, &token, &id, &body).await;
            assert_eq!((status, code(&resp)), (400, "invalid_request"), "{body}");
        }
        for reason in [String::new(), "   ".to_string(), "r".repeat(1001)] {
            let (status, resp) = cancel(&request, &token, &id, &json!({"reason": reason})).await;
            assert_eq!(
                (status, code(&resp)),
                (400, "validation_failed"),
                "{}",
                reason.len()
            );
        }
        assert_eq!(row(&ctx, &id).await.status, "published");

        // Published: 200 with the fields set.
        let (status, resp) = cancel(
            &request,
            &token,
            &id,
            &json!({"reason": "  Venue closed  "}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["status"], "cancelled");
        assert_eq!(resp["cancellation_reason"], "Venue closed");
        assert!(resp["cancelled_at"].as_str().unwrap().ends_with('Z'));
        let event = row(&ctx, &id).await;
        assert_eq!(event.status, "cancelled");
        assert_eq!(event.cancellation_reason.as_deref(), Some("Venue closed"));
        let cancelled_at = event.cancelled_at.expect("cancelled_at");

        // Again: 200, unchanged (the new reason is ignored).
        let (status, resp) = cancel(&request, &token, &id, &json!({"reason": "Another"})).await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["cancellation_reason"], "Venue closed");
        let event = row(&ctx, &id).await;
        assert_eq!(event.cancelled_at, Some(cancelled_at));
        assert_eq!(event.cancellation_reason.as_deref(), Some("Venue closed"));

        // Draft and completed: 409.
        for status_name in ["draft", "completed"] {
            let other = insert_event(&ctx, lan.id, status_name, &[]).await;
            let (status, resp) = cancel(&request, &token, &other, &json!({"reason": "x"})).await;
            assert_eq!(
                (status, code(&resp)),
                (409, "invalid_state_transition"),
                "{status_name}"
            );
            assert_eq!(
                resp["errors"],
                json!({"from": status_name, "to": "cancelled"})
            );
            assert_eq!(row(&ctx, &other).await.status, status_name);
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_manages_any_event() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let creator = create_admin(&ctx, "creator@example.com").await;
        let draft = insert_event(&ctx, creator.id, "draft", &[]).await;
        let (status, resp) = patch(
            &request,
            &admin_token,
            &draft,
            &json!({"title": "By admin"}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        let (status, resp) = publish(&request, &admin_token, &draft).await;
        assert_eq!(status, 200, "{resp}");
        let (status, resp) = cancel(
            &request,
            &admin_token,
            &draft,
            &json!({"reason": "admin call"}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["status"], "cancelled");
        assert_eq!(resp["viewer"]["can_manage"], true);
        // Any admin can delete another admin's draft.
        let other = insert_event(&ctx, creator.id, "draft", &[]).await;
        let (status, _) = send(
            &request,
            "DELETE",
            &format!("{BASE}/{other}"),
            &admin_token,
            None,
        )
        .await;
        assert_eq!(status, 204);
        assert!(maybe_row(&ctx, &other).await.is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// ids and tokens
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn a_malformed_id_is_404_on_every_route() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "lan@example.com").await;
        let unknown = uuid::Uuid::new_v4().to_string();
        for id in ["not-a-uuid", "123", unknown.as_str()] {
            let (status, resp) = patch(&request, &token, id, &json!({"title": "Whatever"})).await;
            assert_eq!((status, code(&resp)), (404, "not_found"), "PATCH {id}");
            let (status, resp) =
                send(&request, "DELETE", &format!("{BASE}/{id}"), &token, None).await;
            assert_eq!((status, code(&resp)), (404, "not_found"), "DELETE {id}");
            let (status, resp) = publish(&request, &token, id).await;
            assert_eq!((status, code(&resp)), (404, "not_found"), "publish {id}");
            let (status, resp) = cancel(&request, &token, id, &json!({"reason": "x"})).await;
            assert_eq!((status, code(&resp)), (404, "not_found"), "cancel {id}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn no_token_is_401_on_every_route() {
    request::<App, _, _>(|request, ctx| async move {
        let lan = create_admin(&ctx, "lan@example.com").await;
        let id = insert_event(&ctx, lan.id, "draft", &[]).await;
        let before = row(&ctx, &id).await;
        let responses = [
            request.post(BASE).json(&valid_event_body()).await,
            request
                .patch(&format!("{BASE}/{id}"))
                .json(&json!({"title": "No token"}))
                .await,
            request.delete(&format!("{BASE}/{id}")).await,
            request.post(&format!("{BASE}/{id}/publish")).await,
            request
                .post(&format!("{BASE}/{id}/cancel"))
                .json(&json!({"reason": "x"}))
                .await,
        ];
        for response in responses {
            assert_eq!(response.status_code(), 401, "{}", response.text());
        }
        assert_eq!(row(&ctx, &id).await, before);
        assert_eq!(event_count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_suspended_account_cannot_write() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(&ctx, lan.id, "draft", &[]).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'seeded' WHERE id = $1",
            vec![lan.id.into()],
        )
        .await;
        let (status, resp) =
            patch(&request, &token, &id, &json!({"title": "Suspended edit"})).await;
        assert_eq!((status, code(&resp)), (403, "account_suspended"));
        let (status, resp) = post(&request, &token, BASE, &valid_event_body()).await;
        assert_eq!((status, code(&resp)), (403, "account_suspended"));
        assert_eq!(row(&ctx, &id).await.title, "Rust meetup");
        assert_eq!(event_count(&ctx).await, 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// review fixes
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn unknown_location_type_is_reported_under_type_on_create_and_patch() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let mut body = valid_event_body();
        body["location"] = json!({"type": "outdoor", "venue_name": "V"});
        let (status, resp) = post(&request, &token, BASE, &body).await;
        assert_eq!((status, code(&resp)), (400, "validation_failed"), "{resp}");
        assert_eq!(field_code(&resp, "type"), "invalid_location_type");
        assert!(resp["errors"].get("kind").is_none());

        let id = insert_event(&ctx, lan.id, "draft", &[]).await;
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"location": {"type": "outdoor", "venue_name": "V"}}),
        )
        .await;
        assert_eq!((status, code(&resp)), (400, "validation_failed"), "{resp}");
        assert_eq!(field_code(&resp, "type"), "invalid_location_type");
        assert_eq!(row(&ctx, &id).await.location_type, "in_person");
        assert_eq!(event_count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn non_applicable_location_fields_are_ignored_not_validated() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let mut body = valid_event_body();
        body["location"] = json!({
            "type": "in_person",
            "venue_name": "V",
            "online_url": "http://x"
        });
        let (status, resp) = post(&request, &token, BASE, &body).await;
        assert_eq!(status, 201, "{resp}");
        let event = row(&ctx, resp["id"].as_str().unwrap()).await;
        assert_eq!(event.online_url, None);

        // Online with an overlong venue name: ignored too.
        let mut body = valid_event_body();
        body["location"] = json!({
            "type": "online",
            "venue_name": "v".repeat(500),
            "online_url": "https://meet.example.com/x"
        });
        let (status, resp) = post(&request, &token, BASE, &body).await;
        assert_eq!(status, 201, "{resp}");
        assert_eq!(
            row(&ctx, resp["id"].as_str().unwrap()).await.venue_name,
            None
        );

        // Same on PATCH.
        let id = insert_event(&ctx, lan.id, "draft", &[]).await;
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({"location": {"type": "in_person", "venue_name": "W", "online_url": "ftp://x"}}),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(row(&ctx, &id).await.online_url, None);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn resending_the_stored_starts_at_of_a_running_event_succeeds() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = admin(&request, &ctx, "lan@example.com").await;
        let id = insert_event(
            &ctx,
            lan.id,
            "published",
            &[
                (
                    "starts_at",
                    "date_trunc('second', now() - interval '1 hour')",
                ),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        let stored = row(&ctx, &id).await.starts_at.to_utc();
        let (status, resp) = patch(
            &request,
            &token,
            &id,
            &json!({
                "starts_at": stored.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "description": "Whole form resent"
            }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        let event = row(&ctx, &id).await;
        assert_eq!(event.description, "Whole form resent");
        assert_eq!(event.starts_at.to_utc(), stored);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn timezone_is_length_limited_on_create_and_patch() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let id = insert_event(&ctx, boss.id, "draft", &[]).await;

        for tz in ["A".repeat(65), format!("Europe/{}", "a".repeat(80))] {
            let (status, resp) = patch(&request, &token, &id, &json!({"timezone": tz})).await;
            assert_eq!((status, code(&resp)), (400, "validation_failed"));
            assert_eq!(field_code(&resp, "timezone"), "invalid_timezone");
            let mut body = valid_event_body();
            body["timezone"] = json!(tz);
            let (status, resp) = post(&request, &token, BASE, &body).await;
            assert_eq!((status, code(&resp)), (400, "validation_failed"));
            assert_eq!(field_code(&resp, "timezone"), "invalid_timezone");
        }
        assert_eq!(event_count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn an_invalid_body_on_an_unknown_id_is_400_and_non_admin_is_403() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let plain_token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let draft = insert_event(&ctx, boss.id, "draft", &[]).await;
        let unknown = uuid::Uuid::new_v4().to_string();
        let bad = json!({"title": "ab"});

        let (s1, r1) = patch(&request, &admin_token, &draft, &bad).await;
        let (s2, r2) = patch(&request, &admin_token, &unknown, &bad).await;
        assert_eq!((s1, code(&r1)), (400, "validation_failed"));
        assert_eq!(s1, s2);
        assert_eq!(r1, r2, "no existence oracle for admins");
        let (s, _) = cancel(&request, &admin_token, &draft, &json!({"reason": ""})).await;
        assert_eq!(s, 400);

        // Non-admin receives identical 403 regardless of whether event exists.
        let (s1, r1) = patch(&request, &plain_token, &draft, &bad).await;
        let (s2, r2) = patch(&request, &plain_token, &unknown, &bad).await;
        assert_eq!((s1, code(&r1)), (403, "forbidden"));
        assert_eq!((s1, r1), (s2, r2), "no existence oracle for non-admins");
    })
    .await;
}
