//! Integration tests for Finding 8:
//! - `API-87`: `POST /api/v1/me/email-change`
//! - `API-88`: `POST /api/v1/me/email-change/confirm`
//! - `API-89`: `DELETE /api/v1/me/email-change`
//! - `API-90`: `POST /api/v1/me/deactivate`
//! - Deactivated status enforcement across auth (`API-02`), extractor (`API-11`),
//!   admin user actions (`API-43`, `API-45`, `API-46`, `API-49`, `API-57`), waitlist (`API-66`),
//!   waitlist promotion, speaker withdrawal + fallback cancellation, avatar retirement,
//!   and notification preference opt-out.

use axum::http::header;
use event_platform::{
    app::App,
    authz::AccountStatus,
    models::{
        _entities::{
            account_verification_audits, attendee_applications, event_participations,
            notification_preferences, speaker_submission_fallbacks, speaker_submissions,
            user_avatars,
        },
        account_verification_audits::{EventKind, VerificationSource},
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_manual_verified_user, create_user, execute, fake_smtp::ReceivedMessage,
    insert_event, login, preference_insert_sql, registration_insert_sql, reload, row,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn parsed_mail(raw: &str) -> ReceivedMessage {
    ReceivedMessage {
        rcpt: vec![],
        data: raw.to_string(),
    }
}

#[tokio::test]
#[serial]
async fn api87_88_89_verified_email_change_lifecycle_cancel_rate_limit_and_audit() {
    request::<App, _, _>(|request, ctx| async move {
        let alice = create_user(&ctx, "alice.change@example.test", TEST_PASSWORD, true).await;
        let bob = create_user(&ctx, "bob.existing@example.test", TEST_PASSWORD, true).await;
        let alice_tok = login(&request, &alice.email, TEST_PASSWORD).await;
        let bob_tok = login(&request, &bob.email, TEST_PASSWORD).await;

        // 1. Unauthenticated requests fail with 401.
        assert_eq!(
            request
                .post("/api/v1/me/email-change")
                .json(&json!({"current_password": TEST_PASSWORD, "new_email": "x@example.test"}))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .post("/api/v1/me/email-change/confirm")
                .json(&json!({"token": "tok"}))
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .delete("/api/v1/me/email-change")
                .await
                .status_code(),
            401
        );

        // 2. Wrong password -> 401 invalid_credentials.
        let wrong_pw = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": "wrong password 123",
                "new_email": "alice.new@example.test"
            }))
            .await;
        assert_eq!(wrong_pw.status_code(), 401, "{}", wrong_pw.text());
        assert_eq!(json_body(&wrong_pw.text())["error"], "invalid_credentials");

        // 3. Same email as current (case-insensitive) -> 400 validation_failed on new_email.
        let same_email = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "ALICE.CHANGE@example.test"
            }))
            .await;
        assert_eq!(same_email.status_code(), 400, "{}", same_email.text());
        let same_body = json_body(&same_email.text());
        assert_eq!(same_body["error"], "validation_failed");
        assert!(same_body["errors"]["new_email"].is_array(), "{same_body}");

        // 4. Existing user email -> 409 email_already_exists.
        let dup_email = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "BOB.EXISTING@example.test"
            }))
            .await;
        assert_eq!(dup_email.status_code(), 409, "{}", dup_email.text());
        assert_eq!(
            json_body(&dup_email.text())["error"],
            "email_already_exists"
        );

        // 5. Valid API-87 request -> 202 Accepted, Cache-Control: no-store, emails sent to BOTH addresses.
        let before_msgs = ctx
            .mailer
            .as_ref()
            .expect("mailer")
            .deliveries()
            .messages
            .len();
        let req1 = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "  Alice.Step1@Example.Test "
            }))
            .await;
        assert_eq!(req1.status_code(), 202, "{}", req1.text());
        assert_eq!(
            req1.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let req1_body = json_body(&req1.text());
        assert_eq!(req1_body["user"]["email"], "alice.change@example.test");
        assert_eq!(
            req1_body["user"]["pending_email_change"]["pending_email"],
            "alice.step1@example.test"
        );
        assert!(req1_body["user"]["pending_email_change"]["expires_at"]
            .as_str()
            .is_some());

        let msgs = ctx.mailer.as_ref().unwrap().deliveries().messages;
        let new_msgs: Vec<ReceivedMessage> =
            msgs[before_msgs..].iter().map(|s| parsed_mail(s)).collect();
        let confirm_mail = new_msgs
            .iter()
            .find(|m| {
                m.header("To")
                    .as_deref()
                    .is_some_and(|to| to.contains("alice.step1@example.test"))
            })
            .expect("confirm email delivered to pending address");
        let notice_mail = new_msgs
            .iter()
            .find(|m| {
                m.header("To")
                    .as_deref()
                    .is_some_and(|to| to.contains("alice.change@example.test"))
            })
            .expect("notice email delivered to current address");
        assert!(!notice_mail.decoded_text().contains("?token="));
        assert!(confirm_mail
            .decoded_text()
            .contains("/me/email-change?token="));
        let token1 = confirm_mail.token();
        assert!(!token1.is_empty());

        // 6. Immediate second request before cooldown -> 429 rate_limited + Retry-After header.
        let throttled = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "alice.step2@example.test"
            }))
            .await;
        assert_eq!(throttled.status_code(), 429, "{}", throttled.text());
        assert_eq!(json_body(&throttled.text())["error"], "rate_limited");
        assert!(throttled.maybe_header(header::RETRY_AFTER).is_some());

        // 7. Bob cannot confirm Alice's token.
        let cross_confirm = request
            .post("/api/v1/me/email-change/confirm")
            .authorization_bearer(&bob_tok)
            .json(&json!({ "token": token1 }))
            .await;
        assert_eq!(cross_confirm.status_code(), 400, "{}", cross_confirm.text());
        assert_eq!(json_body(&cross_confirm.text())["error"], "invalid_token");

        // 8. API-89 cancel clears pending email change; old token becomes invalid.
        let cancel_res = request
            .delete("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .await;
        assert_eq!(cancel_res.status_code(), 200, "{}", cancel_res.text());
        assert_eq!(
            cancel_res.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let cancel_body = json_body(&cancel_res.text());
        assert!(cancel_body["pending_email_change"].is_null());

        let confirm_cancelled = request
            .post("/api/v1/me/email-change/confirm")
            .authorization_bearer(&alice_tok)
            .json(&json!({ "token": token1 }))
            .await;
        assert_eq!(confirm_cancelled.status_code(), 400);
        assert_eq!(
            json_body(&confirm_cancelled.text())["error"],
            "invalid_token"
        );

        // 9. Request new email, then API-88 confirm -> rotates JWT, updates email, records audit.
        let before_msgs2 = ctx.mailer.as_ref().unwrap().deliveries().messages.len();
        let req2 = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "alice.confirmed@example.test"
            }))
            .await;
        assert_eq!(req2.status_code(), 202, "{}", req2.text());
        let msgs2 = ctx.mailer.as_ref().unwrap().deliveries().messages;
        let confirm_mail2 = msgs2[before_msgs2..]
            .iter()
            .map(|s| parsed_mail(s))
            .find(|m| {
                m.header("To")
                    .as_deref()
                    .is_some_and(|to| to.contains("alice.confirmed@example.test"))
            })
            .expect("second confirm mail");
        let token2 = confirm_mail2.token();

        let confirm_ok = request
            .post("/api/v1/me/email-change/confirm")
            .authorization_bearer(&alice_tok)
            .json(&json!({ "token": token2 }))
            .await;
        assert_eq!(confirm_ok.status_code(), 200, "{}", confirm_ok.text());
        assert_eq!(
            confirm_ok.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let cbody = json_body(&confirm_ok.text());
        assert_eq!(cbody["user"]["email"], "alice.confirmed@example.test");
        assert!(cbody["user"]["pending_email_change"].is_null());
        assert_eq!(cbody["user"]["email_ownership"]["status"], "proven");
        let new_jwt = cbody["access_token"].as_str().unwrap().to_string();
        assert!(!new_jwt.is_empty());

        // Old token_version JWT is now rejected with 401; new JWT succeeds.
        assert_eq!(
            request
                .get("/api/v1/me")
                .authorization_bearer(&alice_tok)
                .await
                .status_code(),
            401
        );
        let me_new = request
            .get("/api/v1/me")
            .authorization_bearer(&new_jwt)
            .await;
        assert_eq!(me_new.status_code(), 200);
        assert_eq!(
            json_body(&me_new.text())["email"],
            "alice.confirmed@example.test"
        );

        let db_alice = reload(&ctx, alice.id).await;
        assert_eq!(db_alice.email, "alice.confirmed@example.test");
        assert_eq!(db_alice.token_version, alice.token_version + 1);
        assert!(db_alice.pending_email.is_none());

        let audits = account_verification_audits::Entity::find()
            .filter(account_verification_audits::Column::TargetUserId.eq(alice.id))
            .filter(
                account_verification_audits::Column::Source
                    .eq(VerificationSource::EmailChange.as_str()),
            )
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(
            audits[0].event_kind,
            EventKind::OwnershipEstablished.as_str()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api90_deactivate_enforces_last_admin_clears_state_and_blocks_auth_and_admin_actions() {
    request::<App, _, _>(|request, ctx| async move {
        let admin1 = create_admin(&ctx, "solo-admin@example.test").await;
        let admin1_tok = login(&request, &admin1.email, TEST_PASSWORD).await;

        // 1. Only active admin cannot deactivate self -> 409 cannot_deactivate_last_admin.
        let last_admin = request
            .post("/api/v1/me/deactivate")
            .authorization_bearer(&admin1_tok)
            .json(&json!({ "current_password": TEST_PASSWORD, "reason": "stepping down" }))
            .await;
        assert_eq!(last_admin.status_code(), 409, "{}", last_admin.text());
        assert_eq!(
            json_body(&last_admin.text())["error"],
            "cannot_deactivate_last_admin"
        );
        assert_eq!(
            reload(&ctx, admin1.id).await.account_status().unwrap(),
            AccountStatus::Active
        );

        // Add second active admin so admin1 could deactivate if needed, and keep admin2 for admin API checks.
        let admin2 = create_admin(&ctx, "co-admin@example.test").await;
        let admin2_tok = login(&request, &admin2.email, TEST_PASSWORD).await;

        // 2. Member with full state: notification opt-in, active avatar, pending email change,
        // upcoming attendee registration (waitlisted waiter2), upcoming pending speaker+fallback,
        // upcoming approved speaker, and waitlisted participation on a started event.
        let alice = create_manual_verified_user(&ctx, "deact.alice@example.test", TEST_PASSWORD).await;
        let alice_tok = login(&request, &alice.email, TEST_PASSWORD).await;
        let waiter2 = create_user(&ctx, "deact.waiter2@example.test", TEST_PASSWORD, true).await;
        let waiter2_tok = login(&request, &waiter2.email, TEST_PASSWORD).await;

        // Wrong password on deactivate -> 401 invalid_credentials.
        let bad_pw = request
            .post("/api/v1/me/deactivate")
            .authorization_bearer(&alice_tok)
            .json(&json!({ "current_password": "wrong password" }))
            .await;
        assert_eq!(bad_pw.status_code(), 401);

        // Notification opt-in + pending email change + active avatar row.
        execute(&ctx, &preference_insert_sql(alice.id, &[]), vec![]).await;
        execute(
            &ctx,
            "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, status, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at, activated_at)
             VALUES ($1, $2, $3, $4, 'active', 0, 'image/webp', 128, 64, 64, $5, now() + interval '5 minutes', now())",
            vec![
                Uuid::new_v4().into(),
                alice.id.into(),
                Uuid::new_v4().into(),
                format!("avatars/{}/active.webp", alice.pid).into(),
                "a".repeat(64).into(),
            ],
        )
        .await;
        let pending_ec = request
            .post("/api/v1/me/email-change")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "new_email": "deact.pending@example.test"
            }))
            .await;
        assert_eq!(pending_ec.status_code(), 202, "{}", pending_ec.text());

        // Event 1: capacity 1 upcoming -> Alice approved attendee, Waiter2 waitlisted.
        let ev1_pid = insert_event(
            &ctx,
            admin2.id,
            "published",
            &[
                ("capacity", "1"),
                ("starts_at", "now() + interval '7 days'"),
                ("ends_at", "now() + interval '7 days 3 hours'"),
            ],
        )
        .await;
        let ev1 = row(&ctx, &ev1_pid).await;
        let apply_res = request
            .post(&format!("/api/v1/events/{ev1_pid}/registrations"))
            .authorization_bearer(&alice_tok)
            .json(&json!({ "reason": "Excited to attend this Rust meetup" }))
            .await;
        assert_eq!(apply_res.status_code(), 201, "{}", apply_res.text());
        let reg_id = json_body(&apply_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
                .authorization_bearer(&admin2_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let wait_res = request
            .post(&format!("/api/v1/events/{ev1_pid}/waitlist"))
            .authorization_bearer(&waiter2_tok)
            .json(&json!({ "reason": "Waitlist backup for Rust meetup" }))
            .await;
        assert_eq!(wait_res.status_code(), 201, "{}", wait_res.text());

        // Event 2: upcoming pending speaker with requested attendee fallback.
        let ev2_pid = insert_event(
            &ctx,
            admin2.id,
            "published",
            &[
                ("capacity", "10"),
                ("max_speakers", "5"),
                ("starts_at", "now() + interval '8 days'"),
                ("ends_at", "now() + interval '8 days 2 hours'"),
            ],
        )
        .await;
        let ev2 = row(&ctx, &ev2_pid).await;
        let sub_pend = request
            .post(&format!("/api/v1/events/{ev2_pid}/speaker-submissions"))
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "topic_title": "Pending Talk With Fallback",
                "attendee_fallback_requested": true,
                "attendee_fallback_reason": "Want to attend if talk is not chosen"
            }))
            .await;
        assert_eq!(sub_pend.status_code(), 201, "{}", sub_pend.text());
        let sub_pend_pid = Uuid::parse_str(json_body(&sub_pend.text())["id"].as_str().unwrap()).unwrap();

        // Event 3: upcoming approved speaker -> approved_speaker_count must decrement from 1 to 0.
        let ev3_pid = insert_event(
            &ctx,
            admin2.id,
            "published",
            &[
                ("capacity", "10"),
                ("max_speakers", "5"),
                ("starts_at", "now() + interval '9 days'"),
                ("ends_at", "now() + interval '9 days 2 hours'"),
            ],
        )
        .await;
        let ev3 = row(&ctx, &ev3_pid).await;
        let sub_app = request
            .post(&format!("/api/v1/events/{ev3_pid}/speaker-submissions"))
            .authorization_bearer(&alice_tok)
            .json(&json!({ "topic_title": "Approved Talk" }))
            .await;
        assert_eq!(sub_app.status_code(), 201, "{}", sub_app.text());
        let sub_app_pid = json_body(&sub_app.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_app_pid}/approve"
                ))
                .authorization_bearer(&admin2_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        assert_eq!(row(&ctx, &ev3_pid).await.approved_speaker_count, 1);

        // Event 4: already-started waitlisted row so admin waitlist `applicant_status=deactivated` can observe it.
        let ev4_pid = insert_event(
            &ctx,
            admin2.id,
            "published",
            &[
                ("capacity", "1"),
                ("starts_at", "now() - interval '2 hours'"),
                ("ends_at", "now() + interval '2 hours'"),
            ],
        )
        .await;
        let ev4 = row(&ctx, &ev4_pid).await;
        execute(
            &ctx,
            &registration_insert_sql(ev4.id, alice.id, &[("status", "'waitlisted'")]),
            vec![],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at, waitlisted_at)
             SELECT gen_random_uuid(), id, 'attendee', 'Waitlist reason long enough', now(), now()
             FROM event_participations WHERE event_id = $1 AND user_id = $2",
            vec![ev4.id.into(), alice.id.into()],
        )
        .await;

        // 3. Alice deactivates her own account -> 200 OK { message: "account_deactivated" }.
        let deact = request
            .post("/api/v1/me/deactivate")
            .authorization_bearer(&alice_tok)
            .json(&json!({
                "current_password": TEST_PASSWORD,
                "reason": "Closing my account cleanly"
            }))
            .await;
        assert_eq!(deact.status_code(), 200, "{}", deact.text());
        assert_eq!(
            deact.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        assert_eq!(json_body(&deact.text())["message"], "account_deactivated");

        // DB state checks for Alice: status, deactivated_at, token_version, email change, prefs, avatar.
        let db_alice = reload(&ctx, alice.id).await;
        assert_eq!(db_alice.account_status().unwrap(), AccountStatus::Deactivated);
        assert!(db_alice.deactivated_at.is_some());
        assert_eq!(db_alice.token_version, alice.token_version + 1);
        assert!(db_alice.pending_email.is_none());
        assert!(db_alice.email_change_token_hash.is_none());

        let pref = notification_preferences::Entity::find()
            .filter(notification_preferences::Column::UserId.eq(alice.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!pref.email_enabled);

        let av = user_avatars::Entity::find()
            .filter(user_avatars::Column::UserId.eq(alice.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(av.status, "retired");
        assert!(av.retired_at.is_some());

        // Event 1: Alice cancelled, registered_count decremented, Waiter2 promoted out of waitlisted -> pending.
        let ev1_after = row(&ctx, &ev1_pid).await;
        assert_eq!(ev1_after.registered_count, 0);
        let alice_ev1_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev1.id))
            .filter(event_participations::Column::UserId.eq(alice.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(alice_ev1_part.status, "cancelled");

        let waiter2_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev1.id))
            .filter(event_participations::Column::UserId.eq(waiter2.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(waiter2_part.status, "pending");
        let waiter2_app = attendee_applications::Entity::find()
            .filter(attendee_applications::Column::ParticipationId.eq(waiter2_part.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(waiter2_app.promoted_at.is_some());

        // Event 2 & Event 3: Alice speaker participations withdrawn, fallback cancelled, speaker count decremented.
        let alice_ev2_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev2.id))
            .filter(event_participations::Column::UserId.eq(alice.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(alice_ev2_part.status, "withdrawn");
        let sub_pend_db = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Pid.eq(sub_pend_pid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let fb = speaker_submission_fallbacks::Entity::find()
            .filter(speaker_submission_fallbacks::Column::SubmissionId.eq(sub_pend_db.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(fb.len(), 1);
        assert_eq!(fb[0].intent_status, "cancelled");
        assert_eq!(fb[0].outcome_reason.as_deref(), Some("speaker_withdrawn"));

        let ev3_after = row(&ctx, &ev3_pid).await;
        assert_eq!(ev3_after.approved_speaker_count, 0);
        let alice_ev3_part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev3.id))
            .filter(event_participations::Column::UserId.eq(alice.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(alice_ev3_part.status, "withdrawn");

        // 4. Existing JWT fails with 401 (token_version bumped); login is blocked with 403 account_deactivated.
        let me_after = request
            .get("/api/v1/me")
            .authorization_bearer(&alice_tok)
            .await;
        assert_eq!(me_after.status_code(), 401, "{}", me_after.text());

        let login_after = request
            .post("/api/v1/auth/login")
            .json(&json!({ "email": "deact.alice@example.test", "password": TEST_PASSWORD }))
            .await;
        assert_eq!(login_after.status_code(), 403, "{}", login_after.text());
        assert_eq!(
            json_body(&login_after.text())["error"],
            "account_deactivated"
        );

        // 5. Admin visibility & terminal transitions on deactivated accounts.
        let users_q = request
            .get("/api/v1/admin/users?status=deactivated")
            .authorization_bearer(&admin2_tok)
            .await;
        assert_eq!(users_q.status_code(), 200, "{}", users_q.text());
        let udata = json_body(&users_q.text())["data"].as_array().unwrap().clone();
        assert!(
            udata.iter().any(|u| u["id"] == alice.pid.to_string()
                && u["status"] == "deactivated"
                && u["deactivated_at"].as_str().is_some()),
            "{udata:?}"
        );

        let waitlist_q = request
            .get("/api/v1/admin/waitlist?applicant_status=deactivated")
            .authorization_bearer(&admin2_tok)
            .await;
        assert_eq!(waitlist_q.status_code(), 200, "{}", waitlist_q.text());
        let wdata = json_body(&waitlist_q.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert!(
            wdata
                .iter()
                .any(|w| w["applicant"]["id"] == alice.pid.to_string()
                    || w["user"]["id"] == alice.pid.to_string()),
            "{wdata:?}"
        );

        for (method, path, payload) in [
            (
                "POST",
                format!("/api/v1/admin/users/{}/suspend", alice.pid),
                json!({ "reason": "N/A" }),
            ),
            (
                "POST",
                format!("/api/v1/admin/users/{}/reactivate", alice.pid),
                json!({ "reason": "N/A" }),
            ),
            (
                "POST",
                format!("/api/v1/admin/users/{}/verify-account", alice.pid),
                json!({ "confirm": true }),
            ),
            (
                "PATCH",
                format!("/api/v1/admin/users/{}/role", alice.pid),
                json!({ "role": "admin" }),
            ),
        ] {
            let res = if method == "PATCH" {
                request
                    .patch(&path)
                    .authorization_bearer(&admin2_tok)
                    .json(&payload)
                    .await
            } else {
                request
                    .post(&path)
                    .authorization_bearer(&admin2_tok)
                    .json(&payload)
                    .await
            };
            assert_eq!(res.status_code(), 409, "{path}: {}", res.text());
            assert_eq!(
                json_body(&res.text())["error"],
                "invalid_state_transition",
                "{path}: {}",
                res.text()
            );
        }

        // 6. Admin1 can deactivate while Admin2 exists -> then Admin2 becomes last admin and is blocked.
        let admin1_deact = request
            .post("/api/v1/me/deactivate")
            .authorization_bearer(&admin1_tok)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(admin1_deact.status_code(), 200, "{}", admin1_deact.text());

        let admin2_last = request
            .post("/api/v1/me/deactivate")
            .authorization_bearer(&admin2_tok)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(admin2_last.status_code(), 409, "{}", admin2_last.text());
        assert_eq!(
            json_body(&admin2_last.text())["error"],
            "cannot_deactivate_last_admin"
        );
    })
    .await;
}
