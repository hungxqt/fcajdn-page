//! Request tests for `POST /api/v1/admin/events/{event_id}/check-ins` (API-71) and
//! `GET /api/v1/admin/events/{event_id}/check-ins` (API-72) (Plan Task 3).

use event_platform::{
    app::App,
    models::{
        _entities::{admin_audit_logs, event_check_ins, event_participations},
        event_tickets::Model as TicketModel,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TEST_PASSWORD,
};

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn sorted_keys(v: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

#[tokio::test]
#[serial]
async fn admin_check_in_post_contract_idempotency_and_validation() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "aci-admin@example.test").await;
        let admin_token = login(&request, "aci-admin@example.test", TEST_PASSWORD).await;
        let _admin2 = create_admin(&ctx, "aci-admin2@example.test").await;
        let admin2_token = login(&request, "aci-admin2@example.test", TEST_PASSWORD).await;
        let _u1 = create_user(&ctx, "aci-u1@example.test", TEST_PASSWORD, true).await;
        let u1_token = login(&request, "aci-u1@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "20"),
            ],
        )
        .await;
        let other_event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "20"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        let reg_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&u1_token)
            .json(&json!({ "reason": "Checking in at the door." }))
            .await;
        let reg_pid = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(&admin_token)
            .await;

        let tkt_resp = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .with_session(&u1_token)
            .await;
        let ticket_code = json_body(&tkt_resp.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();

        // Exact HTTP assertion from Plan Task 3:
        let response = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&serde_json::json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(response.status_code(), 201, "{}", response.text());
        assert_eq!(cache_control(&response).as_deref(), Some("no-store"));
        let body: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
        assert_eq!(body["result"], "checked_in");
        assert_eq!(
            sorted_keys(&body),
            ["check_in", "participant", "result", "ticket_id"]
        );
        assert_eq!(sorted_keys(&body["participant"]), ["name", "type"]);
        assert_eq!(
            sorted_keys(&body["check_in"]),
            ["checked_in_at", "checked_in_by", "id", "method"]
        );
        assert_eq!(sorted_keys(&body["check_in"]["checked_in_by"]), ["id", "name"]);
        assert_eq!(body["ticket_id"], ticket_code);
        assert_eq!(body["participant"]["type"], "attendee");
        assert_eq!(body["check_in"]["method"], "manual");
        assert_eq!(body["check_in"]["checked_in_by"]["id"], admin.pid.to_string());

        // Repeat with QR method and second admin -> 200 `already_checked_in`, original receipt preserved, 1 DB row!
        let dup_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin2_token)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{ticket_code}") }))
            .await;
        assert_eq!(dup_resp.status_code(), 200, "{}", dup_resp.text());
        assert_eq!(cache_control(&dup_resp).as_deref(), Some("no-store"));
        let dup_body = json_body(&dup_resp.text());
        assert_eq!(dup_body["result"], "already_checked_in");
        assert_eq!(dup_body["check_in"]["id"], body["check_in"]["id"]);
        assert_eq!(
            dup_body["check_in"]["checked_in_at"],
            body["check_in"]["checked_in_at"]
        );
        assert_eq!(dup_body["check_in"]["method"], "manual");
        assert_eq!(
            dup_body["check_in"]["checked_in_by"]["id"],
            admin.pid.to_string()
        );
        assert_eq!(
            event_check_ins::Entity::find()
                .filter(event_check_ins::Column::EventId.eq(ev.id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            1
        );

        // Wrong-event ticket and unknown ticket return identical `404 ticket_not_found`.
        let wrong_ev = request
            .post(&format!("/api/v1/admin/events/{other_event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(wrong_ev.status_code(), 404);
        let absent_tkt = request
            .post(&format!("/api/v1/admin/events/{other_event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": "FFFFFFFFFFFFFFFFFFFF" }))
            .await;
        assert_eq!(absent_tkt.status_code(), 404);
        assert_eq!(wrong_ev.text(), absent_tkt.text());
        assert_eq!(json_body(&wrong_ev.text())["error"], "ticket_not_found");

        // Unknown event UUID -> 404 `not_found`; malformed event UUID -> 400 `validation_failed` on `event_id`.
        let unk_ev = request
            .post(&format!("/api/v1/admin/events/{UNKNOWN}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(unk_ev.status_code(), 404);
        assert_eq!(json_body(&unk_ev.text())["error"], "not_found");

        let bad_uuid = request
            .post("/api/v1/admin/events/not-a-uuid/check-ins")
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(bad_uuid.status_code(), 400);
        assert_eq!(json_body(&bad_uuid.text())["error"], "validation_failed");
        assert!(json_body(&bad_uuid.text())["errors"]["event_id"].is_array());

        // Malformed ID / QR payloads -> 400 `validation_failed` with field error.
        let bad_manual = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": "NOT-HEX-CODE" }))
            .await;
        assert_eq!(bad_manual.status_code(), 400);
        assert_eq!(json_body(&bad_manual.text())["error"], "validation_failed");
        assert!(json_body(&bad_manual.text())["errors"]["ticket_id"].is_array());

        let bad_qr = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": "EH2:7A2F9C10BD63E08452AC" }))
            .await;
        assert_eq!(bad_qr.status_code(), 400);
        assert_eq!(json_body(&bad_qr.text())["error"], "validation_failed");
        assert!(json_body(&bad_qr.text())["errors"]["qr_payload"].is_array());

        // Discriminated enum (`deny_unknown_fields`): mixed keys, unknown keys, unknown method, empty body -> 400 `invalid_request`.
        for mixed in [
            json!({ "method": "manual", "ticket_id": ticket_code, "qr_payload": format!("EH1:{ticket_code}") }),
            json!({ "method": "manual", "ticket_id": ticket_code, "extra": true }),
            json!({ "method": "nfc", "ticket_id": ticket_code }),
            json!({}),
        ] {
            let rej = request
                .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&mixed)
                .await;
            assert_eq!(rej.status_code(), 400, "{mixed}: {}", rej.text());
            assert_eq!(json_body(&rej.text())["error"], "invalid_request");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_check_in_history_pagination_filtering_summary_and_unavailable_reasons() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "hist-admin@example.test").await;
        let admin_token = login(&request, "hist-admin@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "30"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        // Check in 2 attendees (with leading-zero ticket on one!) and 1 speaker.
        let mut att_codes = Vec::new();
        for i in 0..2 {
            let _u = create_user(
                &ctx,
                &format!("hist-att-{i}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            let tok = login(
                &request,
                &format!("hist-att-{i}@example.test"),
                TEST_PASSWORD,
            )
            .await;
            let r = request
                .post(&format!("/api/v1/events/{event_pid}/registrations"))
                .with_session(&tok)
                .json(&json!({ "reason": "Attendee for history pagination test." }))
                .await;
            let pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/v1/admin/registrations/{pid}/approve"))
                .with_session(&admin_token)
                .await;
            if i == 0 {
                // Force leading zeroes on first ticket to test manual formatted input!
                let part = event_platform::models::_entities::event_participations::Entity::find()
                    .filter(
                        event_platform::models::_entities::event_participations::Column::Pid
                            .eq(uuid::Uuid::parse_str(&pid).unwrap()),
                    )
                    .one(&ctx.db)
                    .await
                    .unwrap()
                    .unwrap();
                execute(
                    &ctx,
                    "UPDATE event_tickets SET ticket_code = '00001234ABCD5678EF90' WHERE participation_id = $1",
                    vec![part.id.into()],
                )
                .await;
                let formatted = " 0000-1234-abcd-5678-ef90 ";
                let ci = request
                    .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                    .with_session(&admin_token)
                    .json(&json!({ "method": "manual", "ticket_id": formatted }))
                    .await;
                assert_eq!(ci.status_code(), 201);
                att_codes.push("00001234ABCD5678EF90".to_string());
            } else {
                let t = json_body(
                    &request
                        .get(&format!("/api/v1/me/participations/{pid}/ticket"))
                        .with_session(&tok)
                        .await
                        .text(),
                )["ticket_id"]
                    .as_str()
                    .unwrap()
                    .to_string();
                let ci = request
                    .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                    .with_session(&admin_token)
                    .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{t}") }))
                    .await;
                assert_eq!(ci.status_code(), 201);
                att_codes.push(t);
            }
        }

        let _spk = create_user(&ctx, "hist-spk@example.test", TEST_PASSWORD, true).await;
        let spk_tok = login(&request, "hist-spk@example.test", TEST_PASSWORD).await;
        let sub_r = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&spk_tok)
            .json(&json!({ "topic_title": "Speaker History Item" }))
            .await;
        let sub_b = json_body(&sub_r.text());
        let sub_id = sub_b["id"].as_str().unwrap();
        let spk_part_id = sub_b["participation_id"].as_str().unwrap();
        request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"))
            .with_session(&admin_token)
            .await;
        let spk_code = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{spk_part_id}/ticket"))
                .with_session(&spk_tok)
                .await
                .text(),
        )["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        let spk_ci = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{spk_code}") }))
            .await;
        assert_eq!(spk_ci.status_code(), 201);

        // A checked-in speaker cannot withdraw (BUG-03); attendance and role remain in API-72.
        let wd = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"))
            .with_session(&spk_tok)
            .await;
        assert_eq!(wd.status_code(), 409);
        assert_eq!(
            json_body(&wd.text())["error"],
            "attendee_already_checked_in"
        );

        // Default GET (default page_size = 20, ordered newest first):
        let hist_resp = request
            .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .await;
        assert_eq!(hist_resp.status_code(), 200, "{}", hist_resp.text());
        assert_eq!(cache_control(&hist_resp).as_deref(), Some("no-store"));
        let hist = json_body(&hist_resp.text());
        assert_eq!(sorted_keys(&hist), ["data", "meta", "summary"]);
        assert_eq!(hist["meta"]["page"], 1);
        assert_eq!(hist["meta"]["page_size"], 20);
        assert_eq!(hist["meta"]["total_items"], 3);
        assert_eq!(
            hist["summary"],
            json!({
                "checked_in_total": 3,
                "checked_in_attendees": 2,
                "checked_in_speakers": 1
            })
        );
        let items = hist["data"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(
            sorted_keys(&items[0]),
            ["checked_in_at", "checked_in_by", "id", "method", "participant", "synced_at", "ticket_id"]
        );
        assert!(!hist_resp.text().contains("@example.test"), "no email in history");
        // Newest first (`checked_in_at DESC, id DESC`): speaker was checked in 3rd -> index 0!
        assert_eq!(items[0]["ticket_id"], spk_code);
        assert_eq!(items[0]["participant"]["type"], "speaker");
        assert_eq!(items[2]["ticket_id"], att_codes[0]);

        // Pagination (`page_size=2&page=2`) AND `type=speaker` filter keep global `summary` intact!
        let page2 = json_body(
            &request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param("page", "2")
                .add_query_param("page_size", "2")
                .with_session(&admin_token)
                .await
                .text(),
        );
        assert_eq!(page2["data"].as_array().unwrap().len(), 1);
        assert_eq!(page2["meta"]["total_items"], 3);
        assert_eq!(page2["meta"]["total_pages"], 2);
        assert_eq!(page2["summary"]["checked_in_total"], 3);

        let only_spk = json_body(
            &request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param("type", "speaker")
                .with_session(&admin_token)
                .await
                .text(),
        );
        assert_eq!(only_spk["data"].as_array().unwrap().len(), 1);
        assert_eq!(only_spk["meta"]["total_items"], 1);
        assert_eq!(
            only_spk["summary"],
            json!({
                "checked_in_total": 3,
                "checked_in_attendees": 2,
                "checked_in_speakers": 1
            })
        );

        // Keyset cursor pagination on API-72 preserves whole-event summary and omits next_cursor at end.
        let cur_p1 = json_body(
            &request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param("page_size", "2")
                .with_session(&admin_token)
                .await
                .text(),
        );
        let cur_tok = cur_p1["next_cursor"].as_str().expect("next_cursor present");
        let cur_p2 = json_body(
            &request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param("page_size", "2")
                .add_query_param("cursor", cur_tok)
                .with_session(&admin_token)
                .await
                .text(),
        );
        assert_eq!(cur_p2["data"].as_array().unwrap().len(), 1);
        assert_eq!(cur_p2["meta"], json!({ "page_size": 2, "has_more": false }));
        assert!(cur_p2.get("next_cursor").is_none());
        assert_eq!(cur_p2["summary"]["checked_in_total"], 3);

        // Invalid `type` and `page_size=101` -> 400 `validation_failed`.
        for (k, v, field) in [("type", "vip", "type"), ("page_size", "101", "page_size")] {
            let bad_q = request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param(k, v)
                .with_session(&admin_token)
                .await;
            assert_eq!(bad_q.status_code(), 400);
            assert_eq!(json_body(&bad_q.text())["error"], "validation_failed");
            assert!(json_body(&bad_q.text())["errors"][field].is_array());
        }

        // Verify `409 check_in_unavailable` `errors.reason` values on HTTP (`not_open`, `ended`, `cancelled`).
        let _u_win = create_user(&ctx, "hist-win@example.test", TEST_PASSWORD, true).await;
        let u_win_tok = login(&request, "hist-win@example.test", TEST_PASSWORD).await;
        let r_win = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&u_win_tok)
            .json(&json!({ "reason": "Testing window errors over HTTP." }))
            .await;
        let win_pid = json_body(&r_win.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{win_pid}/approve"))
            .with_session(&admin_token)
            .await;
        let win_part = event_platform::models::_entities::event_participations::Entity::find()
            .filter(
                event_platform::models::_entities::event_participations::Column::Pid
                    .eq(uuid::Uuid::parse_str(&win_pid).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let win_code = TicketModel::find_by_participation_id(&ctx.db, win_part.id)
            .await
            .unwrap()
            .unwrap()
            .ticket_code;

        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '5 hours', ends_at = now() + interval '7 hours' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let early_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": win_code }))
            .await;
        assert_eq!(early_resp.status_code(), 409);
        assert_eq!(json_body(&early_resp.text())["error"], "check_in_unavailable");
        assert_eq!(json_body(&early_resp.text())["errors"]["reason"], "not_open");

        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '4 hours', ends_at = now() - interval '1 minute' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let ended_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": win_code }))
            .await;
        assert_eq!(ended_resp.status_code(), 409);
        assert_eq!(json_body(&ended_resp.text())["errors"]["reason"], "ended");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api134_check_in_pack_hashes_credentials_enforces_staff_scope_and_window() {
    use chrono::{Duration, Utc};

    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "pack-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let gate_staff = create_user(&ctx, "pack-staff@example.test", TEST_PASSWORD, true).await;
        let gate_token = login(&request, &gate_staff.email, TEST_PASSWORD).await;
        let outsider = create_user(&ctx, "pack-outsider@example.test", TEST_PASSWORD, true).await;
        let outsider_token = login(&request, &outsider.email, TEST_PASSWORD).await;
        let att1 = create_user(&ctx, "pack-att1@example.test", TEST_PASSWORD, true).await;
        let att1_token = login(&request, &att1.email, TEST_PASSWORD).await;
        let att2 = create_user(&ctx, "pack-att2@example.test", TEST_PASSWORD, true).await;
        let att2_token = login(&request, &att2.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = row(&ctx, &ev_pid).await;
        let now = Utc::now();
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now + Duration::hours(3)).into(),
                (now + Duration::hours(6)).into(),
                ev.id.into(),
            ],
        )
        .await;

        // Register & approve 2 attendees; suspend att2 to ensure suspended users stay out of pack.
        for tok in [&att1_token, &att2_token] {
            let r = request
                .post(&format!("/api/v1/events/{ev_pid}/registrations"))
                .with_session(tok)
                .json(&json!({ "reason": "Offline pack verification participant." }))
                .await;
            assert_eq!(r.status_code(), 201, "{}", r.text());
            let reg_pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                    .with_session(&admin_token)
                    .await
                    .status_code(),
                200
            );
        }
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test_suspended' WHERE id = $1",
            vec![att2.id.into()],
        )
        .await;

        // Assign `gate_staff` as `check_in_staff`.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "email": gate_staff.email, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        let att1_part = event_platform::models::_entities::event_participations::Entity::find()
            .filter(
                event_platform::models::_entities::event_participations::Column::EventId.eq(ev.id),
            )
            .filter(
                event_platform::models::_entities::event_participations::Column::UserId.eq(att1.id),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let code1 = TicketModel::find_by_participation_id(&ctx.db, att1_part.id)
            .await
            .unwrap()
            .unwrap()
            .ticket_code;

        // Outsider receives 403; assigned `check_in_staff` downloads pack even before `starts_at - 2h`.
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/check-in-pack"))
                .with_session(&outsider_token)
                .await
                .status_code(),
            403
        );

        let pack_resp = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/check-in-pack"))
            .with_session(&gate_token)
            .await;
        assert_eq!(pack_resp.status_code(), 200, "{}", pack_resp.text());
        assert_eq!(
            pack_resp
                .header(axum::http::header::CACHE_CONTROL)
                .to_str()
                .unwrap(),
            "no-store"
        );
        let raw_pack = pack_resp.text();
        assert!(
            !raw_pack.contains(&code1),
            "plaintext ticket leaked: {raw_pack}"
        );
        assert!(
            !raw_pack.contains("pack-att1@example.test"),
            "email leaked: {raw_pack}"
        );
        let body = json_body(&raw_pack);
        assert_eq!(body["entries"].as_array().unwrap().len(), 1);
        assert_eq!(
            body["entries"][0]["ticket_code_hash"],
            event_platform::models::event_tickets::hash_ticket_code(&code1)
        );
        assert!(body["entries"][0]["checked_in_at"].is_null());

        // Past `ends_at` -> `409 check_in_window_closed`.
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now - Duration::hours(4)).into(),
                (now - Duration::minutes(5)).into(),
                ev.id.into(),
            ],
        )
        .await;
        let closed = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/check-in-pack"))
            .with_session(&admin_token)
            .await;
        assert_eq!(closed.status_code(), 409, "{}", closed.text());
        assert_eq!(json_body(&closed.text())["error"], "check_in_window_closed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api135_sync_handles_mixed_outcomes_self_guard_post_end_grace_and_clamping() {
    use chrono::{Duration, SecondsFormat, Utc};
    use uuid::Uuid;

    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "sync-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let staff = create_user(&ctx, "sync-staff@example.test", TEST_PASSWORD, true).await;
        let staff_token = login(&request, &staff.email, TEST_PASSWORD).await;
        let att_ok = create_user(&ctx, "sync-ok@example.test", TEST_PASSWORD, true).await;
        let att_ok_tok = login(&request, &att_ok.email, TEST_PASSWORD).await;
        let att_prior = create_user(&ctx, "sync-prior@example.test", TEST_PASSWORD, true).await;
        let att_prior_tok = login(&request, &att_prior.email, TEST_PASSWORD).await;
        let att_susp = create_user(&ctx, "sync-susp@example.test", TEST_PASSWORD, true).await;
        let att_susp_tok = login(&request, &att_susp.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = row(&ctx, &ev_pid).await;

        // Register staff too (tests Finding 23 `cannot_check_in_own_ticket` inside sync batch).
        let mut reg_codes = std::collections::HashMap::new();
        for (uid, tok) in [
            (staff.id, &staff_token),
            (att_ok.id, &att_ok_tok),
            (att_prior.id, &att_prior_tok),
            (att_susp.id, &att_susp_tok),
        ] {
            let r = request
                .post(&format!("/api/v1/events/{ev_pid}/registrations"))
                .with_session(tok)
                .json(&json!({ "reason": "Offline sync test attendee application." }))
                .await;
            assert_eq!(r.status_code(), 201, "{}", r.text());
            let reg_pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                    .with_session(&admin_token)
                    .await
                    .status_code(),
                200
            );
            let part = event_platform::models::_entities::event_participations::Entity::find()
                .filter(
                    event_platform::models::_entities::event_participations::Column::Pid
                        .eq(Uuid::parse_str(&reg_pid).unwrap()),
                )
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap();
            let code = TicketModel::find_by_participation_id(&ctx.db, part.id)
                .await
                .unwrap()
                .unwrap()
                .ticket_code;
            reg_codes.insert(uid, code);
        }

        // Open event window and admit `att_prior` live; suspend `att_susp`; assign `staff`.
        let now = Utc::now();
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now - Duration::hours(1)).into(),
                (now + Duration::hours(3)).into(),
                ev.id.into(),
            ],
        )
        .await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": reg_codes[&att_prior.id] }))
                .await
                .status_code(),
            201
        );
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test_suspended' WHERE id = $1",
            vec![att_susp.id.into()],
        )
        .await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "email": staff.email, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        let valid_ts = (now - Duration::minutes(10)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let duplicate_later_ts =
            (now - Duration::minutes(2)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let future_ts = (now + Duration::minutes(20)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let too_early_ts = (now - Duration::hours(5)).to_rfc3339_opts(SecondsFormat::Secs, true);

        let resp = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins/sync"))
            .with_session(&staff_token)
            .json(&json!({
                "entries": [
                    { "ticket_id": reg_codes[&att_ok.id], "method": "qr", "scanned_at": duplicate_later_ts },
                    { "ticket_id": format!("EH1:{}", reg_codes[&att_ok.id]), "method": "qr", "scanned_at": valid_ts },
                    { "ticket_id": reg_codes[&att_prior.id], "method": "manual", "scanned_at": future_ts },
                    { "ticket_id": reg_codes[&staff.id], "method": "manual", "scanned_at": valid_ts },
                    { "ticket_id": reg_codes[&att_susp.id], "method": "manual", "scanned_at": valid_ts },
                    { "ticket_id": "FFFFFFFFFFFFFFFFFFFF", "method": "manual", "scanned_at": too_early_ts }
                ]
            }))
            .await;
        assert_eq!(resp.status_code(), 200, "{}", resp.text());
        let body = json_body(&resp.text());
        assert_eq!(body["checked_in_count"], 1);
        assert_eq!(body["already_checked_in_count"], 2);
        assert_eq!(body["conflict_count"], 3);
        let results = body["results"].as_array().unwrap();
        // Original index 1 (earlier timestamp `-10m`) won the admission, index 0 (`-2m`) got `already_checked_in`.
        assert_eq!(results[0]["outcome"], "already_checked_in");
        assert_eq!(results[1]["outcome"], "checked_in");
        assert_eq!(results[1]["receipt"]["check_in"]["checked_in_at"], valid_ts);
        assert_eq!(results[2]["outcome"], "already_checked_in");
        assert_eq!(results[3]["outcome"], "conflict");
        assert_eq!(results[3]["reason"], "cannot_check_in_own_ticket");
        assert_eq!(results[4]["outcome"], "conflict");
        assert_eq!(results[4]["reason"], "participant_suspended");
        assert_eq!(results[5]["outcome"], "conflict");
        assert_eq!(results[5]["reason"], "not_open");

        // Post-end 24h sync grace even after status transitioned to `completed`!
        let att_grace = create_user(&ctx, "sync-grace@example.test", TEST_PASSWORD, true).await;
        let att_grace_tok = login(&request, &att_grace.email, TEST_PASSWORD).await;
        // Temporarily move window forward to enroll `att_grace`, then close window to -2h and complete event.
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2, status = 'published' WHERE id = $3",
            vec![
                (now + Duration::hours(1)).into(),
                (now + Duration::hours(4)).into(),
                ev.id.into(),
            ],
        )
        .await;
        let r_grace = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&att_grace_tok)
            .json(&json!({ "reason": "Post-end grace sync attendee." }))
            .await;
        assert_eq!(r_grace.status_code(), 201, "{}", r_grace.text());
        let grace_pid = json_body(&r_grace.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{grace_pid}/approve"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );
        let grace_part = event_platform::models::_entities::event_participations::Entity::find()
            .filter(
                event_platform::models::_entities::event_participations::Column::Pid
                    .eq(Uuid::parse_str(&grace_pid).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let grace_code = TicketModel::find_by_participation_id(&ctx.db, grace_part.id)
            .await
            .unwrap()
            .unwrap()
            .ticket_code;

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', starts_at = $1, ends_at = $2, completed_at = $3 WHERE id = $4",
            vec![
                (now - Duration::hours(6)).into(),
                (now - Duration::hours(2)).into(),
                (now - Duration::hours(2)).into(),
                ev.id.into(),
            ],
        )
        .await;
        let in_window_scan = (now - Duration::hours(3)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let grace_sync = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins/sync"))
            .with_session(&staff_token)
            .json(&json!({
                "entries": [{ "ticket_id": grace_code, "method": "manual", "scanned_at": in_window_scan }]
            }))
            .await;
        assert_eq!(grace_sync.status_code(), 200, "{}", grace_sync.text());
        assert_eq!(json_body(&grace_sync.text())["checked_in_count"], 1);

        // Past 24h sync grace (`ends_at = now - 25h`) -> `409 check_in_window_closed`.
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now - Duration::hours(29)).into(),
                (now - Duration::hours(25)).into(),
                ev.id.into(),
            ],
        )
        .await;
        let expired_sync = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins/sync"))
            .with_session(&staff_token)
            .json(&json!({
                "entries": [{ "ticket_id": grace_code, "method": "manual", "scanned_at": in_window_scan }]
            }))
            .await;
        assert_eq!(expired_sync.status_code(), 409, "{}", expired_sync.text());
        assert_eq!(json_body(&expired_sync.text())["error"], "check_in_window_closed");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn admin_check_in_guest_search_scopes_and_admits() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "search-admin@example.test").await;
        let staff = create_user(&ctx, "search-staff@example.test", TEST_PASSWORD, true).await;
        let attendee = create_user(&ctx, "search_guest@example.test", TEST_PASSWORD, true).await;
        let pending = create_user(&ctx, "search-pending@example.test", TEST_PASSWORD, true).await;
        let invalidated = create_user(&ctx, "search-invalidated@example.test", TEST_PASSWORD, true).await;
        let invalidated_token = login(&request, &invalidated.email, TEST_PASSWORD).await;
        let revoked = create_user(&ctx, "search-revoked@example.test", TEST_PASSWORD, true).await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let staff_token = login(&request, &staff.email, TEST_PASSWORD).await;
        let attendee_token = login(&request, &attendee.email, TEST_PASSWORD).await;
        let event_id = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "20"),
            ],
        ).await;
        let other_event_id = insert_event(&ctx, admin.id, "published", &[]).await;
        let event = row(&ctx, &event_id).await;
        let base = format!("/api/v1/admin/events/{event_id}/check-in");
        let search = format!("{base}/guests");

        assert_eq!(request.get(&format!("{search}?q=guest")).await.status_code(), 401);
        assert_eq!(request.get(&format!("{search}?q=guest")).with_session(&staff_token).await.status_code(), 403);
        assert_eq!(request.post(&format!("{base}/participations/{UNKNOWN}")).with_csrf_origin().await.status_code(), 401);
        assert_eq!(request.post(&format!("{base}/participations/{UNKNOWN}")).with_session(&staff_token).await.status_code(), 403);
        let assignment = request.post(&format!("/api/v1/admin/events/{event_id}/staff"))
            .with_session(&admin_token)
            .json(&json!({ "email": staff.email, "staff_role": "check_in_staff" }))
            .await;
        assert_eq!(assignment.status_code(), 201, "{}", assignment.text());

        execute(&ctx, "UPDATE users SET name = $1 WHERE id = $2",
            vec![r"Đặng 100%_\Khách".into(), attendee.id.into()]).await;
        for (user, name) in [(&pending, "Dang 100XXKhach"), (&revoked, "Đặng Revoked")] {
            execute(&ctx, "UPDATE users SET name = $1 WHERE id = $2", vec![name.into(), user.id.into()]).await;
        }

        let mut participations = Vec::new();
        for token in [&attendee_token, &login(&request, &pending.email, TEST_PASSWORD).await,
                      &login(&request, &revoked.email, TEST_PASSWORD).await, &staff_token, &invalidated_token] {
            let registration = request.post(&format!("/api/v1/events/{event_id}/registrations"))
                .with_session(token).json(&json!({ "reason": "Guest lookup at the check-in desk." })).await;
            assert_eq!(registration.status_code(), 201, "{}", registration.text());
            participations.push(json_body(&registration.text())["id"].as_str().unwrap().to_owned());
        }
        let [attendee_id, pending_id, revoked_id, staff_id, invalidated_id] = participations.as_slice() else { unreachable!() };
        for pid in [attendee_id, revoked_id, staff_id, invalidated_id] {
            let approval = request.post(&format!("/api/v1/admin/registrations/{pid}/approve")).with_session(&admin_token).await;
            assert_eq!(approval.status_code(), 200, "{}", approval.text());
        }
        let revocation = request.post(&format!("/api/v1/admin/registrations/{revoked_id}/revoke"))
            .with_session(&admin_token).json(&json!({ "review_note": "Registration revoked before the event." })).await;
        assert_eq!(revocation.status_code(), 200, "{}", revocation.text());

        let response = request.get(&format!("{search}?q=dang")).with_session(&admin_token).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(cache_control(&response).as_deref(), Some("no-store"));
        let body = json_body(&response.text());
        let guests = body["data"].as_array().unwrap();
        let find = |id: &str| guests.iter().find(|guest| guest["id"] == id).unwrap();
        assert_eq!(guests.len(), 3);
        assert_eq!(find(attendee_id)["email"], attendee.email);
        assert_eq!(find(attendee_id)["user_id"], attendee.pid.to_string());
        assert_eq!(find(attendee_id)["type"], "attendee");
        assert_eq!(find(attendee_id)["status"], "registered");
        assert_eq!(find(attendee_id)["eligible"], true);
        assert_eq!(find(pending_id)["status"], "pending");
        assert_eq!(find(pending_id)["eligible"], false);
        assert_eq!(find(revoked_id)["status"], "revoked");
        assert_eq!(find(revoked_id)["eligible"], false);
        assert!(find(attendee_id).get("ticket_id").is_none());

        let staff_name_match = request.get(&format!("{search}?q=dang")).with_session(&staff_token).await;
        assert_eq!(staff_name_match.status_code(), 200, "{}", staff_name_match.text());
        let staff_body = json_body(&staff_name_match.text());
        let staff_guests = staff_body["data"].as_array().unwrap();
        assert_eq!(staff_guests.len(), 3);
        assert!(staff_guests.iter().all(|guest| guest.get("user_id").is_none()));

        for q in ["guest%40example", "search_guest", "example.test"] {
            let staff_match = request.get(&format!("{search}?q={q}")).with_session(&staff_token).await;
            assert_eq!(staff_match.status_code(), 200, "{}", staff_match.text());
            assert_eq!(json_body(&staff_match.text())["data"], json!([]), "{q}");
            let admin_match = request.get(&format!("{search}?q={q}")).with_session(&admin_token).await;
            assert_eq!(admin_match.status_code(), 200, "{}", admin_match.text());
            assert!(json_body(&admin_match.text())["data"].as_array().unwrap().iter()
                .any(|guest| guest["id"] == attendee_id.as_str()), "{q}");
        }

        for q in ["100%25", "%25_", "_%5C", "SEARCH_GUEST%40EXAMPLE.TEST"] {
            let response = request.get(&format!("{search}?q={q}")).with_session(&staff_token).await;
            assert_eq!(response.status_code(), 200, "{}", response.text());
            let body = json_body(&response.text());
            let matches = body["data"].as_array().unwrap();
            assert_eq!(matches.len(), 1, "{q}: {body}");
            assert_eq!(matches[0]["id"], attendee_id.as_str());
            assert_eq!(matches[0]["email"], "s***@example.test");
        }
        assert_eq!(request.get(&format!("{search}?q=d")).with_session(&admin_token).await.status_code(), 400);
        assert_eq!(request.get(&format!("/api/v1/admin/events/{other_event_id}/check-in/guests?q=dang")).with_session(&staff_token).await.status_code(), 403);
        assert_eq!(request.post(&format!("/api/v1/admin/events/{other_event_id}/check-in/participations/{attendee_id}")).with_session(&admin_token).await.status_code(), 404);

        let own = request.get(&format!("{search}?q=search-staff%40example.test")).with_session(&staff_token).await;
        assert_eq!(json_body(&own.text())["data"][0]["eligible"], false);
        let own_attempt = request.post(&format!("{base}/participations/{staff_id}")).with_session(&staff_token).await;
        assert_eq!(json_body(&own_attempt.text())["error"], "cannot_check_in_own_ticket");

        execute(&ctx,
            "UPDATE event_tickets SET status = 'invalidated', invalidated_at = now()
             WHERE participation_id = (SELECT id FROM event_participations WHERE pid = $1)",
            vec![uuid::Uuid::parse_str(invalidated_id).unwrap().into()]).await;
        let invalid = request.get(&format!("{search}?q=search-invalidated%40example.test"))
            .with_session(&staff_token).await;
        assert_eq!(invalid.status_code(), 200, "{}", invalid.text());
        let invalid_guest = &json_body(&invalid.text())["data"][0];
        assert_eq!(invalid_guest["id"], invalidated_id.as_str());
        assert_eq!(invalid_guest["status"], "registered");
        assert_eq!(invalid_guest["eligible"], false);

        for pid in [pending_id, revoked_id, invalidated_id] {
            let rejected = request.post(&format!("{base}/participations/{pid}")).with_session(&admin_token).await;
            assert_eq!(rejected.status_code(), 409, "{}", rejected.text());
            assert_eq!(json_body(&rejected.text())["error"], "participation_ineligible");
        }

        let admit = format!("{base}/participations/{attendee_id}");
        execute(&ctx, "UPDATE events SET starts_at = now() + interval '3 hours', ends_at = now() + interval '4 hours' WHERE id = $1",
            vec![event.id.into()]).await;
        let early = request.get(&format!("{search}?q=search_guest")).with_session(&admin_token).await;
        assert_eq!(json_body(&early.text())["data"][0]["eligible"], false);
        let closed = request.post(&admit).with_session(&admin_token).await;
        assert_eq!(closed.status_code(), 409, "{}", closed.text());
        assert_eq!(json_body(&closed.text())["errors"]["reason"], "not_open");

        execute(&ctx, "UPDATE events SET starts_at = now() + interval '30 minutes', ends_at = now() + interval '150 minutes' WHERE id = $1",
            vec![event.id.into()]).await;
        let approved = request.post(&admit).with_session(&staff_token).await;
        assert_eq!(approved.status_code(), 201, "{}", approved.text());
        assert_eq!(cache_control(&approved).as_deref(), Some("no-store"));
        let first = json_body(&approved.text());
        assert_eq!(first["result"], "checked_in");
        assert_eq!(first["check_in"]["method"], "manual_search");
        assert_eq!(first["check_in"]["checked_in_by"]["id"], staff.pid.to_string());
        let repeated = request.post(&admit).with_session(&admin_token).await;
        assert_eq!(repeated.status_code(), 200, "{}", repeated.text());
        assert_eq!(json_body(&repeated.text())["result"], "already_checked_in");
        assert_eq!(json_body(&repeated.text())["check_in"], first["check_in"]);
        let duplicate_ticket = request.post(&format!("/api/v1/admin/events/{event_id}/check-ins"))
            .with_session(&admin_token).json(&json!({ "method": "manual", "ticket_id": first["ticket_id"] })).await;
        assert_eq!(duplicate_ticket.status_code(), 200, "{}", duplicate_ticket.text());
        assert_eq!(json_body(&duplicate_ticket.text())["check_in"], first["check_in"]);
        let response = request.get(&format!("{search}?q=search_guest%40example.test")).with_session(&staff_token).await;
        let body = json_body(&response.text());
        assert_eq!(body["data"][0]["checked_in_at"], first["check_in"]["checked_in_at"]);
        assert_eq!(body["data"][0]["eligible"], false);

        let audit = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::Action.eq("check_in.recorded"))
            .all(&ctx.db).await.unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].actor_user_id, staff.id);
        assert_eq!(audit[0].target_pid.to_string(), event_id);
        assert_eq!(audit[0].metadata, json!({
            "check_in_id": first["check_in"]["id"],
            "participation_id": attendee_id,
            "method": "manual_search",
        }));

        let history_path = format!("/api/v1/admin/events/{event_id}/check-ins");
        let staff_history = request.get(&history_path).with_session(&staff_token).await;
        assert_eq!(staff_history.status_code(), 200, "{}", staff_history.text());
        let staff_history_body = json_body(&staff_history.text());
        let staff_participant = &staff_history_body["data"][0]["participant"];
        assert_eq!(staff_participant["name"], r"Đặng 100%_\Khách");
        assert_eq!(sorted_keys(staff_participant), ["name", "type"]);

        let admin_history = request.get(&history_path).with_session(&admin_token).await;
        assert_eq!(admin_history.status_code(), 200, "{}", admin_history.text());
        let admin_history_body = json_body(&admin_history.text());
        let admin_participant = &admin_history_body["data"][0]["participant"];
        assert_eq!(admin_participant["user_id"], attendee.pid.to_string());
        assert_eq!(sorted_keys(admin_participant), ["name", "type", "user_id"]);
        assert!(first["participant"].get("user_id").is_none());

        // Rehearse the code-only rollback conversion and verify history and duplicate scans.
        execute(&ctx, "UPDATE event_check_ins SET method = 'manual' WHERE method = 'manual_search'", vec![]).await;
        let history = request.get(&format!("/api/v1/admin/events/{event_id}/check-ins"))
            .with_session(&admin_token).await;
        assert_eq!(history.status_code(), 200, "{}", history.text());
        assert_eq!(json_body(&history.text())["data"][0]["id"], first["check_in"]["id"]);
        assert_eq!(json_body(&history.text())["data"][0]["method"], "manual");
        let duplicate_scan = request.post(&format!("/api/v1/admin/events/{event_id}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{}", first["ticket_id"].as_str().unwrap()) })).await;
        assert_eq!(duplicate_scan.status_code(), 200, "{}", duplicate_scan.text());
        assert_eq!(json_body(&duplicate_scan.text())["check_in"]["id"], first["check_in"]["id"]);
        assert_eq!(json_body(&duplicate_scan.text())["check_in"]["method"], "manual");
    }).await;
}

#[tokio::test]
#[serial]
async fn admin_check_in_guest_search_admits_speaker_and_is_idempotent_across_desks() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "guest-race-admin@example.test").await;
        let qr_admin = create_admin(&ctx, "guest-race-qr@example.test").await;
        let speaker =
            create_user(&ctx, "guest-race-speaker@example.test", TEST_PASSWORD, true).await;
        let attendee = create_user(
            &ctx,
            "guest-race-attendee@example.test",
            TEST_PASSWORD,
            true,
        )
        .await;
        let search_desk = login(&request, &admin.email, TEST_PASSWORD).await;
        let qr_desk = login(&request, &qr_admin.email, TEST_PASSWORD).await;
        let speaker_token = login(&request, &speaker.email, TEST_PASSWORD).await;
        let attendee_token = login(&request, &attendee.email, TEST_PASSWORD).await;
        let event_id = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
            ],
        )
        .await;
        let base = format!("/api/v1/admin/events/{event_id}");

        let submission = request
            .post(&format!("/api/v1/events/{event_id}/speaker-submissions"))
            .with_session(&speaker_token)
            .json(&json!({ "topic_title": "Speaker guest check-in" }))
            .await;
        assert_eq!(submission.status_code(), 201, "{}", submission.text());
        let submission = json_body(&submission.text());
        let sub_id = submission["id"].as_str().unwrap();
        let speaker_pid = submission["participation_id"].as_str().unwrap();
        let approved = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/approve"
            ))
            .with_session(&search_desk)
            .await;
        assert_eq!(approved.status_code(), 200, "{}", approved.text());
        let speakers = request
            .get(&format!("{base}/check-in/guests"))
            .add_query_param("q", &speaker.email)
            .with_session(&search_desk)
            .await;
        assert_eq!(speakers.status_code(), 200, "{}", speakers.text());
        let body = json_body(&speakers.text());
        assert_eq!(body["data"][0]["id"], speaker_pid);
        assert_eq!(body["data"][0]["type"], "speaker");
        assert_eq!(body["data"][0]["eligible"], true);

        let speaker_admission = request
            .post(&format!("{base}/check-in/participations/{speaker_pid}"))
            .with_session(&search_desk)
            .await;
        assert_eq!(
            speaker_admission.status_code(),
            201,
            "{}",
            speaker_admission.text()
        );
        let receipt = json_body(&speaker_admission.text());
        assert_eq!(receipt["participant"]["type"], "speaker");
        assert_eq!(receipt["check_in"]["method"], "manual_search");

        let registration = request
            .post(&format!("/api/v1/events/{event_id}/registrations"))
            .with_session(&attendee_token)
            .json(&json!({ "reason": "Check in from two separate desks." }))
            .await;
        assert_eq!(registration.status_code(), 201, "{}", registration.text());
        let registration = json_body(&registration.text());
        let attendee_pid = registration["id"].as_str().unwrap();
        let approved = request
            .post(&format!(
                "/api/v1/admin/registrations/{attendee_pid}/approve"
            ))
            .with_session(&search_desk)
            .await;
        assert_eq!(approved.status_code(), 200, "{}", approved.text());
        let ticket = request
            .get(&format!("/api/v1/me/participations/{attendee_pid}/ticket"))
            .with_session(&attendee_token)
            .await;
        assert_eq!(ticket.status_code(), 200, "{}", ticket.text());
        let ticket = json_body(&ticket.text());
        let ticket_code = ticket["ticket_id"].as_str().unwrap();
        let search_path = format!("{base}/check-in/participations/{attendee_pid}");
        let scan_path = format!("{base}/check-ins");
        let (searched, scanned) = tokio::join!(
            async { request.post(&search_path).with_session(&search_desk).await },
            async {
                request
                    .post(&scan_path)
                    .with_session(&qr_desk)
                    .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{ticket_code}") }))
                    .await
            },
        );
        let mut statuses = [
            searched.status_code().as_u16(),
            scanned.status_code().as_u16(),
        ];
        statuses.sort_unstable();
        assert_eq!(
            statuses,
            [200, 201],
            "search: {}; QR: {}",
            searched.text(),
            scanned.text()
        );
        let search_won = searched.status_code() == 201;
        let searched = json_body(&searched.text());
        let scanned = json_body(&scanned.text());
        assert_eq!(searched["check_in"], scanned["check_in"]);
        assert_eq!(
            searched["result"],
            if search_won {
                "checked_in"
            } else {
                "already_checked_in"
            }
        );
        assert_eq!(
            scanned["result"],
            if search_won {
                "already_checked_in"
            } else {
                "checked_in"
            }
        );
        assert_eq!(
            searched["check_in"]["method"],
            if search_won { "manual_search" } else { "qr" }
        );
        assert_eq!(
            searched["check_in"]["checked_in_by"]["id"],
            if search_won {
                admin.pid.to_string()
            } else {
                qr_admin.pid.to_string()
            }
        );

        let part = event_participations::Entity::find()
            .filter(
                event_participations::Column::Pid.eq(uuid::Uuid::parse_str(attendee_pid).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let attendance = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(part.event_id))
            .filter(event_check_ins::Column::UserId.eq(attendee.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(attendance.len(), 1);
        assert_eq!(attendance[0].pid.to_string(), searched["check_in"]["id"]);
        let audit_rows = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::Action.eq("check_in.recorded"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(
            audit_rows
                .iter()
                .filter(|audit| audit.metadata["participation_id"] == attendee_pid)
                .count(),
            usize::from(search_won)
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn check_in_progress_counts_confirmed_roles_and_enforces_event_scope() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "progress-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let gate = create_user(&ctx, "progress-gate@example.test", TEST_PASSWORD, true).await;
        let gate_token = login(&request, &gate.email, TEST_PASSWORD).await;
        let outsider = create_user(&ctx, "progress-outsider@example.test", TEST_PASSWORD, true).await;
        let outsider_token = login(&request, &outsider.email, TEST_PASSWORD).await;
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("capacity", "120"), ("registered_count", "99"), ("approved_speaker_count", "9")],
        )
        .await;
        let event = row(&ctx, &event_pid).await;
        let other_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        for (pid, email, role) in [
            (&event_pid, &gate.email, "check_in_staff"),
            (&other_pid, &outsider.email, "co_organizer"),
        ] {
            let assigned = request
                .post(&format!("/api/v1/admin/events/{pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "email": email, "staff_role": role }))
                .await;
            assert_eq!(assigned.status_code(), 201, "{}", assigned.text());
        }

        for (index, (role, status, checked_in)) in [
            ("attendee", "registered", true),
            ("attendee", "registered", false),
            ("attendee", "pending", false),
            ("speaker", "approved", false),
            ("speaker", "pending", false),
            ("co_speaker", "approved", true),
            ("co_speaker", "revoked", true),
        ]
        .into_iter()
        .enumerate()
        {
            let user = create_user(
                &ctx,
                &format!("progress-participant-{index}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            let sql = registration_insert_sql(
                event.id,
                user.id,
                &[
                    ("participation_type", &format!("'{role}'")),
                    ("status", &format!("'{status}'")),
                ],
            );
            execute(&ctx, &sql, vec![]).await;
            if checked_in {
                execute(
                    &ctx,
                    r"WITH ticket AS (
                        INSERT INTO event_tickets (pid, participation_id, ticket_code)
                        SELECT gen_random_uuid(), id, lpad(upper(to_hex(id)), 20, '0')
                        FROM event_participations WHERE event_id = $1 AND user_id = $2
                        RETURNING id
                    )
                    INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, method)
                    SELECT gen_random_uuid(), id, $1, $2, $3, 'manual' FROM ticket",
                    vec![event.id.into(), user.id.into(), admin.id.into()],
                )
                .await;
            }
        }

        let url = format!("/api/v1/admin/events/{event_pid}/check-ins/progress");
        assert_eq!(request.get(&url).await.status_code(), 401);
        assert_eq!(
            request.get(&url).with_session(&outsider_token).await.status_code(),
            403
        );
        for token in [&admin_token, &gate_token] {
            let response = request.get(&url).with_session(token).await;
            assert_eq!(response.status_code(), 200, "{}", response.text());
            assert_eq!(cache_control(&response).as_deref(), Some("no-store"));
            assert_eq!(
                json_body(&response.text()),
                json!({
                    "checked_in_attendees": 1,
                    "confirmed_attendees": 2,
                    "checked_in_speakers": 1,
                    "approved_speakers": 2,
                })
            );
        }
        let draft_url = format!("/api/v1/admin/events/{draft_pid}/check-ins/progress");
        assert_eq!(request.get(&draft_url).with_session(&gate_token).await.status_code(), 404);
        let draft = request.get(&draft_url).with_session(&admin_token).await;
        assert_eq!(draft.status_code(), 200, "{}", draft.text());
        assert_eq!(
            json_body(&draft.text()),
            json!({
                "checked_in_attendees": 0, "confirmed_attendees": 0,
                "checked_in_speakers": 0, "approved_speakers": 0,
            })
        );
    })
    .await;
}

/// Sync time of offline check-ins (ADR-multi-account 3.10.5, R8; PLAN D6): the sync endpoint
/// stores the batch's server time in `synced_at` (never before `checked_in_at`), online
/// admissions leave it NULL, and the history exposes it.
#[tokio::test]
#[serial]
async fn synced_at_is_set_by_offline_sync_and_null_for_online_admissions() {
    use chrono::{DateTime, Duration, SecondsFormat, Utc};
    use uuid::Uuid;

    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "synced-at-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = row(&ctx, &ev_pid).await;

        let mut codes = Vec::new();
        for email in [
            "synced-at-online@example.test",
            "synced-at-offline@example.test",
        ] {
            let user = create_user(&ctx, email, TEST_PASSWORD, true).await;
            let tok = login(&request, &user.email, TEST_PASSWORD).await;
            let r = request
                .post(&format!("/api/v1/events/{ev_pid}/registrations"))
                .with_session(&tok)
                .json(&json!({ "reason": "Synced-at test attendee application." }))
                .await;
            assert_eq!(r.status_code(), 201, "{}", r.text());
            let reg_pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                    .with_session(&admin_token)
                    .await
                    .status_code(),
                200
            );
            let part = event_participations::Entity::find()
                .filter(event_participations::Column::Pid.eq(Uuid::parse_str(&reg_pid).unwrap()))
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap();
            codes.push(
                TicketModel::find_by_participation_id(&ctx.db, part.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .ticket_code,
            );
        }

        let now = Utc::now();
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now - Duration::hours(1)).into(),
                (now + Duration::hours(3)).into(),
                ev.id.into(),
            ],
        )
        .await;

        let online = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": codes[0] }))
            .await;
        assert_eq!(online.status_code(), 201, "{}", online.text());

        let scanned_at = (now - Duration::minutes(20)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let before_sync = Utc::now();
        let sync = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins/sync"))
            .with_session(&admin_token)
            .json(&json!({
                "entries": [{ "ticket_id": codes[1], "method": "qr", "scanned_at": scanned_at }]
            }))
            .await;
        let after_sync = Utc::now();
        assert_eq!(sync.status_code(), 200, "{}", sync.text());
        assert_eq!(json_body(&sync.text())["checked_in_count"], 1);

        let rows = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(ev.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        let offline_row = rows.iter().find(|r| r.method == "qr").expect("offline row");
        let online_row = rows
            .iter()
            .find(|r| r.method == "manual")
            .expect("online row");
        assert_eq!(
            online_row.synced_at, None,
            "online admissions leave synced_at NULL"
        );
        let synced_at = offline_row.synced_at.expect("sync sets synced_at");
        assert!(synced_at >= offline_row.checked_in_at);
        assert!(
            synced_at.to_utc() >= before_sync - Duration::seconds(1)
                && synced_at.to_utc() <= after_sync + Duration::seconds(1),
            "synced_at is the batch's server time: {synced_at}"
        );
        assert_eq!(
            offline_row
                .checked_in_at
                .to_rfc3339_opts(SecondsFormat::Secs, true),
            scanned_at,
            "checked_in_at keeps the scan time"
        );

        let hist = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
            .with_session(&admin_token)
            .await;
        assert_eq!(hist.status_code(), 200, "{}", hist.text());
        let body = json_body(&hist.text());
        let items = body["data"].as_array().unwrap();
        let offline_item = items
            .iter()
            .find(|i| i["ticket_id"] == codes[1].as_str())
            .expect("offline item");
        let online_item = items
            .iter()
            .find(|i| i["ticket_id"] == codes[0].as_str())
            .expect("online item");
        assert!(online_item["synced_at"].is_null());
        let shown = DateTime::parse_from_rfc3339(offline_item["synced_at"].as_str().unwrap())
            .expect("RFC 3339 synced_at");
        assert_eq!(shown.timestamp(), synced_at.timestamp());
    })
    .await;
}
