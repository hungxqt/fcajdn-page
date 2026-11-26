//! Request tests for `POST /api/v1/admin/events/{event_id}/check-ins` (API-71) and
//! `GET /api/v1/admin/events/{event_id}/check-ins` (API-72) (Plan Task 3).

use event_platform::{
    app::App,
    models::{_entities::event_check_ins, event_tickets::Model as TicketModel},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, TestRequestSessionExt,
    TEST_PASSWORD,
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
            ["checked_in_at", "checked_in_by", "id", "method", "participant", "ticket_id"]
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
