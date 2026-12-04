//! Integration tests for Wave 5 analytics overview & formula-safe CSV (`Finding 33`), live
//! analytics (`Finding 45`), reactions & presence (`Finding 42`), interactive venue maps
//! (`Finding 43`), personalized recaps (`Finding 46`), achievement badges, and UI hints.

use event_platform::{app::App, models::events::EventStatus};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, event_insert_sql, execute, insert_event, login,
    TestRequestSessionExt, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn insert_event_with_series(
    ctx: &loco_rs::app::AppContext,
    created_by: i64,
    series_id: Option<i64>,
    starts_sql: &str,
    ends_sql: &str,
) -> (i64, String) {
    let series_lit = series_id.map_or_else(|| "NULL".to_string(), |id| id.to_string());
    let sql = format!(
        "{} RETURNING id, pid::text AS pid",
        event_insert_sql(
            created_by,
            &[
                ("status", "'published'"),
                ("published_at", "now()"),
                ("series_id", &series_lit),
                ("topic_tags", "ARRAY['rust','pg17']::text[]"),
                ("starts_at", starts_sql),
                ("ends_at", ends_sql),
                ("capacity", "40"),
            ],
        )
    );
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("insert event")
        .expect("returning row");
    (
        row.try_get::<i64>("", "id").unwrap(),
        row.try_get::<String>("", "pid").unwrap(),
    )
}

#[tokio::test]
#[serial]
async fn longitudinal_analytics_overview_formula_safe_csv_and_live_metrics() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "an-admin@example.test").await;
        let admin_token = login(&request, "an-admin@example.test", TEST_PASSWORD).await;

        let _u1 = create_user(&ctx, "an-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "an-u1@example.test", TEST_PASSWORD).await;
        let _u2 = create_user(&ctx, "an-u2@example.test", TEST_PASSWORD, true).await;
        let u2_token = login(&request, "an-u2@example.test", TEST_PASSWORD).await;

        // Create a series whose title begins with `=` to test CSV formula-injection neutralization.
        let series_resp = request
            .post("/api/v1/admin/series")
            .with_session(&admin_token)
            .json(&json!({
                "slug": "formula-guard-series",
                "title": "=HYPERLINK(\"https://evil.example\",\"Series\")",
                "description": "Longitudinal test series"
            }))
            .await;
        assert_eq!(series_resp.status_code(), 201, "{}", series_resp.text());
        let series_pid = json_body(&series_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let series_row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM event_series WHERE pid = $1::uuid",
                [series_pid.clone().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let series_db_id: i64 = series_row.try_get("", "id").unwrap();

        let (_ev1_id, ev1_pid) = insert_event_with_series(
            &ctx,
            admin.id,
            Some(series_db_id),
            "now() + interval '20 minutes'",
            "now() + interval '120 minutes'",
        )
        .await;
        let (_ev2_id, ev2_pid) = insert_event_with_series(
            &ctx,
            admin.id,
            Some(series_db_id),
            "now() + interval '40 minutes'",
            "now() + interval '160 minutes'",
        )
        .await;

        // Register, approve, and check in u1 across BOTH events (repeat attendee) and u2 on ev1 only.
        for (ev_pid, token) in [(&ev1_pid, &u1_token), (&ev2_pid, &u1_token), (&ev1_pid, &u2_token)]
        {
            let r = request
                .post(&format!("/api/v1/events/{ev_pid}/registrations"))
                .with_session(token)
                .json(&json!({ "reason": "Analytics cohort member" }))
                .await;
            assert_eq!(r.status_code(), 201, "{}", r.text());
            let reg_pid = json_body(&r.text())["id"].as_str().unwrap().to_string();

            let ap = request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_token)
                .await;
            assert_eq!(ap.status_code(), 200, "{}", ap.text());

            let tkt = request
                .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
                .with_session(token)
                .await;
            let ticket_id = json_body(&tkt.text())["ticket_id"]
                .as_str()
                .unwrap()
                .to_string();

            let ci = request
                .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": ticket_id }))
                .await;
            assert_eq!(ci.status_code(), 201, "{}", ci.text());
        }

        // Complete ev1, leave ev2 published, and add live presence/reactions/Q&A on ev2.
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '3 hours', ends_at = now() - interval '1 hour' WHERE pid = $1::uuid",
            vec![ev1_pid.into()],
        )
        .await;

        let q = request
            .post(&format!("/api/v1/events/{ev2_pid}/questions"))
            .with_session(&u1_token)
            .json(&json!({ "body": "How many attendees returned this cohort?" }))
            .await;
        assert_eq!(q.status_code(), 201, "{}", q.text());

        let rx = request
            .post(&format!("/api/v1/events/{ev2_pid}/reactions"))
            .with_session(&u1_token)
            .json(&json!({ "reaction_kind": "applause" }))
            .await;
        assert_eq!(rx.status_code(), 200, "{}", rx.text());

        let pres = request
            .post(&format!("/api/v1/events/{ev2_pid}/presence"))
            .with_session(&u1_token)
            .json(&json!({ "surface": "qa", "is_typing": true }))
            .await;
        assert_eq!(pres.status_code(), 200, "{}", pres.text());

        // Non-admin receives 403 on analytics endpoints.
        assert_eq!(
            request
                .get("/api/v1/admin/analytics/overview")
                .with_session(&u1_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get("/api/v1/admin/analytics/overview.csv")
                .with_session(&u1_token)
                .await
                .status_code(),
            403
        );

        let overview_resp = request
            .get(&format!(
                "/api/v1/admin/analytics/overview?months=12&series_id={series_pid}"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(overview_resp.status_code(), 200, "{}", overview_resp.text());
        let ov = json_body(&overview_resp.text());
        assert_eq!(ov["kpis"]["total_events"], 2);
        assert_eq!(ov["kpis"]["total_check_ins"], 3);
        assert_eq!(ov["kpis"]["repeat_attendee_count"], 1);
        assert_eq!(ov["kpis"]["total_qa_questions"], 1);
        assert!(!ov["series_breakdown"].as_array().unwrap().is_empty());
        assert!(!ov["topic_tags_breakdown"].as_array().unwrap().is_empty());

        let csv_resp = request
            .get("/api/v1/admin/analytics/overview.csv?months=12")
            .with_session(&admin_token)
            .await;
        assert_eq!(csv_resp.status_code(), 200, "{}", csv_resp.text());
        let csv_text = csv_resp.text();
        assert!(csv_text.starts_with('\u{FEFF}'), "missing UTF-8 BOM");
        assert!(
            csv_text.contains("'=HYPERLINK("),
            "formula title must be single-quote neutralized: {csv_text}"
        );

        let live_resp = request
            .get(&format!("/api/v1/admin/events/{ev2_pid}/live-analytics"))
            .with_session(&admin_token)
            .await;
        assert_eq!(live_resp.status_code(), 200, "{}", live_resp.text());
        let live = json_body(&live_resp.text());
        assert_eq!(live["checked_in_count"], 1);
        assert_eq!(live["active_presence_count"], 1);
        assert_eq!(live["typing_count"], 1);
        assert_eq!(live["qa_total_count"], 1);
        assert_eq!(live["qa_open_count"], 1);
        assert_eq!(live["reactions_total"], 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn reactions_presence_venue_map_recap_and_ui_hints_workflows() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "eng-admin@example.test").await;
        let admin_token = login(&request, "eng-admin@example.test", TEST_PASSWORD).await;
        let _u1 = create_user(&ctx, "eng-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "eng-u1@example.test", TEST_PASSWORD).await;

        let (_, ev_pub) = insert_event_with_series(
            &ctx,
            admin.id,
            None,
            "now() + interval '20 minutes'",
            "now() + interval '120 minutes'",
        )
        .await;

        // 1. Live Reactions (F42)
        let bad_rx = request
            .post(&format!("/api/v1/events/{ev_pub}/reactions"))
            .with_session(&u1_token)
            .json(&json!({ "reaction_kind": "not_an_emoji" }))
            .await;
        assert_eq!(bad_rx.status_code(), 400);

        let good_rx = request
            .post(&format!("/api/v1/events/{ev_pub}/reactions"))
            .with_session(&u1_token)
            .json(&json!({ "reaction_kind": "fire" }))
            .await;
        assert_eq!(good_rx.status_code(), 200, "{}", good_rx.text());
        assert_eq!(json_body(&good_rx.text())["total_count"], 1);

        // 2. Presence (UNLOGGED event_presence)
        let p_qa = request
            .post(&format!("/api/v1/events/{ev_pub}/presence"))
            .with_session(&u1_token)
            .json(&json!({ "surface": "qa", "is_typing": true }))
            .await;
        assert_eq!(p_qa.status_code(), 200, "{}", p_qa.text());
        assert_eq!(json_body(&p_qa.text())["qa_surface_count"], 1);
        assert_eq!(json_body(&p_qa.text())["typing_count"], 1);

        let p_prog = request
            .post(&format!("/api/v1/events/{ev_pub}/presence"))
            .with_session(&u1_token)
            .json(&json!({ "surface": "program", "is_typing": true }))
            .await;
        assert_eq!(p_prog.status_code(), 200);
        // is_typing is ignored off the Q&A surface
        assert_eq!(json_body(&p_prog.text())["typing_count"], 0);
        assert_eq!(json_body(&p_prog.text())["program_surface_count"], 1);

        let p_bad = request
            .post(&format!("/api/v1/events/{ev_pub}/presence"))
            .with_session(&u1_token)
            .json(&json!({ "surface": "bad_surface", "is_typing": false }))
            .await;
        assert_eq!(p_bad.status_code(), 400);

        // 3. Structured SVG Venue Map (F43)
        let missing_map = request
            .get(&format!("/api/v1/events/{ev_pub}/venue-map"))
            .await;
        assert_eq!(missing_map.status_code(), 404);

        let forbidden_put = request
            .put(&format!("/api/v1/admin/events/{ev_pub}/venue-map"))
            .with_session(&u1_token)
            .json(&json!({
                "title": "Main Hall",
                "width": 800,
                "height": 500,
                "zones": []
            }))
            .await;
        assert_eq!(forbidden_put.status_code(), 403);

        let out_of_bounds = request
            .put(&format!("/api/v1/admin/events/{ev_pub}/venue-map"))
            .with_session(&admin_token)
            .json(&json!({
                "title": "Main Hall",
                "width": 800,
                "height": 500,
                "zones": [{
                    "id": "overflow_stage",
                    "label": "Main Stage",
                    "kind": "stage",
                    "x": 750,
                    "y": 10,
                    "width": 100,
                    "height": 80,
                    "capacity": 200,
                    "description": null,
                    "color_token": "brand"
                }]
            }))
            .await;
        assert_eq!(out_of_bounds.status_code(), 400, "{}", out_of_bounds.text());

        let valid_map = request
            .put(&format!("/api/v1/admin/events/{ev_pub}/venue-map"))
            .with_session(&admin_token)
            .json(&json!({
                "title": "Da Nang Convention Floor",
                "width": 1000,
                "height": 600,
                "zones": [
                    {
                        "id": "main_stage",
                        "label": "Keynote Stage",
                        "kind": "stage",
                        "x": 50,
                        "y": 40,
                        "width": 320,
                        "height": 180,
                        "capacity": 250,
                        "description": "Primary keynote auditorium",
                        "color_token": "brand"
                    },
                    {
                        "id": "checkin_desk",
                        "label": "Registration Desk",
                        "kind": "check_in",
                        "x": 420,
                        "y": 40,
                        "width": 200,
                        "height": 120,
                        "capacity": 30,
                        "description": null,
                        "color_token": "success"
                    }
                ]
            }))
            .await;
        assert_eq!(valid_map.status_code(), 200, "{}", valid_map.text());

        let public_map = request
            .get(&format!("/api/v1/events/{ev_pub}/venue-map"))
            .await;
        assert_eq!(public_map.status_code(), 200, "{}", public_map.text());
        assert_eq!(json_body(&public_map.text())["zones"].as_array().unwrap().len(), 2);

        let del_map = request
            .delete(&format!("/api/v1/admin/events/{ev_pub}/venue-map"))
            .with_session(&admin_token)
            .await;
        assert_eq!(del_map.status_code(), 204);
        assert_eq!(
            request
                .get(&format!("/api/v1/events/{ev_pub}/venue-map"))
                .await
                .status_code(),
            404
        );

        // 4. Recap (F46): blocked on published event, generated & persisted once completed
        let not_completed = request
            .post(&format!("/api/v1/events/{ev_pub}/me/recap"))
            .with_session(&u1_token)
            .await;
        assert_eq!(not_completed.status_code(), 409, "{}", not_completed.text());
        assert_eq!(json_body(&not_completed.text())["error"], "event_not_completed");

        // Register, approve, check in u1, then mark event completed.
        let reg = request
            .post(&format!("/api/v1/events/{ev_pub}/registrations"))
            .with_session(&u1_token)
            .json(&json!({ "reason": "Want my post-event recap" }))
            .await;
        let reg_pid = json_body(&reg.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(&admin_token)
            .await;
        let tkt = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .with_session(&u1_token)
            .await;
        let ticket_id = json_body(&tkt.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/events/{ev_pub}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_id }))
            .await;

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '4 hours', ends_at = now() - interval '2 hours' WHERE pid = $1::uuid",
            vec![ev_pub.clone().into()],
        )
        .await;

        let missing_recap = request
            .get(&format!("/api/v1/events/{ev_pub}/me/recap"))
            .with_session(&u1_token)
            .await;
        assert_eq!(missing_recap.status_code(), 404);

        let gen_recap = request
            .post(&format!("/api/v1/events/{ev_pub}/me/recap"))
            .with_session(&u1_token)
            .await;
        assert_eq!(gen_recap.status_code(), 200, "{}", gen_recap.text());
        let recap = json_body(&gen_recap.text());
        assert_eq!(recap["summary"]["role_summary"], "Attendee");
        assert_eq!(recap["summary"]["checked_in"], true);
        let badge_slugs: Vec<String> = recap["summary"]["badges_earned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["slug"].as_str().unwrap().to_string())
            .collect();
        assert!(badge_slugs.contains(&"first-check-in".to_string()), "{badge_slugs:?}");

        let get_recap = request
            .get(&format!("/api/v1/events/{ev_pub}/me/recap"))
            .with_session(&u1_token)
            .await;
        assert_eq!(get_recap.status_code(), 200, "{}", get_recap.text());
        assert_eq!(json_body(&get_recap.text())["id"], recap["id"]);

        // 5. Context-Aware UI Hint Dismissals
        let hints_init = request
            .get("/api/v1/me/ui-hints")
            .with_session(&u1_token)
            .await;
        assert_eq!(hints_init.status_code(), 200);
        assert_eq!(json_body(&hints_init.text())["dismissed_keys"], json!([]));

        let dismiss_ok = request
            .post("/api/v1/me/ui-hints/qa.first_visit_hint/dismiss")
            .with_session(&u1_token)
            .await;
        assert_eq!(dismiss_ok.status_code(), 200, "{}", dismiss_ok.text());
        assert_eq!(
            json_body(&dismiss_ok.text())["dismissed_keys"],
            json!(["qa.first_visit_hint"])
        );

        let dismiss_idem = request
            .post("/api/v1/me/ui-hints/qa.first_visit_hint/dismiss")
            .with_session(&u1_token)
            .await;
        assert_eq!(dismiss_idem.status_code(), 200);
        assert_eq!(
            json_body(&dismiss_idem.text())["dismissed_keys"],
            json!(["qa.first_visit_hint"])
        );

        let dismiss_bad = request
            .post("/api/v1/me/ui-hints/BAD$KEY/dismiss")
            .with_session(&u1_token)
            .await;
        assert_eq!(dismiss_bad.status_code(), 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn me_recaps_listing_orders_newest_events_and_enforces_owner_isolation() {
    request::<App, _, _>(|request, ctx| async move {
        assert_eq!(request.get("/api/v1/me/recaps").await.status_code(), 401);

        let admin = create_admin(&ctx, "recap-list-admin@example.test").await;
        let u1 = create_user(&ctx, "recap-list-u1@example.test", TEST_PASSWORD, true).await;
        let u2 = create_user(&ctx, "recap-list-u2@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let u1_token = login(&request, &u1.email, TEST_PASSWORD).await;
        let u2_token = login(&request, &u2.email, TEST_PASSWORD).await;

        let ev_older = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Older Meetup'"),
                ("starts_at", "now() + interval '1 hour'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "10"),
            ],
        )
        .await;
        let ev_newer = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Newer Meetup'"),
                ("starts_at", "now() + interval '5 hours'"),
                ("ends_at", "now() + interval '7 hours'"),
                ("capacity", "10"),
            ],
        )
        .await;

        for (ev, tok, reason) in [
            (&ev_older, &u1_token, "Looking forward to joining the older meetup."),
            (&ev_newer, &u1_token, "Looking forward to joining the newer meetup."),
            (&ev_older, &u2_token, "Excited to attend the older meetup session."),
        ] {
            let reg = request
                .post(&format!("/api/v1/events/{ev}/registrations"))
                .with_session(tok)
                .json(&json!({ "reason": reason }))
                .await;
            assert_eq!(reg.status_code(), 201);
            let reg_id = json_body(&reg.text())["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
                    .with_session(&admin_token)
                    .json(&json!({}))
                    .await
                    .status_code(),
                200
            );
        }

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '10 days', ends_at = now() - interval '10 days' + interval '2 hours' WHERE pid = $1::uuid",
            vec![ev_older.clone().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '2 days', ends_at = now() - interval '2 days' + interval '2 hours' WHERE pid = $1::uuid",
            vec![ev_newer.clone().into()],
        )
        .await;

        assert_eq!(
            request
                .post(&format!("/api/v1/events/{ev_older}/me/recap"))
                .with_session(&u1_token)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{ev_newer}/me/recap"))
                .with_session(&u1_token)
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/events/{ev_older}/me/recap"))
                .with_session(&u2_token)
                .await
                .status_code(),
            200
        );

        let u1_recaps = request
            .get("/api/v1/me/recaps")
            .with_session(&u1_token)
            .await;
        assert_eq!(u1_recaps.status_code(), 200, "{}", u1_recaps.text());
        assert_eq!(
            u1_recaps
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let u1_json = json_body(&u1_recaps.text());
        assert_eq!(u1_json["meta"]["total_items"], 2);
        assert_eq!(u1_json["data"][0]["event_id"], ev_newer);
        assert_eq!(u1_json["data"][0]["event_title"], "Newer Meetup");
        assert!(u1_json["data"][0]["event_starts_at"].is_string());
        assert_eq!(u1_json["data"][1]["event_id"], ev_older);

        // Pagination.
        let p2 = request
            .get("/api/v1/me/recaps?page=2&page_size=1")
            .with_session(&u1_token)
            .await;
        assert_eq!(p2.status_code(), 200);
        let p2_json = json_body(&p2.text());
        assert_eq!(p2_json["meta"]["total_pages"], 2);
        assert_eq!(p2_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(p2_json["data"][0]["event_id"], ev_older);

        // Bounds validation.
        assert_eq!(
            request
                .get("/api/v1/me/recaps?page_size=51")
                .with_session(&u1_token)
                .await
                .status_code(),
            400
        );
        assert_eq!(
            request
                .get("/api/v1/me/recaps?page=0")
                .with_session(&u1_token)
                .await
                .status_code(),
            400
        );

        // BL-06 owner isolation.
        let admin_recaps = request
            .get("/api/v1/me/recaps")
            .with_session(&admin_token)
            .await;
        assert_eq!(admin_recaps.status_code(), 200);
        assert_eq!(json_body(&admin_recaps.text())["meta"]["total_items"], 0);

        let u2_recaps = request
            .get("/api/v1/me/recaps")
            .with_session(&u2_token)
            .await;
        assert_eq!(u2_recaps.status_code(), 200);
        assert_eq!(json_body(&u2_recaps.text())["meta"]["total_items"], 1);
    })
    .await;
}
