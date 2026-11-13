//! Endpoints #24, #25, #17 and #42 (design 8.6.1, 8.6.2, TC-AZ-05, TC-AZ-08).

use event_platform::{app::App, models::_entities::users};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use serde_json::Value;
use serial_test::serial;

use crate::support::{
    create_admin, create_speaker, create_user, execute, insert_event, login, TEST_PASSWORD,
};

const BASE: &str = "/api/v1/events";
const ME: &str = "/api/v1/me/events";
const ADMIN: &str = "/api/v1/admin/events";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// GET with an optional token and query parameters.
async fn get(
    request: &TestServer,
    token: Option<&str>,
    path: &str,
    query: &[(&str, &str)],
) -> (u16, Value) {
    let mut req = request.get(path);
    if let Some(token) = token {
        req = req.authorization_bearer(token);
    }
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let response = req.await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn speaker(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_speaker(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_admin(ctx, email).await;
    let token = login(request, email, TEST_PASSWORD).await;
    (user, token)
}

async fn plain(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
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
    insert_event(ctx, owner.id, Some(owner.id), status, &overrides).await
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

const VIEW_KEYS: [&str; 20] = [
    "cancellation_deadline",
    "cancellation_reason",
    "cancelled_at",
    "capacity",
    "created_at",
    "description",
    "ends_at",
    "id",
    "location",
    "published_at",
    "registered_count",
    "registration_closes_at",
    "seats_remaining",
    "speaker",
    "starts_at",
    "status",
    "timezone",
    "title",
    "updated_at",
    "viewer",
];

// ---------------------------------------------------------------------------------------------
// #25 GET /events/{id}
// ---------------------------------------------------------------------------------------------

/// TC-AZ-05: another speaker's draft is 404 for everyone but its owner and an admin.
#[tokio::test]
#[serial]
async fn tc_az_05_a_draft_is_visible_to_its_manager_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "b@example.com").await;
        let (_, other_token) = speaker(&request, &ctx, "a@example.com").await;
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let draft = event_at(&ctx, &owner, "draft", "Secret plans", 48, &[]).await;
        let path = format!("{BASE}/{draft}");

        for token in [None, Some(other_token.as_str()), Some(user_token.as_str())] {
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

/// E2: the owner is the speaker who is *currently* a speaker. An ex-speaker gets 404 on their own
/// draft (writes give 403) and can_manage=false on a published one.
#[tokio::test]
#[serial]
async fn an_ex_speaker_cannot_read_their_own_draft() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = speaker(&request, &ctx, "ex@example.com").await;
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

/// TC-AZ-08: the online link is for the owner, admins and registered users (the registered part is
/// in `registrations_read`); `viewer` is null for a guest and carries `can_manage` for everyone
/// else. Here: managers see it, an unregistered user and another speaker do not.
#[tokio::test]
#[serial]
async fn tc_az_08_online_url_for_managers_and_not_for_unregistered() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.com").await;
        let (_, other_token) = speaker(&request, &ctx, "other@example.com").await;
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
                    "registration_id": null,
                    "registration_status": null,
                    "can_manage": false
                })
            );
            assert!(!body.to_string().contains("meet.example.com"));
        }

        // Owner and admin.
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
                    "registration_id": null,
                    "registration_status": null,
                    "can_manage": true
                })
            );
        }
    })
    .await;
}

/// The response has exactly the 8.6 keys, with nulls present, UTC `Z` timestamps and no numeric
/// ids or internal columns.
#[tokio::test]
#[serial]
async fn event_view_has_the_documented_shape() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        assert_eq!(keys(&body["speaker"]), ["headline", "id", "name"]);
        assert_eq!(body["speaker"]["id"], owner.pid.to_string());
        assert_eq!(body["speaker"]["name"], "Test User");
        assert_eq!(body["speaker"]["headline"], "Seeded speaker");
        assert_eq!(body["description"], "Description");
        assert_eq!(body["capacity"], 10);
        assert_eq!(body["registered_count"], 3);
        assert_eq!(body["seats_remaining"], 7);
        assert_eq!(body["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(body["location"]["venue_name"], "Venue");
        assert!(body["location"]["venue_address"].is_null());
        for field in [
            "registration_closes_at",
            "cancellation_deadline",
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

/// A speaker without a profile row has `headline: null`; an event without a speaker has
/// `speaker: null`.
#[tokio::test]
#[serial]
async fn speaker_card_handles_missing_profile_and_missing_speaker() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let bare = crate::support::create_with_role(&ctx, "bare@example.com", "speaker").await;
        let with_bare = insert_event(&ctx, admin_user.id, Some(bare.id), "published", &[]).await;
        let (status, body) = get(&request, None, &format!("{BASE}/{with_bare}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["speaker"]["headline"].is_null());
        assert_eq!(body["speaker"]["id"], bare.pid.to_string());

        let draft = insert_event(&ctx, admin_user.id, None, "draft", &[]).await;
        let (status, body) = get(
            &request,
            Some(&admin_token),
            &format!("{BASE}/{draft}"),
            &[],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert!(body["speaker"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn malformed_and_unknown_ids_are_404_and_bad_tokens_are_401() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
        let id = event_at(&ctx, &owner, "published", "Fine", 48, &[]).await;
        for bad in ["nope", "1", UNKNOWN] {
            let (status, body) = get(&request, None, &format!("{BASE}/{bad}"), &[]).await;
            assert_eq!(status, 404, "{bad}");
            assert_eq!(body["error"], "not_found");
        }
        // A header that is not a valid token is an error, not a silent guest.
        let (status, body) = get(&request, Some("garbage"), &format!("{BASE}/{id}"), &[]).await;
        assert_eq!(status, 401, "{body}");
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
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

        // Even the owner and an admin never get the link in a list.
        for token in [None, Some(owner_token.as_str()), Some(admin_token.as_str())] {
            let (status, body) = get(&request, token, BASE, &[]).await;
            assert_eq!(status, 200, "{body}");
            let item = &body["data"][0];
            let expected: Vec<&str> = VIEW_KEYS
                .iter()
                .copied()
                .filter(|k| *k != "description" && *k != "viewer")
                .collect();
            assert_eq!(keys(item), expected);
            assert!(item["location"]["online_url"].is_null());
            assert_eq!(item["location"]["type"], "online");
            assert_eq!(item["speaker"]["headline"], "Seeded speaker");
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
async fn public_list_filters_by_location_type_and_speaker() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, _) = speaker(&request, &ctx, "lan@example.com").await;
        let (minh, _) = speaker(&request, &ctx, "minh@example.com").await;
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
        let (_, body) = get(&request, None, BASE, &[("location_type", "hybrid")]).await;
        assert!(titles(&body).is_empty());
        let (status, body) = get(&request, None, BASE, &[("location_type", "virtual")]).await;
        assert_eq!(status, 400);
        assert_eq!(
            body["errors"]["location_type"][0]["code"],
            "invalid_location_type"
        );

        let lan_pid = lan.pid.to_string();
        let (_, body) = get(&request, None, BASE, &[("speaker_id", lan_pid.as_str())]).await;
        assert_eq!(titles(&body), ["Lan in person", "Lan online"]);
        // Both filters together.
        let (_, body) = get(
            &request,
            None,
            BASE,
            &[
                ("speaker_id", lan_pid.as_str()),
                ("location_type", "online"),
            ],
        )
        .await;
        assert_eq!(titles(&body), ["Lan online"]);
        // Unknown speaker: empty, not an error.
        let (status, body) = get(&request, None, BASE, &[("speaker_id", UNKNOWN)]).await;
        assert_eq!(status, 200, "{body}");
        assert!(titles(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 0);
        // A user who is not the speaker of anything: empty too.
        let (user_row, _) = plain(&request, &ctx, "u@example.com").await;
        let user_pid = user_row.pid.to_string();
        let (status, body) = get(&request, None, BASE, &[("speaker_id", user_pid.as_str())]).await;
        assert_eq!(status, 200, "{body}");
        assert!(titles(&body).is_empty());
        // Malformed: 400.
        for bad in ["nope", "1", ""] {
            let (status, body) = get(&request, None, BASE, &[("speaker_id", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(
                body["errors"]["speaker_id"][0]["code"],
                "invalid_speaker_id"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_list_search_is_case_insensitive_and_literal() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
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
        let (lan, _) = speaker(&request, &ctx, "lan@example.com").await;
        let (minh, _) = speaker(&request, &ctx, "minh@example.com").await;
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
        event_at(&ctx, &minh, "published", "Rust night minh", 31, &[]).await;
        let lan_pid = lan.pid.to_string();
        let (status, body) = get(
            &request,
            None,
            BASE,
            &[
                ("q", "rust"),
                ("status", "published"),
                ("speaker_id", lan_pid.as_str()),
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

#[tokio::test]
#[serial]
async fn public_list_loads_speaker_cards_for_the_whole_page() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, _) = speaker(&request, &ctx, "lan@example.com").await;
        let (admin_user, _) = admin(&request, &ctx, "boss@example.com").await;
        let bare = crate::support::create_with_role(&ctx, "bare@example.com", "speaker").await;
        event_at(&ctx, &lan, "published", "With profile", 24, &[]).await;
        event_at(&ctx, &lan, "published", "Same speaker", 25, &[]).await;
        insert_event(
            &ctx,
            admin_user.id,
            Some(bare.id),
            "published",
            &[
                ("title", "'No profile'"),
                ("starts_at", "now() + interval '26 hours'"),
                ("ends_at", "now() + interval '27 hours'"),
            ],
        )
        .await;
        insert_event(
            &ctx,
            admin_user.id,
            None,
            "draft",
            &[("title", "'No speaker'")],
        )
        .await;
        let (_, body) = get(&request, None, BASE, &[]).await;
        let data = body["data"].as_array().unwrap();
        assert_eq!(data.len(), 3);
        assert_eq!(data[0]["speaker"]["id"], lan.pid.to_string());
        assert_eq!(data[0]["speaker"]["headline"], "Seeded speaker");
        assert_eq!(data[1]["speaker"]["id"], lan.pid.to_string());
        assert!(data[2]["speaker"]["headline"].is_null());
        assert_eq!(data[2]["speaker"]["id"], bare.pid.to_string());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #17 GET /me/events
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn my_events_lists_own_events_in_every_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, lan_token) = speaker(&request, &ctx, "lan@example.com").await;
        let (minh, _) = speaker(&request, &ctx, "minh@example.com").await;
        event_at(&ctx, &lan, "draft", "Lan draft", 24, &[]).await;
        event_at(&ctx, &lan, "published", "Lan published", 25, &[]).await;
        event_at(&ctx, &lan, "published", "Lan running", -1, &[]).await;
        event_at(&ctx, &lan, "cancelled", "Lan cancelled", 26, &[]).await;
        event_at(&ctx, &lan, "completed", "Lan completed", -72, &[]).await;
        event_at(&ctx, &minh, "draft", "Minh draft", 24, &[]).await;
        event_at(&ctx, &minh, "published", "Minh published", 24, &[]).await;

        let (status, body) = get(&request, Some(&lan_token), ME, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            titles(&body),
            [
                "Lan completed",
                "Lan running",
                "Lan draft",
                "Lan published",
                "Lan cancelled"
            ]
        );
        assert_eq!(body["meta"]["total_items"], 5);
        // Summaries: no description, no viewer, no link.
        let item = &body["data"][0];
        assert!(item.get("description").is_none());
        assert!(item.get("viewer").is_none());

        let (_, body) = get(&request, Some(&lan_token), ME, &[("status", "draft")]).await;
        assert_eq!(titles(&body), ["Lan draft"]);
        let (_, body) = get(&request, Some(&lan_token), ME, &[("status", "cancelled")]).await;
        assert_eq!(titles(&body), ["Lan cancelled"]);
        let (_, body) = get(&request, Some(&lan_token), ME, &[("sort", "-starts_at")]).await;
        assert_eq!(titles(&body)[0], "Lan cancelled");
        // `speaker_id` of someone else cannot widen the list.
        let minh_pid = minh.pid.to_string();
        let (_, body) = get(
            &request,
            Some(&lan_token),
            ME,
            &[("speaker_id", minh_pid.as_str())],
        )
        .await;
        assert!(titles(&body).is_empty());
        let (status, body) = get(&request, Some(&lan_token), ME, &[("status", "bogus")]).await;
        assert_eq!(status, 400);
        assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn my_events_never_carries_the_online_link() {
    request::<App, _, _>(|request, ctx| async move {
        let (lan, token) = speaker(&request, &ctx, "lan@example.com").await;
        event_at(
            &ctx,
            &lan,
            "draft",
            "Online draft",
            24,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;
        let (status, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(status, 200);
        assert!(body["data"][0]["location"]["online_url"].is_null());
        assert!(!body.to_string().contains("meet.example.com"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn my_events_requires_the_speaker_role() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (lan, lan_token) = speaker(&request, &ctx, "lan@example.com").await;
        event_at(&ctx, &lan, "draft", "Lan draft", 24, &[]).await;

        for token in [&user_token, &admin_token] {
            let (status, body) = get(&request, Some(token), ME, &[]).await;
            assert_eq!(status, 403, "{body}");
            assert_eq!(body["error"], "forbidden");
        }
        let (status, body) = get(&request, None, ME, &[]).await;
        assert_eq!(status, 401, "{body}");
        assert_eq!(body["error"], "unauthorized");

        // Revoked after the token was issued (SQL, no `token_version` bump): 403, not an empty list.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![lan.id.into()],
        )
        .await;
        let (status, body) = get(&request, Some(&lan_token), ME, &[]).await;
        assert_eq!(status, 403, "{body}");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #42 GET /admin/events
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn admin_list_returns_every_event_including_foreign_drafts() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_user, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (lan, _) = speaker(&request, &ctx, "lan@example.com").await;
        let (minh, _) = speaker(&request, &ctx, "minh@example.com").await;
        event_at(&ctx, &lan, "draft", "Lan draft", 24, &[]).await;
        event_at(&ctx, &minh, "published", "Minh published", 25, &[]).await;
        event_at(&ctx, &minh, "cancelled", "Minh cancelled", 26, &[]).await;
        event_at(&ctx, &lan, "completed", "Lan completed", -72, &[]).await;
        insert_event(
            &ctx,
            admin_user.id,
            None,
            "draft",
            &[
                ("title", "'Nobody draft'"),
                ("starts_at", "now() + interval '27 hours'"),
                ("ends_at", "now() + interval '28 hours'"),
            ],
        )
        .await;

        let (status, body) = get(&request, Some(&admin_token), ADMIN, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            titles(&body),
            [
                "Lan completed",
                "Lan draft",
                "Minh published",
                "Minh cancelled",
                "Nobody draft"
            ]
        );
        assert_eq!(body["meta"]["total_items"], 5);
        assert!(body["data"][0].get("description").is_none());
        assert!(body["data"][0].get("viewer").is_none());
        // The speaker-less draft has a null speaker.
        assert!(body["data"][4]["speaker"].is_null());

        let (_, body) = get(&request, Some(&admin_token), ADMIN, &[("status", "draft")]).await;
        assert_eq!(titles(&body), ["Lan draft", "Nobody draft"]);
        let lan_pid = lan.pid.to_string();
        let (_, body) = get(
            &request,
            Some(&admin_token),
            ADMIN,
            &[("speaker_id", lan_pid.as_str())],
        )
        .await;
        assert_eq!(titles(&body), ["Lan completed", "Lan draft"]);
        let (_, body) = get(&request, Some(&admin_token), ADMIN, &[("q", "MINH")]).await;
        assert_eq!(titles(&body), ["Minh published", "Minh cancelled"]);
        let (_, body) = get(
            &request,
            Some(&admin_token),
            ADMIN,
            &[("page_size", "2"), ("page", "3")],
        )
        .await;
        assert_eq!(titles(&body), ["Nobody draft"]);
        assert_eq!(body["meta"]["total_pages"], 3);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_list_is_for_admins_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (lan, lan_token) = speaker(&request, &ctx, "lan@example.com").await;
        event_at(&ctx, &lan, "draft", "Lan draft", 24, &[]).await;
        for token in [&user_token, &lan_token] {
            let (status, body) = get(&request, Some(token), ADMIN, &[]).await;
            assert_eq!(status, 403, "{body}");
            assert_eq!(body["error"], "forbidden");
            assert!(!body.to_string().contains("Lan draft"));
        }
        let (status, body) = get(&request, None, ADMIN, &[]).await;
        assert_eq!(status, 401, "{body}");
    })
    .await;
}

/// Titles matching `q` on the public list.
async fn search(request: &TestServer, q: &str) -> Vec<String> {
    let (status, body) = get(request, None, BASE, &[("q", q)]).await;
    assert_eq!(status, 200, "{q}: {body}");
    titles(&body)
}

/// Drafts have no `published_at`: they sort last in both directions (`NULLS LAST`), in
/// `/me/events` and `/admin/events`.
#[tokio::test]
#[serial]
async fn published_at_sorts_put_drafts_last_in_both_directions() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.com").await;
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

        for (path, token) in [(ME, &owner_token), (ADMIN, &admin_token)] {
            let (status, asc) = get(&request, Some(token), path, &[("sort", "published_at")]).await;
            assert_eq!(status, 200, "{path}: {asc}");
            assert_eq!(
                titles(&asc),
                ["old", "new", "draft-1", "draft-2"],
                "{path} ascending"
            );
            let (status, desc) =
                get(&request, Some(token), path, &[("sort", "-published_at")]).await;
            assert_eq!(status, 200, "{path}: {desc}");
            assert_eq!(
                titles(&desc),
                ["new", "old", "draft-2", "draft-1"],
                "{path} descending"
            );
        }
    })
    .await;
}
