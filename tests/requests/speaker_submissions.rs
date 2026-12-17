//! Speaker submission author & list endpoints (`API-21..25`, `BL-06 / V44`, `BL-14 / V46 & V47`,
//! `TC-AZ-04`, `TC-AZ-10`, `TC-SUB-09`).

use std::collections::HashSet;

use event_platform::app::App;
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

const ME: &str = "/api/v1/me/speaker-submissions";
const ADMIN: &str = "/api/v1/admin/speaker-submissions";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn get(
    request: &TestServer,
    token: Option<&TestSession>,
    path: &str,
    query: &[(&str, &str)],
) -> (u16, Value) {
    let mut req = request.get(path);
    if let Some(t) = token {
        req = req.with_session(t);
    }
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let resp = req.await;
    (resp.status_code().as_u16(), json_body(&resp.text()))
}

fn ids(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .map(|item| item["id"].as_str().expect("id string").to_string())
        .collect()
}

async fn seed_submission(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    status: &str,
    topic_title: &str,
    submitted_at_sql: &str,
) -> String {
    let cancelled_expr = if status == "withdrawn" {
        submitted_at_sql
    } else {
        "NULL"
    };
    let reviewed_expr = if matches!(status, "approved" | "rejected") {
        submitted_at_sql
    } else {
        "NULL"
    };
    let sql = format!(
        "WITH p AS ( \
           INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at, cancelled_at) \
           VALUES (gen_random_uuid(), $1, $2, 'speaker', $3, {submitted_at_sql}, {cancelled_expr}) \
           RETURNING id \
         ) \
         INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, tags, submitted_at, reviewed_at) \
         SELECT gen_random_uuid(), p.id, 'speaker', $4, ARRAY[]::text[], {submitted_at_sql}, {reviewed_expr} FROM p \
         RETURNING pid::text AS pid"
    );
    let rec = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            &sql,
            [
                event_id.into(),
                user_id.into(),
                status.into(),
                topic_title.into(),
            ],
        ))
        .await
        .expect("seed speaker submission")
        .expect("returning submission pid");
    rec.try_get("", "pid").expect("pid text")
}

#[tokio::test]
#[serial]
async fn admin_reviewable_filter_applies_before_pagination_and_preserves_status_history() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "reviewable-admin@example.test").await;
        let token = login(&request, &admin.email, TEST_PASSWORD).await;
        let speaker =
            create_user(&ctx, "reviewable-speaker@example.test", TEST_PASSWORD, true).await;

        let mut expected = Vec::new();
        let mut events = Vec::new();
        for (event_status, proposal_status, title, submitted_at) in [
            (
                "completed",
                "pending",
                "Reviewable test ended",
                "now() - interval '5 days'",
            ),
            (
                "cancelled",
                "revision_requested",
                "Reviewable test canceled",
                "now() - interval '4 days'",
            ),
            (
                "published",
                "approved",
                "Reviewable test approved",
                "now() - interval '3 days'",
            ),
            (
                "published",
                "pending",
                "Reviewable test pending",
                "now() - interval '2 days'",
            ),
            (
                "published",
                "revision_requested",
                "Reviewable test revision",
                "now() - interval '1 day'",
            ),
        ] {
            let event_pid = insert_event(&ctx, admin.id, event_status, &[]).await;
            let event = row(&ctx, &event_pid).await;
            expected.push(
                seed_submission(
                    &ctx,
                    event.id,
                    speaker.id,
                    proposal_status,
                    title,
                    submitted_at,
                )
                .await,
            );
            events.push(event_pid);
        }

        for (page, index) in [("1", 3), ("2", 4)] {
            let (status, body) = get(
                &request,
                Some(&token),
                ADMIN,
                &[
                    ("reviewable", "true"),
                    ("q", "Reviewable test"),
                    ("page_size", "1"),
                    ("page", page),
                ],
            )
            .await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(ids(&body), &expected[index..=index]);
            assert_eq!(body["meta"]["total_items"], 2);
            assert_eq!(body["meta"]["total_pages"], 2);
        }

        let (status, body) = get(&request, Some(&token), ADMIN, &[("status", "pending")]).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [expected[0].clone(), expected[3].clone()]);
        assert_eq!(body["data"][0]["effective_status"], "event_completed");

        let (status, body) = get(
            &request,
            Some(&token),
            ADMIN,
            &[
                ("reviewable", "true"),
                ("event_id", &events[0]),
                ("status", "pending"),
            ],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert!(ids(&body).is_empty());
        assert_eq!(body["meta"]["total_items"], 0);

        let (status, body) = get(
            &request,
            Some(&token),
            ADMIN,
            &[("reviewable", "false"), ("status", "pending")],
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ids(&body), [expected[0].clone(), expected[3].clone()]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_az_04_and_tc_az_10_submissions_me_routes_are_owner_only_even_for_admin() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_user = create_admin(&ctx, "sub-az-admin@example.test").await;
        let admin_token = login(&request, "sub-az-admin@example.test", TEST_PASSWORD).await;
        let _u1 = create_user(&ctx, "sub-az-u1@example.com", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "sub-az-u1@example.com", TEST_PASSWORD).await;
        let _u2 = create_user(&ctx, "sub-az-u2@example.com", TEST_PASSWORD, true).await;
        let u2_token = login(&request, "sub-az-u2@example.com", TEST_PASSWORD).await;

        let e1 = insert_event(
            &ctx,
            admin_user.id,
            "published",
            &[
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 2 hours'"),
            ],
        )
        .await;
        let e2 = insert_event(
            &ctx,
            admin_user.id,
            "published",
            &[
                ("starts_at", "now() + interval '6 days'"),
                ("ends_at", "now() + interval '6 days 2 hours'"),
            ],
        )
        .await;

        // u1 submits S1 on E1 and S2 on E2; admin submits S_admin on E2.
        let r1 = request
            .post(&format!("/api/v1/events/{e1}/speaker-submissions"))
            .with_session(&u1_token)
            .json(&json!({
                "topic_title": "Ownership Guards in Rust",
                "notes_to_admin": "Private speaker note"
            }))
            .await;
        assert_eq!(r1.status_code().as_u16(), 201, "{}", r1.text());
        let s1_body = json_body(&r1.text());
        let s1 = s1_body["id"].as_str().unwrap().to_string();
        assert_eq!(s1_body["status"], "pending");
        assert_eq!(s1_body["effective_status"], "pending");

        let r2 = request
            .post(&format!("/api/v1/events/{e2}/speaker-submissions"))
            .with_session(&u1_token)
            .json(&json!({"topic_title": "Second Event Proposal"}))
            .await;
        assert_eq!(r2.status_code().as_u16(), 201, "{}", r2.text());
        let s2 = json_body(&r2.text())["id"].as_str().unwrap().to_string();

        let ra = request
            .post(&format!("/api/v1/events/{e2}/speaker-submissions"))
            .with_session(&admin_token)
            .json(&json!({"topic_title": "Admin Own Proposal"}))
            .await;
        assert_eq!(ra.status_code().as_u16(), 201, "{}", ra.text());
        let s_admin = json_body(&ra.text())["id"].as_str().unwrap().to_string();

        // Owner sees own submissions in API-22 / API-23; u2 sees none; admin sees ONLY S_admin.
        let (u2_list_s, u2_list_b) = get(&request, Some(&u2_token), ME, &[]).await;
        assert_eq!(u2_list_s, 200);
        assert!(ids(&u2_list_b).is_empty());

        let (adm_me_s, adm_me_b) = get(&request, Some(&admin_token), ME, &[]).await;
        assert_eq!(adm_me_s, 200);
        assert_eq!(ids(&adm_me_b), std::slice::from_ref(&s_admin));
        assert_eq!(adm_me_b["data"][0]["effective_status"], "pending");

        // Admin filtering /me/speaker-submissions?event_id={e1} gets empty (not S1!).
        let (adm_e1_s, adm_e1_b) =
            get(&request, Some(&admin_token), ME, &[("event_id", &e1)]).await;
        assert_eq!(adm_e1_s, 200);
        assert!(ids(&adm_e1_b).is_empty());

        // Reference unknown/malformed 404 body for indistinguishability checks.
        let (unk_s, unk_body) =
            get(&request, Some(&admin_token), &format!("{ME}/{UNKNOWN}"), &[]).await;
        assert_eq!(unk_s, 404);
        assert_eq!(unk_body["error"], "not_found");
        let (bad_s, bad_body) = get(&request, Some(&u2_token), &format!("{ME}/not-a-uuid"), &[]).await;
        assert_eq!(bad_s, 404);
        assert_eq!(bad_body, unk_body);

        // Both u2 AND admin receive identical 404 on GET/PATCH/withdraw of S1.
        for actor_token in [&u2_token, &admin_token] {
            let (s_get, b_get) = get(&request, Some(actor_token), &format!("{ME}/{s1}"), &[]).await;
            assert_eq!(s_get, 404);
            assert_eq!(b_get, unk_body);

            let resp_patch = request
                .patch(&format!("{ME}/{s1}"))
                .with_session(actor_token)
                .json(&json!({"topic_title": "Tampered Title"}))
                .await;
            assert_eq!(resp_patch.status_code().as_u16(), 404);
            assert_eq!(json_body(&resp_patch.text()), unk_body);

            let resp_wd = request
                .post(&format!("{ME}/{s1}/withdraw"))
                .with_session(actor_token)
                .await;
            assert_eq!(resp_wd.status_code().as_u16(), 404);
            assert_eq!(json_body(&resp_wd.text()), unk_body);
        }

        // Verify S1 stays untouched in owner's detail response.
        let (owner_s, owner_b) = get(&request, Some(&u1_token), &format!("{ME}/{s1}"), &[]).await;
        assert_eq!(owner_s, 200);
        assert_eq!(owner_b["topic_title"], "Ownership Guards in Rust");
        assert_eq!(owner_b["status"], "pending");

        // Admin DID access S1 via API-38 and API-39 (`200`).
        let (adm_list_s, adm_list_b) = get(&request, Some(&admin_token), ADMIN, &[("event_id", &e1)]).await;
        assert_eq!(adm_list_s, 200, "{adm_list_b}");
        assert_eq!(ids(&adm_list_b), std::slice::from_ref(&s1));
        assert_eq!(adm_list_b["data"][0]["effective_status"], "pending");

        let (adm_get_s, adm_get_b) =
            get(&request, Some(&admin_token), &format!("{ADMIN}/{s1}"), &[]).await;
        assert_eq!(adm_get_s, 200, "{adm_get_b}");
        assert_eq!(adm_get_b["id"], s1.as_str());
        assert_eq!(adm_get_b["effective_status"], "pending");

        // Verify `effective_status` reflects `event_cancelled` and `event_completed` across views.
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'test' WHERE pid = $1",
            vec![uuid::Uuid::parse_str(&e1).unwrap().into()],
        )
        .await;
        let (_, owner_cancel_b) = get(&request, Some(&u1_token), &format!("{ME}/{s1}"), &[]).await;
        assert_eq!(owner_cancel_b["status"], "pending");
        assert_eq!(owner_cancel_b["effective_status"], "event_cancelled");

        let (_, adm_cancel_detail) =
            get(&request, Some(&admin_token), &format!("{ADMIN}/{s1}"), &[]).await;
        assert_eq!(adm_cancel_detail["effective_status"], "event_cancelled");
        let (_, adm_cancel_list) =
            get(&request, Some(&admin_token), ADMIN, &[("event_id", &e1)]).await;
        assert_eq!(adm_cancel_list["data"][0]["effective_status"], "event_cancelled");

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE pid = $1",
            vec![uuid::Uuid::parse_str(&e2).unwrap().into()],
        )
        .await;
        let (_, owner_comp_b) = get(&request, Some(&u1_token), &format!("{ME}/{s2}"), &[]).await;
        assert_eq!(owner_comp_b["status"], "pending");
        assert_eq!(owner_comp_b["effective_status"], "event_completed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_sub_09_list_mine_filters_time_event_id_sort_status_and_paginates_in_sql() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_user = create_admin(&ctx, "sub09-admin@example.test").await;
        let u1 = create_user(&ctx, "sub09-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "sub09-u1@example.test", TEST_PASSWORD).await;
        let u2 = create_user(&ctx, "sub09-u2@example.test", TEST_PASSWORD, true).await;

        let mut upcoming_ids = Vec::new();
        let mut past_ids = Vec::new();
        let mut all_chronological = Vec::new(); // sorted by submitted_at ASC (oldest -> newest)
        let mut by_starts_at_asc = Vec::new(); // (hours_offset, sub_pid)

        // 5 past events:
        //   -6 days (completed, rejected)
        //   -5 days (completed, pending -> effective_status event_completed)
        //   -3 days (completed, approved)
        //   -2 days (completed, withdrawn)
        //   -1 hour (published ongoing: starts_at now-1h, ends_at now+1h, approved)
        let past_specs = [
            (
                -144_i64,
                "completed",
                "rejected",
                "now() - interval '12 hours'",
                "Past 1",
            ),
            (
                -120_i64,
                "completed",
                "pending",
                "now() - interval '11 hours'",
                "Past 2",
            ),
            (
                -72_i64,
                "completed",
                "approved",
                "now() - interval '10 hours'",
                "Past 3",
            ),
            (
                -48_i64,
                "completed",
                "withdrawn",
                "now() - interval '9 hours'",
                "Past 4",
            ),
            (
                -1_i64,
                "published",
                "approved",
                "now() - interval '8 hours'",
                "Ongoing 5",
            ),
        ];

        let mut ongoing_event_pid = String::new();
        let mut upcoming_cancelled_sub_pid = String::new();
        let mut upcoming_pending_ids = Vec::new();
        let mut past_approved_ids = Vec::new();

        for (hours, ev_status, sub_status, sub_time, title) in &past_specs {
            let starts = format!("now() + interval '{hours} hours'");
            let ends = format!("now() + interval '{} hours'", hours + 2);
            let ev_pid = insert_event(
                &ctx,
                admin_user.id,
                ev_status,
                &[("starts_at", &starts), ("ends_at", &ends)],
            )
            .await;
            let ev = row(&ctx, &ev_pid).await;
            let sub_pid = seed_submission(&ctx, ev.id, u1.id, sub_status, title, sub_time).await;
            if *hours == -1 {
                ongoing_event_pid = ev_pid.clone();
                // Also plant u2 submission on this event to prove strict isolation.
                let _ = seed_submission(&ctx, ev.id, u2.id, "pending", "U2 Other", sub_time).await;
            }
            if *sub_status == "approved" {
                past_approved_ids.push(sub_pid.clone());
            }
            past_ids.push(sub_pid.clone());
            all_chronological.push(sub_pid.clone());
            by_starts_at_asc.push((*hours, sub_pid));
        }

        // 7 upcoming events:
        //   +24h..+144h (6 published, mix statuses) + +240h (1 cancelled future event, pending)
        let upcoming_specs = [
            (
                24_i64,
                "published",
                "pending",
                "now() - interval '7 hours'",
                "Up 1",
            ),
            (
                48_i64,
                "published",
                "approved",
                "now() - interval '6 hours'",
                "Up 2",
            ),
            (
                72_i64,
                "published",
                "rejected",
                "now() - interval '5 hours'",
                "Up 3",
            ),
            (
                96_i64,
                "published",
                "withdrawn",
                "now() - interval '4 hours'",
                "Up 4",
            ),
            (
                120_i64,
                "published",
                "pending",
                "now() - interval '3 hours'",
                "Up 5",
            ),
            (
                144_i64,
                "published",
                "approved",
                "now() - interval '2 hours'",
                "Up 6",
            ),
            (
                240_i64,
                "cancelled",
                "pending",
                "now() - interval '1 hours'",
                "Up Cancelled 7",
            ),
        ];

        for (hours, ev_status, sub_status, sub_time, title) in &upcoming_specs {
            let starts = format!("now() + interval '{hours} hours'");
            let ends = format!("now() + interval '{} hours'", hours + 2);
            let ev_pid = insert_event(
                &ctx,
                admin_user.id,
                ev_status,
                &[("starts_at", &starts), ("ends_at", &ends)],
            )
            .await;
            let ev = row(&ctx, &ev_pid).await;
            let sub_pid = seed_submission(&ctx, ev.id, u1.id, sub_status, title, sub_time).await;
            if *ev_status == "cancelled" {
                upcoming_cancelled_sub_pid = sub_pid.clone();
                let _ = seed_submission(&ctx, ev.id, u2.id, "approved", "U2 Up", sub_time).await;
            }
            if *sub_status == "pending" {
                upcoming_pending_ids.push(sub_pid.clone());
            }
            upcoming_ids.push(sub_pid.clone());
            all_chronological.push(sub_pid.clone());
            by_starts_at_asc.push((*hours, sub_pid));
        }

        // Default (`all`, `-submitted_at`): total_items = 12, total_pages = 4 at page_size = 3.
        let (def_s, def_b) = get(&request, Some(&u1_token), ME, &[("page_size", "3")]).await;
        assert_eq!(def_s, 200, "{def_b}");
        assert_eq!(def_b["meta"]["total_items"], 12);
        assert_eq!(def_b["meta"]["total_pages"], 4);

        // time=upcoming with page_size=3 across pages 1..=3 -> 7 items total, meta reflects 7.
        let mut collected_upcoming = Vec::new();
        for (page, expected_len) in [("1", 3), ("2", 3), ("3", 1)] {
            let (s, b) = get(
                &request,
                Some(&u1_token),
                ME,
                &[("time", "upcoming"), ("page", page), ("page_size", "3")],
            )
            .await;
            assert_eq!(s, 200, "{b}");
            assert_eq!(b["meta"]["total_items"], 7);
            assert_eq!(b["meta"]["total_pages"], 3);
            let page_ids = ids(&b);
            assert_eq!(page_ids.len(), expected_len);
            if page_ids.contains(&upcoming_cancelled_sub_pid) {
                let item = b["data"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["id"] == upcoming_cancelled_sub_pid)
                    .unwrap();
                assert_eq!(item["effective_status"], "event_cancelled");
            }
            collected_upcoming.extend(page_ids);
        }
        assert_eq!(
            collected_upcoming.iter().cloned().collect::<HashSet<_>>(),
            upcoming_ids.iter().cloned().collect::<HashSet<_>>()
        );
        assert_eq!(collected_upcoming.len(), 7);

        // time=past with page_size=3 across pages 1..=2 -> 5 items total (includes ongoing + completed).
        let mut collected_past = Vec::new();
        for (page, expected_len) in [("1", 3), ("2", 2)] {
            let (s, b) = get(
                &request,
                Some(&u1_token),
                ME,
                &[("time", "past"), ("page", page), ("page_size", "3")],
            )
            .await;
            assert_eq!(s, 200, "{b}");
            assert_eq!(b["meta"]["total_items"], 5);
            assert_eq!(b["meta"]["total_pages"], 2);
            let page_ids = ids(&b);
            assert_eq!(page_ids.len(), expected_len);
            collected_past.extend(page_ids);
        }
        assert_eq!(
            collected_past.iter().cloned().collect::<HashSet<_>>(),
            past_ids.iter().cloned().collect::<HashSet<_>>()
        );
        assert_eq!(collected_past.len(), 5);

        // Combine `time` + `status` in SQL before pagination.
        let (up_pend_s, up_pend_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("time", "upcoming"), ("status", "pending")],
        )
        .await;
        assert_eq!(up_pend_s, 200);
        assert_eq!(up_pend_b["meta"]["total_items"], 3);
        assert_eq!(
            ids(&up_pend_b).into_iter().collect::<HashSet<_>>(),
            upcoming_pending_ids.into_iter().collect::<HashSet<_>>()
        );

        let (past_app_s, past_app_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("time", "past"), ("status", "approved")],
        )
        .await;
        assert_eq!(past_app_s, 200);
        assert_eq!(past_app_b["meta"]["total_items"], 2);
        assert_eq!(
            ids(&past_app_b).into_iter().collect::<HashSet<_>>(),
            past_approved_ids.into_iter().collect::<HashSet<_>>()
        );

        // `event_id` filter returns only matching event's submission for u1; unknown UUID -> empty 200.
        let (ev_s, ev_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("event_id", &ongoing_event_pid)],
        )
        .await;
        assert_eq!(ev_s, 200);
        assert_eq!(ev_b["meta"]["total_items"], 1);
        assert_eq!(ids(&ev_b), [past_ids[4].clone()]);

        let (ev_none_s, ev_none_b) =
            get(&request, Some(&u1_token), ME, &[("event_id", UNKNOWN)]).await;
        assert_eq!(ev_none_s, 200);
        assert_eq!(ev_none_b["meta"]["total_items"], 0);
        assert!(ids(&ev_none_b).is_empty());

        // `sort=submitted_at` vs `-submitted_at` and `event_starts_at` vs `-event_starts_at`.
        let (asc_s, asc_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("sort", "submitted_at"), ("page_size", "12")],
        )
        .await;
        assert_eq!(asc_s, 200);
        assert_eq!(ids(&asc_b), all_chronological);

        let mut all_rev = all_chronological.clone();
        all_rev.reverse();
        let (desc_s, desc_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("sort", "-submitted_at"), ("page_size", "12")],
        )
        .await;
        assert_eq!(desc_s, 200);
        assert_eq!(ids(&desc_b), all_rev);

        by_starts_at_asc.sort_by_key(|(h, _)| *h);
        let starts_asc: Vec<String> = by_starts_at_asc.iter().map(|(_, p)| p.clone()).collect();
        let mut starts_desc = starts_asc.clone();
        starts_desc.reverse();

        let (es_asc_s, es_asc_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("sort", "event_starts_at"), ("page_size", "12")],
        )
        .await;
        assert_eq!(es_asc_s, 200);
        assert_eq!(ids(&es_asc_b), starts_asc);

        let (es_desc_s, es_desc_b) = get(
            &request,
            Some(&u1_token),
            ME,
            &[("sort", "-event_starts_at"), ("page_size", "12")],
        )
        .await;
        assert_eq!(es_desc_s, 200);
        assert_eq!(ids(&es_desc_b), starts_desc);

        // Invalid filter/sort values -> 400 validation_failed with field-specific codes.
        for (param, val, field, code) in [
            ("time", "future", "time", "invalid_time"),
            ("event_id", "not-a-uuid", "event_id", "invalid_event_id"),
            ("sort", "topic_title", "sort", "invalid_sort"),
            ("status", "unknown_state", "status", "invalid_status"),
        ] {
            let (bad_s, bad_b) = get(&request, Some(&u1_token), ME, &[(param, val)]).await;
            assert_eq!(bad_s, 400, "{param}={val}: {bad_b}");
            assert_eq!(bad_b["error"], "validation_failed", "{bad_b}");
            assert_eq!(bad_b["errors"][field][0]["code"], code, "{bad_b}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api21_save_as_default_bio_updates_users_default_speaker_bio_and_admin_applicant_view() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f18-sub-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let speaker = create_user(&ctx, "f18-sub-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, &speaker.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;

        let patch_profile = request
            .patch("/api/v1/me")
            .with_session(&spk_token)
            .json(&json!({
                "headline": "Systems Architect",
                "github_url": "https://github.com/sysarch",
                "linkedin_url": "https://linkedin.com/in/sysarch",
                "website_url": "https://sysarch.dev"
            }))
            .await;
        assert_eq!(patch_profile.status_code(), 200, "{}", patch_profile.text());

        let create_res = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({
                "topic_title": "Zero-Copy Parsers in Rust",
                "speaker_bio": "  Built parsers for 10 years.  ",
                "save_as_default_bio": true
            }))
            .await;
        assert_eq!(create_res.status_code(), 201, "{}", create_res.text());
        let create_body = json_body(&create_res.text());
        assert_eq!(create_body["speaker_bio"], "Built parsers for 10 years.");
        let sub_pid = create_body["id"].as_str().unwrap();

        let me_res = request.get("/api/v1/me").with_session(&spk_token).await;
        assert_eq!(me_res.status_code(), 200);
        assert_eq!(
            json_body(&me_res.text())["default_speaker_bio"],
            "Built parsers for 10 years."
        );

        let admin_list = request
            .get("/api/v1/admin/speaker-submissions")
            .with_session(&admin_token)
            .await;
        assert_eq!(admin_list.status_code(), 200, "{}", admin_list.text());
        let list_body = json_body(&admin_list.text());
        let applicant = &list_body["data"][0]["applicant"];
        assert_eq!(applicant["headline"], "Systems Architect");
        assert_eq!(applicant["bio"], "Built parsers for 10 years.");
        assert_eq!(applicant["github_url"], "https://github.com/sysarch");
        assert_eq!(
            applicant["linkedin_url"],
            "https://www.linkedin.com/in/sysarch"
        );
        assert_eq!(applicant["website_url"], "https://sysarch.dev");

        let admin_detail = request
            .get(&format!("/api/v1/admin/speaker-submissions/{sub_pid}"))
            .with_session(&admin_token)
            .await;
        assert_eq!(admin_detail.status_code(), 200, "{}", admin_detail.text());
        let detail_app = &json_body(&admin_detail.text())["applicant"];
        assert_eq!(detail_app["headline"], "Systems Architect");
        assert_eq!(detail_app["bio"], "Built parsers for 10 years.");
        assert_eq!(detail_app["github_url"], "https://github.com/sysarch");

        // A legacy profile edit must not change the existing pending proposal.
        execute(
            &ctx,
            "UPDATE users SET linkedin_url = 'https://n/a' WHERE id = $1",
            vec![speaker.id.into()],
        )
        .await;
        let (status, legacy_detail) = get(
            &request,
            Some(&admin_token),
            &format!("{ADMIN}/{sub_pid}"),
            &[],
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(legacy_detail["status"], "pending");
        assert_eq!(legacy_detail["submitted_at"], create_body["submitted_at"]);
        assert!(legacy_detail["applicant"]["linkedin_url"].is_null());
        assert_eq!(legacy_detail["applicant"]["invalid_linkedin_url"], true);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api21_save_as_default_bio_skips_blank_bio_and_false_flag() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f18-sub-admin2@example.test").await;
        let speaker = create_user(&ctx, "f18-sub-spk2@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, &speaker.email, TEST_PASSWORD).await;

        let ev_a = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let ev_b = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;

        let set_default = request
            .patch("/api/v1/me")
            .with_session(&spk_token)
            .json(&json!({ "default_speaker_bio": "Keep Existing Bio" }))
            .await;
        assert_eq!(set_default.status_code(), 200);

        let res_false = request
            .post(&format!("/api/v1/events/{ev_a}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({
                "topic_title": "One-off Event Talk",
                "speaker_bio": "Temporary Event Bio",
                "save_as_default_bio": false
            }))
            .await;
        assert_eq!(res_false.status_code(), 201, "{}", res_false.text());

        let me_after_false = json_body(
            &request
                .get("/api/v1/me")
                .with_session(&spk_token)
                .await
                .text(),
        );
        assert_eq!(me_after_false["default_speaker_bio"], "Keep Existing Bio");

        let res_blank = request
            .post(&format!("/api/v1/events/{ev_b}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({
                "topic_title": "Blank Bio Talk",
                "speaker_bio": "   ",
                "save_as_default_bio": true
            }))
            .await;
        assert_eq!(res_blank.status_code(), 201, "{}", res_blank.text());

        let me_after_blank = json_body(
            &request
                .get("/api/v1/me")
                .with_session(&spk_token)
                .await
                .text(),
        );
        assert_eq!(me_after_blank["default_speaker_bio"], "Keep Existing Bio");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api21_concurrent_save_as_default_bio_submissions_do_not_deadlock() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f18-sub-conc-admin@example.test").await;
        let speaker = create_user(&ctx, "f18-sub-conc-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, &speaker.email, TEST_PASSWORD).await;

        let ev_a = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let ev_b = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;

        let req_a = request
            .post(&format!("/api/v1/events/{ev_a}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({
                "topic_title": "Concurrent Talk A",
                "speaker_bio": "Concurrent Bio A",
                "save_as_default_bio": true
            }));
        let req_b = request
            .post(&format!("/api/v1/events/{ev_b}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({
                "topic_title": "Concurrent Talk B",
                "speaker_bio": "Concurrent Bio B",
                "save_as_default_bio": true
            }));

        let (res_a, res_b) = tokio::join!(req_a, req_b);
        assert_eq!(res_a.status_code(), 201, "{}", res_a.text());
        assert_eq!(res_b.status_code(), 201, "{}", res_b.text());

        let me_after = json_body(
            &request
                .get("/api/v1/me")
                .with_session(&spk_token)
                .await
                .text(),
        );
        let saved = me_after["default_speaker_bio"].as_str().unwrap_or_default();
        assert!(
            saved == "Concurrent Bio A" || saved == "Concurrent Bio B",
            "unexpected default_speaker_bio: {me_after}"
        );
    })
    .await;
}

/// CR-S1/CR-S2: API-21 reports `attendee_application_result` as `not_requested`, `created` or
/// `already_exists`; the response of API-22 never carries it.
#[tokio::test]
#[serial]
async fn cr_s1_s2_submit_reports_attendee_application_result() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "s12-admin@example.com").await;
        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let reason = "Attending to learn production Rust and observability.";
        let submit_path = format!("/api/v1/events/{event_pid}/speaker-submissions");

        let mut tokens = Vec::new();
        for n in 0..3 {
            let email = format!("s12-user-{n}@example.com");
            create_user(&ctx, &email, TEST_PASSWORD, true).await;
            tokens.push(login(&request, &email, TEST_PASSWORD).await);
        }

        // not_requested: flag absent.
        let r = request
            .post(&submit_path)
            .with_session(&tokens[0])
            .json(&json!({ "topic_title": "Plain talk" }))
            .await;
        assert_eq!(r.status_code(), 201, "{}", r.text());
        assert_eq!(
            json_body(&r.text())["attendee_application_result"],
            "not_requested"
        );

        // created: flag set, no attendee row yet.
        let r = request
            .post(&submit_path)
            .with_session(&tokens[1])
            .json(&json!({
                "topic_title": "Talk plus attendee",
                "apply_as_attendee": true,
                "attendee_reason": reason,
            }))
            .await;
        assert_eq!(r.status_code(), 201, "{}", r.text());
        assert_eq!(
            json_body(&r.text())["attendee_application_result"],
            "created"
        );

        // already_exists: an attendee row exists before the speaker submit.
        let a = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&tokens[2])
            .json(&json!({ "reason": reason }))
            .await;
        assert_eq!(a.status_code(), 201, "{}", a.text());
        let r = request
            .post(&submit_path)
            .with_session(&tokens[2])
            .json(&json!({
                "topic_title": "Talk with existing attendee",
                "apply_as_attendee": true,
                "attendee_reason": reason,
            }))
            .await;
        assert_eq!(r.status_code(), 201, "{}", r.text());
        assert_eq!(
            json_body(&r.text())["attendee_application_result"],
            "already_exists"
        );

        // The list view does not carry the submit-only key.
        let (s, list) = get(&request, Some(&tokens[1]), ME, &[]).await;
        assert_eq!(s, 200, "{list}");
        assert!(list["data"][0].get("attendee_application_result").is_none());
    })
    .await;
}
