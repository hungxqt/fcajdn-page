//! Integration tests for Post-Event Knowledge Hub (`API-128`, `API-129`, `API-73` extensions,
//! `API-14/15/16/96/110` fields) and Verifiable Attendance & Speaker Certificates (`Finding 27`,
//! `API-130`, `API-131`, `RegistrationView.checked_in_at`).

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{event_certificates, event_check_ins, event_participations},
        event_certificates::normalize_certificate_code,
        events::EventStatus,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row as event_row,
    TestRequestSessionExt, TEST_PASSWORD,
};

#[tokio::test]
#[serial]
async fn knowledge_hub_recap_resources_admin_lock_clone_and_robots() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "kh-admin@example.test").await;
        let co_org = create_user(&ctx, "kh-co@example.test", TEST_PASSWORD, true).await;
        let check_in_staff = create_user(&ctx, "kh-ci@example.test", TEST_PASSWORD, true).await;
        let speaker = create_user(&ctx, "kh-spk@example.test", TEST_PASSWORD, true).await;
        let pending_spk = create_user(&ctx, "kh-pend@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "kh-other@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_token = login(&request, &co_org.email, TEST_PASSWORD).await;
        let ci_token = login(&request, &check_in_staff.email, TEST_PASSWORD).await;
        let spk_token = login(&request, &speaker.email, TEST_PASSWORD).await;
        let pend_token = login(&request, &pending_spk.email, TEST_PASSWORD).await;
        let other_token = login(&request, &other.email, TEST_PASSWORD).await;

        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("starts_at", "now() + interval '1 hour'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("capacity", "10"),
            ],
        )
        .await;
        let cancel_pid = insert_event(&ctx, admin.id, EventStatus::Cancelled.as_str(), &[]).await;

        // Assign co_organizer & check_in_staff on pub_pid.
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": co_org.pid, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
                .with_session(&admin_token)
                .json(&json!({ "user_id": check_in_staff.pid, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );

        // Speaker submits & gets approved on pub_pid + pending speaker stays pending + another approved talk on cancelled event.
        let sub_res = request
            .post(&format!("/api/v1/events/{pub_pid}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({ "topic_title": "Building Event-Driven Rust Services" }))
            .await;
        assert_eq!(sub_res.status_code(), 201);
        let sub_pid = sub_res.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
                ))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let pend_sub = request
            .post(&format!("/api/v1/events/{pub_pid}/speaker-submissions"))
            .with_session(&pend_token)
            .json(&json!({ "topic_title": "Unapproved Pending Talk" }))
            .await;
        assert_eq!(pend_sub.status_code(), 201);
        let pend_pid = pend_sub.json::<Value>()["id"].as_str().unwrap().to_string();

        // 1. API-128 Authz, validation, and schedule_revision immutability.
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
                .with_session(&ci_token)
                .json(&json!({ "recap_markdown": "Blocked check-in staff" }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
                .with_session(&other_token)
                .json(&json!({ "recap_markdown": "Blocked user" }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{draft_pid}/recap"))
                .with_session(&co_token)
                .json(&json!({ "recap_markdown": "Co-org cannot see draft" }))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{draft_pid}/recap"))
                .with_session(&admin_token)
                .json(&json!({ "recap_markdown": "Admin draft recap invalid state" }))
                .await
                .status_code(),
            409
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{cancel_pid}/recap"))
                .with_session(&admin_token)
                .json(&json!({ "recap_markdown": "Cancelled invalid state" }))
                .await
                .status_code(),
            409
        );

        let empty_recap = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
            .with_session(&admin_token)
            .json(&json!({}))
            .await;
        assert_eq!(empty_recap.status_code(), 400);
        assert_eq!(
            empty_recap.json::<Value>()["errors"]["body"][0]["code"],
            "at_least_one_field_required"
        );

        let http_rec = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
            .with_session(&admin_token)
            .json(&json!({ "recording_url": "http://youtube.com/watch?v=123" }))
            .await;
        assert_eq!(http_rec.status_code(), 400);
        assert_eq!(
            http_rec.json::<Value>()["errors"]["recording_url"][0]["code"],
            "https_required"
        );

        let long_recap = "a".repeat(10_001);
        let too_long = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
            .with_session(&admin_token)
            .json(&json!({ "recap_markdown": long_recap }))
            .await;
        assert_eq!(too_long.status_code(), 400);

        // Co-organizer updates recap on published event (`200 OK`, schedule_revision unchanged).
        let co_recap = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
            .with_session(&co_token)
            .json(&json!({
                "recap_markdown": "### Recap\n\nThank you **FCAJ**!",
                "recording_url": "HTTPS://youtube.com/watch?v=fcaj1"
            }))
            .await;
        assert_eq!(co_recap.status_code(), 200, "{}", co_recap.text());
        let co_body: Value = co_recap.json();
        assert_eq!(co_body["has_recap"], true);
        assert_eq!(co_body["has_recording"], true);
        assert_eq!(
            co_body["recording_url"],
            "https://youtube.com/watch?v=fcaj1"
        );
        assert_eq!(event_row(&ctx, &pub_pid).await.schedule_revision, 0);

        // Verify list vs detail projection (list has boolean badges only, no recap_markdown).
        let list_res = request.get("/api/v1/events").await;
        assert_eq!(list_res.status_code(), 200);
        let item = list_res.json::<Value>()["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == pub_pid)
            .cloned()
            .unwrap();
        assert_eq!(item["has_recap"], true);
        assert_eq!(item["has_recording"], true);
        assert!(item.get("recap_markdown").is_none());

        // 2. Speaker resources API-129 & BL-06 non-owner isolation + pending rejection.
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/me/speaker-submissions/{sub_pid}/resources"
                ))
                .with_session(&admin_token)
                .json(&json!({ "repo_url": "https://github.com/fcaj/demo" }))
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/me/speaker-submissions/{pend_pid}/resources"
                ))
                .with_session(&pend_token)
                .json(&json!({ "repo_url": "https://github.com/fcaj/pending" }))
                .await
                .status_code(),
            409
        );
        let spk_res = request
            .patch(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/resources"
            ))
            .with_session(&spk_token)
            .json(&json!({
                "recording_url": "https://youtu.be/talk-replay",
                "repo_url": "https://github.com/fcaj/rust-talk"
            }))
            .await;
        assert_eq!(spk_res.status_code(), 200, "{}", spk_res.text());
        let spk_body: Value = spk_res.json();
        assert_eq!(spk_body["recording_url"], "https://youtu.be/talk-replay");
        assert_eq!(spk_body["repo_url"], "https://github.com/fcaj/rust-talk");
        assert_eq!(spk_body["resources_locked_by_admin"], false);

        // Program (`API-16`) & Speaker portfolio (`API-110`) expose both links.
        let prog = request
            .get(&format!("/api/v1/events/{pub_pid}/program"))
            .await;
        assert_eq!(prog.status_code(), 200);
        assert_eq!(
            prog.json::<Value>()["data"][0]["recording_url"],
            "https://youtu.be/talk-replay"
        );
        assert_eq!(
            prog.json::<Value>()["data"][0]["repo_url"],
            "https://github.com/fcaj/rust-talk"
        );
        let portfolio = request
            .get(&format!("/api/v1/speakers/{}", speaker.pid))
            .await;
        assert_eq!(portfolio.status_code(), 200);
        assert_eq!(
            portfolio.json::<Value>()["talks"][0]["repo_url"],
            "https://github.com/fcaj/rust-talk"
        );

        // 3. Complete the event: API-32 blocked, API-128 & API-73 resource moderation + lock work!
        execute(
            &ctx,
            "UPDATE events \
                SET starts_at = now() - interval '3 hours', \
                    ends_at = now() - interval '1 hour', \
                    completed_at = now(), \
                    status = 'completed' \
              WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&pub_pid).unwrap().into()],
        )
        .await;
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/events/{pub_pid}"))
                .with_session(&admin_token)
                .json(&json!({ "title": "Should fail on completed" }))
                .await
                .status_code(),
            409
        );
        let completed_recap = request
            .patch(&format!("/api/v1/admin/events/{pub_pid}/recap"))
            .with_session(&admin_token)
            .json(&json!({ "recording_url": "" }))
            .await;
        assert_eq!(completed_recap.status_code(), 200);
        assert!(completed_recap.json::<Value>()["recording_url"].is_null());
        assert_eq!(completed_recap.json::<Value>()["has_recording"], false);

        // Admin schedule change fails 409 on completed event, while resource lock/clear works!
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
                ))
                .with_session(&admin_token)
                .json(&json!({ "display_order": 5 }))
                .await
                .status_code(),
            409
        );
        let mod_lock = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .with_session(&admin_token)
            .json(&json!({
                "recording_url": null,
                "resources_locked_by_admin": true
            }))
            .await;
        assert_eq!(mod_lock.status_code(), 200, "{}", mod_lock.text());
        assert!(mod_lock.json::<Value>()["recording_url"].is_null());
        assert_eq!(mod_lock.json::<Value>()["resources_locked_by_admin"], true);

        let locked_edit = request
            .patch(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/resources"
            ))
            .with_session(&spk_token)
            .json(&json!({ "recording_url": "https://youtu.be/override" }))
            .await;
        assert_eq!(locked_edit.status_code(), 403);
        assert_eq!(
            locked_edit.json::<Value>()["error"],
            "speaker_resources_locked"
        );

        // Unlocking restores speaker edit access.
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
                ))
                .with_session(&admin_token)
                .json(&json!({ "resources_locked_by_admin": false }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .patch(&format!(
                    "/api/v1/me/speaker-submissions/{sub_pid}/resources"
                ))
                .with_session(&spk_token)
                .json(&json!({ "recording_url": "https://youtu.be/restored" }))
                .await
                .status_code(),
            200
        );

        // 4. API-96 Clone resets recap_markdown & recording_url to null.
        let future_start = (Utc::now() + Duration::days(7)).to_rfc3339();
        let clone_res = request
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_token)
            .json(&json!({ "starts_at": future_start }))
            .await;
        assert_eq!(clone_res.status_code(), 201, "{}", clone_res.text());
        let cloned: Value = clone_res.json();
        assert_eq!(cloned["has_recap"], false);
        assert_eq!(cloned["has_recording"], false);
        assert!(cloned["recap_markdown"].is_null());
        assert!(cloned["recording_url"].is_null());

        // 5. robots.txt includes Disallow: /certificates/.
        let robots = request.get("/robots.txt").await;
        assert_eq!(robots.status_code(), 200);
        assert!(robots.text().contains("Disallow: /certificates/\n"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn certificates_mint_no_show_gate_idempotency_snapshot_immutability_and_public_verify() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "cert-admin@example.test").await;
        let att_checked = create_user(&ctx, "cert-checked@example.test", TEST_PASSWORD, true).await;
        let att_noshow = create_user(&ctx, "cert-noshow@example.test", TEST_PASSWORD, true).await;
        let att_pending = create_user(&ctx, "cert-pending@example.test", TEST_PASSWORD, true).await;
        let spk_approved = create_user(&ctx, "cert-spk-ok@example.test", TEST_PASSWORD, true).await;
        let spk_pending =
            create_user(&ctx, "cert-spk-pend@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let checked_token = login(&request, &att_checked.email, TEST_PASSWORD).await;
        let noshow_token = login(&request, &att_noshow.email, TEST_PASSWORD).await;
        let pending_token = login(&request, &att_pending.email, TEST_PASSWORD).await;
        let spk_ok_token = login(&request, &spk_approved.email, TEST_PASSWORD).await;
        let spk_pend_token = login(&request, &spk_pending.email, TEST_PASSWORD).await;

        let window = [
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '3 hours'"),
            ("capacity", "20"),
        ];
        let comp_pid = insert_event(&ctx, admin.id, EventStatus::Published.as_str(), &window).await;
        let pub_pid = insert_event(&ctx, admin.id, EventStatus::Published.as_str(), &window).await;
        let draft_pid = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &window).await;
        let comp_ev = event_row(&ctx, &comp_pid).await;
        let _draft_ev = event_row(&ctx, &draft_pid).await;

        // Register & approve checked-in attendee, no-show attendee, pending attendee.
        let r_chk = request
            .post(&format!("/api/v1/events/{comp_pid}/registrations"))
            .with_session(&checked_token)
            .json(&json!({ "reason": "Confirmed attendee joining live session for certificate." }))
            .await;
        assert_eq!(r_chk.status_code(), 201);
        let r_chk_pid = r_chk.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{r_chk_pid}/approve"))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let r_ns = request
            .post(&format!("/api/v1/events/{comp_pid}/registrations"))
            .with_session(&noshow_token)
            .json(&json!({ "reason": "Registered no-show user without door check-in." }))
            .await;
        assert_eq!(r_ns.status_code(), 201);
        let r_ns_pid = r_ns.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{r_ns_pid}/approve"))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let r_pend = request
            .post(&format!("/api/v1/events/{comp_pid}/registrations"))
            .with_session(&pending_token)
            .json(&json!({ "reason": "Pending applicant that never gets confirmed." }))
            .await;
        assert_eq!(r_pend.status_code(), 201);
        let r_pend_pid = r_pend.json::<Value>()["id"].as_str().unwrap().to_string();

        // Register checked-in attendee on published event too (for event_not_completed 409 check).
        let r_pub = request
            .post(&format!("/api/v1/events/{pub_pid}/registrations"))
            .with_session(&checked_token)
            .json(&json!({ "reason": "Confirmed user on still-published event." }))
            .await;
        let r_pub_pid = r_pub.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{r_pub_pid}/approve"))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Submit approved speaker (no check-in!) & pending speaker.
        let spk_sub = request
            .post(&format!("/api/v1/events/{comp_pid}/speaker-submissions"))
            .with_session(&spk_ok_token)
            .json(&json!({ "topic_title": "Async Rust Certificate Talk" }))
            .await;
        assert_eq!(spk_sub.status_code(), 201);
        let spk_sub_pid = spk_sub.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{spk_sub_pid}/approve"
                ))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let spk_part_pid = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(comp_ev.id))
            .filter(event_participations::Column::UserId.eq(spk_approved.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .pid
            .to_string();

        let spk_p = request
            .post(&format!("/api/v1/events/{comp_pid}/speaker-submissions"))
            .with_session(&spk_pend_token)
            .json(&json!({ "topic_title": "Unapproved Speaker Proposal" }))
            .await;
        assert_eq!(spk_p.status_code(), 201);
        let spk_p_part_pid = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(comp_ev.id))
            .filter(event_participations::Column::UserId.eq(spk_pending.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .pid
            .to_string();

        // Check in `att_checked` via ticket code on API-71 before marking event completed!
        let chk_ticket = request
            .get(&format!("/api/v1/me/participations/{r_chk_pid}/ticket"))
            .with_session(&checked_token)
            .await;
        assert_eq!(chk_ticket.status_code(), 200);
        let chk_code = chk_ticket.json::<Value>()["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{comp_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": chk_code }))
                .await
                .status_code(),
            201
        );

        // Transition comp_ev to `completed`.
        execute(
            &ctx,
            "UPDATE events \
                SET starts_at = now() - interval '4 hours', \
                    ends_at = now() - interval '1 hour', \
                    completed_at = now(), \
                    status = 'completed' \
              WHERE id = $1",
            vec![comp_ev.id.into()],
        )
        .await;

        // 1. Check RegistrationView.checked_in_at and EventView viewer.participation.{participation_id, checked_in}.
        let my_chk_reg = request
            .get(&format!("/api/v1/me/registrations/{r_chk_pid}"))
            .with_session(&checked_token)
            .await;
        assert_eq!(my_chk_reg.status_code(), 200);
        assert!(my_chk_reg.json::<Value>()["checked_in_at"].is_string());

        let my_ns_reg = request
            .get(&format!("/api/v1/me/registrations/{r_ns_pid}"))
            .with_session(&noshow_token)
            .await;
        assert_eq!(my_ns_reg.status_code(), 200);
        assert!(my_ns_reg.json::<Value>()["checked_in_at"].is_null());

        let ev_viewer_chk = request
            .get(&format!("/api/v1/events/{comp_pid}"))
            .with_session(&checked_token)
            .await;
        assert_eq!(ev_viewer_chk.json::<Value>()["viewer"]["participation"]["participation_id"], r_chk_pid);
        assert_eq!(ev_viewer_chk.json::<Value>()["viewer"]["participation"]["checked_in"], true);

        let ev_viewer_ns = request
            .get(&format!("/api/v1/events/{comp_pid}"))
            .with_session(&noshow_token)
            .await;
        assert_eq!(ev_viewer_ns.json::<Value>()["viewer"]["participation"]["checked_in"], false);

        // 2. BL-06 non-owner isolation (even Admin gets 404!).
        assert_eq!(
            request
                .post(&format!("/api/v1/me/participations/{r_chk_pid}/certificate"))
                .with_session(&admin_token)
                .await
                .status_code(),
            404
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/me/participations/{r_pub_pid}/certificate"))
                .with_session(&checked_token)
                .await
                .status_code(),
            409
        );

        // 3. Eligibility & NO-SHOW gate!
        let pend_cert = request
            .post(&format!("/api/v1/me/participations/{r_pend_pid}/certificate"))
            .with_session(&pending_token)
            .await;
        assert_eq!(pend_cert.status_code(), 409);
        assert_eq!(
            pend_cert.json::<Value>()["errors"]["reason"],
            "registration_not_confirmed"
        );

        let spk_pend_cert = request
            .post(&format!(
                "/api/v1/me/participations/{spk_p_part_pid}/certificate"
            ))
            .with_session(&spk_pend_token)
            .await;
        assert_eq!(spk_pend_cert.status_code(), 409);
        assert_eq!(
            spk_pend_cert.json::<Value>()["errors"]["reason"],
            "submission_not_approved"
        );

        let ns_cert = request
            .post(&format!("/api/v1/me/participations/{r_ns_pid}/certificate"))
            .with_session(&noshow_token)
            .await;
        assert_eq!(ns_cert.status_code(), 403, "{}", ns_cert.text());
        assert_eq!(ns_cert.json::<Value>()["error"], "attendance_not_verified");
        assert_eq!(
            event_certificates::Entity::find()
                .filter(event_certificates::Column::UserId.eq(att_noshow.id))
                .count(&ctx.db)
                .await
                .unwrap(),
            0
        );

        // 4. First mint for verified attendee (`201 Created`) + idempotent repeat (`200 OK`) + snapshot immutability!
        let mint1 = request
            .post(&format!("/api/v1/me/participations/{r_chk_pid}/certificate"))
            .with_session(&checked_token)
            .await;
        assert_eq!(mint1.status_code(), 201, "{}", mint1.text());
        assert_eq!(
            mint1
                .maybe_header("cache-control")
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some("no-store")
        );
        let b1: Value = mint1.json();
        let code = b1["certificate_code"].as_str().unwrap().to_string();
        assert_eq!(normalize_certificate_code(&code).unwrap(), code);
        assert_eq!(b1["role_kind"], "attendee");
        assert!(b1["topic_title"].is_null());
        assert_eq!(b1["recipient_name"], att_checked.name);
        assert_eq!(
            mint1
                .maybe_header("location")
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some(format!("/api/v1/certificates/{code}").as_str())
        );

        // Mutate user's name in DB: repeat POST returns `200 OK` with frozen `recipient_name` snapshot!
        execute(
            &ctx,
            "UPDATE users SET name = 'Renamed Later' WHERE id = $1",
            vec![att_checked.id.into()],
        )
        .await;
        let mint2 = request
            .post(&format!("/api/v1/me/participations/{r_chk_pid}/certificate"))
            .with_session(&checked_token)
            .await;
        assert_eq!(mint2.status_code(), 200);
        let b2: Value = mint2.json();
        assert_eq!(b2["certificate_code"], code);
        assert_eq!(b2["issued_at"], b1["issued_at"]);
        assert_eq!(b2["recipient_name"], att_checked.name);

        // 5. Speaker certificate (remote-safe without door check-in) carries `topic_title`.
        let spk_mint = request
            .post(&format!(
                "/api/v1/me/participations/{spk_part_pid}/certificate"
            ))
            .with_session(&spk_ok_token)
            .await;
        assert_eq!(spk_mint.status_code(), 201, "{}", spk_mint.text());
        let sb: Value = spk_mint.json();
        assert_eq!(sb["role_kind"], "speaker");
        assert_eq!(sb["topic_title"], "Async Rust Certificate Talk");

        // 6. Public verification `API-131`: tolerant formats, zero PII, suspended -> 404 (Q45b).
        let stripped = code.replace('-', "").to_lowercase();
        let prefixless = code.strip_prefix("FCAJ-").unwrap().replace('-', " ").to_lowercase();
        let aliased = code.replace('0', "o").replace('1', "i").to_lowercase();
        for variant in [&code, &stripped, &prefixless, &aliased] {
            let enc = variant.replace(' ', "%20");
            let ver = request.get(&format!("/api/v1/certificates/{enc}")).await;
            assert_eq!(ver.status_code(), 200, "variant {variant}: {}", ver.text());
            let vb: Value = ver.json();
            assert_eq!(vb["certificate_code"], code);
            assert!(vb.get("id").is_none());
            assert!(vb.get("participation_id").is_none());
            assert!(vb.get("user_id").is_none());
            assert!(vb.get("email").is_none());
            assert!(vb.get("ticket_code").is_none());
            assert!(vb.get("online_url").is_none());
        }

        assert_eq!(
            request
                .get("/api/v1/certificates/FCAJ-0000-0000-0000-000U")
                .await
                .status_code(),
            404
        );

        // Q45(b): Suspending owner causes 404; reactivating restores 200!
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'Test suspend', status_changed_at = now() WHERE id = $1",
            vec![att_checked.id.into()],
        )
        .await;
        assert_eq!(
            request
                .get(&format!("/api/v1/certificates/{code}"))
                .await
                .status_code(),
            404
        );
        execute(
            &ctx,
            "UPDATE users SET status = 'active', status_reason = NULL, status_changed_at = NULL WHERE id = $1",
            vec![att_checked.id.into()],
        )
        .await;
        assert_eq!(
            request
                .get(&format!("/api/v1/certificates/{code}"))
                .await
                .status_code(),
            200
        );
        let _ = (event_check_ins::Entity::find(), Uuid::new_v4());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn dual_role_certificates_and_me_certificates_listing_filters_and_isolation() {
    request::<App, _, _>(|request, ctx| async move {
        assert_eq!(
            request.get("/api/v1/me/certificates").await.status_code(),
            401
        );

        let admin = create_admin(&ctx, "cert-dual-admin@example.test").await;
        let member = create_user(&ctx, "cert-dual-member@example.test", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "cert-dual-other@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let member_token = login(&request, &member.email, TEST_PASSWORD).await;
        let other_token = login(&request, &other.email, TEST_PASSWORD).await;

        let ev1 = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Dual Role Event One'"),
                ("starts_at", "now() + interval '1 hour'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'FCAJ Hall A'"),
                ("capacity", "10"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev2 = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Single Role Event Two'"),
                ("starts_at", "now() + interval '5 hours'"),
                ("ends_at", "now() + interval '7 hours'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'FCAJ Hall B'"),
                ("capacity", "10"),
            ],
        )
        .await;

        // Member registers as attendee + gets approved as speaker on ev1, and attendee on ev2.
        let reg1 = request
            .post(&format!("/api/v1/events/{ev1}/registrations"))
            .with_session(&member_token)
            .json(&json!({ "reason": "Attending dual-role event" }))
            .await;
        assert_eq!(reg1.status_code(), 201, "{}", reg1.text());
        let reg1_pid = reg1.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg1_pid}/approve"))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let sub1 = request
            .post(&format!("/api/v1/events/{ev1}/speaker-submissions"))
            .with_session(&member_token)
            .json(&json!({ "topic_title": "Dual Role Rust Talk" }))
            .await;
        assert_eq!(sub1.status_code(), 201, "{}", sub1.text());
        let sub1_pid = sub1.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub1_pid}/approve"
                ))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let reg2 = request
            .post(&format!("/api/v1/events/{ev2}/registrations"))
            .with_session(&member_token)
            .json(&json!({ "reason": "Attending event two" }))
            .await;
        assert_eq!(reg2.status_code(), 201, "{}", reg2.text());
        let reg2_pid = reg2.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg2_pid}/approve"))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Other user registers on ev2 so BL-06 isolation is tested on real sibling rows.
        let other_reg2 = request
            .post(&format!("/api/v1/events/{ev2}/registrations"))
            .with_session(&other_token)
            .json(&json!({ "reason": "Other attendee" }))
            .await;
        assert_eq!(other_reg2.status_code(), 201);
        let other_reg2_pid = other_reg2.json::<Value>()["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/registrations/{other_reg2_pid}/approve"
                ))
                .with_session(&admin_token)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Complete both events in past and insert check-ins.
        for ev in [&ev1, &ev2] {
            execute(
                &ctx,
                "UPDATE events SET status = 'published', starts_at = now() - interval '30 minutes', ends_at = now() + interval '2 hours' WHERE pid = $1::uuid",
                vec![ev.clone().into()],
            )
            .await;
        }
        // Ensure dual-role member holds an active attendee participation alongside approved speaker on ev1.
        execute(
            &ctx,
            "UPDATE event_participations SET status = 'registered', cancelled_at = NULL, cancelled_from_status = NULL, cancel_reason = NULL, cancelled_by = NULL WHERE pid = $1::uuid",
            vec![reg1_pid.clone().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE event_tickets SET status = 'active', invalidated_at = NULL, invalidation_reason = NULL WHERE participation_id = (SELECT id FROM event_participations WHERE pid = $1::uuid)",
            vec![reg1_pid.clone().into()],
        )
        .await;
        let tkt1 = request
            .get(&format!("/api/v1/me/participations/{reg1_pid}/ticket"))
            .with_session(&member_token)
            .await
            .json::<Value>()["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        let ci1 = request
            .post(&format!("/api/v1/admin/events/{ev1}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": tkt1 }))
            .await;
        assert_eq!(ci1.status_code(), 201, "{}", ci1.text());
        let tkt2 = request
            .get(&format!("/api/v1/me/participations/{reg2_pid}/ticket"))
            .with_session(&member_token)
            .await
            .json::<Value>()["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev2}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": tkt2 }))
                .await
                .status_code(),
            201
        );
        let other_tkt2 = request
            .get(&format!(
                "/api/v1/me/participations/{other_reg2_pid}/ticket"
            ))
            .with_session(&other_token)
            .await
            .json::<Value>()["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev2}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": other_tkt2 }))
                .await
                .status_code(),
            201
        );

        for ev in [&ev1, &ev2] {
            execute(
                &ctx,
                "UPDATE events SET status = 'completed', completed_at = now(), starts_at = now() - interval '4 hours', ends_at = now() - interval '1 hour' WHERE pid = $1::uuid",
                vec![ev.clone().into()],
            )
            .await;
        }

        let ev1_row = event_row(&ctx, &ev1).await;
        let spk_part_pid = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev1_row.id))
            .filter(event_participations::Column::UserId.eq(member.id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .pid
            .to_string();

        // Dual-role user mints BOTH attendee & speaker certificates on ev1 cleanly!
        let att_ev1 = request
            .post(&format!("/api/v1/me/participations/{reg1_pid}/certificate"))
            .with_session(&member_token)
            .await;
        assert_eq!(att_ev1.status_code(), 201, "{}", att_ev1.text());
        let att_ev1_json: Value = att_ev1.json();
        assert_eq!(att_ev1_json["role_kind"], "attendee");

        let spk_ev1 = request
            .post(&format!(
                "/api/v1/me/participations/{spk_part_pid}/certificate"
            ))
            .with_session(&member_token)
            .await;
        assert_eq!(spk_ev1.status_code(), 201, "{}", spk_ev1.text());
        let spk_ev1_json: Value = spk_ev1.json();
        assert_eq!(spk_ev1_json["role_kind"], "speaker");
        assert_eq!(spk_ev1_json["topic_title"], "Dual Role Rust Talk");
        assert_ne!(
            att_ev1_json["certificate_code"],
            spk_ev1_json["certificate_code"]
        );

        let att_ev2 = request
            .post(&format!("/api/v1/me/participations/{reg2_pid}/certificate"))
            .with_session(&member_token)
            .await;
        assert_eq!(att_ev2.status_code(), 201);

        let other_ev2 = request
            .post(&format!(
                "/api/v1/me/participations/{other_reg2_pid}/certificate"
            ))
            .with_session(&other_token)
            .await;
        assert_eq!(other_ev2.status_code(), 201);

        // List all my certificates (`Cache-Control: no-store`, descending order, total 3).
        let list_all = request
            .get("/api/v1/me/certificates")
            .with_session(&member_token)
            .await;
        assert_eq!(list_all.status_code(), 200, "{}", list_all.text());
        assert_eq!(
            list_all
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let list_all_json: Value = list_all.json();
        assert_eq!(list_all_json["meta"]["total_items"], 3);
        assert_eq!(list_all_json["meta"]["page_size"], 20);
        let codes: Vec<String> = list_all_json["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["certificate_code"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(codes.len(), 3);
        assert!(codes.contains(&att_ev1_json["certificate_code"].as_str().unwrap().to_string()));
        assert!(codes.contains(&spk_ev1_json["certificate_code"].as_str().unwrap().to_string()));

        // Role & event filters.
        let list_spk = request
            .get("/api/v1/me/certificates?role_kind=speaker")
            .with_session(&member_token)
            .await;
        assert_eq!(list_spk.status_code(), 200);
        let list_spk_json: Value = list_spk.json();
        assert_eq!(list_spk_json["meta"]["total_items"], 1);
        assert_eq!(list_spk_json["data"][0]["role_kind"], "speaker");

        let list_ev1 = request
            .get(&format!("/api/v1/me/certificates?event_id={ev1}"))
            .with_session(&member_token)
            .await;
        assert_eq!(list_ev1.status_code(), 200);
        assert_eq!(list_ev1.json::<Value>()["meta"]["total_items"], 2);

        // Pagination.
        let list_p2 = request
            .get("/api/v1/me/certificates?page=2&page_size=2")
            .with_session(&member_token)
            .await;
        assert_eq!(list_p2.status_code(), 200);
        assert_eq!(list_p2.json::<Value>()["data"].as_array().unwrap().len(), 1);
        assert_eq!(list_p2.json::<Value>()["meta"]["total_pages"], 2);

        // Bounds & filter validation.
        for bad in [
            "/api/v1/me/certificates?role_kind=organizer",
            "/api/v1/me/certificates?event_id=not-a-uuid",
            "/api/v1/me/certificates?page_size=51",
            "/api/v1/me/certificates?page=0",
        ] {
            assert_eq!(
                request
                    .get(bad)
                    .with_session(&member_token)
                    .await
                    .status_code(),
                400,
                "expected 400 for {bad}"
            );
        }

        // BL-06 owner isolation: admin sees 0 certificates of others; random event UUID -> empty list.
        let admin_list = request
            .get("/api/v1/me/certificates")
            .with_session(&admin_token)
            .await;
        assert_eq!(admin_list.status_code(), 200);
        assert_eq!(admin_list.json::<Value>()["meta"]["total_items"], 0);

        let nonexistent_ev = Uuid::new_v4();
        let unknown_ev_list = request
            .get(&format!("/api/v1/me/certificates?event_id={nonexistent_ev}"))
            .with_session(&member_token)
            .await;
        assert_eq!(unknown_ev_list.status_code(), 200);
        assert_eq!(unknown_ev_list.json::<Value>()["meta"]["total_items"], 0);
    })
    .await;
}
