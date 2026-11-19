//! Request tests for Feature 4:
//! - `API-44` (`GET /api/v1/admin/users/{id}` `attendance_summary`)
//! - `API-77` (`GET /api/v1/admin/users/{id}/attendance`)
//! - `API-36` (`GET /api/v1/admin/events/{id}/registrations` `checked_in_at`, `check_in_method`, `summary.checked_in`)
//! - `API-50..53` & `API-66/67/69` (`applicant_attendance`)
//! - Non-leakage on public & owner endpoints (`API-14..20`)

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::event_participations, event_check_ins::CheckInMethod,
        event_tickets::Model as TicketModel,
    },
    services::begin_locking_tx,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

async fn seed_tracked_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    check_in: Option<(i64, CheckInMethod, i64)>,
) -> (Uuid, TicketModel) {
    let ptype = format!("'{participation_type}'");
    let status = if participation_type == "attendee" {
        "'registered'"
    } else {
        "'approved'"
    };
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        registration_insert_sql(
            event_id,
            user_id,
            &[("participation_type", ptype.as_str()), ("status", status)],
        )
    );
    let rec = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap();
    let pid = Uuid::parse_str(&rec.try_get::<String>("", "pid").unwrap()).unwrap();
    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let ticket = TicketModel::issue_in_tx(&tx, &part).await.unwrap();
    tx.commit().await.unwrap();

    if let Some((admin_id, method, offset_mins)) = check_in {
        let ts = (Utc::now() + Duration::minutes(offset_mins)).fixed_offset();
        execute(
            ctx,
            "INSERT INTO event_check_ins (pid, event_id, ticket_id, user_id, checked_in_by, method, checked_in_at) \
             VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, $6)",
            vec![
                event_id.into(),
                ticket.id.into(),
                user_id.into(),
                admin_id.into(),
                method.as_str().into(),
                ts.into(),
            ],
        )
        .await;
    }

    (pid, ticket)
}

#[tokio::test]
#[serial]
async fn api_44_and_api_77_user_attendance_authz_filters_pagination_and_privacy() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "aua-admin@example.test").await;
        let admin_token = login(&request, "aua-admin@example.test", TEST_PASSWORD).await;
        let suspended_admin = create_admin(&ctx, "aua-susp@example.test").await;
        let susp_token = login(&request, "aua-susp@example.test", TEST_PASSWORD).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'audit' WHERE id = $1",
            vec![suspended_admin.id.into()],
        )
        .await;

        let member = create_user(&ctx, "aua-member@example.test", TEST_PASSWORD, true).await;
        let member_token = login(&request, "aua-member@example.test", TEST_PASSWORD).await;
        let other = create_user(&ctx, "aua-other@example.test", TEST_PASSWORD, true).await;

        // Event 1: completed tracked event — member checked in as attendee.
        let ev1_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '6 days'"),
                ("ends_at", "now() - interval '6 days' + interval '2 hours'"),
                ("registered_count", "1"),
            ],
        )
        .await;
        let ev1 = row(&ctx, &ev1_pid).await;
        let (p1_pid, t1) = seed_tracked_participation(
            &ctx,
            ev1.id,
            member.id,
            "attendee",
            Some((admin.id, CheckInMethod::Qr, -8_600)),
        )
        .await;

        // Event 2: completed tracked event — other checked in, member did NOT -> no_show!
        let ev2_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '4 days'"),
                ("ends_at", "now() - interval '4 days' + interval '2 hours'"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let ev2 = row(&ctx, &ev2_pid).await;
        let _ = seed_tracked_participation(
            &ctx,
            ev2.id,
            other.id,
            "attendee",
            Some((admin.id, CheckInMethod::Manual, -5_700)),
        )
        .await;
        let (p2_pid, t2) =
            seed_tracked_participation(&ctx, ev2.id, member.id, "attendee", None).await;

        // Event 3: completed tracked event — member checked in as speaker!
        let ev3_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '2 days'"),
                ("ends_at", "now() - interval '2 days' + interval '2 hours'"),
            ],
        )
        .await;
        let ev3 = row(&ctx, &ev3_pid).await;
        let (p3_pid, t3) = seed_tracked_participation(
            &ctx,
            ev3.id,
            member.id,
            "speaker",
            Some((admin.id, CheckInMethod::Manual, -2_800)),
        )
        .await;

        // API-44 (`GET /api/v1/admin/users/{id}`) includes `attendance_summary`.
        let detail_resp = request
            .get(&format!("/api/v1/admin/users/{}", member.pid))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(detail_resp.status_code(), 200, "{}", detail_resp.text());
        let detail = json_body(&detail_resp.text());
        assert_eq!(detail["attendance_summary"]["checked_in_attendee_count"], 1);
        assert_eq!(detail["attendance_summary"]["checked_in_speaker_count"], 1);
        assert_eq!(
            detail["attendance_summary"]["tracked_completed_registered_count"],
            2
        );
        assert_eq!(detail["attendance_summary"]["no_show_count"], 1);
        assert!(detail["attendance_summary"]["last_checked_in_at"]
            .as_str()
            .unwrap()
            .ends_with('Z'));

        // API-77 authz & 404 checks.
        let att_url = format!("/api/v1/admin/users/{}/attendance", member.pid);
        assert_eq!(request.get(&att_url).await.status_code(), 401);
        assert_eq!(
            request
                .get(&att_url)
                .authorization_bearer(&member_token)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&att_url)
                .authorization_bearer(&susp_token)
                .await
                .status_code(),
            403
        );
        for bad_id in [UNKNOWN, "not-a-uuid"] {
            assert_eq!(
                request
                    .get(&format!("/api/v1/admin/users/{bad_id}/attendance"))
                    .authorization_bearer(&admin_token)
                    .await
                    .status_code(),
                404
            );
        }

        // Invalid `outcome` -> 400 validation_failed.
        let bad_out = request
            .get(&att_url)
            .add_query_param("outcome", "invalid")
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(bad_out.status_code(), 400, "{}", bad_out.text());
        let bad_body = json_body(&bad_out.text());
        assert_eq!(bad_body["error"], "validation_failed");
        assert_eq!(bad_body["errors"]["outcome"][0]["code"], "invalid_outcome");

        // `outcome=all` (default, page_size=20, Cache-Control: no-store): newest first `[p3, p2, p1]`.
        let all_resp = request
            .get(&att_url)
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(all_resp.status_code(), 200, "{}", all_resp.text());
        assert_eq!(cache_control(&all_resp).as_deref(), Some("no-store"));
        let all_raw = all_resp.text();
        let all_body = json_body(&all_raw);
        assert_eq!(all_body["meta"]["page"], 1);
        assert_eq!(all_body["meta"]["page_size"], 20);
        assert_eq!(all_body["meta"]["total_items"], 3);
        let pids: Vec<String> = all_body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["participation_id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            pids,
            vec![p3_pid.to_string(), p2_pid.to_string(), p1_pid.to_string()]
        );

        // Zero leakage of ticket codes or numeric IDs.
        for code in [&t1.ticket_code, &t2.ticket_code, &t3.ticket_code] {
            assert!(
                !all_raw.contains(code.as_str()),
                "leaked ticket_code {code}"
            );
        }
        assert!(!all_raw.contains("\"ticket_id\""));
        assert!(!all_raw.contains("\"ticket_code\""));
        assert!(!all_raw.contains("\"user_id\""));

        // `outcome=checked_in` -> `[p3, p1]`.
        let ci_resp = request
            .get(&att_url)
            .add_query_param("outcome", "checked_in")
            .authorization_bearer(&admin_token)
            .await;
        let ci_body = json_body(&ci_resp.text());
        assert_eq!(ci_body["meta"]["total_items"], 2);
        assert_eq!(ci_body["data"][0]["outcome"], "checked_in");
        assert_eq!(ci_body["data"][0]["participation_id"], p3_pid.to_string());
        assert_eq!(ci_body["data"][1]["participation_id"], p1_pid.to_string());

        // `outcome=no_show` -> `[p2]`.
        let ns_resp = request
            .get(&att_url)
            .add_query_param("outcome", "no_show")
            .authorization_bearer(&admin_token)
            .await;
        let ns_body = json_body(&ns_resp.text());
        assert_eq!(ns_body["meta"]["total_items"], 1);
        assert_eq!(ns_body["data"][0]["participation_id"], p2_pid.to_string());
        assert_eq!(ns_body["data"][0]["outcome"], "no_show");
        assert!(ns_body["data"][0]["checked_in_at"].is_null());
        assert!(ns_body["data"][0]["check_in_method"].is_null());

        // Deterministic pagination (`page=2&page_size=2` -> `[p1]`).
        let p2_resp = request
            .get(&att_url)
            .add_query_param("page", "2")
            .add_query_param("page_size", "2")
            .authorization_bearer(&admin_token)
            .await;
        let p2_body = json_body(&p2_resp.text());
        assert_eq!(p2_body["meta"]["page"], 2);
        assert_eq!(p2_body["meta"]["page_size"], 2);
        assert_eq!(p2_body["meta"]["total_pages"], 2);
        assert_eq!(p2_body["data"].as_array().unwrap().len(), 1);
        assert_eq!(p2_body["data"][0]["participation_id"], p1_pid.to_string());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api_36_50_to_53_and_66_expose_attendance_only_to_admins() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ar-admin@example.test").await;
        let admin_token = login(&request, "ar-admin@example.test", TEST_PASSWORD).await;
        let applicant = create_user(&ctx, "ar-app@example.test", TEST_PASSWORD, true).await;
        let app_token = login(&request, "ar-app@example.test", TEST_PASSWORD).await;
        let seat_holder = create_user(&ctx, "ar-seat@example.test", TEST_PASSWORD, true).await;
        let seat_token = login(&request, "ar-seat@example.test", TEST_PASSWORD).await;

        // Past tracked completed event where `applicant` was a no-show and `seat_holder` checked in.
        let past_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '5 days'"),
                ("ends_at", "now() - interval '5 days' + interval '2 hours'"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let past_ev = row(&ctx, &past_pid).await;
        let _ = seed_tracked_participation(
            &ctx,
            past_ev.id,
            seat_holder.id,
            "attendee",
            Some((admin.id, CheckInMethod::Qr, -7_100)),
        )
        .await;
        let _ = seed_tracked_participation(&ctx, past_ev.id, applicant.id, "attendee", None).await;

        // API-36 on `past_pid`: seat_holder shows `checked_in_at` + `qr`, applicant shows null, `summary.checked_in == 1`.
        let roster_resp = request
            .get(&format!("/api/v1/admin/events/{past_pid}/registrations"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(roster_resp.status_code(), 200, "{}", roster_resp.text());
        let roster = json_body(&roster_resp.text());
        assert_eq!(roster["summary"]["checked_in"], 1);
        assert_eq!(roster["summary"]["registered"], 2);
        let items = roster["data"].as_array().unwrap();
        let seat_item = items
            .iter()
            .find(|i| i["attendee"]["id"] == seat_holder.pid.to_string())
            .expect("seat_holder item");
        assert!(seat_item["checked_in_at"].is_string());
        assert_eq!(seat_item["check_in_method"], "qr");
        let app_item = items
            .iter()
            .find(|i| i["attendee"]["id"] == applicant.pid.to_string())
            .expect("applicant item");
        assert!(app_item["checked_in_at"].is_null());
        assert!(app_item["check_in_method"].is_null());

        // Upcoming capacity-1 event: seat_holder takes the 1 seat -> applicant joins waitlist -> promoted -> approved.
        let next_pid = insert_event(&ctx, admin.id, "published", &[("capacity", "2")]).await;
        let reg_resp = request
            .post(&format!("/api/v1/events/{next_pid}/registrations"))
            .authorization_bearer(&app_token)
            .json(&json!({ "reason": "Keen to attend!" }))
            .await;
        assert_eq!(reg_resp.status_code(), 201);
        let reg_id = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // API-52 (queue) & API-53 (detail) & API-50 (approve) carry `applicant_attendance`.
        let expected_att = json!({
            "checked_in_count": 0,
            "tracked_completed_registered_count": 1,
            "no_show_count": 1,
        });
        let q_resp = request
            .get("/api/v1/admin/registrations")
            .add_query_param("event_id", &next_pid)
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            json_body(&q_resp.text())["data"][0]["applicant_attendance"],
            expected_att
        );

        let d_resp = request
            .get(&format!("/api/v1/admin/registrations/{reg_id}"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            json_body(&d_resp.text())["applicant_attendance"],
            expected_att
        );

        let ap_resp = request
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            json_body(&ap_resp.text())["applicant_attendance"],
            expected_att
        );

        // Waitlist event (`API-66`): capacity 1 occupied by seat_holder, applicant waitlisted.
        let wl_event_pid = insert_event(&ctx, admin.id, "published", &[("capacity", "1")]).await;
        let s_reg = json_body(
            &request
                .post(&format!("/api/v1/events/{wl_event_pid}/registrations"))
                .authorization_bearer(&seat_token)
                .json(&json!({ "reason": "Seat 1 holder application" }))
                .await
                .text(),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{s_reg}/approve"))
            .authorization_bearer(&admin_token)
            .await;
        let wl_resp = request
            .post(&format!("/api/v1/events/{wl_event_pid}/waitlist"))
            .authorization_bearer(&app_token)
            .json(&json!({ "reason": "Waitlist me please!" }))
            .await;
        assert_eq!(wl_resp.status_code(), 201);

        let wl_list = request
            .get("/api/v1/admin/waitlist")
            .add_query_param("event_id", &wl_event_pid)
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            json_body(&wl_list.text())["data"][0]["applicant_attendance"],
            expected_att
        );

        // Public & owner endpoints (`API-14`, `API-15`, `API-18`, `API-19`) never expose attendance summary fields.
        for pub_resp in [
            request.get("/api/v1/events").await,
            request.get(&format!("/api/v1/events/{next_pid}")).await,
            request
                .get("/api/v1/me/registrations")
                .authorization_bearer(&app_token)
                .await,
            request
                .get(&format!("/api/v1/me/registrations/{reg_id}"))
                .authorization_bearer(&app_token)
                .await,
        ] {
            let txt = pub_resp.text();
            for forbidden_key in [
                "\"attendance_summary\"",
                "\"applicant_attendance\"",
                "\"no_show_count\"",
                "\"checked_in_at\"",
            ] {
                assert!(
                    !txt.contains(forbidden_key),
                    "leaked {forbidden_key} in {txt}"
                );
            }
        }
    })
    .await;
}
