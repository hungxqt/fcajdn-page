//! Security, BOLA, RBAC, revocation, and log-hygiene tests for ticket and check-in endpoints
//! (`API-70..72`, Plan Section 3 & Task 3).

use std::collections::BTreeSet;

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, log_capture, login, TEST_PASSWORD,
};

const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn ticket_and_check_in_bola_rbac_revocation_and_log_hygiene() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "sec-ci-admin@example.test").await;
        let admin_token = login(&request, "sec-ci-admin@example.test", TEST_PASSWORD).await;
        let admin_demote = create_admin(&ctx, "sec-ci-demote@example.test").await;
        let demote_token = login(&request, "sec-ci-demote@example.test", TEST_PASSWORD).await;
        let admin_susp = create_admin(&ctx, "sec-ci-susp@example.test").await;
        let susp_admin_token = login(&request, "sec-ci-susp@example.test", TEST_PASSWORD).await;

        let holder = create_user(&ctx, "sec-holder-secret@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET name = 'Secret Holder Name' WHERE id = $1",
            vec![holder.id.into()],
        )
        .await;
        let holder_token = login(&request, "sec-holder-secret@example.test", TEST_PASSWORD).await;

        let _intruder = create_user(&ctx, "sec-intruder@example.test", TEST_PASSWORD, true).await;
        let intruder_token = login(&request, "sec-intruder@example.test", TEST_PASSWORD).await;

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

        let reg_r = request
            .post(&format!("/api/v1/events/{event_pid}/registrations"))
            .authorization_bearer(&holder_token)
            .json(&json!({ "reason": "Security test attendee registration." }))
            .await;
        let reg_id = json_body(&reg_r.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/registrations/{reg_id}/approve"))
            .authorization_bearer(&admin_token)
            .await;

        let own_tkt = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .authorization_bearer(&holder_token)
            .await;
        assert_eq!(own_tkt.status_code(), 200);
        let ticket_code = json_body(&own_tkt.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();

        // 1. Guests receive 401 across all three endpoints (`Cache-Control: no-store`).
        for resp in [
            request
                .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
                .await,
            request
                .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
                .await,
            request
                .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
                .await,
        ] {
            assert_eq!(resp.status_code(), 401);
            assert_eq!(
                resp.maybe_header("cache-control")
                    .and_then(|v| v.to_str().ok().map(str::to_owned))
                    .as_deref(),
                Some("no-store")
            );
        }

        // 2. BOLA on API-70: both another regular user AND an admin get identical 404 body to unknown/malformed IDs.
        let mut not_found_bodies = BTreeSet::new();
        for tok in [&intruder_token, &admin_token] {
            for target in [reg_id.as_str(), UNKNOWN, "not-a-uuid"] {
                let r = request
                    .get(&format!("/api/v1/me/participations/{target}/ticket"))
                    .authorization_bearer(tok)
                    .await;
                assert_eq!(r.status_code(), 404);
                assert!(!r.text().contains(&reg_id));
                assert!(!r.text().contains(&ticket_code));
                not_found_bodies.insert(r.text());
            }
        }
        assert_eq!(not_found_bodies.len(), 1, "must share one indistinguishable 404 body");

        // 3. Regular users cannot POST or GET admin check-ins -> 403 `forbidden`.
        let user_post = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&intruder_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(user_post.status_code(), 403);
        assert_eq!(json_body(&user_post.text())["error"], "forbidden");

        let user_get = request
            .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&intruder_token)
            .await;
        assert_eq!(user_get.status_code(), 403);
        assert_eq!(json_body(&user_get.text())["error"], "forbidden");

        // 4. Demoted admin -> 403 `forbidden` (or 401 if tv bumped); suspended admin -> 403 `account_suspended`; stale token -> 401!
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![admin_demote.id.into()],
        )
        .await;
        let demoted_post = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&demote_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(demoted_post.status_code(), 403);
        assert_eq!(json_body(&demoted_post.text())["error"], "forbidden");

        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'suspended admin', status_changed_at = now() WHERE id = $1",
            vec![admin_susp.id.into()],
        )
        .await;
        let susp_post = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&susp_admin_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(susp_post.status_code(), 403);
        assert_eq!(json_body(&susp_post.text())["error"], "account_suspended");

        execute(
            &ctx,
            "UPDATE users SET role = 'admin', token_version = token_version + 1 WHERE id = $1",
            vec![admin_demote.id.into()],
        )
        .await;
        let stale_post = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&demote_token)
            .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
            .await;
        assert_eq!(stale_post.status_code(), 401);

        // 5. Log hygiene & public endpoint isolation: capture all logs during ticket view, check-in, error, and history!
        log_capture::start();
        let _ = request
            .get(&format!("/api/v1/me/participations/{reg_id}/ticket"))
            .authorization_bearer(&holder_token)
            .await;
        let ok = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "qr", "qr_payload": format!("EH1:{ticket_code}") }))
            .await;
        let _ = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": "BAD-SECRET-TICKET-99" }))
            .await;
        let _ = request
            .get(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .authorization_bearer(&admin_token)
            .await;
        let combined_logs = log_capture::stop();
        assert_eq!(ok.status_code(), 201);
        for forbidden_secret in [
            ticket_code.as_str(),
            "EH1:",
            "BAD-SECRET-TICKET-99",
            "Secret Holder Name",
            "sec-holder-secret@example.test",
            admin_token.as_str(),
            holder_token.as_str(),
        ] {
            assert!(
                !combined_logs.contains(forbidden_secret),
                "logs leaked `{forbidden_secret}`:\n{combined_logs}"
            );
        }

        // Public endpoints never expose ticket codes, QR payloads, attendee identities, or check-in records.
        for pub_path in [
            "/api/v1/events".to_string(),
            format!("/api/v1/events/{event_pid}"),
            format!("/api/v1/events/{event_pid}/program"),
        ] {
            let pub_resp = request.get(&pub_path).await;
            assert_eq!(pub_resp.status_code(), 200);
            let text = pub_resp.text();
            for leak in [
                ticket_code.as_str(),
                "EH1:",
                "Secret Holder Name",
                "sec-holder-secret@example.test",
                "checked_in",
            ] {
                assert!(
                    !text.contains(leak),
                    "public endpoint `{pub_path}` leaked `{leak}`: {text}"
                );
            }
        }
    })
    .await;
}
