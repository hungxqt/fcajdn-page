//! Integration tests for P4-F05 Organizer Analytics bug fixes & domain metrics:
//! - Unbounded `lifetime_first_participation` cohort classification (`seen_ever` regression fix)
//! - Exclusion of `draft` and `cancelled` events from eligible metrics
//! - Configurable reporting timezone (`Asia/Ho_Chi_Minh`) & `monthly`/`quarterly`/`yearly` rollups
//! - `all_time=true`, cross-domain speakers/volunteers/resources/topic bank/reconfirmation, and CSV formula safety

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, event_insert_sql, execute, login, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn insert_custom_event(
    ctx: &loco_rs::app::AppContext,
    created_by: i64,
    series_id: Option<i64>,
    status: &str,
    starts_sql: &str,
    ends_sql: &str,
) -> (i64, String) {
    let series_lit = series_id.map_or_else(|| "NULL".to_string(), |id| id.to_string());
    let status_sql = format!("'{status}'");
    let mut cols = vec![
        ("status", status_sql.as_str()),
        ("series_id", series_lit.as_str()),
        ("topic_tags", "ARRAY['rust','analytics']::text[]"),
        ("starts_at", starts_sql),
        ("ends_at", ends_sql),
        ("capacity", "50"),
    ];
    if status == "published" || status == "completed" {
        cols.push(("published_at", "now()"));
    }
    if status == "completed" {
        cols.push(("completed_at", "now()"));
    }
    if status == "cancelled" {
        cols.extend([
            ("published_at", "now()"),
            ("cancelled_at", "now()"),
            ("cancellation_reason", "'Cancelled in test'"),
        ]);
    }
    let sql = format!(
        "{} RETURNING id, pid::text AS pid",
        event_insert_sql(created_by, &cols)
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

async fn register_approve_and_optional_checkin(
    request: &loco_rs::TestServer,
    admin_token: &TestSession,
    member_token: &TestSession,
    event_pid: &str,
    check_in: bool,
) -> String {
    let r = request
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(member_token)
        .json(&json!({ "reason": "Analytics verification" }))
        .await;
    assert_eq!(r.status_code(), 201, "{}", r.text());
    let reg_pid = json_body(&r.text())["id"].as_str().unwrap().to_string();

    let ap = request
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(admin_token)
        .await;
    assert_eq!(ap.status_code(), 200, "{}", ap.text());

    if check_in {
        let tkt = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .with_session(member_token)
            .await;
        let ticket_id = json_body(&tkt.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        let ci = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_id }))
            .await;
        assert_eq!(ci.status_code(), 201, "{}", ci.text());
    }

    reg_pid
}

#[tokio::test]
#[serial]
async fn cohort_lifetime_regression_draft_exclusion_and_timezone_rollups() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "p4f05-admin@example.test").await;
        let admin_token = login(&request, "p4f05-admin@example.test", TEST_PASSWORD).await;

        let _u1 = create_user(&ctx, "p4f05-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "p4f05-u1@example.test", TEST_PASSWORD).await;
        let _u2 = create_user(&ctx, "p4f05-u2@example.test", TEST_PASSWORD, true).await;
        let u2_token = login(&request, "p4f05-u2@example.test", TEST_PASSWORD).await;

        let series_resp = request
            .post("/api/v1/admin/series")
            .with_session(&admin_token)
            .json(&json!({
                "slug": "p4f05-cohort-series",
                "title": "=cmd|'/C p4f05' Series"
            }))
            .await;
        assert_eq!(series_resp.status_code(), 201, "{}", series_resp.text());
        let series_pid = json_body(&series_resp.text())["id"].as_str().unwrap().to_string();
        let series_row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM event_series WHERE pid = $1::uuid",
                vec![uuid::Uuid::parse_str(&series_pid).unwrap().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        let series_id: i64 = series_row.try_get("", "id").unwrap();

        // 1. Pre-window historical event (14 months ago) — outside a 6-month window.
        let (_ev_old_id, ev_old_pid) = insert_custom_event(
            &ctx,
            admin.id,
            Some(series_id),
            "published",
            "now() + interval '20 minutes'",
            "now() + interval '140 minutes'",
        )
        .await;
        register_approve_and_optional_checkin(&request, &admin_token, &u1_token, &ev_old_pid, true)
            .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
             starts_at = now() - interval '14 months', \
             ends_at = now() - interval '14 months' + interval '2 hours' \
             WHERE pid = $1::uuid",
            vec![ev_old_pid.clone().into()],
        )
        .await;

        // 2. Current-window completed event (1 month ago) with u1 (returning) and u2 (new).
        let (ev_curr_id, ev_curr_pid) = insert_custom_event(
            &ctx,
            admin.id,
            Some(series_id),
            "published",
            "now() + interval '30 minutes'",
            "now() + interval '150 minutes'",
        )
        .await;
        register_approve_and_optional_checkin(&request, &admin_token, &u1_token, &ev_curr_pid, true)
            .await;
        register_approve_and_optional_checkin(
            &request,
            &admin_token,
            &u2_token,
            &ev_curr_pid,
            false,
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
             starts_at = now() - interval '1 month', \
             ends_at = now() - interval '1 month' + interval '2 hours' \
             WHERE pid = $1::uuid",
            vec![ev_curr_pid.clone().into()],
        )
        .await;

        // 3. Draft & Cancelled events that MUST be excluded from KPI activity denominators.
        let (_ev_draft_id, _ev_draft_pid) = insert_custom_event(
            &ctx,
            admin.id,
            Some(series_id),
            "draft",
            "now() - interval '10 days'",
            "now() - interval '10 days' + interval '2 hours'",
        )
        .await;
        let (_ev_canc_id, _ev_canc_pid) = insert_custom_event(
            &ctx,
            admin.id,
            Some(series_id),
            "cancelled",
            "now() - interval '5 days'",
            "now() - interval '5 days' + interval '2 hours'",
        )
        .await;

        // 4. Add Wave 1 volunteer role + completed shift, topic bank, and curated resource.
        // Re-open window briefly on published event so role creation and volunteer application pass lifecycle/window checks:
        execute(
            &ctx,
            "UPDATE events SET status = 'published', starts_at = now() + interval '10 minutes', ends_at = now() + interval '130 minutes' WHERE id = $1",
            vec![ev_curr_id.into()],
        )
        .await;
        let vol_role = request
            .post(&format!("/api/v1/admin/events/{ev_curr_pid}/volunteer-roles"))
            .with_session(&admin_token)
            .json(&json!({
                "title": "Check-in Lead",
                "description": "Manage check-in kiosk",
                "capacity": 2,
                "display_order": 1
            }))
            .await;
        assert_eq!(vol_role.status_code(), 201, "{}", vol_role.text());
        let role_id = json_body(&vol_role.text())["id"].as_str().unwrap().to_string();

        let vol_apply = request
            .post(&format!("/api/v1/events/{ev_curr_pid}/volunteer-applications"))
            .with_session(&u2_token)
            .json(&json!({ "role_id": role_id, "motivation": "Happy to help" }))
            .await;
        assert_eq!(vol_apply.status_code(), 201, "{}", vol_apply.text());
        let assign_id = json_body(&vol_apply.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!(
                "/api/v1/admin/events/{ev_curr_pid}/volunteer-assignments/{assign_id}/review"
            ))
            .with_session(&admin_token)
            .json(&json!({ "decision": "approve" }))
            .await
            .assert_status_ok();
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
             starts_at = now() - interval '1 month', \
             ends_at = now() - interval '1 month' + interval '2 hours' \
             WHERE id = $1",
            vec![ev_curr_id.into()],
        )
        .await;
        request
            .post(&format!(
                "/api/v1/admin/events/{ev_curr_pid}/volunteer-assignments/{assign_id}/complete"
            ))
            .with_session(&admin_token)
            .json(&json!({ "outcome": "completed" }))
            .await
            .assert_status_ok();

        // Topic request + vote
        let topic_resp = request
            .post("/api/v1/topic-bank")
            .with_session(&u1_token)
            .json(&json!({
                "title": "Zero-Copy Rust Analytics",
                "tags": ["rust", "analytics"]
            }))
            .await;
        assert_eq!(topic_resp.status_code(), 201, "{}", topic_resp.text());

        // Curated resource
        let res_resp = request
            .post("/api/v1/admin/resources")
            .with_session(&admin_token)
            .json(&json!({
                "title": "Impact Runbook",
                "resource_kind": "guide",
                "url": "https://example.test/impact-guide",
                "series_id": series_pid,
                "tags": ["rust"]
            }))
            .await;
        assert_eq!(res_resp.status_code(), 201, "{}", res_resp.text());

        // A) Query 6-month window: u1 MUST be classified as returning_attendees (lifetime fix!)
        let resp_6m = request
            .get(&format!(
                "/api/v1/admin/analytics/overview?months=6&granularity=monthly&series_id={series_pid}"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(resp_6m.status_code(), 200, "{}", resp_6m.text());
        let ov_6m = json_body(&resp_6m.text());

        assert_eq!(ov_6m["timezone"], "Asia/Ho_Chi_Minh");
        assert_eq!(ov_6m["granularity"], "monthly");
        assert_eq!(ov_6m["all_time"], false);
        assert_eq!(ov_6m["kpis"]["total_events"], 1, "draft+cancelled+prewindow excluded");
        assert_eq!(ov_6m["kpis"]["draft_events"], 1);
        assert_eq!(ov_6m["kpis"]["cancelled_events"], 1);
        assert_eq!(ov_6m["kpis"]["unique_participants"], 2);
        assert_eq!(ov_6m["kpis"]["window_repeat_rate_pct"], 0.0);
        assert_eq!(ov_6m["kpis"]["lifetime_return_rate_pct"], 50.0);
        assert_eq!(ov_6m["kpis"]["tracked_events_count"], 1);
        assert_eq!(ov_6m["kpis"]["tracked_conversion_rate_pct"], 50.0);
        assert_eq!(ov_6m["kpis"]["no_show_rate_pct"], 50.0);
        assert_eq!(ov_6m["ops_friction"]["no_show_count"], 1);

        let cohorts_6m = ov_6m["cohorts"].as_array().unwrap();
        assert_eq!(cohorts_6m.len(), 1);
        assert_eq!(cohorts_6m[0]["unique_attendees"], 2);
        assert_eq!(
            cohorts_6m[0]["returning_attendees"], 1,
            "u1 attended ev_old 14m ago so MUST be returning in 6m window"
        );
        assert_eq!(cohorts_6m[0]["new_attendees"], 1, "only u2 is truly new");

        // Volunteer hours & topic/resource counts populated
        assert_eq!(ov_6m["volunteers"]["completed_assignments"], 1);
        assert_eq!(ov_6m["volunteers"]["volunteer_hours"], 2.0);
        assert_eq!(ov_6m["resources"]["published_curated_resources"], 1);
        assert_eq!(ov_6m["topics"]["total_requests"], 1);

        // B) Query all_time=true: includes BOTH ev_old and ev_curr
        let resp_all = request
            .get(&format!(
                "/api/v1/admin/analytics/overview?all_time=true&granularity=quarterly&series_id={series_pid}"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(resp_all.status_code(), 200, "{}", resp_all.text());
        let ov_all = json_body(&resp_all.text());
        assert_eq!(ov_all["all_time"], true);
        assert_eq!(ov_all["granularity"], "quarterly");
        assert_eq!(ov_all["kpis"]["total_events"], 2);
        let q_period = ov_all["cohorts"][0]["period_key"].as_str().unwrap();
        assert!(q_period.contains("-Q"), "expected quarterly period_key, got {q_period}");

        // C) Verify reporting_timezone Asia/Ho_Chi_Minh UTC+7 boundary rolls 2026-01-31T18:30Z into 2026-02 / 2026-Q1
        execute(
            &ctx,
            "UPDATE events SET starts_at = '2026-01-31T18:30:00Z', ends_at = '2026-01-31T20:30:00Z' WHERE id = $1",
            vec![ev_curr_id.into()],
        )
        .await;
        let resp_tz = request
            .get(&format!(
                "/api/v1/admin/analytics/overview?all_time=true&granularity=monthly&series_id={series_pid}"
            ))
            .with_session(&admin_token)
            .await;
        let ov_tz = json_body(&resp_tz.text());
        let periods: Vec<&str> = ov_tz["cohorts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["period_key"].as_str().unwrap())
            .collect();
        assert!(
            periods.contains(&"2026-02"),
            "expected Asia/Ho_Chi_Minh UTC+7 boundary to land 18:30Z Jan 31 into 2026-02, got {periods:?}"
        );

        // D) Formula-safe CSV export check with all_time + quarterly
        let csv_resp = request
            .get("/api/v1/admin/analytics/overview.csv?all_time=true&granularity=quarterly")
            .with_session(&admin_token)
            .await;
        assert_eq!(csv_resp.status_code(), 200);
        let csv_text = csv_resp.text();
        assert!(csv_text.starts_with('\u{FEFF}'));
        assert!(csv_text.contains("'=cmd|"));

        // E) Invalid granularity returns 400 validation error
        let bad_gran = request
            .get("/api/v1/admin/analytics/overview?granularity=hourly")
            .with_session(&admin_token)
            .await;
        assert_eq!(bad_gran.status_code(), 400);
    })
    .await;
}
