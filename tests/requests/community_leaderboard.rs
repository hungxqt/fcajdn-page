//! Public contribution endpoints (ADR-056, FEAT-004; design 4.10, 5.2; AC 20-23 backend half,
//! 34, plan R3-9, R3-11): `GET /api/v1/community/contributions/config`,
//! `GET /api/v1/community/leaderboard`, `GET /api/v1/members/{id}/contributions` and
//! `GET /api/v1/members/{id}/contributions/history`.

use std::sync::Arc;

use axum::http::{header, HeaderName, HeaderValue};
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    settings::{AppSettings, BucketRule},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::admin_contributions::{admin_with, json_body, proof},
    services::{
        contributions_ranking::{adjust, at, award, award_recorded, list, listed_member, reverse},
        contributions_reconcile::{exec, scalar_i64},
    },
    support::{create_user, login, TestRequestSessionExt, TestSession, TEST_PASSWORD},
};

const BOARD: &str = "/api/v1/community/leaderboard";
const CONFIG: &str = "/api/v1/community/contributions/config";

fn assert_no_store_vary_cookie(res: &axum_test::TestResponse) {
    assert_eq!(
        res.headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "Cache-Control on {} {}",
        res.status_code(),
        res.text()
    );
    let vary = res
        .headers()
        .get(header::VARY)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(vary.to_ascii_lowercase().contains("cookie"), "Vary: {vary}");
}

async fn get_json(request: &TestServer, url: &str, session: Option<&TestSession>) -> Value {
    let mut req = request.get(url);
    if let Some(s) = session {
        req = req.with_session(s);
    }
    let res = req.await;
    assert_eq!(res.status_code(), 200, "{url}: {}", res.text());
    assert_no_store_vary_cookie(&res);
    json_body(&res.text())
}

async fn status(request: &TestServer, url: &str, session: Option<&TestSession>) -> u16 {
    let mut req = request.get(url);
    if let Some(s) = session {
        req = req.with_session(s);
    }
    let res = req.await;
    assert_no_store_vary_cookie(&res);
    res.status_code().as_u16()
}

async fn ctx_pid(ctx: &AppContext, user_id: i64) -> Uuid {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pid FROM users WHERE id = $1",
            [user_id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap()
}

async fn revision(ctx: &AppContext) -> i64 {
    scalar_i64(
        ctx,
        "SELECT revision FROM contribution_ledger_state",
        vec![],
    )
    .await
}

fn ranks(items: &Value) -> Vec<i64> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["rank"].as_i64().unwrap())
        .collect()
}

fn field_code(body: &Value) -> String {
    let (field, errors) = body["errors"].as_object().unwrap().iter().next().unwrap();
    format!("{field}:{}", errors[0]["code"].as_str().unwrap())
}

/// `n` listed members with totals 1000, 990, ... (rank = index + 1). Returns their ids.
async fn ranked_members(ctx: &AppContext, tag: &str, n: usize) -> Vec<i64> {
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let id = listed_member(ctx, &format!("lb-{tag}-{i}@example.test")).await;
        award(
            ctx,
            id,
            1_000 - i32::try_from(i).unwrap() * 10,
            at(2026, 1, 5),
            None,
        )
        .await;
        ids.push(id);
    }
    ids
}

// ---------------------------------------------------------------------------------------------
// Config, and 404 right after a switch-off.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn the_config_lists_active_rules_and_a_switch_off_answers_404_at_once() {
    request::<App, _, _>(|request, ctx| async move {
        let config = get_json(&request, CONFIG, None).await;
        assert_eq!(config["leaderboard_enabled"], true);
        assert_eq!(config["earliest_period"], Value::Null);
        let rules = config["rules"].as_array().unwrap();
        assert_eq!(rules.len(), 8);
        let rule = |kind: &str| rules.iter().find(|r| r["kind"] == kind).unwrap().clone();
        assert_eq!(rule("event_attendance")["points"], 10);
        assert_eq!(rule("event_attendance")["label"], "Event attendance");
        assert_eq!(rule("event_attendance")["automatic"], true);
        assert_eq!(rule("special_contribution")["points"], Value::Null);
        assert_eq!(rule("organizer_duty")["automatic"], false);

        let alice = listed_member(&ctx, "lb-cfg-alice@example.test").await;
        // 23:30 on 31 March in Ho Chi Minh is March, whatever UTC says.
        award(
            &ctx,
            alice,
            10,
            chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 3, 31, 16, 30, 0).unwrap(),
            None,
        )
        .await;
        let config = get_json(&request, CONFIG, None).await;
        assert_eq!(config["earliest_period"], "2026-03");
        let alice_pid = ctx_pid(&ctx, alice).await;
        let summary = format!("/api/v1/members/{alice_pid}/contributions");
        let history = format!("{summary}/history");
        assert_eq!(status(&request, BOARD, None).await, 200);
        assert_eq!(status(&request, &summary, None).await, 200);

        // Switch off through the admin PATCH: the next requests in the same process answer 404.
        let (_admin, session) = admin_with(
            &request,
            &ctx,
            "lb-cfg-admin@example.test",
            &["contributions.configure"],
        )
        .await;
        let token = proof(&request, &session).await;
        let res = request
            .patch("/api/v1/admin/settings/feature-switches")
            .with_session(&session)
            .add_header("x-step-up-token", token)
            .json(&json!({ "switch": "community_leaderboard_enabled", "enabled": false }))
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        for url in [BOARD, summary.as_str(), history.as_str()] {
            let res = request.get(url).await;
            assert_eq!(res.status_code(), 404, "{url}");
            assert_no_store_vary_cookie(&res);
            assert_eq!(json_body(&res.text())["error"], "not_found");
        }
        let config = get_json(&request, CONFIG, None).await;
        assert_eq!(
            config,
            json!({ "leaderboard_enabled": false, "earliest_period": null, "rules": [] })
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 20 with R3-9: pages, the range line, `as_of` stability and expiry.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac20_pages_ranges_and_as_of_snapshots() {
    request::<App, _, _>(|request, ctx| async move {
        let ids = ranked_members(&ctx, "pg", 34).await;
        let page1 = get_json(&request, BOARD, None).await;
        assert_eq!(ranks(&page1["podium"]), vec![1, 2, 3]);
        assert_eq!(ranks(&page1["items"]), (4..=28).collect::<Vec<_>>());
        assert_eq!(page1["list_range"], json!({ "first": 4, "last": 28 }));
        assert_eq!(page1["ranked_members"], 34);
        assert_eq!(
            page1["meta"],
            json!({ "page": 1, "page_size": 25, "total_pages": 2, "total_items": 31 })
        );
        assert_eq!(page1["period"]["kind"], "all");
        assert_eq!(page1["period"]["label"], "All time");
        assert_eq!(page1["viewer"], Value::Null);
        assert_eq!(page1["snapshot_expired"], false);
        let r1 = page1["revision"].as_i64().unwrap();
        assert_eq!(r1, revision(&ctx).await);
        assert_eq!(page1["latest_revision"], r1);
        assert!(page1["updated_at"].is_string());
        assert_eq!(page1["podium"][0]["total_points"], 1_000);
        assert_eq!(
            page1["podium"][0]["member"]["id"],
            ctx_pid(&ctx, ids[0]).await.to_string()
        );
        assert!(page1["podium"][0]["member"]["name"].is_string());

        let page2 = get_json(&request, &format!("{BOARD}?page=2&as_of={r1}"), None).await;
        assert_eq!(ranks(&page2["items"]), (29..=34).collect::<Vec<_>>());
        assert_eq!(page2["list_range"], json!({ "first": 29, "last": 34 }));
        assert_eq!(
            ranks(&page2["podium"]),
            vec![1, 2, 3],
            "the podium comes with every page"
        );

        // A ledger change between two pages: with `as_of` the ranks do not shift.
        award(&ctx, ids[33], 5_000, at(2026, 1, 6), None).await;
        let stable = get_json(&request, &format!("{BOARD}?page=2&as_of={r1}"), None).await;
        assert_eq!(stable["items"], page2["items"]);
        assert_eq!(stable["revision"], r1);
        assert_eq!(stable["latest_revision"], r1 + 1);
        assert_eq!(stable["snapshot_expired"], false);
        // Without `as_of` the response is at the new revision (the client shows the notice).
        let live = get_json(&request, &format!("{BOARD}?page=2"), None).await;
        assert_eq!(live["revision"], r1 + 1);
        assert_eq!(
            live["podium"][0]["member"]["id"],
            ctx_pid(&ctx, ids[33]).await.to_string()
        );

        // The successor of `as_of` committed 31 minutes ago: the current revision, expired.
        award_recorded(
            &ctx,
            ids[5],
            1,
            at(2026, 1, 7),
            Utc::now() - Duration::minutes(31),
        )
        .await;
        let expired = get_json(&request, &format!("{BOARD}?page=2&as_of={}", r1 + 1), None).await;
        assert_eq!(expired["snapshot_expired"], true);
        assert_eq!(expired["revision"], r1 + 2);
        assert_eq!(expired["latest_revision"], r1 + 2);

        // R3-9: an `as_of` above the current revision is an expired snapshot, not an error.
        let ahead = get_json(&request, &format!("{BOARD}?as_of={}", r1 + 100), None).await;
        assert_eq!(ahead["snapshot_expired"], true);
        assert_eq!(ahead["revision"], r1 + 2);
        for bad in ["-1", "abc", "1.5"] {
            let res = request.get(&format!("{BOARD}?as_of={bad}")).await;
            assert_eq!(res.status_code(), 400, "{bad}");
            assert_no_store_vary_cookie(&res);
            assert_eq!(
                field_code(&json_body(&res.text())),
                "as_of:invalid_revision"
            );
        }

        // A page beyond the end: empty items, correct meta, no range.
        let beyond = get_json(&request, &format!("{BOARD}?page=5"), None).await;
        assert_eq!(beyond["items"], json!([]));
        assert_eq!(beyond["list_range"], Value::Null);
        assert_eq!(beyond["meta"]["total_items"], 31);
        assert_eq!(beyond["meta"]["page"], 5);
        assert_eq!(ranks(&beyond["podium"]), vec![1, 2, 3]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn invalid_parameters_answer_400_with_the_field_code() {
    request::<App, _, _>(|request, ctx| async move {
        let alice = listed_member(&ctx, "lb-bad-alice@example.test").await;
        award(&ctx, alice, 10, at(2026, 1, 5), None).await;
        let pid = ctx_pid(&ctx, alice).await;
        let next_year = Utc::now().format("%Y").to_string().parse::<i32>().unwrap() + 1;
        for (url, code) in [
            (format!("{BOARD}?period=week"), "period:invalid_period"),
            (format!("{BOARD}?period=year"), "year:out_of_range"),
            (
                format!("{BOARD}?period=year&year=1999"),
                "year:out_of_range",
            ),
            (
                format!("{BOARD}?period=year&year={next_year}"),
                "year:out_of_range",
            ),
            (
                format!("{BOARD}?period=month&year=2026&month=13"),
                "month:out_of_range",
            ),
            (
                format!("{BOARD}?period=year&year=2026&month=1"),
                "month:out_of_range",
            ),
            (format!("{BOARD}?page=0"), "page:range"),
            (format!("{BOARD}?page=1001"), "page:range"),
            (format!("{BOARD}?page_size=101"), "page_size:range"),
            (
                format!("/api/v1/members/{pid}/contributions?months=6"),
                "months:invalid",
            ),
            (
                format!("/api/v1/members/{pid}/contributions/history?page=1001"),
                "page:range",
            ),
            (
                format!("/api/v1/members/{pid}/contributions/history?page=0"),
                "page:range",
            ),
            (
                format!("/api/v1/members/{pid}/contributions/history?page_size=51"),
                "page_size:range",
            ),
        ] {
            let res = request.get(&url).await;
            assert_eq!(res.status_code(), 400, "{url}: {}", res.text());
            assert_no_store_vary_cookie(&res);
            assert_eq!(field_code(&json_body(&res.text())), code, "{url}");
        }
        let ok = get_json(
            &request,
            &format!("{BOARD}?period=month&year=2026&month=1"),
            None,
        )
        .await;
        assert_eq!(
            ok["period"],
            json!({ "kind": "month", "year": 2026, "month": 1, "label": "January 2026" })
        );
        assert_eq!(ok["ranked_members"], 1);
        // Unknown member ids are 404, never 400.
        assert_eq!(
            status(&request, "/api/v1/members/not-a-uuid/contributions", None).await,
            404
        );
        assert_eq!(
            status(
                &request,
                &format!("/api/v1/members/{}/contributions/history", Uuid::new_v4()),
                None
            )
            .await,
            404
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 23 (backend half): 0, 1, 2, 3 and 4 ranked members.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac23_fewer_than_four_ranked_members_fill_only_existing_places() {
    request::<App, _, _>(|request, ctx| async move {
        let empty = get_json(&request, BOARD, None).await;
        assert_eq!(empty["podium"], json!([]));
        assert_eq!(empty["items"], json!([]));
        assert_eq!(empty["ranked_members"], 0);
        assert_eq!(empty["list_range"], Value::Null);
        assert_eq!(empty["meta"]["total_items"], 0);
        assert_eq!(empty["meta"]["total_pages"], 0);
        assert_eq!(empty["revision"], 0);
        assert_eq!(empty["updated_at"], Value::Null);
        for n in 1..=4usize {
            let id = listed_member(&ctx, &format!("lb-few-{n}@example.test")).await;
            award(
                &ctx,
                id,
                100 - i32::try_from(n).unwrap(),
                at(2026, 1, 5),
                None,
            )
            .await;
            let board = get_json(&request, BOARD, None).await;
            assert_eq!(board["podium"].as_array().unwrap().len(), n.min(3), "{n}");
            assert_eq!(
                board["items"].as_array().unwrap().len(),
                n.saturating_sub(3),
                "{n}"
            );
            assert_eq!(board["ranked_members"], n);
            assert_eq!(board["meta"]["total_items"], n.saturating_sub(3));
            if n == 4 {
                assert_eq!(board["list_range"], json!({ "first": 4, "last": 4 }));
            } else {
                assert_eq!(board["list_range"], Value::Null);
            }
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 21 and My Ranking: who is listed, who sees what.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac21_members_who_are_not_eligible_are_absent_and_only_their_owner_sees_their_page() {
    request::<App, _, _>(|request, ctx| async move {
        let listed = listed_member(&ctx, "lb-ac21-listed@example.test").await;
        award(&ctx, listed, 30, at(2026, 1, 5), None).await;

        let private = create_user(&ctx, "lb-ac21-private@example.test", TEST_PASSWORD, true).await;
        list(&ctx, private.id).await;
        exec(&ctx, "UPDATE users SET public_profile_enabled = FALSE WHERE id = $1", vec![private.id.into()]).await;
        let not_opted = create_user(&ctx, "lb-ac21-notopted@example.test", TEST_PASSWORD, true).await;
        exec(&ctx, "UPDATE users SET public_profile_enabled = TRUE WHERE id = $1", vec![not_opted.id.into()]).await;
        let suspended = listed_member(&ctx, "lb-ac21-suspended@example.test").await;
        let deactivated = listed_member(&ctx, "lb-ac21-deactivated@example.test").await;
        let no_points = create_user(&ctx, "lb-ac21-nopoints@example.test", TEST_PASSWORD, true).await;
        list(&ctx, no_points.id).await;
        for m in [private.id, not_opted.id, suspended, deactivated] {
            award(&ctx, m, 500, at(2026, 1, 5), None).await;
        }
        exec(&ctx, "UPDATE users SET status = 'suspended', status_reason = 'Suspended for a test' WHERE id = $1", vec![suspended.into()]).await;
        exec(&ctx, "UPDATE users SET status = 'deactivated', deactivated_at = now() WHERE id = $1", vec![deactivated.into()]).await;

        let board = get_json(&request, BOARD, None).await;
        assert_eq!(board["ranked_members"], 1);
        assert_eq!(board["podium"][0]["member"]["id"], ctx_pid(&ctx, listed).await.to_string());

        let viewer_session = login(&request, "lb-ac21-nopoints@example.test", TEST_PASSWORD).await;
        for m in [private.id, not_opted.id, suspended, deactivated] {
            let pid = ctx_pid(&ctx, m).await;
            for url in [
                format!("/api/v1/members/{pid}/contributions"),
                format!("/api/v1/members/{pid}/contributions/history"),
            ] {
                assert_eq!(status(&request, &url, None).await, 404, "guest {url}");
                assert_eq!(status(&request, &url, Some(&viewer_session)).await, 404, "peer {url}");
            }
        }

        // The owner always sees their own page, and points keep accruing.
        let private_session = login(&request, "lb-ac21-private@example.test", TEST_PASSWORD).await;
        award(&ctx, private.id, 25, at(2026, 2, 5), None).await;
        let own = get_json(
            &request,
            &format!("/api/v1/members/{}/contributions", private.pid),
            Some(&private_session),
        )
        .await;
        assert_eq!(own["is_owner"], true);
        assert_eq!(own["publicly_listed"], false);
        assert_eq!(own["total_points"], 525);
        assert_eq!(own["all_time_rank"], Value::Null);
        assert_eq!(own["ranked_members"], Value::Null);
        assert_eq!(own["honor_rank"], Value::Null);
        let own_history = get_json(
            &request,
            &format!("/api/v1/members/{}/contributions/history", private.pid),
            Some(&private_session),
        )
        .await;
        assert_eq!(own_history["meta"]["total_items"], 2);

        // My Ranking: the first reason that applies, own totals, no hypothetical rank.
        let board = get_json(&request, BOARD, Some(&private_session)).await;
        assert_eq!(
            board["viewer"],
            json!({ "eligible": false, "reason": "profile_private", "rank": null, "total_points": 525,
                    "events_contributed": 0, "contributions_url": format!("/members/{}/contributions", private.pid) })
        );
        let not_opted_session = login(&request, "lb-ac21-notopted@example.test", TEST_PASSWORD).await;
        let board = get_json(&request, BOARD, Some(&not_opted_session)).await;
        assert_eq!(board["viewer"]["reason"], "not_opted_in");
        assert_eq!(board["viewer"]["total_points"], 500);
        let board = get_json(&request, BOARD, Some(&viewer_session)).await;
        assert_eq!(board["viewer"]["reason"], "no_points");
        assert_eq!(board["viewer"]["total_points"], 0);
        assert_eq!(board["viewer"]["eligible"], false);

        let listed_session = login(&request, "lb-ac21-listed@example.test", TEST_PASSWORD).await;

        let board = get_json(&request, BOARD, Some(&listed_session)).await;
        assert_eq!(board["viewer"]["eligible"], true);
        assert_eq!(board["viewer"]["rank"], 1);
        assert_eq!(board["viewer"]["reason"], Value::Null);
        assert_eq!(board["podium"][0]["is_viewer"], true);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 22: no internal data, no reversed rows, no correction markers for the public.
// ---------------------------------------------------------------------------------------------

/// A replacement in one revision: a reversal of `entry_id` plus a new award that names it.
async fn replace(ctx: &AppContext, entry_id: i64, points: i32) -> i64 {
    scalar_i64(
        ctx,
        "WITH s AS (
           UPDATE contribution_ledger_state
              SET revision = revision + 1, public_revision = public_revision + 1
            WHERE id = 1 RETURNING revision
         ), rev AS (
           INSERT INTO contribution_entries
             (member_user_id, entry_type, kind, points, contributed_at, origin, revision,
              reverses_entry_id, internal_reason, system_reason)
           SELECT t.member_user_id, 'reversal', t.kind, -t.points, t.contributed_at, 'system',
                  s.revision, t.id, 'Secret internal note', 'reconcile_repair'
             FROM s, contribution_entries t WHERE t.id = $1
           RETURNING id
         )
         INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, contributed_at, origin, revision,
            replaces_entry_id, internal_reason, public_description, system_reason)
         SELECT t.member_user_id, 'award', t.kind, $2, t.contributed_at, 'system', s.revision, t.id,
                'Secret internal note', 'Recorded again', 'reconcile_repair'
           FROM s, contribution_entries t, rev WHERE t.id = $1
         RETURNING id",
        vec![entry_id.into(), points.into()],
    )
    .await
}

#[tokio::test]
#[serial]
async fn ac22_public_views_carry_no_internal_data_and_hide_corrections() {
    request::<App, _, _>(|request, ctx| async move {
        let owner = create_user(&ctx, "lb-ac22-owner@example.test", TEST_PASSWORD, true).await;
        list(&ctx, owner.id).await;
        let counted = award(&ctx, owner.id, 10, at(2026, 1, 5), Some(Uuid::new_v4())).await;
        let reversed = award(&ctx, owner.id, 20, at(2026, 1, 6), None).await;
        reverse(&ctx, reversed).await;
        let replaced = award(&ctx, owner.id, 30, at(2026, 1, 7), None).await;
        replace(&ctx, replaced, 35).await;
        adjust(&ctx, owner.id, -5, at(2026, 1, 8)).await;
        exec(
            &ctx,
            "UPDATE contribution_entries SET internal_reason = 'Secret internal note' WHERE id = $1",
            vec![counted.into()],
        )
        .await;

        let base = format!("/api/v1/members/{}/contributions", owner.pid);
        let history_url = format!("{base}/history");
        for url in [BOARD.to_string(), base.clone(), history_url.clone(), CONFIG.to_string()] {
            let res = request.get(&url).await;
            assert_eq!(res.status_code(), 200, "{url}");
            let text = res.text();
            for forbidden in [
                "Secret internal note",
                "internal_reason",
                "evidence",
                "operation",
                "actor",
                "email",
                "system_reason",
                "reconcile_repair",
                "lb-ac22-owner",
            ] {
                assert!(!text.contains(forbidden), "{url} leaks {forbidden}: {text}");
            }
        }

        let public = get_json(&request, &history_url, None).await;
        let items = public["items"].as_array().unwrap();
        assert_eq!(public["meta"]["total_items"], 3, "counted award, replacement, adjustment");
        assert!(items.iter().all(|i| i["status"] == "counted"));
        assert!(items.iter().all(|i| i["replaces_earlier_entry"] == false));
        assert!(items.iter().all(|i| i["reversed_on"].is_null()));
        assert_eq!(items[0]["kind"], "adjustment");
        assert_eq!(items[0]["points"], -5);
        assert_eq!(items[1]["points"], 35);
        assert_eq!(items[1]["description"], "Recorded again");
        assert_eq!(items[2]["contributed_on"], "2026-01-05");
        assert_eq!(items[2]["event"]["title"], "Crafted event");
        assert_eq!(items[2]["event"]["linkable"], false, "the crafted event does not exist");
        assert_eq!(items[2]["event"]["id"], Value::Null);

        let session = login(&request, "lb-ac22-owner@example.test", TEST_PASSWORD).await;
        let own = get_json(&request, &history_url, Some(&session)).await;
        let items = own["items"].as_array().unwrap();
        assert_eq!(own["meta"]["total_items"], 5);
        let statuses: Vec<(&str, bool, bool)> = items
            .iter()
            .map(|i| {
                (
                    i["status"].as_str().unwrap(),
                    i["replaces_earlier_entry"].as_bool().unwrap(),
                    i["reversed_on"].is_string(),
                )
            })
            .collect();
        assert_eq!(
            statuses,
            vec![
                ("counted", false, false),  // adjustment, 8 Jan
                ("counted", true, false),   // replacement, 7 Jan, newer id
                ("replaced", false, true),  // replaced award, 7 Jan
                ("reversed", false, true),  // reversed award, 6 Jan
                ("counted", false, false),  // counted award, 5 Jan
            ]
        );

        // The summary has no `as_of`: the parameter is ignored and the current revision answers.
        let summary = get_json(&request, &format!("{base}?as_of=1"), None).await;
        assert_eq!(summary["revision"], revision(&ctx).await);
        assert_eq!(summary["total_points"], 40);
        assert!(summary.get("as_of").is_none());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// The contribution summary: breakdown, adjustments, trend, latest badge and honor rank.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn the_summary_breaks_down_active_points_and_gates_the_badge() {
    request::<App, _, _>(|request, ctx| async move {
        let alice = create_user(&ctx, "lb-sum-alice@example.test", TEST_PASSWORD, true).await;
        list(&ctx, alice.id).await;
        let event = Uuid::new_v4();
        let now = Utc::now();
        award(&ctx, alice.id, 100, now - Duration::days(1), None).await;
        award(&ctx, alice.id, 40, now - Duration::days(2), Some(event)).await;
        let gone = award(&ctx, alice.id, 60, now - Duration::days(2), None).await;
        reverse(&ctx, gone).await;
        adjust(&ctx, alice.id, -10, now - Duration::days(1)).await;
        exec(
            &ctx,
            "INSERT INTO user_badges (pid, user_id, badge_id, awarded_at)
             SELECT gen_random_uuid(), $1, b.id, now() FROM badges b ORDER BY b.id LIMIT 1",
            vec![alice.id.into()],
        )
        .await;
        exec(&ctx, "UPDATE users SET profile_show_badges = FALSE WHERE id = $1", vec![alice.id.into()]).await;

        let url = format!("/api/v1/members/{}/contributions", alice.pid);
        let view = get_json(&request, &url, None).await;
        assert_eq!(view["is_owner"], false);
        assert_eq!(view["publicly_listed"], true);
        assert_eq!(view["total_points"], 130);
        assert_eq!(view["events_contributed"], 1);
        assert_eq!(view["all_time_rank"], 1);
        assert_eq!(view["ranked_members"], 1);
        assert_eq!(view["honor_rank"], 1);
        assert_eq!(view["member"]["id"], alice.pid.to_string());
        assert_eq!(view["latest_badge"], Value::Null, "badges are hidden on the profile");
        assert_eq!(
            view["breakdown"],
            json!([
                { "kind": "special_contribution", "label": "Special contribution", "points": 100, "entries": 1, "share_percent": 71.4 },
                { "kind": "event_attendance", "label": "Event attendance", "points": 40, "entries": 1, "share_percent": 28.6 }
            ])
        );
        assert_eq!(view["adjustments"], json!({ "points": -10, "entries": 1 }));
        let trend = view["trend"].as_array().unwrap();
        assert_eq!(trend.len(), 12);
        assert!(trend[..10].iter().all(|m| m["points"] == 0 && m["events"] == 0));
        let recent: i64 = trend.iter().map(|m| m["points"].as_i64().unwrap()).sum();
        assert_eq!(recent, 130, "signed values over the window");
        assert_eq!(
            get_json(&request, &format!("{url}?months=24"), None).await["trend"]
                .as_array()
                .unwrap()
                .len(),
            24
        );

        // The owner sees the badge; the public sees it once badges are shown.
        let session = login(&request, "lb-sum-alice@example.test", TEST_PASSWORD).await;
        let own = get_json(&request, &url, Some(&session)).await;
        assert_eq!(own["is_owner"], true);
        assert!(own["latest_badge"]["name"].is_string());
        exec(&ctx, "UPDATE users SET profile_show_badges = TRUE WHERE id = $1", vec![alice.id.into()]).await;
        assert!(get_json(&request, &url, None).await["latest_badge"]["icon_key"].is_string());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn history_pages_follow_their_limits() {
    request::<App, _, _>(|request, ctx| async move {
        let alice = listed_member(&ctx, "lb-hist-alice@example.test").await;
        for day in 1..=23u32 {
            award(&ctx, alice, 1, at(2026, 1, day), None).await;
        }
        let pid = ctx_pid(&ctx, alice).await;
        let url = format!("/api/v1/members/{pid}/contributions/history");
        let first = get_json(&request, &url, None).await;
        assert_eq!(first["items"].as_array().unwrap().len(), 20);
        assert_eq!(
            first["meta"],
            json!({ "page": 1, "page_size": 20, "total_pages": 2, "total_items": 23 })
        );
        assert_eq!(
            first["items"][0]["contributed_on"], "2026-01-23",
            "newest first"
        );
        let second = get_json(&request, &format!("{url}?page=2"), None).await;
        assert_eq!(second["items"].as_array().unwrap().len(), 3);
        let big = get_json(&request, &format!("{url}?page_size=50"), None).await;
        assert_eq!(big["items"].as_array().unwrap().len(), 23);
        let beyond = get_json(&request, &format!("{url}?page=1000"), None).await;
        assert_eq!(beyond["items"], json!([]));
        assert_eq!(beyond["meta"]["total_items"], 23);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 34: rate limits, and the headers on every response.
// ---------------------------------------------------------------------------------------------

fn overwrite_rate_limits(ctx: &AppContext, member: BucketRule, impact: BucketRule) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    custom.http_rate_limit.public_member_profile_ip = member;
    custom.http_rate_limit.public_impact_ip = impact;
    ctx.shared_store.insert(Arc::new(custom));
}

#[tokio::test]
#[serial]
async fn ac34_public_endpoints_answer_429_after_their_burst_with_no_store() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, BucketRule::new(2, 2), BucketRule::new(2, 2));
        let alice = listed_member(&ctx, "lb-ac34-alice@example.test").await;
        let pid = ctx_pid(&ctx, alice).await;
        let forwarded = |ip: &'static str| {
            (
                HeaderName::from_static("x-forwarded-for"),
                HeaderValue::from_static(ip),
            )
        };
        for (urls, ip) in [
            (vec![BOARD.to_string(), CONFIG.to_string()], "203.0.113.91"),
            (
                vec![
                    format!("/api/v1/members/{pid}/contributions"),
                    format!("/api/v1/members/{pid}/contributions/history"),
                ],
                "203.0.113.92",
            ),
        ] {
            let (name, value) = forwarded(ip);
            for url in &urls {
                let res = request
                    .get(url)
                    .add_header(name.clone(), value.clone())
                    .await;
                assert_eq!(res.status_code(), 200, "{url}");
                assert_no_store_vary_cookie(&res);
            }
            let blocked = request.get(&urls[0]).add_header(name, value).await;
            assert_eq!(blocked.status_code(), 429, "{}", blocked.text());
            assert_no_store_vary_cookie(&blocked);
            assert_eq!(json_body(&blocked.text())["error"], "rate_limited");
        }
    })
    .await;
}
