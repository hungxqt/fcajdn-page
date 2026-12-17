//! Endpoints #14, #15, #31 and the registration part of #25 (design 8.6.2, 8.6.8, 8.7.3, 6.7,
//! TC-AZ-08). Reads only: seeding is raw SQL, so counters are not touched here.

use event_platform::{
    app::App,
    models::{_entities::event_participations, _entities::users},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::Value;
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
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

async fn plain(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
    let user = create_user(ctx, email, TEST_PASSWORD, true).await;
    (user, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (users::Model, TestSession) {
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
    insert_event(ctx, owner.id, status, &overrides).await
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
    event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(user_id))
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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
                "application",
                "applied_at",
                "can_cancel_until",
                "can_reconfirm",
                "cancelled_at",
                "checked_in_at",
                "closed_reason",
                "effective_status",
                "event",
                "id",
                "reconfirmation_auto_release_deadline_at",
                "reconfirmation_open_at",
                "reconfirmation_requested_at",
                "reconfirmation_responded_at",
                "reconfirmation_status",
                "registered_at",
                "rsvp_reconfirmation_enabled",
                "status"
            ]
        );
        assert_eq!(
            sorted_keys(&data[0]["event"]),
            ["ends_at", "id", "starts_at", "status", "title"]
        );
        assert!(data[0]["application"].is_null());
        assert!(data[0]["applied_at"].is_string());
        assert!(data[0]["registered_at"].is_string());
        assert!(data[0]["cancelled_at"].is_null());
        assert!(data[2]["cancelled_at"].is_string());
        assert!(data[2]["can_cancel_until"].is_null());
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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
        let owner = create_admin(&ctx, "owner@example.com").await;
        let e1 = event_at(&ctx, &owner, "published", 24, &[]).await;
        let e2 = event_at(&ctx, &owner, "published", 25, &[]).await;
        let e3 = event_at(&ctx, &owner, "published", 26, &[]).await;
        let e4 = event_at(&ctx, &owner, "published", 27, &[]).await;
        let reg = seed(
            &ctx,
            &e1,
            me.id,
            "registered",
            "now() - interval '4 minutes'",
        )
        .await;
        let can = seed(
            &ctx,
            &e2,
            me.id,
            "cancelled",
            "now() - interval '3 minutes'",
        )
        .await;
        let pend = seed(&ctx, &e3, me.id, "pending", "now() - interval '2 minutes'").await;
        let rej = seed(&ctx, &e4, me.id, "rejected", "now() - interval '1 minutes'").await;

        let (_, body) = get(&request, Some(&token), ME, &[("status", "registered")]).await;
        assert_eq!(ids(&body), [reg.as_str()]);
        let (_, body) = get(&request, Some(&token), ME, &[("status", "cancelled")]).await;
        assert_eq!(ids(&body), [can.as_str()]);
        let (_, body) = get(&request, Some(&token), ME, &[("status", "pending")]).await;
        assert_eq!(ids(&body), [pend.as_str()]);
        let (_, body) = get(&request, Some(&token), ME, &[("status", "rejected")]).await;
        assert_eq!(ids(&body), [rej.as_str()]);
        let (_, body) = get(&request, Some(&token), ME, &[("event_id", &e3)]).await;
        assert_eq!(ids(&body), [pend.as_str()]);
        // No default filter: newest first.
        let (_, body) = get(&request, Some(&token), ME, &[]).await;
        assert_eq!(ids(&body), [rej, pend, can, reg]);

        let (status, body) = get(&request, Some(&token), ME, &[("event_id", "bad-uuid")]).await;
        assert_eq!(status, 400);
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["event_id"][0]["code"], "invalid_event_id");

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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
        let (_, body) = get(&request, Some(&token), ME, &sorted("applied_at")).await;
        assert_eq!(ids(&body), [r_far.clone(), r_mid.clone(), r_near.clone()]);
        let (_, body) = get(&request, Some(&token), ME, &sorted("-applied_at")).await;
        assert_eq!(ids(&body), [r_near.clone(), r_mid.clone(), r_far.clone()]);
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
        execute(&ctx, "DELETE FROM event_participations", vec![]).await;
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
                event_participations::Entity::find()
                    .filter(event_participations::Column::Pid.eq(pid))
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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
        let owner = create_admin(&ctx, "owner@example.com").await;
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
async fn attendees_admin_sees_registered_list_with_emails() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (_, plain_token) = plain(&request, &ctx, "plain@example.com").await;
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
        let path = format!("/api/v1/admin/events/{event}/registrations");

        let (status, body) = get(&request, Some(&plain_token), &path, &[]).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");

        let (status, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(sorted_keys(&body), ["data", "meta", "summary"]);
        assert_eq!(
            sorted_keys(&body["summary"]),
            [
                "cancelled",
                "capacity",
                "checked_in",
                "pending",
                "reconfirmation_counts",
                "registered",
                "rejected",
                "revoked",
                "seats_remaining",
                "stale_pending_count"
            ]
        );
        assert_eq!(body["summary"]["checked_in"], 0);
        assert_eq!(ids(&body), [ra.clone(), rb.clone()]);
        let item = &body["data"][0];
        assert_eq!(
            sorted_keys(item),
            [
                "active_restriction",
                "application",
                "applied_at",
                "attendee",
                "check_in_method",
                "checked_in_at",
                "effective_status",
                "has_checked_in",
                "id",
                "reconfirmation_requested_at",
                "reconfirmation_responded_at",
                "reconfirmation_status",
                "registered_at",
                "review",
                "status"
            ]
        );
        assert!(item["checked_in_at"].is_null());
        assert!(item["check_in_method"].is_null());
        assert_eq!(
            sorted_keys(&item["attendee"]),
            ["email", "id", "name", "status"]
        );
        assert_eq!(item["status"], "registered");
        assert_eq!(item["effective_status"], "registered");
        assert!(item["applied_at"].is_string());
        assert!(item["registered_at"].is_string());
        assert!(item["application"].is_null());
        assert_eq!(item["attendee"]["id"], a.pid.to_string());
        assert_eq!(item["attendee"]["name"], "Tran Minh");
        assert_eq!(body["meta"]["total_items"], 2);
        assert_eq!(body["data"][0]["attendee"]["email"], "a@example.com");
        assert_eq!(body["data"][1]["attendee"]["email"], "b@example.com");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn attendees_access_matrix() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, admin_token) = admin(&request, &ctx, "boss@example.com").await;
        let (_, user_token) = plain(&request, &ctx, "u@example.com").await;
        let published = event_at(&ctx, &owner, "published", 24, &[]).await;
        let draft = event_at(&ctx, &owner, "draft", 24, &[]).await;
        let p_path = format!("/api/v1/admin/events/{published}/registrations");
        let d_path = format!("/api/v1/admin/events/{draft}/registrations");

        // Non-admins receive 403 on all admin attendee routes.
        for path in [&p_path, &d_path] {
            let (status, body) = get(&request, Some(&user_token), path, &[]).await;
            assert_eq!((status, body["error"].as_str()), (403, Some("forbidden")));
        }
        // Admin sees both published and draft; drafts have no registrations yet.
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
                &format!("/api/v1/admin/events/{id}/registrations"),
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
async fn attendees_live_demoted_admin_loses_access() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, owner_token) = admin(&request, &ctx, "owner@example.com").await;
        let draft = event_at(&ctx, &owner, "draft", 24, &[]).await;
        let path = format!("/api/v1/admin/events/{draft}/registrations");
        let (status, _) = get(&request, Some(&owner_token), &path, &[]).await;
        assert_eq!(status, 200);
        // Role is read from the current DB row: once demoted to user, admin endpoints are 403.
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![owner.id.into()],
        )
        .await;
        let (status, body) = get(&request, Some(&owner_token), &path, &[]).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");
        let published = event_at(&ctx, &owner, "published", 24, &[]).await;
        let (status, body) = get(
            &request,
            Some(&owner_token),
            &format!("/api/v1/admin/events/{published}/registrations"),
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
        let (owner, token) = admin(&request, &ctx, "owner@example.com").await;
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
        let path = format!("/api/v1/admin/events/{event}/registrations");

        // Default: registered, ascending.
        let (_, body) = get(&request, Some(&token), &path, &[]).await;
        assert_eq!(ids(&body), regs);
        assert_eq!(body["meta"]["total_items"], 5);
        let (_, body) = get(&request, Some(&token), &path, &[("sort", "-applied_at")]).await;
        let mut rev = regs.clone();
        rev.reverse();
        assert_eq!(ids(&body), rev);
        let (_, body) = get(&request, Some(&token), &path, &[("sort", "-registered_at")]).await;
        assert_eq!(ids(&body), rev);
        let (_, body) = get(&request, Some(&token), &path, &[("status", "cancelled")]).await;
        assert_eq!(ids(&body), [cancelled]);
        assert_eq!(body["data"][0]["status"], "cancelled");
        let (_, body) = get(&request, Some(&token), &path, &[("status", "pending")]).await;
        assert!(ids(&body).is_empty());
        let (_, body) = get(&request, Some(&token), &path, &[("status", "rejected")]).await;
        assert!(ids(&body).is_empty());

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
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let (registered, t_registered) = plain(&request, &ctx, "reg@example.com").await;
        let (cancelled, t_cancelled) = plain(&request, &ctx, "can@example.com").await;
        let (_, t_none) = plain(&request, &ctx, "none@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let reg = seed(&ctx, &event, registered.id, "registered", "now()").await;
        let _can = seed(&ctx, &event, cancelled.id, "cancelled", "now()").await;
        let path = format!("{EVENTS}/{event}");

        let (_, body) = get(&request, Some(&t_registered), &path, &[]).await;
        let open_at = body["viewer"]["participation"]["reconfirmation_open_at"].clone();
        assert!(open_at.is_string());
        assert_eq!(
            body["viewer"],
            serde_json::json!({
                "participation": {
                    "type": "attendee",
                    "status": "registered",
                    "effective_status": "registered",
                    "participation_id": reg,
                    "checked_in": false,
                    "registration_id": reg,
                    "submission_id": null,
                    "reconfirmation_status": "not_requested",
                    "reconfirmation_requested_at": null,
                    "reconfirmation_responded_at": null,
                    "reconfirmation_open_at": open_at,
                    "reconfirmation_auto_release_deadline_at": null,
                    "can_reconfirm": true
                },
                "attendee_participation": {
                    "type": "attendee",
                    "status": "registered",
                    "effective_status": "registered",
                    "registration_id": reg,
                    "participation_id": reg,
                    "submission_id": null,
                    "checked_in": false,
                    "reconfirmation_status": "not_requested",
                    "reconfirmation_requested_at": null,
                    "reconfirmation_responded_at": null,
                    "reconfirmation_open_at": open_at,
                    "reconfirmation_auto_release_deadline_at": null,
                    "can_reconfirm": true
                },
                "speaker_participation": null,
                "co_speaker_participation": null,
                "self_service_restricted": false,
                "restriction": null,
                "can_manage": false,
                "staff_role": null
            })
        );
        let (_, body) = get(&request, Some(&t_cancelled), &path, &[]).await;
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
        let (_, body) = get(&request, Some(&t_none), &path, &[]).await;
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
        assert!(body["viewer"]["participation"].is_null());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_az_08_registered_viewer_sees_the_online_url_and_lists_never_do() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, _) = admin(&request, &ctx, "owner@example.com").await;
        let (registered, t_registered) = plain(&request, &ctx, "reg@example.com").await;
        let (pending, t_pending) = plain(&request, &ctx, "pend@example.com").await;
        let (rejected, t_rejected) = plain(&request, &ctx, "rej@example.com").await;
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
        let pend_pid = seed(&ctx, &event, pending.id, "pending", "now()").await;
        seed(&ctx, &event, rejected.id, "rejected", "now()").await;
        seed(&ctx, &event, cancelled.id, "cancelled", "now()").await;
        let path = format!("{EVENTS}/{event}");

        let (status, body) = get(&request, Some(&t_registered), &path, &[]).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["location"]["online_url"],
            "https://meet.example.com/room"
        );
        // Pending user sees viewer.participation = pending, but NEVER online_url.
        let (_, pend_body) = get(&request, Some(&t_pending), &path, &[]).await;
        assert_eq!(pend_body["viewer"]["participation"]["status"], "pending");
        assert_eq!(
            pend_body["viewer"]["participation"]["registration_id"],
            pend_pid
        );
        assert!(pend_body["location"]["online_url"].is_null());
        assert!(!pend_body.to_string().contains("meet.example.com"));

        // A rejected user (rejection already notified) sees `rejected` and NEVER online_url.
        let (_, rej_body) = get(&request, Some(&t_rejected), &path, &[]).await;
        assert_eq!(rej_body["viewer"]["participation"]["status"], "rejected");
        assert!(rej_body["location"]["online_url"].is_null());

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
        let owner = create_admin(&ctx, "owner@example.com").await;
        let path = format!("/api/v1/admin/users/{}", me.pid);

        let (status, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["registration_count"], 0);

        let e1 = event_at(&ctx, &owner, "published", 24, &[]).await;
        let e2 = event_at(&ctx, &owner, "published", 25, &[]).await;
        let e3 = event_at(&ctx, &owner, "cancelled", 26, &[]).await;
        let e4 = event_at(&ctx, &owner, "published", 27, &[]).await;
        seed(&ctx, &e1, me.id, "registered", "now()").await;
        seed(&ctx, &e2, me.id, "cancelled", "now()").await;
        seed(&ctx, &e3, me.id, "registered", "now()").await;
        seed(&ctx, &e4, me.id, "pending", "now()").await;
        let (_, body) = get(&request, Some(&admin_token), &path, &[]).await;
        assert_eq!(body["registration_count"], 4);
        assert_eq!(body["pending_application_count"], 1);
        assert_eq!(body["speaker_submission_count"], 0);
        assert!(body.get("managed_event_count").is_none());
        // Another user's registrations do not count.
        let (_, body) = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/users/{}", owner.pid),
            &[],
        )
        .await;
        assert_eq!(body["registration_count"], 0);
        assert_eq!(body["speaker_submission_count"], 0);
        assert!(body.get("managed_event_count").is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_az_10_admin_on_me_registrations_gets_404_while_admin_attendee_route_returns_200() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, admin_token) = admin(&request, &ctx, "az10-admin@example.com").await;
        let (u1, _u1_token) = plain(&request, &ctx, "az10-u1@example.com").await;
        let e1 = event_at(&ctx, &owner, "published", 24, &[]).await;
        let e2 = event_at(&ctx, &owner, "published", 48, &[]).await;

        let u1_reg = seed(
            &ctx,
            &e1,
            u1.id,
            "registered",
            "now() - interval '2 minutes'",
        )
        .await;
        let admin_reg = seed(
            &ctx,
            &e2,
            owner.id,
            "registered",
            "now() - interval '1 minute'",
        )
        .await;

        // API-18 (/me/registrations): Admin sees ONLY their own registration (`admin_reg`).
        let (list_s, list_body) = get(&request, Some(&admin_token), ME, &[]).await;
        assert_eq!(list_s, 200, "{list_body}");
        assert_eq!(ids(&list_body), std::slice::from_ref(&admin_reg));

        // API-19 & API-20 (/me/registrations/{other_id}*): Admin gets 404 identical to unknown UUID.
        let (s_foreign, b_foreign) =
            get(&request, Some(&admin_token), &format!("{ME}/{u1_reg}"), &[]).await;
        let (s_unknown, b_unknown) = get(
            &request,
            Some(&admin_token),
            &format!("{ME}/{UNKNOWN}"),
            &[],
        )
        .await;
        assert_eq!(s_foreign, 404);
        assert_eq!(s_unknown, 404);
        assert_eq!(b_foreign, b_unknown);

        let cancel_foreign = request
            .post(&format!("{ME}/{u1_reg}/cancel"))
            .with_session(&admin_token)
            .await;
        assert_eq!(cancel_foreign.status_code().as_u16(), 404);
        assert_eq!(json_body(&cancel_foreign.text()), b_unknown);

        // Admin route (API-36) DOES expose `u1_reg` on `e1`, while wrong event `e2` does not.
        let (admin_e1_s, admin_e1_b) = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{e1}/registrations"),
            &[],
        )
        .await;
        assert_eq!(admin_e1_s, 200, "{admin_e1_b}");
        assert_eq!(ids(&admin_e1_b), [u1_reg]);

        let (admin_e2_s, admin_e2_b) = get(
            &request,
            Some(&admin_token),
            &format!("/api/v1/admin/events/{e2}/registrations"),
            &[],
        )
        .await;
        assert_eq!(admin_e2_s, 200, "{admin_e2_b}");
        assert_eq!(ids(&admin_e2_b), [admin_reg]);
    })
    .await;
}

/// TC-APP-24: API-18 full history (legacy + v1.4 reapplication), `event_id` filter, and API-36
/// `summary` + `application` metadata (`reviewed_by`, `reason`, `review_note`).
#[tokio::test]
#[serial]
async fn tc_app_24_history_legacy_rows_and_attendees_summary() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, admin_token) = admin(&request, &ctx, "a24-admin@example.com").await;
        let (u1, u1_token) = plain(&request, &ctx, "a24-u1@example.com").await;
        let (_, u2_token) = plain(&request, &ctx, "a24-u2@example.com").await;
        let e1 = event_at(&ctx, &owner, "published", 24, &[("capacity", "10")]).await;
        let e2 = event_at(&ctx, &owner, "published", 48, &[("capacity", "10")]).await;

        // Pre-v1.4 legacy registered row on E1 (no attendee_applications row).
        let legacy_pid = seed(&ctx, &e1, u1.id, "registered", "now() - interval '3 hours'").await;
        let ev1 = row(&ctx, &e1).await;
        execute(
            &ctx,
            "UPDATE events SET registered_count = 1 WHERE id = $1",
            vec![ev1.id.into()],
        )
        .await;

        // Post-v1.4 flow on E2: u1 applies, is rejected, applies again (pending); u2 approved.
        let r_rej = request
            .post(&format!("{EVENTS}/{e2}/registrations"))
            .with_session(&u1_token)
            .json(&serde_json::json!({ "reason": "First try motivation statement." }))
            .await;
        assert_eq!(r_rej.status_code(), 201);
        let r_rej_id = json_body(&r_rej.text())["id"].as_str().unwrap().to_string();
        let rej_resp = request
            .post(&format!("/api/v1/me/registrations/{r_rej_id}/cancel"))
            .with_session(&u1_token)
            .await;
        assert_eq!(rej_resp.status_code(), 200);

        let r_pend = request
            .post(&format!("{EVENTS}/{e2}/registrations"))
            .with_session(&u1_token)
            .json(&serde_json::json!({ "reason": "Second try with detailed motivation." }))
            .await;
        assert_eq!(r_pend.status_code(), 201);
        let r_pend_id = json_body(&r_pend.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let r_u2 = request
            .post(&format!("{EVENTS}/{e2}/registrations"))
            .with_session(&u2_token)
            .json(&serde_json::json!({ "reason": "Confirmed attendee motivation." }))
            .await;
        assert_eq!(r_u2.status_code(), 201);
        let r_u2_id = json_body(&r_u2.text())["id"].as_str().unwrap().to_string();
        let app_resp = request
            .post(&format!("/api/v1/admin/registrations/{r_u2_id}/approve"))
            .with_session(&admin_token)
            .json(&serde_json::json!({ "review_note": "Approved for E2." }))
            .await;
        assert_eq!(app_resp.status_code(), 200);

        // API-18 unfiltered: returns all 3 in newest-first order.
        let (st, body) = get(&request, Some(&u1_token), ME, &[]).await;
        assert_eq!(st, 200, "{body}");
        assert_eq!(
            ids(&body),
            [r_pend_id.clone(), r_rej_id.clone(), legacy_pid.clone()]
        );
        // Most recent (pending) has application and null registered_at.
        assert_eq!(body["data"][0]["status"], "pending");
        assert!(body["data"][0]["registered_at"].is_null());
        assert_eq!(
            body["data"][0]["application"]["reason"],
            "Second try with detailed motivation."
        );
        // The withdrawn first try is cancelled with a null registered_at and no review note.
        assert_eq!(body["data"][1]["status"], "cancelled");
        assert!(body["data"][1]["registered_at"].is_null());
        assert!(body["data"][1]["application"].get("review_note").is_none());
        // Legacy E1 row has application = null and non-null registered_at.
        assert_eq!(body["data"][2]["status"], "registered");
        assert!(body["data"][2]["application"].is_null());
        assert!(body["data"][2]["registered_at"].is_string());

        // API-18 filtered by event_id=E2 returns only E2 history.
        let (_, by_e2) = get(&request, Some(&u1_token), ME, &[("event_id", &e2)]).await;
        assert_eq!(ids(&by_e2), [r_pend_id.clone(), r_rej_id.clone()]);

        // API-19 detail for legacy row keeps application = null.
        let (st_det, det_legacy) = get(
            &request,
            Some(&u1_token),
            &format!("{ME}/{legacy_pid}"),
            &[],
        )
        .await;
        assert_eq!(st_det, 200);
        assert!(det_legacy["application"].is_null());
        assert!(det_legacy["registered_at"].is_string());

        // API-36 summary & status tabs on E2.
        let path_e2 = format!("/api/v1/admin/events/{e2}/registrations");
        let (_, reg_tab) = get(&request, Some(&admin_token), &path_e2, &[]).await;
        assert_eq!(ids(&reg_tab), [r_u2_id]);
        assert_eq!(
            reg_tab["summary"],
            serde_json::json!({
                "pending": 1,
                "registered": 1,
                "checked_in": 0,
                "rejected": 0,
                "cancelled": 1,
                "revoked": 0,
                "capacity": 10,
                "seats_remaining": 9,
                "stale_pending_count": 0,
                "reconfirmation_counts": {
                    "not_requested": 0,
                    "pending": 0,
                    "confirmed": 1,
                    "released": 0,
                    "auto_released": 0
                }
            })
        );
        assert_eq!(
            reg_tab["data"][0]["application"]["reviewed_by"]["id"],
            owner.pid.to_string()
        );
        assert_eq!(
            reg_tab["data"][0]["application"]["review_note"],
            "Approved for E2."
        );

        let (_, rej_tab) = get(
            &request,
            Some(&admin_token),
            &path_e2,
            &[("status", "cancelled")],
        )
        .await;
        assert_eq!(ids(&rej_tab), [r_rej_id]);

        let (_, pend_tab) = get(
            &request,
            Some(&admin_token),
            &path_e2,
            &[("status", "pending")],
        )
        .await;
        assert_eq!(ids(&pend_tab), [r_pend_id]);
        assert!(pend_tab["data"][0]["registered_at"].is_null());
    })
    .await;
}

async fn assert_csv_matches_attendee_pages(
    request: &TestServer,
    token: &TestSession,
    path: &str,
    filters: &[(&str, &str)],
    expected_emails: &[&str],
) {
    let mut filters_and_page = filters.to_vec();
    filters_and_page.push(("page_size", "10"));
    let (status, first) = get(request, Some(token), path, &filters_and_page).await;
    assert_eq!(status, 200, "{filters:?}: {first}");
    let count = first["meta"]["total_items"].as_u64().unwrap();
    assert_eq!(count, expected_emails.len() as u64, "{filters:?}");
    let mut api_rows = first["data"].as_array().unwrap().clone();
    for page in 2..=first["meta"]["total_pages"].as_u64().unwrap() {
        let page = page.to_string();
        let mut params = filters_and_page.clone();
        params.push(("page", &page));
        let (status, body) = get(request, Some(token), path, &params).await;
        assert_eq!(status, 200, "{filters:?}: {body}");
        api_rows.extend(body["data"].as_array().unwrap().iter().cloned());
    }

    let mut req = request
        .get(&format!("{path}.csv"))
        .with_session(token)
        .add_query_param("expected_count", count.to_string());
    for (key, value) in filters {
        req = req.add_query_param(key, value);
    }
    let response = req.await;
    assert_eq!(
        response.status_code(),
        200,
        "{filters:?}: {}",
        response.text()
    );
    let csv = response.text();
    assert!(csv.starts_with('\u{FEFF}'));
    let csv_rows: Vec<_> = csv
        .strip_suffix("\r\n")
        .unwrap()
        .split("\r\n")
        .skip(1)
        .collect();
    assert_eq!(csv_rows.len(), api_rows.len(), "{filters:?}");
    assert_eq!(csv_rows.len(), expected_emails.len(), "{filters:?}");
    for ((row, api), email) in csv_rows.iter().zip(&api_rows).zip(expected_emails) {
        // The fixtures in this test use comma-free names and emails.
        let fields: Vec<_> = row.split(',').collect();
        assert_eq!(fields[1], *email, "{filters:?}");
        assert_eq!(fields[1], api["attendee"]["email"], "{filters:?}");
        assert_eq!(fields[2], "attendee", "{filters:?}");
        assert_eq!(fields[3], api["status"], "{filters:?}");
    }
}

#[tokio::test]
#[serial]
async fn registrations_csv_matches_all_attendee_pages_and_filter_defaults() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = admin(&request, &ctx, "csv-owner@example.com").await;
        let event = event_at(&ctx, &owner, "published", 72, &[]).await;
        let event_id = row(&ctx, &event).await.id;
        let other = event_at(&ctx, &owner, "published", 72, &[]).await;
        let other_id = row(&ctx, &other).await.id;
        let path = format!("/api/v1/admin/events/{event}/registrations");

        // Thirty-four registered attendees span four API-36 pages, all with the same timestamp.
        execute(
            &ctx,
            "WITH seeded_users AS (
                INSERT INTO users (pid, api_key, email, name, created_at, updated_at)
                SELECT gen_random_uuid(), gen_random_uuid()::text, 'csv-' || lpad(n::text, 2, '0') || '@example.test',
                       CASE WHEN n <= 2 THEN 'Đặng Văn Ánh' ELSE 'Export User' END,
                       now(), now()
                  FROM generate_series(1, 34) n
                RETURNING id, email
             )
             INSERT INTO event_participations
                 (pid, event_id, user_id, participation_type, status, registered_at, reconfirmation_status)
             SELECT gen_random_uuid(), $1, id, 'attendee', 'registered', '2020-01-01T00:00:00Z',
                    CASE WHEN email = 'csv-01@example.test' THEN 'confirmed'
                         WHEN email = 'csv-02@example.test' THEN 'pending'
                         ELSE 'not_requested' END
               FROM seeded_users ORDER BY email",
            vec![event_id.into()],
        )
        .await;
        let extra_fixtures = [
            ("stale_%@example.test", "pending", "not_requested", "'2020-01-01T00:00:00Z'"),
            ("stale-2@example.test", "pending", "not_requested", "'2020-01-01T00:00:00Z'"),
            ("stalexa@example.test", "pending", "not_requested", "'2020-01-02T00:00:00Z'"),
            ("fresh@example.test", "pending", "not_requested", "now()"),
            ("rejected@example.test", "rejected", "not_requested", "now()"),
            ("cancelled@example.test", "cancelled", "released", "now()"),
            ("auto@example.test", "cancelled", "auto_released", "now()"),
            ("revoked@example.test", "revoked", "not_requested", "now()"),
        ];
        for (email, status, reconfirmation, at) in extra_fixtures {
            let user = create_user(&ctx, email, TEST_PASSWORD, true).await;
            execute(
                &ctx,
                "UPDATE users SET name = 'Đặng Văn Ánh' WHERE id = $1",
                vec![user.id.into()],
            )
            .await;
            let status_sql = format!("'{status}'");
            let reconfirmation = format!("'{reconfirmation}'");
            let mut overrides = vec![
                ("status", status_sql.as_str()),
                ("reconfirmation_status", reconfirmation.as_str()),
                ("registered_at", at),
            ];
            if matches!(status, "cancelled" | "revoked") {
                overrides.push(("cancelled_at", "now()"));
            }
            if status == "revoked" {
                overrides.extend([
                    ("cancelled_from_status", "'registered'"),
                    ("cancelled_by", "'admin'"),
                    ("cancel_reason", "'Revoked for this fixture'"),
                ]);
            }
            execute(&ctx, &registration_insert_sql(event_id, user.id, &overrides), vec![]).await;
        }
        let scoped = create_user(&ctx, "outside-csv@example.test", TEST_PASSWORD, true).await;
        for (id, kind, status) in [
            (other_id, "'attendee'", "'registered'"),
            (event_id, "'speaker'", "'pending'"),
            (event_id, "'co_speaker'", "'approved'"),
            (event_id, "'co_speaker'", "'revoked'"),
        ] {
            execute(
                &ctx,
                &registration_insert_sql(
                    id,
                    scoped.id,
                    &[("participation_type", kind), ("status", status)],
                ),
                vec![],
            ).await;
        }

        let emails: Vec<_> = (1..=34).map(|n| format!("csv-{n:02}@example.test")).collect();
        let asc: Vec<_> = emails.iter().map(String::as_str).collect();
        let desc: Vec<_> = asc.iter().rev().copied().collect();
        assert_csv_matches_attendee_pages(&request, &token, &path, &[], &asc).await;
        assert_csv_matches_attendee_pages(
            &request, &token, &path, &[("status", "registered"), ("sort", "-registered_at")], &desc,
        ).await;
        for q in ["ĐẶNG Văn Ánh", "dang van anh"] {
            assert_csv_matches_attendee_pages(&request, &token, &path, &[("q", q)], &asc[..2]).await;
        }
        assert_csv_matches_attendee_pages(
            &request, &token, &path, &[("q", "CSV-03@EXAMPLE.TEST")], &asc[2..3],
        ).await;

        for (filters, emails) in [
            (vec![("status", "pending")], vec!["stale_%@example.test", "stale-2@example.test", "stalexa@example.test", "fresh@example.test"]),
            (vec![("status", "rejected")], vec!["rejected@example.test"]),
            (vec![("status", "cancelled")], vec!["cancelled@example.test", "auto@example.test"]),
            (vec![("status", "revoked")], vec!["revoked@example.test"]),
            (vec![("reconfirmation_status", "not_requested")], asc[2..].to_vec()),
            (vec![("reconfirmation_status", "pending")], asc[1..2].to_vec()),
            (vec![("reconfirmation_status", "confirmed")], asc[..1].to_vec()),
            (vec![("reconfirmation_status", "released")], vec!["cancelled@example.test"]),
            (vec![("reconfirmation_status", "auto_released")], vec!["auto@example.test"]),
            (vec![("q", "no matching users")], vec![]),
            (vec![("status", "pending"), ("q", "STALE_%")], vec!["stale_%@example.test"]),
            (vec![("stale_hours", "48")], vec!["stale_%@example.test", "stale-2@example.test", "stalexa@example.test"]),
        ] {
            assert_csv_matches_attendee_pages(&request, &token, &path, &filters, &emails).await;
        }
        for (sort, emails) in [
            ("applied_at", ["stale_%@example.test", "stale-2@example.test", "stalexa@example.test"]),
            ("-applied_at", ["stalexa@example.test", "stale-2@example.test", "stale_%@example.test"]),
        ] {
            assert_csv_matches_attendee_pages(
                &request, &token, &path,
                &[("status", "pending"), ("q", "dang van anh"), ("stale_hours", "48"),
                  ("reconfirmation_status", "not_requested"), ("sort", sort)], &emails,
            ).await;
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn registrations_csv_checks_global_admin_and_validates_query_and_count() {
    request::<App, _, _>(|request, ctx| async move {
        let (owner, token) = admin(&request, &ctx, "csv-owner@example.com").await;
        let (_, member) = plain(&request, &ctx, "csv-member@example.com").await;
        let event = event_at(&ctx, &owner, "published", 24, &[]).await;
        let event_id = row(&ctx, &event).await.id;
        let list_path = format!("/api/v1/admin/events/{event}/registrations");
        let path = format!("{list_path}.csv");
        let zero = [("expected_count", "0")];

        let (status, body) = get(&request, None, &path, &zero).await;
        assert_eq!(status, 401, "{body}");
        let (status, body) = get(&request, Some(&member), &path, &zero).await;
        assert_eq!(status, 403, "{body}");

        for role in ["check_in_staff", "co_organizer"] {
            let (staff, session) = plain(&request, &ctx, &format!("{role}@example.com")).await;
            execute(
                &ctx,
                "INSERT INTO event_staff_assignments (pid, event_id, event_pid, user_id, staff_role, status, granted_by)
                 VALUES (gen_random_uuid(), $1, $2, $3, $4, 'active', $5)",
                vec![event_id.into(), Uuid::parse_str(&event).unwrap().into(), staff.id.into(),
                     role.into(), owner.id.into()],
            ).await;
            let (status, body) = get(&request, Some(&session), &path, &zero).await;
            assert_eq!(status, 403, "{body}");
            if role == "co_organizer" {
                let (status, body) = get(&request, Some(&session), &list_path, &[]).await;
                assert_eq!(status, 200, "{body}");
            }
        }

        for missing in [UNKNOWN, "not-a-uuid"] {
            let (status, body) = get(
                &request, Some(&token),
                &format!("/api/v1/admin/events/{missing}/registrations.csv"), &zero,
            ).await;
            assert_eq!(status, 404, "{body}");
        }

        for filters in [
            vec![], vec![("expected_count", "-1")], vec![("expected_count", "1.5")],
            vec![("expected_count", "bogus")], vec![("expected_count", "0"), ("expected_count", "1")],
        ] {
            let (status, body) = get(&request, Some(&token), &path, &filters).await;
            assert_eq!(status, 400, "{filters:?}: {body}");
            assert_eq!(body["error"], "validation_failed");
        }
        for (field, value) in [
            ("page", "1"), ("page_size", "25"), ("include", "all"), ("type", "attendee"),
            ("unknown", "value"), ("status", "approved"), ("sort", "email"), ("q", "x"),
            ("reconfirmation_status", "bogus"), ("stale_hours", "0"), ("stale_hours", "721"),
        ] {
            let (status, body) = get(&request, Some(&token), &path, &[zero[0], (field, value)]).await;
            assert_eq!(status, 400, "{field}: {body}");
            assert_eq!(body["error"], "validation_failed");
        }
        let (status, body) = get(
            &request, Some(&token), &path,
            &[zero[0], ("status", "registered"), ("stale_hours", "48")],
        ).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(body["error"], "validation_failed");

        let success = request.get(&path).with_session(&token).add_query_param("expected_count", "0").await;
        assert_eq!(success.status_code(), 200, "{}", success.text());
        assert_eq!(success.text().matches("\r\n").count(), 1);
        let participant = create_user(&ctx, "csv-new@example.com", TEST_PASSWORD, true).await;
        seed(&ctx, &event, participant.id, "registered", "now()").await;
        for expected_count in ["0", "2"] {
            let mismatch = request.get(&path).with_session(&token).add_query_param("expected_count", expected_count).await;
            assert_eq!(mismatch.status_code(), 409, "{}", mismatch.text());
            assert!(mismatch.header("content-type").to_str().unwrap().starts_with("application/json"));
            assert_eq!(mismatch.header("cache-control"), "no-store");
            let body = mismatch.json::<Value>();
            assert_eq!(body["error"], "export_count_changed");
            assert_eq!(body["description"], "The number of matching registrations has changed.");
        }

        execute(
            &ctx,
            "INSERT INTO email_ownership_policies
             (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails, require_mfa_for_admins)
             VALUES (1, true, true, true)
             ON CONFLICT (id) DO UPDATE SET require_mfa_for_admins = true",
            vec![],
        ).await;
        let (status, body) = get(&request, Some(&token), &path, &zero).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "admin_mfa_enrollment_required");

        execute(&ctx, "UPDATE users SET role = 'user' WHERE id = $1", vec![owner.id.into()]).await;
        let (status, body) = get(&request, Some(&token), &path, &zero).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["error"], "forbidden");
    })
    .await;
}
