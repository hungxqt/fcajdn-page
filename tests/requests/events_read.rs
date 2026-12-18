//! Endpoints #24, #25, #17 and #42 (design 8.6.1, 8.6.2, TC-AZ-05, TC-AZ-08).

use axum::http::{header, HeaderValue};
use event_platform::{app::App, models::_entities::users};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use serde_json::Value;
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, TestRequestSessionExt, TestSession,
    TEST_PASSWORD,
};

const BASE: &str = "/api/v1/events";
const ADMIN: &str = "/api/v1/admin/events";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// GET with an optional session and query parameters.
async fn get(
    request: &TestServer,
    token: Option<&TestSession>,
    path: &str,
    query: &[(&str, &str)],
) -> (u16, Value) {
    let mut req = request.get(path);
    if let Some(token) = token {
        req = req.with_session(token);
    }
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let response = req.await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let user = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

async fn plain(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

/// An event `hours` from now (negative = past), one hour long.
async fn event_at(
    ctx: &AppContext,
    owner: &users::Model,
    status: &str,
    title: &str,
    hours: i64,
    extra: &[(&str, &str)],
) -> String {
    let title_sql = format!("'{title}'");
    let starts = format!("now() + interval '{hours} hours'");
    let ends = format!("now() + interval '{} hours'", hours + 1);
    let mut overrides: Vec<(&str, &str)> = vec![
        ("title", title_sql.as_str()),
        ("starts_at", starts.as_str()),
        ("ends_at", ends.as_str()),
    ];
    overrides.extend_from_slice(extra);
    insert_event(ctx, owner.id, status, &overrides).await
}

fn titles(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .unwrap_or_else(|| panic!("no data: {body}"))
        .iter()
        .map(|e| e["title"].as_str().unwrap().to_string())
        .collect()
}

fn ids(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect()
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

const VIEW_KEYS: [&str; 38] = [
    "approved_speaker_count",
    "banner",
    "banner_version",
    "cancellation_reason",
    "cancelled_at",
    "capacity",
    "created_at",
    "description",
    "ends_at",
    "has_recap",
    "has_recording",
    "id",
    "intake_questions",
    "live_engagement_enabled",
    "location",
    "max_speakers",
    "networking_directory_enabled",
    "published_at",
    "qa_enabled",
    "qa_require_check_in",
    "recap_markdown",
    "recording_url",
    "registered_count",
    "registration_closes_at",
    "registration_opens_at",
    "registration_window",
    "seats_remaining",
    "selection_criteria_note",
    "series",
    "speaker_application_window",
    "speaker_materials_closes_at",
    "starts_at",
    "status",
    "timezone",
    "title",
    "topic_tags",
    "updated_at",
    "viewer",
];

// ---------------------------------------------------------------------------------------------
// #25 GET /events/{id}
// ---------------------------------------------------------------------------------------------

/// TC-AZ-05: a draft is visible to admins only, and 404 for guests and non-admin users.
#[tokio::test]
#[serial]
async fn tc_az_05_a_draft_is_visible_to_its_manager_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "b@example.com").await;
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let draft = event_at(&ctx, &owner, "draft", "Secret plans", 48, &[]).await;
        let path = format!("{BASE}/{draft}");

        for token in [None, Some(&user_token)] {
            let (status, body) = get(&request, token, &path, &[]).await;
            assert_eq!(status, 404, "{token:?}: {body}");
            assert_eq!(body["error"], "not_found");
            assert!(!body.to_string().contains("Secret plans"));
        }
        // Same body as an unknown id.
        let (_, unknown) = get(&request, None, &format!("{BASE}/{UNKNOWN}"), &[]).await;
        let (_, hidden) = get(&request, None, &path, &[]).await;
        assert_eq!(hidden, unknown);

        for token in [&owner_token, &admin_token] {
            let (status, body) = get(&request, Some(token), &path, &[]).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(body["id"], draft);
            assert_eq!(body["status"], "draft");
            assert_eq!(body["viewer"]["can_manage"], true);
        }

        // A published event is public.
        let published = event_at(&ctx, &owner, "published", "Open talk", 48, &[]).await;
        let (status, body) = get(&request, None, &format!("{BASE}/{published}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["viewer"].is_null());
    })
    .await;
}

/// Live DB role check: a demoted admin gets 404 on a draft and `can_manage=false` on published
/// even with a still-valid token.
#[tokio::test]
#[serial]
async fn a_demoted_admin_cannot_read_a_draft() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = admin(&request, &ctx, "ex@example.com").await;
        let draft = event_at(&ctx, &owner, "draft", "Old draft", 48, &[]).await;
        let published = event_at(&ctx, &owner, "published", "Old talk", 49, &[]).await;
        // Role flipped by SQL: the token still passes (no `token_version` bump).
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![owner.id.into()],
        )
        .await;

        let (status, body) = get(&request, Some(&token), &format!("{BASE}/{draft}"), &[]).await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["error"], "not_found");
        let (status, body) = get(&request, Some(&token), &format!("{BASE}/{published}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["viewer"]["can_manage"], false);
    })
    .await;
}

/// TC-AZ-08: the online link is for admins and registered users (the registered part is in
/// `registrations_read`); `viewer` is null for a guest and carries `can_manage` for everyone
/// else. Here: admins see it, unregistered plain users do not.
#[tokio::test]
#[serial]
async fn tc_az_08_online_url_for_managers_and_not_for_unregistered() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.com").await;
        let (_, other_token) = plain(&request, &ctx, "other@example.com").await;
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let id = event_at(
            &ctx,
            &owner,
            "published",
            "Online talk",
            48,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;
        let path = format!("{BASE}/{id}");

        // Guest.
        let (status, body) = get(&request, None, &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["location"]["online_url"].is_null());
        assert!(body["viewer"].is_null());
        assert_eq!(body["location"]["type"], "online");
        assert!(!body.to_string().contains("meet.example.com"));

        // Signed in, not a manager.
        for token in [&user_token, &other_token] {
            let (status, body) = get(&request, Some(token), &path, &[]).await;
            assert_eq!(status, 200, "{body}");
            assert!(body["location"]["online_url"].is_null());
            assert_eq!(
                body["viewer"],
                serde_json::json!({
                    "participation": null,
                    "attendee_participation": null,
                    "speaker_participation": null,
                    "co_speaker_participation": null,
                    "self_service_restricted": false,
                    "restriction": null,
                    "can_manage": false,
                    "staff_role": null
                })
            );
            assert!(!body.to_string().contains("meet.example.com"));
        }

        // Admins.
        for token in [&owner_token, &admin_token] {
            let (status, body) = get(&request, Some(token), &path, &[]).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(
                body["location"]["online_url"],
                "https://meet.example.com/room"
            );
            assert_eq!(
                body["viewer"],
                serde_json::json!({
                    "participation": null,
                    "attendee_participation": null,
                    "speaker_participation": null,
                    "co_speaker_participation": null,
                    "self_service_restricted": false,
                    "restriction": null,
                    "can_manage": true,
                    "staff_role": null
                })
            );
        }
    })
    .await;
}

/// The response has the documented v1.3 keys, with nulls present, UTC `Z` timestamps and no
/// numeric ids or internal columns.
#[tokio::test]
#[serial]
async fn event_view_has_the_documented_shape() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let id = event_at(
            &ctx,
            &owner,
            "published",
            "Shape test",
            48,
            &[
                ("capacity", "10"),
                ("registered_count", "3"),
                ("timezone", "'Asia/Ho_Chi_Minh'"),
            ],
        )
        .await;
        let (status, body) = get(&request, None, &format!("{BASE}/{id}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(keys(&body), VIEW_KEYS);
        assert_eq!(
            keys(&body["location"]),
            ["online_url", "type", "venue_address", "venue_name"]
        );
        assert_eq!(
            keys(&body["registration_window"]),
            ["closes_at", "is_open", "opens_at"]
        );
        assert_eq!(body["registration_window"]["is_open"], true);
        assert!(body["registration_window"]["closes_at"].is_null());
        assert!(body["registration_window"]["opens_at"].is_null());
        assert_eq!(
            keys(&body["speaker_application_window"]),
            ["closes_at", "enabled", "is_open"]
        );
        assert_eq!(body["speaker_application_window"]["enabled"], true);
        assert_eq!(body["speaker_application_window"]["is_open"], true);
        assert!(body["speaker_application_window"]["closes_at"].is_null());
        assert_eq!(body["approved_speaker_count"], 0);
        assert!(body["max_speakers"].is_null());
        assert_eq!(body["description"], "Description");
        assert_eq!(body["capacity"], 10);
        assert!(body["registered_count"].is_null());
        // Seats left are public while registration is open: capacity 10 minus 3 confirmed.
        assert_eq!(body["seats_remaining"], 7);
        assert_eq!(body["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(body["location"]["venue_name"], "Venue");
        assert!(body["location"]["venue_address"].is_null());
        for field in [
            "registration_closes_at",
            "speaker_materials_closes_at",
            "cancelled_at",
            "cancellation_reason",
        ] {
            assert!(body[field].is_null(), "{field}");
        }
        for field in [
            "starts_at",
            "ends_at",
            "published_at",
            "created_at",
            "updated_at",
        ] {
            assert!(body[field].as_str().unwrap().ends_with('Z'), "{field}");
        }
        let text = body.to_string();
        for forbidden in ["speaker_id", "created_by", "\"pid\"", "owner@example.com"] {
            assert!(!text.contains(forbidden), "{forbidden}: {text}");
        }
        // The only `id` is the pid string.
        assert!(body["id"].is_string());
    })
    .await;
}

/// `speaker_application_window.is_open` reflects published status, `speaker_applications_enabled`,
/// and `speaker_application_closes_at`.
#[tokio::test]
#[serial]
async fn event_view_reports_speaker_application_window_state() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let open = event_at(
            &ctx,
            &admin_user,
            "published",
            "Open Call",
            48,
            &[
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let (status, body) = get(&request, None, &format!("{BASE}/{open}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["speaker_application_window"]["enabled"], true);
        assert_eq!(body["speaker_application_window"]["is_open"], true);
        assert_eq!(body["max_speakers"], 5);

        let draft = event_at(
            &ctx,
            &admin_user,
            "draft",
            "Draft Call",
            48,
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let (status, body) = get(
            &request,
            Some(&admin_token),
            &format!("{BASE}/{draft}"),
            &[],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["speaker_application_window"]["enabled"], true);
        assert_eq!(body["speaker_application_window"]["is_open"], false);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn malformed_and_unknown_event_ids_are_404_and_invalid_sessions_see_guest_view() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let id = event_at(&ctx, &owner, "published", "Fine", 48, &[]).await;
        for bad in ["nope", "1", UNKNOWN] {
            let (status, body) = get(&request, None, &format!("{BASE}/{bad}"), &[]).await;
            assert_eq!(status, 404, "{bad}");
            assert_eq!(body["error"], "not_found");
        }
        // An invalid session cookie receives the guest view without a cookie update.
        let bad_resp = request
            .get(&format!("{BASE}/{id}"))
            .add_header(
                header::COOKIE,
                HeaderValue::from_static("eh_session=garbage"),
            )
            .await;
        assert_eq!(bad_resp.status_code(), 200, "{}", bad_resp.text());
        let body = json_body(&bad_resp.text());
        assert_eq!(body.get("viewer"), Some(&Value::Null));
        assert!(bad_resp.maybe_header(header::SET_COOKIE).is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #24 GET /events
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn public_list_defaults_to_upcoming_published_sorted_by_start() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        event_at(&ctx, &owner, "published", "Third", 72, &[]).await;
        event_at(&ctx, &owner, "published", "First", 24, &[]).await;
        event_at(&ctx, &owner, "published", "Second", 48, &[]).await;
        event_at(&ctx, &owner, "published", "Already started", -5, &[]).await;
        event_at(&ctx, &owner, "draft", "A draft", 30, &[]).await;
        event_at(&ctx, &owner, "cancelled", "Cancelled one", 30, &[]).await;
        event_at(&ctx, &owner, "completed", "Done one", 30, &[]).await;

        let (status, body) = get(&request, None, BASE, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(titles(&body), ["First", "Second", "Third"]);
        assert_eq!(
            body["meta"],
            serde_json::json!({"page": 1, "page_size": 25, "total_pages": 1, "total_items": 3})
        );
        // Signed-in callers see the same list.
        let (_, token) = plain(&request, &ctx, "u@example.com").await;
        let (status, again) = get(&request, Some(&token), BASE, &[]).await;
        assert_eq!(status, 200);
        assert_eq!(again, body);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_items_are_summaries() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.com").await;
        let (_, plain_token) = plain(&request, &ctx, "user@example.com").await;
        event_at(
            &ctx,
            &owner,
            "published",
            "Online talk",
            24,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;

        // Even an admin never gets the link in a list.
        for token in [None, Some(&plain_token), Some(&owner_token)] {
            let (status, body) = get(&request, token, BASE, &[]).await;
            assert_eq!(status, 200, "{body}");
            let item = &body["data"][0];
            let expected: Vec<&str> = VIEW_KEYS
                .iter()
                .copied()
                .filter(|k| {
                    !matches!(
                        *k,
                        "description"
                            | "viewer"
                            | "selection_criteria_note"
                            | "recap_markdown"
                            | "recording_url"
                            | "intake_questions"
                            | "live_engagement_enabled"
                            | "networking_directory_enabled"
                            | "qa_enabled"
                            | "qa_require_check_in"
                    )
                })
                .collect();
            assert_eq!(keys(item), expected);
            assert!(item["location"]["online_url"].is_null());
            assert_eq!(item["location"]["type"], "online");
            assert_eq!(item["speaker_application_window"]["enabled"], true);
            assert!(!body.to_string().contains("meet.example.com"));
            assert!(!body.to_string().contains("speaker_id"));
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_never_lists_drafts() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        event_at(&ctx, &owner, "draft", "Hidden", 24, &[]).await;
        for status_param in ["draft", "DRAFT"] {
            let (status, body) = get(&request, None, BASE, &[("status", status_param)]).await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        }
        let (status, body) = get(&request, None, BASE, &[("status", "bogus")]).await;
        assert_eq!(status, 400);
        assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        for status_param in ["published", "completed", "cancelled"] {
            let (_, body) = get(&request, None, BASE, &[("status", status_param)]).await;
            assert!(!titles(&body).contains(&"Hidden".to_string()));
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_status_filter_and_from_default() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        event_at(&ctx, &owner, "published", "Upcoming", 24, &[]).await;
        event_at(&ctx, &owner, "published", "Running", -1, &[]).await;
        event_at(&ctx, &owner, "completed", "Past completed", -72, &[]).await;
        event_at(&ctx, &owner, "cancelled", "Past cancelled", -48, &[]).await;
        event_at(&ctx, &owner, "cancelled", "Future cancelled", 48, &[]).await;

        // `from` defaults to now only for `published`.
        let (_, body) = get(&request, None, BASE, &[("status", "completed")]).await;
        assert_eq!(titles(&body), ["Past completed"]);
        let (_, body) = get(&request, None, BASE, &[("status", "cancelled")]).await;
        assert_eq!(titles(&body), ["Past cancelled", "Future cancelled"]);
        let (_, body) = get(&request, None, BASE, &[("status", "published")]).await;
        assert_eq!(titles(&body), ["Upcoming"]);
        // An explicit `from` in the past lifts the default.
        let (_, body) = get(
            &request,
            None,
            BASE,
            &[("status", "published"), ("from", "2000-01-01T00:00:00Z")],
        )
        .await;
        assert_eq!(titles(&body), ["Running", "Upcoming"]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_from_is_inclusive_and_to_is_exclusive() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        for (title, hour) in [("ten", 10), ("eleven", 11), ("twelve", 12)] {
            let starts = format!("'2031-05-01T{hour}:00:00Z'");
            let ends = format!("'2031-05-01T{hour}:30:00Z'");
            event_at(
                &ctx,
                &owner,
                "published",
                title,
                1,
                &[("starts_at", starts.as_str()), ("ends_at", ends.as_str())],
            )
            .await;
        }
        let (_, body) = get(
            &request,
            None,
            BASE,
            &[
                ("from", "2031-05-01T10:00:00Z"),
                ("to", "2031-05-01T12:00:00Z"),
            ],
        )
        .await;
        assert_eq!(titles(&body), ["ten", "eleven"]);
        // Offsets are honoured: 18:00+07:00 is 11:00Z.
        let (_, body) = get(
            &request,
            None,
            BASE,
            &[
                ("from", "2031-05-01T18:00:00+07:00"),
                ("to", "2031-05-01T19:00:00+07:00"),
            ],
        )
        .await;
        assert_eq!(titles(&body), ["eleven"]);
        let (_, body) = get(&request, None, BASE, &[("to", "2031-05-01T10:00:00Z")]).await;
        assert!(titles(&body).is_empty(), "to is exclusive");
        // `from` after the last one is empty.
        let (_, body) = get(&request, None, BASE, &[("from", "2031-05-01T12:00:01Z")]).await;
        assert!(titles(&body).is_empty());

        for (param, value) in [("from", "yesterday"), ("to", "2031-05-01"), ("from", "")] {
            let (status, body) = get(&request, None, BASE, &[(param, value)]).await;
            assert_eq!(status, 400, "{param}={value}");
            assert_eq!(body["errors"][param][0]["code"], "invalid_datetime");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_filters_by_location_type() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, _) = admin(&request, &ctx, "lan@example.com").await;
        let (minh, _) = admin(&request, &ctx, "minh@example.com").await;
        event_at(&ctx, &lan, "published", "Lan in person", 24, &[]).await;
        event_at(
            &ctx,
            &lan,
            "published",
            "Lan online",
            25,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://x.example.com'"),
            ],
        )
        .await;
        event_at(&ctx, &minh, "published", "Minh in person", 26, &[]).await;

        let (_, body) = get(&request, None, BASE, &[("location_type", "online")]).await;
        assert_eq!(titles(&body), ["Lan online"]);
        let (_, body) = get(&request, None, BASE, &[("location_type", "in_person")]).await;
        assert_eq!(titles(&body), ["Lan in person", "Minh in person"]);
        let (_, body) = get(&request, None, BASE, &[("location_type", "hybrid")]).await;
        assert!(titles(&body).is_empty());
        let (status, body) = get(&request, None, BASE, &[("location_type", "virtual")]).await;
        assert_eq!(status, 400);
        assert_eq!(
            body["errors"]["location_type"][0]["code"],
            "invalid_location_type"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_search_is_case_insensitive_and_literal() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        event_at(&ctx, &owner, "published", "100% Rust", 24, &[]).await;
        event_at(&ctx, &owner, "published", "100x Rust", 25, &[]).await;
        event_at(&ctx, &owner, "published", "snake_case talk", 26, &[]).await;
        event_at(&ctx, &owner, "published", "snakeXcase talk", 27, &[]).await;
        event_at(&ctx, &owner, "published", "Back\\slash", 28, &[]).await;

        assert_eq!(search(&request, "RUST").await, ["100% Rust", "100x Rust"]);
        assert_eq!(search(&request, "rUsT").await, ["100% Rust", "100x Rust"]);
        assert_eq!(search(&request, "100%").await, ["100% Rust"]);
        assert_eq!(search(&request, "0%").await, ["100% Rust"]);
        assert_eq!(search(&request, "e_c").await, ["snake_case talk"]);
        assert_eq!(search(&request, "e_").await, ["snake_case talk"]);
        assert_eq!(search(&request, "k\\s").await, ["Back\\slash"]);
        assert!(search(&request, "nothing like it").await.is_empty());
        // The search text is trimmed.
        assert_eq!(search(&request, "  100%  ").await, ["100% Rust"]);

        for bad in ["a", " a ", &"x".repeat(101)] {
            let (status, body) = get(&request, None, BASE, &[("q", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["errors"]["q"][0]["code"], "length");
        }
        let (status, _) = get(&request, None, BASE, &[("q", &"x".repeat(100))]).await;
        assert_eq!(status, 200);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_sorts_with_an_id_tiebreak() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        // Same start for `a` and `b` (tiebreak by id = insertion order), `c` starts later.
        let a = event_at(
            &ctx,
            &owner,
            "published",
            "a",
            24,
            &[("published_at", "now() - interval '3 days'")],
        )
        .await;
        let b = event_at(
            &ctx,
            &owner,
            "published",
            "b",
            24,
            &[("published_at", "now() - interval '1 days'")],
        )
        .await;
        // Make `b`'s start identical to `a`'s.
        execute(
            &ctx,
            "UPDATE events SET starts_at = (SELECT starts_at FROM events WHERE title = 'a'), \
             ends_at = (SELECT ends_at FROM events WHERE title = 'a') WHERE title = 'b'",
            vec![],
        )
        .await;
        let c = event_at(
            &ctx,
            &owner,
            "published",
            "c",
            48,
            &[("published_at", "now() - interval '2 days'")],
        )
        .await;

        let order = |sort: Option<&'static str>| {
            let request = &request;
            async move {
                let query: Vec<(&str, &str)> = sort.map(|s| ("sort", s)).into_iter().collect();
                let (status, body) = get(request, None, BASE, &query).await;
                assert_eq!(status, 200, "{sort:?}: {body}");
                ids(&body)
            }
        };
        assert_eq!(order(None).await, [a.clone(), b.clone(), c.clone()]);
        assert_eq!(
            order(Some("starts_at")).await,
            [a.clone(), b.clone(), c.clone()]
        );
        assert_eq!(
            order(Some("-starts_at")).await,
            [c.clone(), b.clone(), a.clone()]
        );
        // published: a (-3d), c (-2d), b (-1d).
        assert_eq!(
            order(Some("published_at")).await,
            [a.clone(), c.clone(), b.clone()]
        );
        assert_eq!(
            order(Some("-published_at")).await,
            [b.clone(), c.clone(), a.clone()]
        );

        for bad in ["title", "-title", "starts_at,id", "", "STARTS_AT"] {
            let (status, body) = get(&request, None, BASE, &[("sort", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_paginates_and_validates_paging() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        for n in 1..=5 {
            event_at(
                &ctx,
                &owner,
                "published",
                &format!("Event {n}"),
                24 + n,
                &[],
            )
            .await;
        }
        let (_, body) = get(&request, None, BASE, &[("page_size", "2"), ("page", "1")]).await;
        assert_eq!(titles(&body), ["Event 1", "Event 2"]);
        assert_eq!(
            body["meta"],
            serde_json::json!({"page": 1, "page_size": 2, "total_pages": 3, "total_items": 5})
        );
        let (_, body) = get(&request, None, BASE, &[("page_size", "2"), ("page", "3")]).await;
        assert_eq!(titles(&body), ["Event 5"]);
        // Past the end: empty data, same totals.
        let (status, body) = get(&request, None, BASE, &[("page_size", "2"), ("page", "9")]).await;
        assert_eq!(status, 200);
        assert!(titles(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 5);

        for (param, value) in [("page", "0"), ("page_size", "0"), ("page_size", "101")] {
            let (status, body) = get(&request, None, BASE, &[(param, value)]).await;
            assert_eq!(status, 400, "{param}={value}");
            assert_eq!(body["errors"][param][0]["code"], "range");
        }
    })
    .await;
}

/// The hand-written ILIKE fragment uses `$1`; it must keep working next to the other binds.
#[tokio::test]
#[serial]
async fn public_list_combines_every_filter() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, _) = admin(&request, &ctx, "lan@example.com").await;
        let (minh, _) = admin(&request, &ctx, "minh@example.com").await;
        for n in 1..=4 {
            event_at(
                &ctx,
                &lan,
                "published",
                &format!("Rust night {n}"),
                24 + n,
                &[],
            )
            .await;
        }
        event_at(&ctx, &lan, "published", "Go night", 30, &[]).await;
        event_at(
            &ctx,
            &minh,
            "published",
            "Rust night online",
            31,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("q", "rust"),
                ("status", "published"),
                ("location_type", "in_person"),
                ("from", "2000-01-01T00:00:00Z"),
                ("to", "2100-01-01T00:00:00Z"),
                ("sort", "-starts_at"),
                ("page_size", "2"),
                ("page", "2"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(titles(&body), ["Rust night 2", "Rust night 1"]);
        assert_eq!(body["meta"]["total_items"], 4);
        assert_eq!(body["meta"]["total_pages"], 2);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #42 GET /api/v1/admin/events
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn admin_list_returns_every_event_in_every_status_without_online_url() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (other_admin, _) = admin(&request, &ctx, "other-admin@example.com").await;
        event_at(&ctx, &admin_user, "draft", "Lan draft", 24, &[]).await;
        event_at(&ctx, &other_admin, "published", "Minh published", 25, &[]).await;
        event_at(&ctx, &other_admin, "cancelled", "Minh cancelled", 26, &[]).await;
        event_at(&ctx, &admin_user, "completed", "Lan completed", -72, &[]).await;
        event_at(
            &ctx,
            &admin_user,
            "draft",
            "Online draft",
            27,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;

        let (status, body) = get(&request, Some(&admin_token), ADMIN, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["data"][0]["pending_application_count"], 0);
        // Public list/detail never include pending_application_count even for Admin.
        let (_, pub_list) = get(&request, Some(&admin_token), BASE, &[]).await;
        assert!(pub_list["data"][0]
            .get("pending_application_count")
            .is_none());
        let (_, pub_detail) = get(
            &request,
            Some(&admin_token),
            &format!("{BASE}/{}", body["data"][2]["id"].as_str().unwrap()),
            &[],
        )
        .await;
        assert!(pub_detail.get("pending_application_count").is_none());
        assert_eq!(
            titles(&body),
            [
                "Lan completed",
                "Lan draft",
                "Minh published",
                "Minh cancelled",
                "Online draft"
            ]
        );
        assert_eq!(body["meta"]["total_items"], 5);
        assert!(body["data"][0].get("description").is_none());
        assert!(body["data"][0].get("viewer").is_none());
        assert!(body["data"][4]["location"]["online_url"].is_null());
        assert!(!body.to_string().contains("meet.example.com"));

        let (_, body) = get(&request, Some(&admin_token), ADMIN, &[("status", "draft")]).await;
        assert_eq!(titles(&body), ["Lan draft", "Online draft"]);
        let (_, body) = get(&request, Some(&admin_token), ADMIN, &[("q", "MINH")]).await;
        assert_eq!(titles(&body), ["Minh published", "Minh cancelled"]);
        let (status, body) = get(&request, Some(&admin_token), ADMIN, &[("status", "bogus")]).await;
        assert_eq!(status, 400);
        assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        let (_, body) = get(
            &request,
            Some(&admin_token),
            ADMIN,
            &[("page_size", "2"), ("page", "3")],
        )
        .await;
        assert_eq!(titles(&body), ["Online draft"]);
        assert_eq!(body["meta"]["total_pages"], 3);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_list_is_for_admins_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (admin2, admin2_token) = admin(&request, &ctx, "lan@example.com").await;
        event_at(&ctx, &admin2, "draft", "Lan draft", 24, &[]).await;

        let (status, body) = get(&request, Some(&user_token), ADMIN, &[]).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");
        assert!(!body.to_string().contains("Lan draft"));

        let (status, body) = get(&request, None, ADMIN, &[]).await;
        assert_eq!(status, 401, "{body}");
        assert_eq!(body["error"], "unauthorized");

        // Demoted admin (SQL, no `token_version` bump): 403 on live DB role check.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![admin2.id.into()],
        )
        .await;
        let (status, body) = get(&request, Some(&admin2_token), ADMIN, &[]).await;
        assert_eq!(status, 403, "{body}");
    })
    .await;
}

/// Titles matching `q` on the public list.
async fn search(request: &TestServer, q: &str) -> Vec<String> {
    let (status, body) = get(request, None, BASE, &[("q", q)]).await;
    assert_eq!(status, 200, "{q}: {body}");
    titles(&body)
}

/// Drafts have no `published_at`: they sort last in both directions (`NULLS LAST`) in
/// `/api/v1/admin/events`.
#[tokio::test]
#[serial]
async fn published_at_sorts_put_drafts_last_in_both_directions() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        event_at(&ctx, &owner, "draft", "draft-1", 10, &[]).await;
        event_at(
            &ctx,
            &owner,
            "published",
            "old",
            11,
            &[("published_at", "now() - interval '3 days'")],
        )
        .await;
        event_at(
            &ctx,
            &owner,
            "published",
            "new",
            12,
            &[("published_at", "now() - interval '1 days'")],
        )
        .await;
        event_at(&ctx, &owner, "draft", "draft-2", 13, &[]).await;

        let (status, asc) = get(
            &request,
            Some(&admin_token),
            ADMIN,
            &[("sort", "published_at")],
        )
        .await;
        assert_eq!(status, 200, "{ADMIN}: {asc}");
        assert_eq!(
            titles(&asc),
            ["old", "new", "draft-1", "draft-2"],
            "{ADMIN} ascending"
        );
        let (status, desc) = get(
            &request,
            Some(&admin_token),
            ADMIN,
            &[("sort", "-published_at")],
        )
        .await;
        assert_eq!(status, 200, "{ADMIN}: {desc}");
        assert_eq!(
            titles(&desc),
            ["new", "old", "draft-2", "draft-1"],
            "{ADMIN} descending"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Calendar extensions (API-14 & shared API-30 parser, CAL-02..CAL-11, CAL-23)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn calendar_all_public_excludes_drafts() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "calendar@example.com").await;
        let public = event_at(&ctx, &owner, "published", "Future", 48, &[]).await;
        let past = event_at(&ctx, &owner, "completed", "Past", -48, &[]).await;
        let cancelled = event_at(&ctx, &owner, "cancelled", "Cancelled", 72, &[]).await;
        let draft = event_at(
            &ctx,
            &owner,
            "draft",
            "Private",
            96,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/secret'"),
            ],
        )
        .await;

        // CAL-03: status=all includes published, completed, cancelled and excludes draft (guest & Admin).
        for token in [None, Some(&owner_token)] {
            let (status, body) = get(&request, token, BASE, &[("status", "all")]).await;
            assert_eq!(status, 200, "{body}");
            let result = ids(&body);
            assert!(result.contains(&public));
            assert!(result.contains(&past));
            assert!(result.contains(&cancelled));
            assert!(!result.contains(&draft));
            assert_eq!(result.len(), 3);
            assert!(!body.to_string().contains("meet.example.com"));
            assert!(!body.to_string().contains("pending_application_count"));
        }

        // CAL-04: explicit public status=draft remains rejected even for Admin.
        for token in [None, Some(&owner_token)] {
            let (status, body) = get(&request, token, BASE, &[("status", "draft")]).await;
            assert_eq!(status, 400, "{body}");
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        }

        // CAL-02: omitted status on public still defaults to upcoming published only.
        let (status, body) = get(&request, None, BASE, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), std::slice::from_ref(&public));

        // CAL-11: Admin defaults remain all statuses including drafts, and Admin rejects status=all.
        let (status, body) = get(&request, Some(&owner_token), ADMIN, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body).len(), 4);
        assert!(ids(&body).contains(&draft));

        let (status, body) = get(&request, Some(&owner_token), ADMIN, &[("status", "all")]).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_overlap_boundaries_and_spanning_events() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "overlap@example.com").await;

        let insert_range = |title: &'static str,
                            status: &'static str,
                            starts: &'static str,
                            ends: &'static str| {
            let ctx = &ctx;
            let owner = &owner;
            async move {
                let title_sql = format!("'{title}'");
                let starts_sql = format!("'{starts}'");
                let ends_sql = format!("'{ends}'");
                insert_event(
                    ctx,
                    owner.id,
                    status,
                    &[
                        ("title", title_sql.as_str()),
                        ("starts_at", starts_sql.as_str()),
                        ("ends_at", ends_sql.as_str()),
                    ],
                )
                .await
            }
        };

        // Visible window: [2031-11-01T00:00:00+07:00, 2031-12-01T00:00:00+07:00)
        // CAL-07: ends exactly at range start -> excluded.
        insert_range(
            "Ends at from",
            "published",
            "2031-10-31T22:00:00+07:00",
            "2031-11-01T00:00:00+07:00",
        )
        .await;
        // CAL-08: starts exactly at range end -> excluded.
        insert_range(
            "Starts at to",
            "published",
            "2031-12-01T00:00:00+07:00",
            "2031-12-01T02:00:00+07:00",
        )
        .await;
        // CAL-06: spans entire range -> included once.
        let spans = insert_range(
            "Spans all",
            "cancelled",
            "2031-10-15T00:00:00+07:00",
            "2031-12-15T00:00:00+07:00",
        )
        .await;
        // CAL-05: starts before range, ends inside -> included.
        let starts_before = insert_range(
            "Starts before",
            "completed",
            "2031-10-31T20:00:00+07:00",
            "2031-11-01T01:00:00+07:00",
        )
        .await;
        // CAL-09: starts exactly at range start -> included.
        let starts_at_from = insert_range(
            "Starts at from",
            "published",
            "2031-11-01T00:00:00+07:00",
            "2031-11-01T01:00:00+07:00",
        )
        .await;
        // CAL-09: ends exactly at range end -> included.
        let ends_at_to = insert_range(
            "Ends at to",
            "published",
            "2031-11-30T23:00:00+07:00",
            "2031-12-01T00:00:00+07:00",
        )
        .await;
        // Draft inside range -> excluded even for Admin calling public endpoint.
        insert_range(
            "Hidden draft",
            "draft",
            "2031-11-15T10:00:00+07:00",
            "2031-11-15T12:00:00+07:00",
        )
        .await;

        let params = [
            ("status", "all"),
            ("date_mode", "overlap"),
            ("from", "2031-11-01T00:00:00+07:00"),
            ("to", "2031-12-01T00:00:00+07:00"),
            ("sort", "starts_at"),
        ];
        for token in [None, Some(&owner_token)] {
            let (status, body) = get(&request, token, BASE, &params).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(
                ids(&body),
                [
                    spans.clone(),
                    starts_before.clone(),
                    starts_at_from.clone(),
                    ends_at_to.clone(),
                ]
            );
            assert_eq!(body["meta"]["total_items"], 4);
        }

        // Overlap must not inject default from=now when status is omitted (published).
        let past_published = insert_range(
            "Past published",
            "published",
            "2020-11-10T10:00:00Z",
            "2020-11-10T12:00:00Z",
        )
        .await;
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("date_mode", "overlap"),
                ("from", "2020-11-01T00:00:00Z"),
                ("to", "2020-12-01T00:00:00Z"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [past_published]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn overlap_validation_and_admin_compatibility() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "validation@example.com").await;
        let draft = event_at(
            &ctx,
            &owner,
            "draft",
            "Draft in window",
            1,
            &[
                ("starts_at", "'2026-11-10T10:00:00Z'"),
                ("ends_at", "'2026-11-10T12:00:00Z'"),
            ],
        )
        .await;
        let published = event_at(
            &ctx,
            &owner,
            "published",
            "Published in window",
            1,
            &[
                ("starts_at", "'2026-11-15T10:00:00Z'"),
                ("ends_at", "'2026-11-15T12:00:00Z'"),
            ],
        )
        .await;

        // Unknown date_mode -> 400 validation_failed (field: date_mode, code: invalid_date_mode).
        for bad_mode in ["ends", "", "OVERLAP"] {
            for (path, token) in [(BASE, None), (ADMIN, Some(&owner_token))] {
                let (status, body) = get(&request, token, path, &[("date_mode", bad_mode)]).await;
                assert_eq!(status, 400, "{path} date_mode={bad_mode}: {body}");
                assert_eq!(body["error"], "validation_failed");
                assert_eq!(body["errors"]["date_mode"][0]["code"], "invalid_date_mode");
            }
        }

        // Legacy date_mode=starts preserves reversed-range empty 200 behavior and optional bounds.
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("date_mode", "starts"),
                ("from", "2031-12-01T00:00:00Z"),
                ("to", "2031-11-01T00:00:00Z"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert!(ids(&body).is_empty());

        // Missing bounds in overlap mode -> field & code "required".
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[("date_mode", "overlap"), ("to", "2026-12-01T00:00:00Z")],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["from"][0]["code"], "required");

        let (status, body) = get(
            &request,
            None,
            BASE,
            &[("date_mode", "overlap"), ("from", "2026-11-01T00:00:00Z")],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["to"][0]["code"], "required");

        let (status, body) = get(&request, None, BASE, &[("date_mode", "overlap")]).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["from"][0]["code"], "required");
        assert_eq!(body["errors"]["to"][0]["code"], "required");

        // Malformed bounds in overlap mode -> invalid_datetime.
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("date_mode", "overlap"),
                ("from", "2026-11-01"),
                ("to", "2026-12-01T00:00:00Z"),
            ],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["from"][0]["code"], "invalid_datetime");

        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("date_mode", "overlap"),
                ("from", "2026-11-01T00:00:00Z"),
                ("to", "not-a-date"),
            ],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["to"][0]["code"], "invalid_datetime");

        // Zero-length (including cross-offset equal instant) & reversed bounds -> to / invalid_date_range.
        for (from, to) in [
            ("2026-11-01T00:00:00Z", "2026-11-01T00:00:00Z"),
            ("2026-11-01T00:00:00+07:00", "2026-10-31T17:00:00Z"),
            ("2026-12-01T00:00:00Z", "2026-11-01T00:00:00Z"),
        ] {
            let (status, body) = get(
                &request,
                None,
                BASE,
                &[("date_mode", "overlap"), ("from", from), ("to", to)],
            )
            .await;
            assert_eq!(status, 400, "{from}..{to}: {body}");
            assert_eq!(body["errors"]["to"][0]["code"], "invalid_date_range");
        }

        // > 62 days -> to / range_too_large; exactly 62 days -> 200.
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("date_mode", "overlap"),
                ("from", "2026-11-01T00:00:00Z"),
                ("to", "2027-01-02T00:00:01Z"),
            ],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["to"][0]["code"], "range_too_large");

        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("status", "all"),
                ("date_mode", "overlap"),
                ("from", "2026-11-01T00:00:00Z"),
                ("to", "2027-01-02T00:00:00Z"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), std::slice::from_ref(&published));

        // Admin endpoint supports date_mode=overlap under the same bounded rules and includes drafts.
        let (status, body) = get(
            &request,
            Some(&owner_token),
            ADMIN,
            &[
                ("date_mode", "overlap"),
                ("from", "2026-11-01T00:00:00Z"),
                ("to", "2027-01-02T00:00:00Z"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [draft, published]);

        let (status, body) = get(
            &request,
            Some(&owner_token),
            ADMIN,
            &[
                ("date_mode", "overlap"),
                ("from", "2026-11-01T00:00:00Z"),
                ("to", "2027-01-02T00:00:01Z"),
            ],
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["errors"]["to"][0]["code"], "range_too_large");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_overlap_intersects_title_search_location_and_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "intersect@example.com").await;

        let match_pub = event_at(
            &ctx,
            &owner,
            "published",
            "Rust Calendar Online",
            1,
            &[
                ("starts_at", "'2031-11-05T10:00:00Z'"),
                ("ends_at", "'2031-11-05T12:00:00Z'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/1'"),
            ],
        )
        .await;
        let match_completed = event_at(
            &ctx,
            &owner,
            "completed",
            "Rust Retrospective Online",
            1,
            &[
                ("starts_at", "'2031-10-31T23:00:00Z'"),
                ("ends_at", "'2031-11-01T01:00:00Z'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/2'"),
            ],
        )
        .await;
        // Excluded by title
        event_at(
            &ctx,
            &owner,
            "published",
            "Go Online",
            1,
            &[
                ("starts_at", "'2031-11-06T10:00:00Z'"),
                ("ends_at", "'2031-11-06T12:00:00Z'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/3'"),
            ],
        )
        .await;
        // Excluded by location_type
        event_at(
            &ctx,
            &owner,
            "published",
            "Rust In-Person",
            1,
            &[
                ("starts_at", "'2031-11-07T10:00:00Z'"),
                ("ends_at", "'2031-11-07T12:00:00Z'"),
                ("location_type", "'in_person'"),
            ],
        )
        .await;
        // Excluded by range
        event_at(
            &ctx,
            &owner,
            "published",
            "Rust Outside Range",
            1,
            &[
                ("starts_at", "'2031-12-01T00:00:00Z'"),
                ("ends_at", "'2031-12-01T02:00:00Z'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/4'"),
            ],
        )
        .await;
        // Excluded by draft status
        event_at(
            &ctx,
            &owner,
            "draft",
            "Rust Draft Online",
            1,
            &[
                ("starts_at", "'2031-11-08T10:00:00Z'"),
                ("ends_at", "'2031-11-08T12:00:00Z'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/5'"),
            ],
        )
        .await;

        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("status", "all"),
                ("date_mode", "overlap"),
                ("from", "2031-11-01T00:00:00Z"),
                ("to", "2031-12-01T00:00:00Z"),
                ("location_type", "online"),
                ("q", "rust"),
                ("sort", "starts_at"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [match_completed, match_pub.clone()]);

        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("status", "published"),
                ("date_mode", "overlap"),
                ("from", "2031-11-01T00:00:00Z"),
                ("to", "2031-12-01T00:00:00Z"),
                ("location_type", "online"),
                ("q", "rust"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [match_pub]);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// ETag of GET /events/{id} depends on the per-viewer body
// ---------------------------------------------------------------------------------------------

async fn get_event_raw(
    request: &TestServer,
    token: Option<&TestSession>,
    id: &str,
    if_none_match: Option<&str>,
) -> axum_test::TestResponse {
    let mut req = request.get(&format!("{BASE}/{id}"));
    if let Some(token) = token {
        req = req.with_session(token);
    }
    if let Some(tag) = if_none_match {
        req = req.add_header(
            axum::http::header::IF_NONE_MATCH,
            axum::http::HeaderValue::from_str(tag).unwrap(),
        );
    }
    req.await
}

fn etag_of(response: &axum_test::TestResponse) -> String {
    response
        .header(axum::http::header::ETAG)
        .to_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
#[serial]
async fn event_etag_follows_the_viewer_body_and_is_never_shared() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let (_, token) = plain(&request, &ctx, "applicant@example.com").await;
        let (_, other_token) = plain(&request, &ctx, "bystander@example.com").await;
        let id = event_at(&ctx, &owner, "published", "Etag test", 48, &[]).await;

        let before = get_event_raw(&request, Some(&token), &id, None).await;
        assert_eq!(before.status_code(), 200);
        assert_eq!(
            before.header("cache-control").to_str().unwrap(),
            "private, no-cache"
        );
        let before_vary = before.header("vary");
        let before_vary = before_vary.to_str().unwrap();
        assert!(
            before_vary
                .split(',')
                .any(|v| v.trim().eq_ignore_ascii_case("cookie")),
            "expected Vary to include Cookie, got {before_vary}"
        );
        let etag_before = etag_of(&before);
        assert!(json_body(&before.text())["viewer"]["attendee_participation"].is_null());

        // An unchanged body still revalidates to 304.
        let same = get_event_raw(&request, Some(&token), &id, Some(&etag_before)).await;
        assert_eq!(same.status_code(), 304);

        let applied = request
            .post(&format!("{BASE}/{id}/registrations"))
            .with_session(&token)
            .json(&serde_json::json!({ "reason": "I want to learn practical cloud skills." }))
            .await;
        assert_eq!(applied.status_code(), 201, "{}", applied.text());

        // The previous ETag must not hide the new participation.
        let after = get_event_raw(&request, Some(&token), &id, Some(&etag_before)).await;
        assert_eq!(after.status_code(), 200);
        let etag_after = etag_of(&after);
        assert_ne!(etag_before, etag_after);
        let body = json_body(&after.text());
        assert_eq!(
            body["viewer"]["attendee_participation"]["status"],
            "pending"
        );

        // Viewers with different bodies never share a validator.
        let bystander = get_event_raw(&request, Some(&other_token), &id, Some(&etag_after)).await;
        assert_eq!(bystander.status_code(), 200);
        assert_ne!(etag_of(&bystander), etag_after);
        let guest = get_event_raw(&request, None, &id, Some(&etag_after)).await;
        assert_eq!(guest.status_code(), 200);
        assert_ne!(etag_of(&guest), etag_after);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn check_in_priority_orders_admin_events_before_pagination() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = admin(&request, &ctx, "priority@example.test").await;
        let (_, member) = plain(&request, &ctx, "priority-member@example.test").await;
        let old_open = event_at(
            &ctx,
            &owner,
            "published",
            "Priority old gate",
            -4,
            &[
                ("starts_at", "now() - interval '1 day'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        let mut ties = Vec::new();
        for title in ["Priority gate A", "Priority gate B"] {
            ties.push(
                event_at(
                    &ctx,
                    &owner,
                    "published",
                    title,
                    0,
                    &[
                        (
                            "starts_at",
                            "date_trunc('day', now() at time zone 'UTC') at time zone 'UTC'",
                        ),
                        ("ends_at", "now() + interval '1 hour'"),
                    ],
                )
                .await,
            );
        }
        ties.reverse(); // Equal opening times use the descending event primary key.
        let soon = event_at(&ctx, &owner, "published", "Priority upcoming near", 4, &[]).await;
        let later = event_at(&ctx, &owner, "published", "Priority upcoming far", 30, &[]).await;
        let draft = event_at(&ctx, &owner, "draft", "Priority draft", 40, &[]).await;
        let cancelled = event_at(&ctx, &owner, "cancelled", "Priority cancelled", 25, &[]).await;
        let closed = event_at(&ctx, &owner, "published", "Priority closed", -5, &[]).await;
        let complete = event_at(&ctx, &owner, "completed", "Priority complete", -72, &[]).await;

        let expected = vec![
            old_open.clone(),
            ties[0].clone(),
            ties[1].clone(),
            soon.clone(),
            later.clone(),
            draft.clone(),
            cancelled,
            closed.clone(),
            complete.clone(),
        ];
        let mut actual = Vec::new();
        let mut default_order = Vec::new();
        let mut descending = Vec::new();
        for n in 1..=5 {
            let page = n.to_string();
            let paging = [("page", page.as_str()), ("page_size", "2")];
            let (status, body) = get(
                &request,
                Some(&token),
                ADMIN,
                &[paging[0], paging[1], ("sort", "check_in_priority")],
            )
            .await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(
                body["meta"],
                serde_json::json!({"page": n, "page_size": 2, "total_pages": 5, "total_items": 9})
            );
            assert!(body["data"][0]["pending_application_count"].is_number());
            actual.extend(ids(&body));

            let (status, body) = get(&request, Some(&token), ADMIN, &paging).await;
            assert_eq!(status, 200, "{body}");
            default_order.extend(ids(&body));
            let (status, body) = get(
                &request,
                Some(&token),
                ADMIN,
                &[paging[0], paging[1], ("sort", "-starts_at")],
            )
            .await;
            assert_eq!(status, 200, "{body}");
            descending.extend(ids(&body));
        }
        assert_eq!(actual, expected);
        assert_eq!(default_order[0], complete);
        assert_eq!(descending[0], draft);
        assert!(descending.iter().position(|id| id == &old_open).unwrap() >= 2);

        let (status, filtered) = get(
            &request,
            Some(&token),
            ADMIN,
            &[
                ("sort", "check_in_priority"),
                ("status", "published"),
                ("q", "Priority upcoming"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{filtered}");
        assert_eq!(ids(&filtered), vec![soon, later]);
        assert_eq!(filtered["meta"]["total_items"], 2);
        for (path, session, sort, expected_status) in [
            (ADMIN, Some(&member), "check_in_priority", 403),
            (ADMIN, Some(&token), "bad_priority", 400),
            (BASE, None, "check_in_priority", 400),
        ] {
            assert_eq!(
                get(&request, session, path, &[("sort", sort)]).await.0,
                expected_status
            );
        }
    })
    .await;
}
