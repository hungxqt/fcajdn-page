//! Integration tests for Finding 31: co-speaker invitations, acceptance/decline/revocation,
//! automatic ticket/program/online_url/shared-slide eligibility when the primary talk is approved.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, insert_event, login, TestRequestSessionExt, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn co_speaker_invite_accept_approval_ticket_program_and_revoke_lifecycle() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cospk-admin@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let primary = create_user(&ctx, "cospk-primary@example.test", TEST_PASSWORD, true).await;
        let primary_sess = login(&request, &primary.email, TEST_PASSWORD).await;
        let co1 = create_user(&ctx, "cospk-co1@example.test", TEST_PASSWORD, true).await;
        let co1_sess = login(&request, &co1.email, TEST_PASSWORD).await;
        let co2 = create_user(&ctx, "cospk-co2@example.test", TEST_PASSWORD, true).await;
        let co2_sess = login(&request, &co2.email, TEST_PASSWORD).await;

        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Cloud Summit'"),
                ("location_type", "'hybrid'"),
                ("venue_name", "'Main Hall'"),
                ("venue_address", "'12 Le Loi'"),
                ("online_url", "'https://meet.example.test/cloud-summit'"),
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 4 hours'"),
                ("capacity", "30"),
            ],
        )
        .await;

        // 1. Primary speaker submits proposal.
        let sub_resp = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&primary_sess)
            .json(&json!({
                "topic_title": "Multi-Speaker Architecture",
                "topic_description": "Resilient workflows across services.",
                "speaker_bio": "Lead Architect"
            }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_id = json_body(&sub_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. Self-invite is rejected (409 conflict).
        let self_inv = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers"
            ))
            .with_session(&primary_sess)
            .json(&json!({ "email": primary.email }))
            .await;
        assert_eq!(self_inv.status_code(), 409, "{}", self_inv.text());

        // 3. Invite co1 and co2.
        let inv1_resp = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers"
            ))
            .with_session(&primary_sess)
            .json(&json!({ "email": co1.email }))
            .await;
        assert_eq!(inv1_resp.status_code(), 201, "{}", inv1_resp.text());
        let inv1_id = json_body(&inv1_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Duplicate invite is rejected with 409.
        let dup_inv = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers"
            ))
            .with_session(&primary_sess)
            .json(&json!({ "email": co1.email }))
            .await;
        assert_eq!(dup_inv.status_code(), 409, "{}", dup_inv.text());

        let inv2_resp = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers"
            ))
            .with_session(&primary_sess)
            .json(&json!({ "email": co2.email }))
            .await;
        assert_eq!(inv2_resp.status_code(), 201, "{}", inv2_resp.text());
        let inv2_id = json_body(&inv2_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Non-owner cannot list submission co-speakers (404).
        let forbidden_list = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers"
            ))
            .with_session(&co1_sess)
            .await;
        assert_eq!(forbidden_list.status_code(), 404);

        // 4. Co1 lists & accepts; co2 declines.
        let my_inv1 = request
            .get("/api/v1/me/co-speaker-invitations")
            .with_session(&co1_sess)
            .await;
        assert_eq!(my_inv1.status_code(), 200);
        let list1 = json_body(&my_inv1.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(list1.len(), 1);
        assert_eq!(list1[0]["status"], "pending");

        let accept_resp = request
            .post(&format!(
                "/api/v1/me/co-speaker-invitations/{inv1_id}/accept"
            ))
            .with_session(&co1_sess)
            .json(&json!({ "speaker_bio": "Staff Engineer" }))
            .await;
        assert_eq!(accept_resp.status_code(), 200, "{}", accept_resp.text());
        assert_eq!(json_body(&accept_resp.text())["status"], "accepted");

        let decline_resp = request
            .post(&format!(
                "/api/v1/me/co-speaker-invitations/{inv2_id}/decline"
            ))
            .with_session(&co2_sess)
            .await;
        assert_eq!(decline_resp.status_code(), 200, "{}", decline_resp.text());
        assert_eq!(json_body(&decline_resp.text())["status"], "declined");

        // 5. Before approval, co1 does not have an approved participation or online_url.
        let pre_ev = request
            .get(&format!("/api/v1/events/{event_pid}"))
            .with_session(&co1_sess)
            .await;
        assert_eq!(pre_ev.status_code(), 200);
        let pre_ev_json = json_body(&pre_ev.text());
        assert!(pre_ev_json["viewer"]["co_speaker_participation"].is_null());
        assert!(pre_ev_json["location"]["online_url"].is_null());

        // 6. Admin approves primary talk -> co1 gets co_speaker/approved participation + ticket + online_url!
        let approve = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_id}/approve"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(approve.status_code(), 200, "{}", approve.text());

        let post_ev = request
            .get(&format!("/api/v1/events/{event_pid}"))
            .with_session(&co1_sess)
            .await;
        assert_eq!(post_ev.status_code(), 200);
        let post_ev_json = json_body(&post_ev.text());
        let co_part = &post_ev_json["viewer"]["co_speaker_participation"];
        assert_eq!(co_part["status"], "approved");
        assert_eq!(
            post_ev_json["location"]["online_url"],
            "https://meet.example.test/cloud-summit"
        );
        let co_part_id = co_part["participation_id"].as_str().unwrap();

        let co_ticket = request
            .get(&format!("/api/v1/me/participations/{co_part_id}/ticket"))
            .with_session(&co1_sess)
            .await;
        assert_eq!(co_ticket.status_code(), 200, "{}", co_ticket.text());
        assert_eq!(
            json_body(&co_ticket.text())["participant"]["type"],
            "co_speaker"
        );

        // 7. Public program displays accepted co1 in `co_speakers`, omitting declined co2.
        let prog = request
            .get(&format!("/api/v1/events/{event_pid}/program"))
            .await;
        assert_eq!(prog.status_code(), 200, "{}", prog.text());
        let prog_json = json_body(&prog.text());
        let sessions = prog_json["data"].as_array().unwrap();
        assert_eq!(sessions.len(), 1);
        let co_speakers = sessions[0]["co_speakers"].as_array().unwrap();
        assert_eq!(co_speakers.len(), 1);
        assert_eq!(co_speakers[0]["bio"], "Staff Engineer");

        // 8. Revoking co1 closes co1's co_speaker participation and removes online_url + ticket access.
        let revoke_resp = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_id}/co-speakers/{inv1_id}"
            ))
            .with_session(&primary_sess)
            .await;
        assert_eq!(revoke_resp.status_code(), 204, "{}", revoke_resp.text());

        let after_revoke_ev = request
            .get(&format!("/api/v1/events/{event_pid}"))
            .with_session(&co1_sess)
            .await;
        let after_json = json_body(&after_revoke_ev.text());
        assert!(after_json["viewer"]["co_speaker_participation"].is_null());
        assert!(after_json["location"]["online_url"].is_null());

        let db_part = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT status FROM event_participations WHERE pid = $1::uuid",
                vec![uuid::Uuid::parse_str(co_part_id).unwrap().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(db_part.try_get::<String>("", "status").unwrap(), "revoked");

        let revoked_tkt = request
            .get(&format!("/api/v1/me/participations/{co_part_id}/ticket"))
            .with_session(&co1_sess)
            .await;
        assert_eq!(revoked_tkt.status_code(), 200, "{}", revoked_tkt.text());
        let rt_json = json_body(&revoked_tkt.text());
        assert_eq!(rt_json["admission_status"], "ineligible");
        assert_eq!(rt_json["blocked_reason"], "participation_ineligible");
    })
    .await;
}
