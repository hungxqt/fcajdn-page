//! Integration tests for Finding 14:
//! - `API-103`: `POST /api/v1/admin/emails/preview`
//! - `API-104`: `POST /api/v1/admin/emails/send-test`
//! - `API-105`: `POST /api/v1/admin/emails/dispatch`
//! - `API-106`: `POST /api/v1/admin/email-notifications/{notification_id}/resend`

use std::sync::Arc;

use axum::http::header;
use event_platform::{app::App, models::_entities::email_notifications, settings::AppSettings};
use loco_rs::{
    app::{Hooks, SharedStore},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, email_notification_insert_sql, execute, fetch_guest_csrf,
    insert_event, login, preference_insert_sql, registration_insert_sql, reload, row,
    TestRequestSessionExt, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn deliveries_count(ctx: &loco_rs::app::AppContext) -> usize {
    ctx.mailer
        .as_ref()
        .expect("mailer")
        .deliveries()
        .messages
        .len()
}

#[tokio::test]
#[serial]
async fn api98_99_100_101_admin_manual_emails_access_preview_test_dispatch_and_resend() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "manual-admin1@example.test").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let co_admin = create_admin(&ctx, "manual-admin2@example.test").await;
        let member = create_user(&ctx, "manual-member@example.test", TEST_PASSWORD, true).await;
        let member_tok = login(&request, &member.email, TEST_PASSWORD).await;
        let unverified =
            create_user(&ctx, "manual-unverified@example.test", TEST_PASSWORD, false).await;
        let suspended =
            create_user(&ctx, "manual-suspended@example.test", TEST_PASSWORD, true).await;

        assert_eq!(
            request
                .post(&format!("/api/v1/admin/users/{}/suspend", suspended.pid))
                .with_session(&admin_tok)
                .json(&json!({ "reason": "Held" }))
                .await
                .status_code(),
            200
        );

        let draft_pid = insert_event(&ctx, admin.id, "draft", &[("title", "'Manual Draft'")]).await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Manual Published Conf'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
            ],
        )
        .await;
        let pub_ev = row(&ctx, &pub_pid).await;

        // 1. Access control: 401 anonymous, 403 non-admin on all 4 endpoints.
        let guest = fetch_guest_csrf(&request).await;
        let fake_id = Uuid::new_v4();
        for (path, payload) in [
            (
                "/api/v1/admin/emails/preview".to_string(),
                json!({ "email_type": "verification" }),
            ),
            (
                "/api/v1/admin/emails/send-test".to_string(),
                json!({ "email_type": "verification" }),
            ),
            (
                "/api/v1/admin/emails/dispatch".to_string(),
                json!({ "email_type": "password_reset", "user_id": member.pid }),
            ),
            (
                format!("/api/v1/admin/email-notifications/{fake_id}/resend"),
                json!({}),
            ),
        ] {
            assert_eq!(
                request
                    .post(&path)
                    .with_guest_csrf(&guest)
                    .json(&payload)
                    .await
                    .status_code(),
                401,
                "{path}"
            );
            assert_eq!(
                request
                    .post(&path)
                    .with_session(&member_tok)
                    .json(&payload)
                    .await
                    .status_code(),
                403,
                "{path}"
            );
        }

        // 2. API-103 Preview: auth, event_notification with variants, XSS escaping, and validation.
        let bad_type = request
            .post("/api/v1/admin/emails/preview")
            .with_session(&admin_tok)
            .json(&json!({ "email_type": "unknown_type" }))
            .await;
        assert_eq!(bad_type.status_code(), 400, "{}", bad_type.text());

        let prev_auth = request
            .post("/api/v1/admin/emails/preview")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "verification",
                "recipient_name": "<script>alert(1)</script>"
            }))
            .await;
        assert_eq!(prev_auth.status_code(), 200, "{}", prev_auth.text());
        assert_eq!(
            prev_auth.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let p_auth = json_body(&prev_auth.text());
        assert_eq!(p_auth["family"], "auth");
        assert_eq!(p_auth["email_type"], "verification");
        assert!(p_auth["subject"].as_str().unwrap().contains("[TEST]"));
        assert!(!p_auth["html"]
            .as_str()
            .unwrap()
            .contains("<script>alert(1)</script>"));

        let prev_notif = request
            .post("/api/v1/admin/emails/preview")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "speaker_submission_reviewed",
                "event_id": pub_pid,
                "variant": {
                    "decision": "rejected",
                    "fallback_source": true,
                    "outcome_reason": "Topic duplicate"
                }
            }))
            .await;
        assert_eq!(prev_notif.status_code(), 200, "{}", prev_notif.text());
        let p_notif = json_body(&prev_notif.text());
        assert_eq!(p_notif["family"], "event_notification");
        assert!(p_notif["text"]
            .as_str()
            .unwrap()
            .contains("Manual Published Conf"));

        // 3. API-104 Send Test: config/test.yaml sets test_allow_any_recipient=true; default false is checked in a dedicated test below.
        let before_any = deliveries_count(&ctx);
        let allowed_any = request
            .post("/api/v1/admin/emails/send-test")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_published",
                "event_id": pub_pid,
                "to_email": member.email
            }))
            .await;
        assert_eq!(allowed_any.status_code(), 200, "{}", allowed_any.text());
        assert_eq!(deliveries_count(&ctx), before_any + 1);

        let before_test = deliveries_count(&ctx);
        let test_self = request
            .post("/api/v1/admin/emails/send-test")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_published",
                "event_id": pub_pid
            }))
            .await;
        assert_eq!(test_self.status_code(), 200, "{}", test_self.text());
        assert_eq!(
            test_self.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let t_body = json_body(&test_self.text());
        assert_eq!(t_body["sent"], true);
        assert!(t_body["subject"].as_str().unwrap().contains("[TEST]"));
        assert!(t_body["to_email_masked"].as_str().unwrap().contains("***@"));
        assert_eq!(deliveries_count(&ctx), before_test + 1);

        let test_co = request
            .post("/api/v1/admin/emails/send-test")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "email_change_confirm",
                "to_email": co_admin.email
            }))
            .await;
        assert_eq!(test_co.status_code(), 200, "{}", test_co.text());
        assert_eq!(deliveries_count(&ctx), before_test + 2);

        // 4. API-105 Auth dispatch conflicts & success.
        let already_ver = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "verification",
                "scope": "single_user",
                "user_id": member.pid
            }))
            .await;
        assert_eq!(already_ver.status_code(), 409, "{}", already_ver.text());
        assert_eq!(json_body(&already_ver.text())["error"], "already_verified");

        let inactive_user = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "password_reset",
                "scope": "single_user",
                "user_id": suspended.pid
            }))
            .await;
        assert_eq!(inactive_user.status_code(), 409, "{}", inactive_user.text());
        assert_eq!(json_body(&inactive_user.text())["error"], "user_not_active");

        let no_ec = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "email_change_confirm",
                "scope": "single_user",
                "user_id": member.pid
            }))
            .await;
        assert_eq!(no_ec.status_code(), 409, "{}", no_ec.text());
        assert_eq!(
            json_body(&no_ec.text())["error"],
            "invalid_state_transition"
        );

        let before_auth_q = deliveries_count(&ctx);
        let q_ver = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "verification",
                "scope": "single_user",
                "user_id": unverified.pid
            }))
            .await;
        assert_eq!(q_ver.status_code(), 202, "{}", q_ver.text());
        let q_ver_body = json_body(&q_ver.text());
        assert_eq!(q_ver_body["kind"], "auth_queued");
        assert_eq!(q_ver_body["user_id"], unverified.pid.to_string());
        assert!(reload(&ctx, unverified.id)
            .await
            .email_verification_token
            .is_some());
        assert_eq!(deliveries_count(&ctx), before_auth_q + 1);

        // 5. API-105 Event audience fanout & single_user reminder.
        let draft_fanout = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_published",
                "scope": "event_audience",
                "event_id": draft_pid
            }))
            .await;
        assert_eq!(draft_fanout.status_code(), 409, "{}", draft_fanout.text());
        assert_eq!(
            json_body(&draft_fanout.text())["error"],
            "event_status_mismatch"
        );

        // Opt member in to event_published + seed registered participation for reminder.
        execute(&ctx, &preference_insert_sql(member.id, &[]), vec![]).await;
        execute(
            &ctx,
            &registration_insert_sql(pub_ev.id, member.id, &[("status", "'registered'")]),
            vec![],
        )
        .await;

        let fanout_ok = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_published",
                "scope": "event_audience",
                "event_id": pub_pid
            }))
            .await;
        assert_eq!(fanout_ok.status_code(), 202, "{}", fanout_ok.text());
        let fan_body = json_body(&fanout_ok.text());
        assert_eq!(fan_body["kind"], "fanout_queued");
        assert_eq!(fan_body["event_id"], pub_pid);

        let ep_rows = email_notifications::Entity::find()
            .filter(email_notifications::Column::UserId.eq(member.id))
            .filter(email_notifications::Column::EventId.eq(pub_ev.id))
            .filter(email_notifications::Column::NotificationType.eq("event_published"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(ep_rows.len(), 1);
        assert_eq!(ep_rows[0].status, "sent");

        // Force existing outbox row back to 'pending' to verify 409 outbox_already_in_flight.
        execute(
            &ctx,
            "UPDATE outbox_events SET status = 'pending' WHERE dedupe_key = $1",
            vec![format!("event.published:{}", pub_ev.id).into()],
        )
        .await;
        let inflight_fanout = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_published",
                "scope": "event_audience",
                "event_id": pub_pid
            }))
            .await;
        assert_eq!(
            inflight_fanout.status_code(),
            409,
            "{}",
            inflight_fanout.text()
        );
        assert_eq!(
            json_body(&inflight_fanout.text())["error"],
            "outbox_already_in_flight"
        );

        // Single-user reminder dispatch creates & delivers email_notification.
        let rem_ok = request
            .post("/api/v1/admin/emails/dispatch")
            .with_session(&admin_tok)
            .json(&json!({
                "email_type": "event_reminder_24h",
                "scope": "single_user",
                "user_id": member.pid,
                "event_id": pub_pid
            }))
            .await;
        assert_eq!(rem_ok.status_code(), 202, "{}", rem_ok.text());
        let rem_body = json_body(&rem_ok.text());
        assert_eq!(rem_body["kind"], "notification_queued");
        assert_eq!(rem_body["email"]["notification_type"], "event_reminder_24h");
        let rem_pid = Uuid::parse_str(rem_body["email"]["id"].as_str().unwrap()).unwrap();
        let rem_row = email_notifications::Entity::find()
            .filter(email_notifications::Column::Pid.eq(rem_pid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rem_row.status, "sent");

        // 6. API-106 Resend failed notification + reject in-flight pending notification.
        let failed_sql = email_notification_insert_sql(
            member.id,
            &[
                ("event_id", &pub_ev.id.to_string()),
                ("recipient_email", &format!("'{}'", member.email)),
                ("notification_type", "'event_published'"),
                ("dedupe_key", "'manual-resend-failed-1'"),
                ("status", "'failed'"),
                ("attempts", "3"),
                ("failed_at", "now()"),
                ("last_error_code", "'smtp_temp'"),
            ],
        );
        execute(&ctx, &failed_sql, vec![]).await;
        let failed_row = email_notifications::Entity::find()
            .filter(email_notifications::Column::DedupeKey.eq("manual-resend-failed-1"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();

        let resend_ok = request
            .post(&format!(
                "/api/v1/admin/email-notifications/{}/resend",
                failed_row.pid
            ))
            .with_session(&admin_tok)
            .await;
        assert_eq!(resend_ok.status_code(), 202, "{}", resend_ok.text());
        assert_eq!(
            resend_ok.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let reloaded_resend = email_notifications::Entity::find_by_id(failed_row.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reloaded_resend.status, "sent");

        // Pending row -> 409 email_already_in_flight.
        execute(
            &ctx,
            "UPDATE email_notifications SET status = 'pending' WHERE id = $1",
            vec![failed_row.id.into()],
        )
        .await;
        let resend_inflight = request
            .post(&format!(
                "/api/v1/admin/email-notifications/{}/resend",
                failed_row.pid
            ))
            .with_session(&admin_tok)
            .await;
        assert_eq!(
            resend_inflight.status_code(),
            409,
            "{}",
            resend_inflight.text()
        );
        assert_eq!(
            json_body(&resend_inflight.text())["error"],
            "email_already_in_flight"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api99_send_test_enforces_rate_limit_with_429_and_retry_after() {
    let boot = boot_test::<App>().await.unwrap();
    let mut ctx = boot.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    settings.admin_manual_email.test_max_per_window = 2;
    settings.admin_manual_email.test_window_seconds = 60;
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("manual email router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("mock server");

    // Advance users.id sequence so `admin.id` never collides with prior tests in the
    // process-local `admin_test_window()` rate-limit map.
    execute(
        &ctx,
        "SELECT setval(pg_get_serial_sequence('users', 'id'), 9000)",
        vec![],
    )
    .await;
    let admin = create_admin(&ctx, "manual-rl-admin@example.test").await;
    let tok = login(&server, &admin.email, TEST_PASSWORD).await;

    for _ in 0..2 {
        let ok = server
            .post("/api/v1/admin/emails/send-test")
            .with_session(&tok)
            .json(&json!({ "email_type": "verification" }))
            .await;
        assert_eq!(ok.status_code(), 200, "{}", ok.text());
    }

    let blocked = server
        .post("/api/v1/admin/emails/send-test")
        .with_session(&tok)
        .json(&json!({ "email_type": "verification" }))
        .await;
    assert_eq!(blocked.status_code(), 429, "{}", blocked.text());
    assert!(blocked.maybe_header(header::RETRY_AFTER).is_some());
    let bbody = json_body(&blocked.text());
    assert_eq!(bbody["error"], "too_many_requests");
    assert!(
        bbody["errors"]["retry_after_seconds"]
            .as_u64()
            .is_some_and(|s| s >= 1),
        "{bbody}"
    );
}

#[tokio::test]
#[serial]
async fn api99_send_test_restricts_non_admin_recipient_when_flag_disabled() {
    let boot = boot_test::<App>().await.unwrap();
    let mut ctx = boot.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    settings.admin_manual_email.test_allow_any_recipient = false;
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("manual email router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("mock server");

    execute(
        &ctx,
        "SELECT setval(pg_get_serial_sequence('users', 'id'), 8000)",
        vec![],
    )
    .await;
    let admin = create_admin(&ctx, "manual-restr-admin@example.test").await;
    let member = create_user(
        &ctx,
        "manual-restr-member@example.test",
        TEST_PASSWORD,
        true,
    )
    .await;
    let tok = login(&server, &admin.email, TEST_PASSWORD).await;

    let restricted = server
        .post("/api/v1/admin/emails/send-test")
        .with_session(&tok)
        .json(&json!({
            "email_type": "verification",
            "to_email": member.email
        }))
        .await;
    assert_eq!(restricted.status_code(), 403, "{}", restricted.text());
    assert_eq!(
        json_body(&restricted.text())["error"],
        "test_recipient_restricted"
    );
}
