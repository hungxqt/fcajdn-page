//! Endpoints #14, #15, #31 and the registration part of #25 (design 8.6.2, 8.6.8, 8.7.3, 6.7,
//! TC-AZ-08). Reads only: seeding is raw SQL, so counters are not touched here.

use event_platform::{
    app::App,
    models::{_entities::event_registrations, _entities::users},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::Value;
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_speaker, create_user, execute, insert_event, login,
    registration_insert_sql, row, TEST_PASSWORD,
};

const ME: &str = "/api/v1/me/registrations";
const EVENTS: &str = "/api/v1/events";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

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

async fn plain(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn speaker(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_speaker(ctx, email).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, String) {
    let user = create_admin(ctx, email).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

/// An event owned by `owner`, starting `hours` from now (negative = past), one hour long; a past
/// start of a published event keeps `ends_at` in the future so the row stays valid.
async fn event_at(
    ctx: &AppContext,
    owner: &users::Model,
    status: &str,
    hours: i64,
    extra: &[(&str, &str)],
) -> String {
    let starts = format!("now() + interval '{hours} hours'");
    let ends = format!("now() + interval '{} hours'", hours + 1);
    let mut overrides: Vec<(&str, &str)> =
        vec![("starts_at", starts.as_str()), ("ends_at", ends.as_str())];
    overrides.extend_from_slice(extra);
    insert_event(ctx, owner.id, Some(owner.id), status, &overrides).await
}

/// Seed a registration by SQL. `registered_at` is a SQL literal; `cancelled` also sets
/// `cancelled_at`. Returns the registration pid.
async fn seed(
    ctx: &AppContext,
    event_pid: &str,
    user_id: i64,
    status: &str,
    registered_at: &str,
) -> String {
    let event = row(ctx, event_pid).await;
    let status_sql = format!("'{status}'");
    let mut overrides = vec![
        ("status", status_sql.as_str()),
        ("registered_at", registered_at),
    ];
    if status == "cancelled" {
        overrides.push(("cancelled_at", "now()"));
    }
    execute(
        ctx,
        &registration_insert_sql(event.id, user_id, &overrides),
        vec![],
    )
    .await;
    event_registrations::Entity::find()
        .filter(event_registrations::Column::EventId.eq(event.id))
        .filter(event_registrations::Column::UserId.eq(user_id))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("seeded")
        .pid
        .to_string()
}

fn ids(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

fn sorted_keys(v: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

// ---------------------------------------------------------------------------------------------
// #14
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn list_has_the_pinned_shape_and_all_four_effective_statuses() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let open = event_at(&ctx, &owner, "published", 24, &[]).await;
        let cancelled_by_me = event_at(&ctx, &owner, "published", 25, &[]).await;
        let cancelled_event = event_at(&ctx, &owner, "cancelled", 26, &[]).await;
        let completed_event = event_at(&ctx, &owner, "completed", -48, &[]).await;
        seed(
            &ctx,
            &open,
            me.id,
            "registered",
            "now() - interval '4 minutes'",
        )
        .await;
        seed(
            &ctx,
            &cancelled_by_me,
            me.id,
            "cancelled",
            "now() - interval '3 minutes'",
        )
        .await;
        seed(
            &ctx,
            &cancelled_event,
            me.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        seed(
            &ctx,
            &completed_event,
            me.id,
            "registered",
            "now() - interval '1 minutes'",
        )
        .await;

        let (status, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(sorted_keys(&body), ["data", "meta"]);
        assert_eq!(body["meta"]["page"], 1);
        assert_eq!(body["meta"]["page_size"], 25);
        assert_eq!(body["meta"]["total_items"], 4);
        let data = body["data"].as_array().unwrap();
        // Default sort: -registered_at.
        let effective: Vec<(&str, &str)> = data
            .iter()
            .map(|i| {
                (
                    i["event"]["id"].as_str().unwrap(),
                    i["effective_status"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            effective,
            [
                (completed_event.as_str(), "event_completed"),
                (cancelled_event.as_str(), "event_cancelled"),
                (cancelled_by_me.as_str(), "cancelled"),
                (open.as_str(), "registered"),
            ]
        );
        assert_eq!(
            sorted_keys(&data[0]),
            [
                "can_cancel_until",
                "cancelled_at",
                "effective_status",
                "event",
                "id",
                "registered_at",
                "status"
            ]
        );
        assert_eq!(
            sorted_keys(&data[0]["event"]),
            ["ends_at", "id", "starts_at", "status", "title"]
        );
        assert!(data[0]["cancelled_at"].is_null());
        assert!(data[2]["cancelled_at"].is_string());
        // The wire status stays the registration's own.
        assert_eq!(data[1]["status"], "registered");
        assert_eq!(data[1]["event"]["status"], "cancelled");
        let text = body.to_string();
        assert!(!text.contains("\"user_id\""));
        assert!(!text.contains("event_id"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_requires_authentication_and_is_own_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let (other, other_token) = plain(&request, &ctx, "other@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let mine = seed(&ctx, &event, me.id, "registered", "now()").await;
        let theirs = seed(&ctx, &event, other.id, "registered", "now()").await;

        let (status, _) = get(&request, None, ME, &[]).await;
        assert_eq!(status, 401);

        let (_, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(ids(&body), [mine.as_str()]);
        let (_, body) = get(&request, Some(&other_token), ME, &[]).await;
        assert_eq!(ids(&body), [theirs]);
        // An admin sees only their own registrations here too.
        let (status, body) = get(&request, Some(&admin_token), ME, &[]).await;
        assert_eq!(status, 200);
        assert!(ids(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_filters_by_status() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let e1 = event_at(&ctx, &owner, "published", 24, &[]).await;
        let e2 = event_at(&ctx, &owner, "published", 25, &[]).await;
        let reg = seed(
            &ctx,
            &e1,
            me.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        let can = seed(
            &ctx,
            &e2,
            me.id,
            "cancelled",
            "now() - interval '1 minutes'",
        )
        .await;

        let (_, body) = get(&request, Some(&token), ME, &[("status", "registered")]).await;
        assert_eq!(ids(&body), [reg.as_str()]);
        let (_, body) = get(&request, Some(&token), ME, &[("status", "cancelled")]).await;
        assert_eq!(ids(&body), [can.as_str()]);
        // No default filter.
        let (_, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(ids(&body), [can, reg]);

        for bad in ["event_cancelled", "REGISTERED", "", "all"] {
            let (status, body) = get(&request, Some(&token), ME, &[("status", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["error"], "validation_failed");
            assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_filters_by_time_around_the_event_start() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let soon = event_at(&ctx, &owner, "published", 1, &[]).await;
        let later = event_at(&ctx, &owner, "published", 48, &[]).await;
        // Started an hour ago, still running: published, so it is `past` by `starts_at`.
        let running = event_at(&ctx, &owner, "published", -1, &[]).await;
        let done = event_at(&ctx, &owner, "completed", -72, &[]).await;
        let r_soon = seed(
            &ctx,
            &soon,
            me.id,
            "registered",
            "now() - interval '4 minutes'",
        )
        .await;
        let r_later = seed(
            &ctx,
            &later,
            me.id,
            "registered",
            "now() - interval '3 minutes'",
        )
        .await;
        let r_running = seed(
            &ctx,
            &running,
            me.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        let r_done = seed(
            &ctx,
            &done,
            me.id,
            "cancelled",
            "now() - interval '1 minutes'",
        )
        .await;

        let q = |time: &'static str| [("time", time), ("sort", "registered_at")];
        let (_, body) = get(&request, Some(&token), ME, &q("upcoming")).await;
        assert_eq!(ids(&body), [r_soon.clone(), r_later.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &q("past")).await;
        assert_eq!(ids(&body), [r_running.clone(), r_done.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &q("all")).await;
        assert_eq!(ids(&body), [r_soon, r_later, r_running, r_done]);
        assert_eq!(body["meta"]["total_items"], 4);

        // Combined with status.
        let (_, body) = get(
            &request,
            Some(&token),
            ME,
            &[("time", "past"), ("status", "cancelled")],
        )
        .await;
        assert_eq!(ids(&body).len(), 1);

        for bad in ["future", "UPCOMING", "", "now"] {
            let (status, body) = get(&request, Some(&token), ME, &[("time", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["errors"]["time"][0]["code"], "invalid_time");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_sorts_with_an_id_tiebreak() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        // Event start order is the reverse of registration order.
        let e_far = event_at(&ctx, &owner, "published", 72, &[]).await;
        let e_mid = event_at(&ctx, &owner, "published", 48, &[]).await;
        let e_near = event_at(&ctx, &owner, "published", 24, &[]).await;
        let r_far = seed(
            &ctx,
            &e_far,
            me.id,
            "registered",
            "now() - interval '3 minutes'",
        )
        .await;
        let r_mid = seed(
            &ctx,
            &e_mid,
            me.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        let r_near = seed(
            &ctx,
            &e_near,
            me.id,
            "registered",
            "now() - interval '1 minutes'",
        )
        .await;

        let sorted = |sort: &'static str| [("sort", sort)];
        let (_, body) = get(&request, Some(&token), ME, &sorted("registered_at")).await;
        assert_eq!(ids(&body), [r_far.clone(), r_mid.clone(), r_near.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &sorted("-registered_at")).await;
        assert_eq!(ids(&body), [r_near.clone(), r_mid.clone(), r_far.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(ids(&body), [r_near.clone(), r_mid.clone(), r_far.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &sorted("event_starts_at")).await;
        assert_eq!(ids(&body), [r_near.clone(), r_mid.clone(), r_far.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &sorted("-event_starts_at")).await;
        assert_eq!(ids(&body), [r_far, r_mid, r_near]);

        for bad in ["starts_at", "registered", "", "-id", "REGISTERED_AT"] {
            let (status, body) = get(&request, Some(&token), ME, &sorted(bad)).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");
        }

        // Ties: same registered_at, and two registrations for events that start together.
        execute(&ctx, "DELETE FROM event_registrations", vec![]).await;
        let same_start = "2099-01-01T00:00:00Z";
        let stamp = format!("'{same_start}'");
        let t1 = event_at(
            &ctx,
            &owner,
            "published",
            24,
            &[
                ("starts_at", "'2099-01-01T00:00:00Z'"),
                ("ends_at", "'2099-01-01T02:00:00Z'"),
            ],
        )
        .await;
        let t2 = event_at(
            &ctx,
            &owner,
            "published",
            24,
            &[
                ("starts_at", "'2099-01-01T00:00:00Z'"),
                ("ends_at", "'2099-01-01T02:00:00Z'"),
            ],
        )
        .await;
        let a = seed(&ctx, &t1, me.id, "registered", &stamp).await;
        let b = seed(&ctx, &t2, me.id, "registered", &stamp).await;
        let by_id = |pid: &str| {
            let pid = Uuid::parse_str(pid).unwrap();
            let ctx = ctx.clone();
            async move {
                event_registrations::Entity::find()
                    .filter(event_registrations::Column::Pid.eq(pid))
                    .one(&ctx.db)
                    .await
                    .unwrap()
                    .unwrap()
                    .id
            }
        };
        assert!(by_id(&a).await < by_id(&b).await);
        for (sort, expected) in [
            ("registered_at", [a.clone(), b.clone()]),
            ("-registered_at", [b.clone(), a.clone()]),
            ("event_starts_at", [a.clone(), b.clone()]),
            ("-event_starts_at", [b.clone(), a.clone()]),
        ] {
            let (_, body) = get(&request, Some(&token), ME, &sorted(sort)).await;
            assert_eq!(ids(&body), expected, "{sort}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_paginates_and_rejects_out_of_range_values() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let mut regs = Vec::new();
        for i in 0..5 {
            let event = event_at(&ctx, &owner, "published", 24 + i, &[]).await;
            let at = format!("now() - interval '{} minutes'", 10 - i);
            regs.push(seed(&ctx, &event, me.id, "registered", &at).await);
        }
        let page = |p: &'static str| [("sort", "registered_at"), ("page_size", "2"), ("page", p)];
        let (_, body) = get(&request, Some(&token), ME, &page("1")).await;
        assert_eq!(ids(&body), regs[0..2]);
        assert_eq!(body["meta"]["total_pages"], 3);
        assert_eq!(body["meta"]["total_items"], 5);
        let (_, body) = get(&request, Some(&token), ME, &page("3")).await;
        assert_eq!(ids(&body), regs[4..5]);
        let (status, body) = get(&request, Some(&token), ME, &page("9")).await;
        assert_eq!(status, 200);
        assert!(ids(&body).is_empty());

        for (param, value) in [("page", "0"), ("page_size", "0"), ("page_size", "101")] {
            let (status, body) = get(&request, Some(&token), ME, &[(param, value)]).await;
            assert_eq!(status, 400, "{param}={value}");
            assert_eq!(body["errors"][param][0]["code"], "range");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #15
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn show_returns_own_registrations_only_with_one_shared_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (me, token) = plain(&request, &ctx, "me@example.com").await;
        let (other, other_token) = plain(&request, &ctx, "other@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let mine = seed(&ctx, &event, me.id, "registered", "now()").await;
        let theirs = seed(&ctx, &event, other.id, "registered", "now()").await;

        let (status, body) = get(&request, Some(&token), &format!("{ME}/{mine}"), &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["id"], mine.as_str());
        assert_eq!(body["effective_status"], "registered");
        assert_eq!(body["event"]["id"], event.as_str());
        let (_, listed) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(listed["data"][0], body);
        let (status, body) =
            get(&request, Some(&other_token), &format!("{ME}/{theirs}"), &[]).await;
        assert_eq!(status, 200, "{body}");

        // Foreign (user and admin), unknown and malformed ids: the same 404 body.
        let foreign = format!("{ME}/{theirs}");
        let unknown = format!("{ME}/{UNKNOWN}");
        let malformed = format!("{ME}/not-a-uuid");
        let mut bodies = Vec::new();
        for (token, path) in [
            (&token, &foreign),
            (&admin_token, &foreign),
            (&token, &unknown),
            (&token, &malformed),
        ] {
            let (status, body) = get(&request, Some(token), path, &[]).await;
            assert_eq!(status, 404, "{path}");
            assert_eq!(body["error"], "not_found");
            bodies.push(body);
        }
        assert!(bodies.windows(2).all(|w| w[0] == w[1]), "{bodies:?}");
        assert!(!bodies[0].to_string().contains(&theirs));

        let (status, _) = get(&request, None, &format!("{ME}/{mine}"), &[]).await;
        assert_eq!(status, 401);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #31
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn attendees_owner_sees_names_without_emails_and_admin_sees_emails() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let a = create_user(&ctx, "a@example.com", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "b@example.com", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Tran Minh' WHERE id = $1",
            vec![a.id.into()],
        )
        .await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let ra = seed(
            &ctx,
            &event,
            a.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        let rb = seed(
            &ctx,
            &event,
            b.id,
            "registered",
            "now() - interval '1 minutes'",
        )
        .await;
        let path = format!("{EVENTS}/{event}/registrations");

        let (status, body) = get(&request, Some(&owner_token), &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(sorted_keys(&body), ["data", "meta"]);
        assert_eq!(ids(&body), [ra.clone(), rb.clone()]);
        let item = &body["data"][0];
        assert_eq!(
            sorted_keys(item),
            ["attendee", "id", "registered_at", "status"]
        );
        assert_eq!(sorted_keys(&item["attendee"]), ["email", "id", "name"]);
        assert_eq!(item["status"], "registered");
        assert_eq!(item["attendee"]["id"], a.pid.to_string());
        assert_eq!(item["attendee"]["name"], "Tran Minh");
        for item in body["data"].as_array().unwrap() {
            assert!(item["attendee"]["email"].is_null());
        }
        assert!(!body.to_string().contains("@example.com"));
        assert_eq!(body["meta"]["total_items"], 2);

        let (status, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [ra, rb]);
        assert_eq!(body["data"][0]["attendee"]["email"], "a@example.com");
        assert_eq!(body["data"][1]["attendee"]["email"], "b@example.com");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn attendees_access_matrix() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
        let (_, other_speaker) = speaker(&request, &ctx, "other@example.com").await;
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let published = event_at(&ctx, &owner, "published", 24, &[]).await;
        let draft = event_at(&ctx, &owner, "draft", 24, &[]).await;
        let p_path = format!("{EVENTS}/{published}/registrations");
        let d_path = format!("{EVENTS}/{draft}/registrations");

        // A published event: visible, but not manageable, so 403.
        for token in [&other_speaker, &user_token] {
            let (status, body) = get(&request, Some(token), &p_path, &[]).await;
            assert_eq!((status, body["error"].as_str()), (403, Some("forbidden")));
        }
        // A draft the viewer cannot manage does not exist for them.
        for token in [&other_speaker, &user_token] {
            let (status, body) = get(&request, Some(token), &d_path, &[]).await;
            assert_eq!((status, body["error"].as_str()), (404, Some("not_found")));
        }
        // Admin and (below) owner reach a draft; it has no registrations.
        let (status, body) = get(&request, Some(&admin_token), &d_path, &[]).await;
        assert_eq!(status, 200);
        assert!(ids(&body).is_empty());
        // Guests.
        for path in [&p_path, &d_path] {
            let (status, _) = get(&request, None, path, &[]).await;
            assert_eq!(status, 401);
        }
        // Unknown and malformed ids.
        for id in [UNKNOWN, "not-a-uuid"] {
            let (status, _) = get(
                &request,
                Some(&admin_token),
                &format!("{EVENTS}/{id}/registrations"),
                &[],
            )
            .await;
            assert_eq!(status, 404, "{id}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn attendees_owner_of_a_draft_and_a_demoted_owner() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = speaker(&request, &ctx, "owner@example.com").await;
        let draft = event_at(&ctx, &owner, "draft", 24, &[]).await;
        let path = format!("{EVENTS}/{draft}/registrations");
        let (status, _) = get(&request, Some(&owner_token), &path, &[]).await;
        assert_eq!(status, 200);
        // Role is read from the current row: once the owner is a plain user, a draft is 404.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![owner.id.into()],
        )
        .await;
        let (status, _) = get(&request, Some(&owner_token), &path, &[]).await;
        assert_eq!(status, 404);
        // On a published event the demoted owner can see it but no longer manage it: 403.
        let published = event_at(&ctx, &owner, "published", 24, &[]).await;
        let (status, body) = get(
            &request,
            Some(&owner_token),
            &format!("{EVENTS}/{published}/registrations"),
            &[],
        )
        .await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn attendees_filter_sort_and_paginate() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = speaker(&request, &ctx, "owner@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let other_event = event_at(&ctx, &owner, "published", 30, &[]).await;
        let mut regs = Vec::new();
        for i in 0..5 {
            let u = create_user(&ctx, &format!("u{i}@example.com"), TEST_PASSWORD, true).await;
            let at = format!("now() - interval '{} minutes'", 10 - i);
            regs.push(seed(&ctx, &event, u.id, "registered", &at).await);
        }
        let gone = create_user(&ctx, "gone@example.com", TEST_PASSWORD, true).await;
        let cancelled = seed(
            &ctx,
            &event,
            gone.id,
            "cancelled",
            "now() - interval '30 minutes'",
        )
        .await;
        // Same user on another event must not leak in.
        seed(&ctx, &other_event, gone.id, "registered", "now()").await;
        let path = format!("{EVENTS}/{event}/registrations");

        // Default: registered, ascending.
        let (_, body) = get(&request, Some(&token), &path, &[]).await;
        assert_eq!(ids(&body), regs);
        assert_eq!(body["meta"]["total_items"], 5);
        let (_, body) = get(&request, Some(&token), &path, &[("sort", "-registered_at")]).await;
        let mut rev = regs.clone();
        rev.reverse();
        assert_eq!(ids(&body), rev);
        let (_, body) = get(&request, Some(&token), &path, &[("status", "cancelled")]).await;
        assert_eq!(ids(&body), [cancelled]);
        assert_eq!(body["data"][0]["status"], "cancelled");

        let page = |p: &'static str| [("page_size", "2"), ("page", p)];
        let (_, body) = get(&request, Some(&token), &path, &page("2")).await;
        assert_eq!(ids(&body), regs[2..4]);
        assert_eq!(body["meta"]["total_pages"], 3);
        let (_, body) = get(&request, Some(&token), &path, &page("3")).await;
        assert_eq!(ids(&body), regs[4..5]);

        for bad in ["starts_at", "event_starts_at", "", "-registered"] {
            let (status, body) = get(&request, Some(&token), &path, &[("sort", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");
        }
        for bad in ["all", "event_cancelled", ""] {
            let (status, body) = get(&request, Some(&token), &path, &[("status", bad)]).await;
            assert_eq!(status, 400, "{bad}");
            assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
        }
        for (param, value) in [("page", "0"), ("page_size", "101")] {
            let (status, body) = get(&request, Some(&token), &path, &[(param, value)]).await;
            assert_eq!(status, 400);
            assert_eq!(body["errors"][param][0]["code"], "range");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// R8: #25 viewer fields, TC-AZ-08 (registered part), admin registration_count
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn event_detail_viewer_carries_the_viewers_registration() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
        let (registered, t_registered) = plain(&request, &ctx, "reg@example.com").await;
        let (cancelled, t_cancelled) = plain(&request, &ctx, "can@example.com").await;
        let (_, t_none) = plain(&request, &ctx, "none@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let reg = seed(&ctx, &event, registered.id, "registered", "now()").await;
        let can = seed(&ctx, &event, cancelled.id, "cancelled", "now()").await;
        let path = format!("{EVENTS}/{event}");

        let (_, body) = get(&request, Some(&t_registered), &path, &[]).await;
        assert_eq!(
            body["viewer"],
            serde_json::json!({
                "registration_id": reg,
                "registration_status": "registered",
                "can_manage": false
            })
        );
        let (_, body) = get(&request, Some(&t_cancelled), &path, &[]).await;
        assert_eq!(
            body["viewer"],
            serde_json::json!({
                "registration_id": can,
                "registration_status": "cancelled",
                "can_manage": false
            })
        );
        let (_, body) = get(&request, Some(&t_none), &path, &[]).await;
        assert_eq!(
            body["viewer"],
            serde_json::json!({
                "registration_id": null,
                "registration_status": null,
                "can_manage": false
            })
        );
        let (_, body) = get(&request, None, &path, &[]).await;
        assert!(body["viewer"].is_null());

        // Another event: the same user has no registration there.
        let other = event_at(&ctx, &owner, "published", 30, &[]).await;
        let (_, body) = get(
            &request,
            Some(&t_registered),
            &format!("{EVENTS}/{other}"),
            &[],
        )
        .await;
        assert!(body["viewer"]["registration_id"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_az_08_registered_viewer_sees_the_online_url_and_lists_never_do() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = speaker(&request, &ctx, "owner@example.com").await;
        let (registered, t_registered) = plain(&request, &ctx, "reg@example.com").await;
        let (cancelled, t_cancelled) = plain(&request, &ctx, "can@example.com").await;
        let (_, t_none) = plain(&request, &ctx, "none@example.com").await;
        let event = event_at(
            &ctx,
            &owner,
            "published",
            24,
            &[
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
            ],
        )
        .await;
        seed(&ctx, &event, registered.id, "registered", "now()").await;
        seed(&ctx, &event, cancelled.id, "cancelled", "now()").await;
        let path = format!("{EVENTS}/{event}");

        let (status, body) = get(&request, Some(&t_registered), &path, &[]).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["location"]["online_url"],
            "https://meet.example.com/room"
        );
        for token in [&t_cancelled, &t_none] {
            let (_, body) = get(&request, Some(token), &path, &[]).await;
            assert!(body["location"]["online_url"].is_null());
            assert!(!body.to_string().contains("meet.example.com"));
        }
        let (_, body) = get(&request, None, &path, &[]).await;
        assert!(!body.to_string().contains("meet.example.com"));

        // Lists never carry the link, for the registered user included: the public list and the
        // user's own registrations.
        let (_, body) = get(&request, Some(&t_registered), EVENTS, &[]).await;
        assert_eq!(body["data"].as_array().unwrap().len(), 1);
        assert!(body["data"][0]["location"]["online_url"].is_null());
        assert!(!body.to_string().contains("meet.example.com"));
        let (_, body) = get(&request, Some(&t_registered), ME, &[]).await;
        assert!(!body.to_string().contains("meet.example.com"));
        assert!(!body.to_string().contains("online_url"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_user_detail_counts_registered_registrations() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (me, _) = plain(&request, &ctx, "me@example.com").await;
        let owner = create_speaker(&ctx, "owner@example.com").await;
        let path = format!("/api/v1/admin/users/{}", me.pid);

        let (status, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["registration_count"], 0);

        let e1 = event_at(&ctx, &owner, "published", 24, &[]).await;
        let e2 = event_at(&ctx, &owner, "published", 25, &[]).await;
        let e3 = event_at(&ctx, &owner, "cancelled", 26, &[]).await;
        seed(&ctx, &e1, me.id, "registered", "now()").await;
        seed(&ctx, &e2, me.id, "cancelled", "now()").await;
        seed(&ctx, &e3, me.id, "registered", "now()").await;
        let (_, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(body["registration_count"], 2);
        assert_eq!(body["managed_event_count"], 0);
        // Another user's registrations do not count.
        let (_, body) = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{}", owner.pid),
            &[],
        )
        .await;
        assert_eq!(body["registration_count"], 0);
        assert_eq!(body["managed_event_count"], 3);
    })
    .await;
}
