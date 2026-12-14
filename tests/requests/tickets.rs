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
    TestRequestSessionExt, TEST_PASSWORD,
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
            .with_session(&att_token)
            .json(&json!({ "reason": "Attending community Rust meetup." }))
            .await;
        assert_eq!(reg_resp.status_code(), 201);
        let reg_id = json_body(&reg_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let pending_tkt = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .with_session(&att_token)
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
            .with_session(&admin_token)
            .await;
        assert_eq!(app_resp.status_code(), 200);

        let att_tkt_resp = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .with_session(&att_token)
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
            .with_session(&att_token)
            .await;
        assert_eq!(json_body(&att_tkt_again.text())["ticket_id"], att_code);

        // 2. Speaker submission exposes `participation_id` on owner views (API-21..25) and never on public program!
        let sub_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({ "topic_title": "Event Tickets in Loco" }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_body = json_body(&sub_resp.text());
        assert_eq!(
            sorted_keys(&sub_body),
            [
                "admin_public_slides_approved",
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
                "speaker_allow_public_slides",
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
            .with_session(&spk_token)
            .await;
        assert_eq!(
            json_body(&list_sub.text())["data"][0]["participation_id"],
            spk_part_id
        );
        let show_sub = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_id}"))
            .with_session(&spk_token)
            .await;
        assert_eq!(json_body(&show_sub.text())["participation_id"], spk_part_id);

        // Passing `sub_id` (wrong UUID type) to `/me/participations/{id}/ticket` returns 404!
        let wrong_kind = request
            .get(&format!("/api/v1/me/participations/{sub_id}/ticket"))
            .with_session(&spk_token)
            .await;
        assert_eq!(wrong_kind.status_code(), 404);

        // Approve speaker -> `/me/participations/{spk_part_id}/ticket` succeeds!
        let spk_approve = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/approve"
            ))
            .with_session(&admin_token)
            .await;
        assert_eq!(spk_approve.status_code(), 200);

        let spk_tkt_resp = request
            .get(&format!("/api/v1/me/participations/{spk_part_id}/ticket"))
            .with_session(&spk_token)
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
            .with_session(&u_token)
            .json(&json!({ "reason": "Initial registration before check-in." }))
            .await;
        let reg1_id = json_body(&reg1_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg1_id}/approve"))
            .with_session(&admin_token)
            .await;

        let t1_body = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg1_id}/ticket"))
                .with_session(&u_token)
                .await
                .text(),
        );
        let t1_code = t1_body["ticket_id"].as_str().unwrap().to_string();

        // Check in on ticket #1 via API-71.
        let ci_resp = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": t1_code }))
            .await;
        assert_eq!(ci_resp.status_code(), 201);
        let ci_at = json_body(&ci_resp.text())["check_in"]["checked_in_at"]
            .as_str()
            .unwrap()
            .to_string();

        // A checked-in attendee cannot cancel (BUG-03): `409 attendee_already_checked_in`.
        let cancel_resp = request
            .post(&format!("/api/v1/me/registrations/{reg1_id}/cancel"))
            .with_session(&u_token)
            .await;
        assert_eq!(cancel_resp.status_code(), 409);
        assert_eq!(
            json_body(&cancel_resp.text())["error"],
            "attendee_already_checked_in"
        );
        // Legacy rows cancelled before that rule: reg1's ticket stays viewable by owner with
        // `ineligible` / `participation_ineligible` AND `checked_in_at`!
        execute(
            &ctx,
            "UPDATE event_participations SET status = 'cancelled', cancelled_at = now(), cancelled_from_status = 'registered', cancelled_by = 'user' WHERE pid = $1::uuid",
            vec![reg1_id.clone().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET registered_count = registered_count - 1 WHERE id = $1",
            vec![ev.id.into()],
        )
        .await;

        let t1_after_cancel = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg1_id}/ticket"))
                .with_session(&u_token)
                .await
                .text(),
        );
        assert_eq!(t1_after_cancel["admission_status"], "ineligible");
        assert_eq!(t1_after_cancel["blocked_reason"], "participation_ineligible");
        assert_eq!(t1_after_cancel["checked_in_at"], ci_at);

        // Reapply & approve reg2 -> replacement ticket #2 ALSO shows `checked_in_at` from the earlier ticket!
        let reg2_resp = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .with_session(&u_token)
            .json(&json!({ "reason": "Second registration after cancelling first." }))
            .await;
        let reg2_id = json_body(&reg2_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg2_id}/approve"))
            .with_session(&admin_token)
            .await;

        let t2_body = json_body(
            &request
                .get(&format!("/api/v1/me/participations/{reg2_id}/ticket"))
                .with_session(&u_token)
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
                .with_session(&u_token)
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
                .with_session(&u_token)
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
                .with_session(&u_token)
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
                .with_session(&u_token)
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
            .with_session(&att_token)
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
            .with_session(&att_token)
            .await;
        assert_eq!(att_resp_2.status_code(), 200);
        assert_eq!(json_body(&att_resp_2.text())["ticket_id"], att_code);

        // First GET lazily issues durable ticket for pre-v1.8 approved speaker.
        let spk_resp_1 = request
            .get(&format!("/api/v1/me/participations/{spk_part_pid}/ticket"))
            .with_session(&spk_token)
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
            .with_session(&spk_token)
            .await;
        assert_eq!(spk_resp_2.status_code(), 200);
        assert_eq!(json_body(&spk_resp_2.text())["ticket_id"], spk_code);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn email_qr_png_decodes_to_valid_api71_checkin_and_rejects_demo_revoked_and_cross_event() {
    use axum::http::header;
    use event_platform::services::{participation, ticket_qr};

    request::<App, _, _>(|request, ctx| async move {
        let admin_user = create_admin(&ctx, "tkt-qr-admin@example.test").await;
        let admin_token = login(&request, "tkt-qr-admin@example.test", TEST_PASSWORD).await;
        let admin_actor =
            crate::support::actor_from(&admin_user, event_platform::authz::Role::Admin);
        let attendee = create_user(&ctx, "tkt-qr-att@example.test", TEST_PASSWORD, true).await;
        let attendee_actor =
            crate::support::actor_from(&attendee, event_platform::authz::Role::User);
        let revoked_user =
            create_user(&ctx, "tkt-qr-revoked@example.test", TEST_PASSWORD, true).await;
        let revoked_actor =
            crate::support::actor_from(&revoked_user, event_platform::authz::Role::User);

        let event_a_pid = insert_event(
            &ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'Email QR Check-in Event A'"),
                ("starts_at", "now() + interval '1 hour'"),
                ("ends_at", "now() + interval '4 hours'"),
            ],
        )
        .await;
        let event_b_pid = insert_event(
            &ctx,
            admin_user.id,
            "published",
            &[
                ("title", "'Email QR Check-in Event B'"),
                ("starts_at", "now() + interval '1 hour'"),
                ("ends_at", "now() + interval '4 hours'"),
            ],
        )
        .await;

        let (p_att, _, _) = participation::apply(&ctx, &attendee_actor, &event_a_pid, "Testing QR")
            .await
            .unwrap();
        let approve_out = participation::approve(&ctx, &admin_actor, &p_att.pid.to_string(), None)
            .await
            .unwrap();
        assert!(approve_out.transitioned);
        let ticket_att = TicketModel::find_by_participation_id(&ctx.db, p_att.id)
            .await
            .unwrap()
            .expect("ticket issued on approval");

        // Render PNG using the exact email QR encoder, decode via independent `rqrr`, then admit via API-71.
        let (ticket_id_display, rendered_png) =
            ticket_qr::render_ticket_qr_png(&ticket_att).expect("render ticket QR");
        let decoded_payload = crate::support::decode_qr_png_bytes(rendered_png.png_bytes());

        let checkin_1 = request
            .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": decoded_payload }))
            .await;
        assert_eq!(checkin_1.status_code(), 201, "{}", checkin_1.text());
        assert_eq!(
            checkin_1.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let c1 = json_body(&checkin_1.text());
        assert_eq!(c1["result"], "checked_in");
        assert_eq!(c1["ticket_id"], ticket_att.ticket_code);

        // Concurrent duplicate check-ins (e.g., scanned email QR + manual Ticket ID at gate) remain idempotent.
        let (dup_a, dup_b) = tokio::join!(
            request
                .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "qr", "qr_payload": decoded_payload })),
            request
                .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": ticket_id_display }))
        );
        assert_eq!(dup_a.status_code(), 200, "{}", dup_a.text());
        let dup_a_json = json_body(&dup_a.text());
        assert_eq!(dup_a_json["result"], "already_checked_in");
        assert_eq!(dup_a_json["check_in"]["id"], c1["check_in"]["id"]);
        assert_eq!(dup_b.status_code(), 200, "{}", dup_b.text());
        let dup_b_json = json_body(&dup_b.text());
        assert_eq!(dup_b_json["result"], "already_checked_in");
        assert_eq!(dup_b_json["check_in"]["id"], c1["check_in"]["id"]);

        // Cross-event check-in returns uniform 404 ticket_not_found.
        let cross_ev = request
            .post(&format!("/api/v1/admin/events/{event_b_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": decoded_payload }))
            .await;
        assert_eq!(cross_ev.status_code(), 404, "{}", cross_ev.text());
        assert_eq!(json_body(&cross_ev.text())["error"], "ticket_not_found");

        // Demonstration QR payload & Ticket ID from admin preview / test-send NEVER authenticate check-in.
        let demo_qr_resp = request
            .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": ticket_qr::DEMO_PREVIEW_QR_PAYLOAD }))
            .await;
        assert_eq!(demo_qr_resp.status_code(), 400, "{}", demo_qr_resp.text());
        assert_eq!(
            json_body(&demo_qr_resp.text())["error"],
            "validation_failed"
        );

        let demo_id_resp = request
            .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_qr::DEMO_PREVIEW_TICKET_ID_DISPLAY }))
            .await;
        assert_eq!(demo_id_resp.status_code(), 400, "{}", demo_id_resp.text());
        assert_eq!(
            json_body(&demo_id_resp.text())["error"],
            "validation_failed"
        );

        // Revoked participant's pre-rendered QR PNG is rejected live at API-71.
        let (p_rev, _, _) = participation::apply(
            &ctx,
            &revoked_actor,
            &event_a_pid,
            "Revoke check reason",
        )
        .await
        .unwrap();
        participation::approve(&ctx, &admin_actor, &p_rev.pid.to_string(), None)
            .await
            .unwrap();
        let rev_ticket = TicketModel::find_by_participation_id(&ctx.db, p_rev.id)
            .await
            .unwrap()
            .expect("ticket issued before revoke");
        let (_, rev_png) = ticket_qr::render_ticket_qr_png(&rev_ticket).unwrap();
        let rev_decoded = crate::support::decode_qr_png_bytes(rev_png.png_bytes());

        participation::revoke(
            &ctx,
            &admin_actor,
            &p_rev.pid.to_string(),
            "Revoked after email",
        )
        .await
        .unwrap();
        let rev_checkin = request
            .post(&format!("/api/v1/admin/events/{event_a_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": rev_decoded }))
            .await;
        assert_eq!(rev_checkin.status_code(), 409, "{}", rev_checkin.text());
        assert_eq!(
            json_body(&rev_checkin.text())["error"],
            "participation_ineligible"
        );
    })
    .await;
}
