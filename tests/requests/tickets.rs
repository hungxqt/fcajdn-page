//! Request tests for `GET /api/v1/me/participations/{participation_id}/ticket` (API-70) and
//! `SpeakerSubmissionView.participation_id` (Plan Task 3).

use event_platform::{
    app::App,
    models::{_entities::event_tickets, event_tickets::Model as TicketModel},
    services::begin_locking_tx,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, EntityTrait};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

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
async fn owner_attendee_and_speaker_ticket_contract_and_submission_participation_id() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "tkt-req-admin@example.test").await;
        let admin_token = login(&request, "tkt-req-admin@example.test", TEST_PASSWORD).await;
        let _att = create_user(&ctx, "tkt-req-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, "tkt-req-att@example.test", TEST_PASSWORD).await;
        let _spk = create_user(&ctx, "tkt-req-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, "tkt-req-spk@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '2 days'"),
                ("ends_at", "now() + interval '2 days 3 hours'"),
                ("capacity", "20"),
            ],
        )
        .await;

        // 1. Attendee applies -> pending: API-70 returns 409 `ticket_not_issued` with zero side effects.
        let reg_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .authorization_bearer(&att_token)
            .json(&json!({ "reason": "Attending community Rust meetup." }))
            .await;
        assert_eq!(reg_resp.status_code(), 201);
        let reg_id = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let pending_tkt = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(pending_tkt.status_code(), 409, "{}", pending_tkt.text());
        assert_eq!(cache_control(&pending_tkt).as_deref(), Some("no-store"));
        assert_eq!(json_body(&pending_tkt.text())["error"], "ticket_not_issued");
        assert_eq!(
            event_tickets::Entity::find()
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0,
            "GET ticket must never issue or mutate rows"
        );

        // Approve attendee -> API-70 returns 200 with exact allowlisted keys and `Cache-Control: no-store`.
        let app_resp = request
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(app_resp.status_code(), 200);

        let att_tkt_resp = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(att_tkt_resp.status_code(), 200, "{}", att_tkt_resp.text());
        assert_eq!(cache_control(&att_tkt_resp).as_deref(), Some("no-store"));
        let att_tkt = json_body(&att_tkt_resp.text());
        assert_eq!(
            sorted_keys(&att_tkt),
            [
                "admission_status",
                "blocked_reason",
                "check_in_closes_at",
                "check_in_opens_at",
                "checked_in_at",
                "event",
                "issued_at",
                "participant",
                "participation_id",
                "qr_payload",
                "ticket_id",
            ]
        );
        assert_eq!(sorted_keys(&att_tkt["participant"]), ["name", "type"]);
        assert_eq!(
            sorted_keys(&att_tkt["event"]),
            ["ends_at", "id", "starts_at", "timezone", "title"]
        );
        let att_code = att_tkt["ticket_id"].as_str().unwrap();
        assert_eq!(att_code.len(), 20);
        assert_eq!(att_tkt["qr_payload"], format!("EH1:{att_code}"));
        assert_eq!(att_tkt["participation_id"], reg_id);
        assert_eq!(att_tkt["participant"]["type"], "attendee");
        assert_eq!(att_tkt["admission_status"], "eligible");
        assert!(att_tkt["blocked_reason"].is_null());
        assert!(att_tkt["checked_in_at"].is_null());

        // Repeated GET returns the exact same ticket code (never regenerates).
        let att_tkt_again = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(json_body(&att_tkt_again.text())["ticket_id"], att_code);

        // 2. Speaker submission exposes `participation_id` on owner views (API-21..25) and never on public program!
        let sub_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .authorization_bearer(&spk_token)
            .json(&json!({ "topic_title": "Event Tickets in Loco" }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_body = json_body(&sub_resp.text());
        assert_eq!(
            sorted_keys(&sub_body),
            [
                "admin_share_slides_approved",
                "attendee_application_result",
                "can_edit",
                "can_manage_files",
                "display_order",
                "effective_status",
                "estimated_duration_minutes",
                "event",
                "file",
                "id",
                "notes_to_admin",
                "participation_id",
                "recording_url",
                "repo_url",
                "resources_locked_by_admin",
                "review_note",
                "reviewed_at",
                "session_ends_at",
                "session_room",
                "session_starts_at",
                "slides_shared_publicly",
                "speaker_bio",
                "speaker_share_slides",
                "status",
                "submitted_at",
                "tags",
                "topic_description",
                "topic_title",
                "updated_at",
            ]
        );
        let sub_id = sub_body["id"].as_str().unwrap().to_string();
        let spk_part_id = sub_body["participation_id"].as_str().unwrap().to_string();
        assert_ne!(sub_id, spk_part_id);

        // List & detail owner endpoints also return `participation_id`.
        let list_sub = request
            .get("/api/v1/me/speaker-submissions")
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(
            json_body(&list_sub.text())["data"][0]["participation_id"],
            spk_part_id
        );
        let show_sub = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(json_body(&show_sub.text())["participation_id"], spk_part_id);

        // Passing `sub_id` (wrong UUID type) to `/me/participations/{id}/ticket` returns 404!
        let wrong_kind = request
            .get(&format!("/api/v1/me/participations/{sub_id}/ticket"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(wrong_kind.status_code(), 404);

        // Approve speaker -> `/me/participations/{spk_part_id}/ticket` succeeds!
        let spk_approve = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/approve"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(spk_approve.status_code(), 200);

        let spk_tkt_resp = request
            .get(&format!("/api/v1/me/participations/{spk_part_id}/ticket"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(spk_tkt_resp.status_code(), 200);
        let spk_tkt = json_body(&spk_tkt_resp.text());
        assert_eq!(spk_tkt["participant"]["type"], "speaker");
        assert_eq!(spk_tkt["admission_status"], "eligible");

        // Public program endpoint (`API-16`) must NOT expose `participation_id` or ticket fields!
        let prog_resp = request
            .get(&format!("/api/v1/events/{event_pid}/program"))
            .await;
        assert_eq!(prog_resp.status_code(), 200);
        let prog_text = prog_resp.text();
        assert!(!prog_text.contains("participation_id"));
        assert!(!prog_text.contains(spk_tkt["ticket_id"].as_str().unwrap()));
        assert!(!prog_text.contains("EH1:"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn owner_ticket_live_ineligible_reasons_and_historical_checked_in_at() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "tkt-inel-admin@example.test").await;
        let admin_token = login(&request, "tkt-inel-admin@example.test", TEST_PASSWORD).await;
        let u = create_user(&ctx, "tkt-inel-u@example.test", TEST_PASSWORD, true).await;
        let u_token = login(&request, "tkt-inel-u@example.test", TEST_PASSWORD).await;

        // Ongoing event so we can check in u on ticket #1, then cancel & issue replacement ticket #2!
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
        let ev = row(&ctx, &event_pid).await;

        let reg1_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .authorization_bearer(&u_token)
            .json(&json!({ "reason": "Initial registration before check-in." }))
            .await;
        let reg1_id = json_body(&reg1_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg1_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;

        let t1_body = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg1_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        let t1_code = t1_body["ticket_id"].as_str().unwrap().to_string();

        // Check in on ticket #1 via API-71.
        let ci_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": t1_code }))
            .await;
        assert_eq!(ci_resp.status_code(), 201);
        let ci_at = json_body(&ci_resp.text())["check_in"]["checked_in_at"]
            .as_str()
            .unwrap()
            .to_string();

        // Cancel reg1 -> reg1's ticket stays viewable by owner with `ineligible` / `participation_ineligible` AND `checked_in_at`!
        let cancel_resp = request
            .post(&format!("/api/v1/me/registrations/{reg1_id}/cancel"))
            .authorization_bearer(&u_token)
            .await;
        assert_eq!(cancel_resp.status_code(), 200);

        let t1_after_cancel = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg1_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(t1_after_cancel["admission_status"], "ineligible");
        assert_eq!(t1_after_cancel["blocked_reason"], "participation_ineligible");
        assert_eq!(t1_after_cancel["checked_in_at"], ci_at);

        // Reapply & approve reg2 -> replacement ticket #2 ALSO shows `checked_in_at` from the earlier ticket!
        let reg2_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .authorization_bearer(&u_token)
            .json(&json!({ "reason": "Second registration after cancelling first." }))
            .await;
        let reg2_id = json_body(&reg2_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg2_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;

        let t2_body = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg2_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(t2_body["admission_status"], "eligible");
        assert_eq!(t2_body["checked_in_at"], ci_at);

        // Event transitions (`event_ended`, `event_cancelled`, `event_completed`, `event_not_published`):
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '3 hours', ends_at = now() - interval '5 minutes' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let ended_view = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg2_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(ended_view["admission_status"], "ineligible");
        assert_eq!(ended_view["blocked_reason"], "event_ended");

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let comp_view = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg2_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(comp_view["blocked_reason"], "event_completed");

        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', completed_at = NULL, cancelled_at = now(), cancellation_reason = 'rain' WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;
        let canc_view = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg2_id}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(canc_view["blocked_reason"], "event_cancelled");

        // Seed a ticket on a draft event directly to verify `event_not_published`.
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let draft_ev = row(&ctx, &draft_pid).await;
        let sql = format!(
            "{} RETURNING id, pid::text AS pid",
            registration_insert_sql(draft_ev.id, u.id, &[])
        );
        let rec = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                sql,
            ))
            .await
            .unwrap()
            .unwrap();
        let dp_id: i64 = rec.try_get("", "id").unwrap();
        let dp_pid: String = rec.try_get("", "pid").unwrap();
        let dp_model = event_platform::models::_entities::event_participations::Entity::find_by_id(dp_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let tx = begin_locking_tx(&ctx.db).await.unwrap();
        TicketModel::issue_in_tx(&tx, &dp_model).await.unwrap();
        tx.commit().await.unwrap();

        let draft_view = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{dp_pid}/ticket"))
                .authorization_bearer(&u_token)
                .await
                .text(),
        );
        assert_eq!(draft_view["admission_status"], "ineligible");
        assert_eq!(draft_view["blocked_reason"], "event_not_published");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn owner_ticket_lazily_backfills_pre_v1_8_approved_participations() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "tkt-lazy-admin@example.test").await;
        let att = create_user(&ctx, "tkt-lazy-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, "tkt-lazy-att@example.test", TEST_PASSWORD).await;
        let spk = create_user(&ctx, "tkt-lazy-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, "tkt-lazy-spk@example.test", TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '1 day'"),
                ("ends_at", "now() + interval '1 day 3 hours'"),
                ("capacity", "20"),
                ("registered_count", "1"),
                ("approved_speaker_count", "1"),
            ],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        // Directly insert pre-v1.8 approved `attendee/registered` and `speaker/approved` rows without `event_tickets`.
        let att_sql = format!(
            "{} RETURNING id, pid::text AS pid",
            registration_insert_sql(
                ev.id,
                att.id,
                &[
                    ("participation_type", "'attendee'"),
                    ("status", "'registered'"),
                ],
            )
        );
        let att_rec = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                att_sql,
            ))
            .await
            .unwrap()
            .unwrap();
        let att_part_id: i64 = att_rec.try_get("", "id").unwrap();
        let att_part_pid: String = att_rec.try_get("", "pid").unwrap();

        let spk_sql = format!(
            "{} RETURNING id, pid::text AS pid",
            registration_insert_sql(
                ev.id,
                spk.id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", "'approved'"),
                ],
            )
        );
        let spk_rec = ctx
            .db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                spk_sql,
            ))
            .await
            .unwrap()
            .unwrap();
        let spk_part_id: i64 = spk_rec.try_get("", "id").unwrap();
        let spk_part_pid: String = spk_rec.try_get("", "pid").unwrap();

        assert!(TicketModel::find_by_participation_id(&ctx.db, att_part_id)
            .await
            .unwrap()
            .is_none());
        assert!(TicketModel::find_by_participation_id(&ctx.db, spk_part_id)
            .await
            .unwrap()
            .is_none());

        // First GET lazily issues durable ticket for pre-v1.8 approved attendee.
        let att_resp_1 = request
            .get(&format!("/api/v1/me/participations/{att_part_pid}/ticket"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(att_resp_1.status_code(), 200, "{}", att_resp_1.text());
        let att_body_1 = json_body(&att_resp_1.text());
        let att_code = att_body_1["ticket_id"].as_str().unwrap().to_string();
        assert_eq!(att_code.len(), 20);
        assert_eq!(att_body_1["admission_status"], "eligible");
        assert_eq!(att_body_1["participant"]["type"], "attendee");

        let stored_att = TicketModel::find_by_participation_id(&ctx.db, att_part_id)
            .await
            .unwrap()
            .expect("durable event_tickets row lazily created for attendee");
        assert_eq!(stored_att.ticket_code, att_code);

        // Subsequent GET returns the exact same ticket_id.
        let att_resp_2 = request
            .get(&format!("/api/v1/me/participations/{att_part_pid}/ticket"))
            .authorization_bearer(&att_token)
            .await;
        assert_eq!(att_resp_2.status_code(), 200);
        assert_eq!(json_body(&att_resp_2.text())["ticket_id"], att_code);

        // First GET lazily issues durable ticket for pre-v1.8 approved speaker.
        let spk_resp_1 = request
            .get(&format!("/api/v1/me/participations/{spk_part_pid}/ticket"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(spk_resp_1.status_code(), 200, "{}", spk_resp_1.text());
        let spk_body_1 = json_body(&spk_resp_1.text());
        let spk_code = spk_body_1["ticket_id"].as_str().unwrap().to_string();
        assert_eq!(spk_code.len(), 20);
        assert_eq!(spk_body_1["admission_status"], "eligible");
        assert_eq!(spk_body_1["participant"]["type"], "speaker");

        let stored_spk = TicketModel::find_by_participation_id(&ctx.db, spk_part_id)
            .await
            .unwrap()
            .expect("durable event_tickets row lazily created for speaker");
        assert_eq!(stored_spk.ticket_code, spk_code);

        let spk_resp_2 = request
            .get(&format!("/api/v1/me/participations/{spk_part_pid}/ticket"))
            .authorization_bearer(&spk_token)
            .await;
        assert_eq!(spk_resp_2.status_code(), 200);
        assert_eq!(json_body(&spk_resp_2.text())["ticket_id"], spk_code);
    })
    .await;
}
