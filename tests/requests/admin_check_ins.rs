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

use crate::support::{create_admin, create_user, execute, insert_event, login, row, TEST_PASSWORD};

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
            .authorization_bearer(&u1_token)
            .json(&json!({ "reason": "Checking in at the door." }))
            .await;
        let reg_pid = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .authorization_bearer(&admin_token)
            .await;

        let tkt_resp = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .authorization_bearer(&u1_token)
            .await;
        let ticket_code = json_body(&tkt_resp.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();

        // Exact HTTP assertion from Plan Task 3:
        let response = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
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
            .authorization_bearer(&admin2_token)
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
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(wrong_ev.status_code(), 404);
        let absent_tkt = request
            .post(&format!("/api/v1/admin/events/{other_event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": "FFFFFFFFFFFFFFFFFFFF" }))
            .await;
        assert_eq!(absent_tkt.status_code(), 404);
        assert_eq!(wrong_ev.text(), absent_tkt.text());
        assert_eq!(json_body(&wrong_ev.text())["error"], "ticket_not_found");

        // Unknown event UUID -> 404 `not_found`; malformed event UUID -> 400 `validation_failed` on `event_id`.
        let unk_ev = request
            .post(&format!("/api/v1/admin/events/{UNKNOWN}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(unk_ev.status_code(), 404);
        assert_eq!(json_body(&unk_ev.text())["error"], "not_found");

        let bad_uuid = request
            .post("/api/v1/admin/events/not-a-uuid/check-ins")
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(bad_uuid.status_code(), 400);
        assert_eq!(json_body(&bad_uuid.text())["error"], "validation_failed");
        assert!(json_body(&bad_uuid.text())["errors"]["event_id"].is_array());

        // Malformed ID / QR payloads -> 400 `validation_failed` with field error.
        let bad_manual = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": "NOT-HEX-CODE" }))
            .await;
        assert_eq!(bad_manual.status_code(), 400);
        assert_eq!(json_body(&bad_manual.text())["error"], "validation_failed");
        assert!(json_body(&bad_manual.text())["errors"]["ticket_id"].is_array());

        let bad_qr = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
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
                .authorization_bearer(&admin_token)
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
                .authorization_bearer(&tok)
                .json(&json!({ "reason": "Attendee for history pagination test." }))
                .await;
            let pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/v1/admin/registrations/{pid}/approve"))
                .authorization_bearer(&admin_token)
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
                    .authorization_bearer(&admin_token)
                    .json(&json!({ "method": "manual", "ticket_id": formatted }))
                    .await;
                assert_eq!(ci.status_code(), 201);
                att_codes.push("00001234ABCD5678EF90".to_string());
            } else {
                let t = json_body(
                    &request
                        .get(&format!("/api/v1/me/participations/{pid}/ticket"))
                        .authorization_bearer(&tok)
                        .await
                        .text(),
                )["ticket_id"]
                    .as_str()
                    .unwrap()
                    .to_string();
                let ci = request
                    .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                    .authorization_bearer(&admin_token)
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
            .authorization_bearer(&spk_tok)
            .json(&json!({ "topic_title": "Speaker History Item" }))
            .await;
        let sub_b = json_body(&sub_r.text());
        let sub_id = sub_b["id"].as_str().unwrap();
        let spk_part_id = sub_b["participation_id"].as_str().unwrap();
        request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;
        let spk_code = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{spk_part_id}/ticket"))
                .authorization_bearer(&spk_tok)
                .await
                .text(),
        )["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        let spk_ci = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{spk_code}") }))
            .await;
        assert_eq!(spk_ci.status_code(), 201);

        // Speaker withdraws AFTER checking in: historical attendance and role MUST remain in API-72!
        let wd = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"))
            .authorization_bearer(&spk_tok)
            .await;
        assert_eq!(wd.status_code(), 200);

        // Default GET (default page_size = 20, ordered newest first):
        let hist_resp = request
            .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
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
                .authorization_bearer(&admin_token)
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
                .authorization_bearer(&admin_token)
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
                .authorization_bearer(&admin_token)
                .await
                .text(),
        );
        let cur_tok = cur_p1["next_cursor"].as_str().expect("next_cursor present");
        let cur_p2 = json_body(
            &request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .add_query_param("page_size", "2")
                .add_query_param("cursor", cur_tok)
                .authorization_bearer(&admin_token)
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
                .authorization_bearer(&admin_token)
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
            .authorization_bearer(&u_win_tok)
            .json(&json!({ "reason": "Testing window errors over HTTP." }))
            .await;
        let win_pid = json_body(&r_win.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{win_pid}/approve"))
            .authorization_bearer(&admin_token)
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
            .authorization_bearer(&admin_token)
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
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": win_code }))
            .await;
        assert_eq!(ended_resp.status_code(), 409);
        assert_eq!(json_body(&ended_resp.text())["errors"]["reason"], "ended");
    })
    .await;
}
