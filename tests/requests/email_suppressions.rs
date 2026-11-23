//! Integration tests for email bounce & complaint suppression (`Finding 24`, `API-122..124`).

use axum::http::header;
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{
            email_delivery_events, email_notifications, email_suppressions,
            notification_preferences,
        },
        email_suppressions as suppressions_model,
    },
    services::{
        auth_email::{self, IssueOutcome, StaleReason},
        email_deliverability::{
            record_smtp_permanent_bounce, sign_webhook_payload, WEBHOOK_SIGNATURE_HEADER,
        },
        email_notifications::{self as email_svc, Prepared, SKIP_EMAIL_SUPPRESSED},
        ops,
    },
    settings::AppSettings,
    workers::auth_email::{AuthEmailArgs, AuthEmailKind},
};
use loco_rs::testing::prelude::*;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait,
    QueryFilter,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    auth_header, create_admin, create_user, insert_event, login, reload, row as event_row,
    TEST_PASSWORD,
};

const WEBHOOK_TEST_SECRET: &str = "test-only-mail-webhook-secret-0123456789abcdef";

#[tokio::test]
#[serial]
async fn webhook_hmac_verification_ses_ingestion_and_duplicate_lift_safety() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "suppression-admin@example.test").await;
        let member = create_user(&ctx, "bounced-user@example.test", TEST_PASSWORD, true).await;
        let complained_user =
            create_user(&ctx, "complainer@example.test", TEST_PASSWORD, true).await;

        // Opt complainer in to event_published with an explicit consented_at timestamp.
        let consented_at = (Utc::now() - Duration::days(10)).fixed_offset();
        notification_preferences::ActiveModel {
            user_id: Set(complained_user.id),
            notification_type: Set("event_published".to_string()),
            email_enabled: Set(true),
            consented_at: Set(Some(consented_at)),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_token = login(&request, &member.email, TEST_PASSWORD).await;
        let (ah_k, ah_v) = auth_header(&admin_token);
        let (uh_k, uh_v) = auth_header(&user_token);

        let admin_header_name = ah_k;
        let admin_header_val = ah_v;

        let now = Utc::now().timestamp();
        let bad_body = br#"not valid json at all"#;

        // 1. Missing / wrong / expired HMAC rejects BEFORE JSON parsing (401 invalid_webhook_signature).
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .text(String::from_utf8_lossy(bad_body))
            .await;
        assert_eq!(res.status_code(), 401);
        assert_eq!(res.json::<Value>()["error"], "invalid_webhook_signature");

        let expired_sig = sign_webhook_payload(WEBHOOK_TEST_SECRET, now - 400, bad_body);
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                expired_sig.parse::<header::HeaderValue>().unwrap(),
            )
            .text(String::from_utf8_lossy(bad_body))
            .await;
        assert_eq!(res.status_code(), 401);

        let wrong_sig =
            sign_webhook_payload("wrong-secret-0123456789abcdef0123456789", now, bad_body);
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                wrong_sig.parse::<header::HeaderValue>().unwrap(),
            )
            .text(String::from_utf8_lossy(bad_body))
            .await;
        assert_eq!(res.status_code(), 401);

        // 2. soft_bounce records delivery telemetry only without suppressing.
        let soft_json = serde_json::to_string(&json!({
            "provider_event_id": "evt-soft-1",
            "event_type": "soft_bounce",
            "email": "soft@example.test",
            "diagnostic_code": "452 4.2.2 Mailbox full"
        }))
        .unwrap();
        let soft_sig = sign_webhook_payload(WEBHOOK_TEST_SECRET, now, soft_json.as_bytes());
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                soft_sig.parse::<header::HeaderValue>().unwrap(),
            )
            .bytes(soft_json.into_bytes().into())
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        assert_eq!(res.json::<Value>()["suppressed"], 0);
        assert!(
            !suppressions_model::Model::is_suppressed(&ctx.db, "soft@example.test")
                .await
                .unwrap()
        );

        // 3. Batch canonical hard_bounce + complaint + SNS SES envelope + SubscriptionConfirmation no-op.
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = event_row(&ctx, &ev_pid).await;
        let notif_pid = Uuid::new_v4();
        let message_id = format!("<en-{notif_pid}@localhost>");
        let inserted_notif = email_notifications::ActiveModel {
            pid: Set(notif_pid),
            notification_type: Set("event_published".to_string()),
            user_id: Set(member.id),
            event_id: Set(Some(ev.id)),
            recipient_email: Set(member.email.clone()),
            dedupe_key: Set(format!("test-corr:{}", Uuid::new_v4())),
            status: Set("sent".to_string()),
            message_id: Set(Some(message_id.clone())),
            sent_at: Set(Some(Utc::now().fixed_offset())),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();

        let batch_body = serde_json::to_string(&json!({
            "events": [
                {
                    "provider_event_id": "evt-hard-1",
                    "event_type": "hard_bounce",
                    "email": "  BOUNCED-USER@example.test ",
                    "message_id": message_id.trim_matches(|c| c == '<' || c == '>'),
                    "diagnostic_code": "550 5.1.1 <bounced-user@example.test>: user unknown"
                },
                {
                    "provider_event_id": "evt-complaint-1",
                    "event_type": "complaint",
                    "email": complained_user.email,
                    "diagnostic_code": "feedback-loop abuse"
                }
            ]
        }))
        .unwrap();
        let sig = sign_webhook_payload(WEBHOOK_TEST_SECRET, now, batch_body.as_bytes());
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                sig.parse::<header::HeaderValue>().unwrap(),
            )
            .bytes(batch_body.as_bytes().to_vec().into())
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let ingest_body: Value = res.json();
        assert_eq!(ingest_body["recorded"], 2);
        assert_eq!(ingest_body["suppressed"], 2);
        assert_eq!(ingest_body["complaints"], 1);

        // Delivery event correlates email_notification_id cleanly and omits raw email.
        let hard_ev = email_delivery_events::Entity::find()
            .filter(email_delivery_events::Column::ProviderEventId.eq("evt-hard-1"))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("hard bounce event");
        assert_eq!(hard_ev.email_notification_id, Some(inserted_notif.id));
        assert!(hard_ev
            .diagnostic_code
            .as_deref()
            .unwrap()
            .contains("<redacted>"));
        assert!(!hard_ev.diagnostic_code.as_deref().unwrap().contains('@'));

        // Complaint automatically opted out event_published while preserving consented_at.
        let pref = notification_preferences::Entity::find()
            .filter(notification_preferences::Column::UserId.eq(complained_user.id))
            .filter(notification_preferences::Column::NotificationType.eq("event_published"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!pref.email_enabled);
        assert!(pref.consented_at.is_some());

        // SNS SubscriptionConfirmation returns 200 with 0 events without outbound network call.
        let sub_confirm = serde_json::to_string(&json!({
            "Type": "SubscriptionConfirmation",
            "SubscribeURL": "https://127.0.0.1:9/must-never-connect"
        }))
        .unwrap();
        let sub_sig = sign_webhook_payload(WEBHOOK_TEST_SECRET, now, sub_confirm.as_bytes());
        let res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                sub_sig.parse::<header::HeaderValue>().unwrap(),
            )
            .bytes(sub_confirm.into_bytes().into())
            .await;
        assert_eq!(res.status_code(), 200);
        assert_eq!(res.json::<Value>()["received"], 0);

        // 4. API-123 list & API-124 lift authz + duplicate provider_event_id lift safety.
        assert_eq!(
            request
                .get("/api/v1/admin/email-suppressions")
                .add_header(uh_k, uh_v)
                .await
                .status_code(),
            403
        );
        let list_res = request
            .get("/api/v1/admin/email-suppressions?status=active&q=bounced-user")
            .add_header(admin_header_name.clone(), admin_header_val.clone())
            .await;
        assert_eq!(list_res.status_code(), 200, "{}", list_res.text());
        assert_eq!(
            list_res.maybe_header(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let list_json: Value = list_res.json();
        assert_eq!(list_json["data"].as_array().unwrap().len(), 1);
        let supp_id = list_json["data"][0]["id"].as_str().unwrap().to_string();

        // Short lift_reason -> 400 validation_failed
        let bad_lift = request
            .post(&format!("/api/v1/admin/email-suppressions/{supp_id}/lift"))
            .add_header(admin_header_name.clone(), admin_header_val.clone())
            .json(&json!({ "lift_reason": "ok" }))
            .await;
        assert_eq!(bad_lift.status_code(), 400);

        // Valid lift -> 200 OK
        let lift_res = request
            .post(&format!("/api/v1/admin/email-suppressions/{supp_id}/lift"))
            .add_header(admin_header_name.clone(), admin_header_val.clone())
            .json(&json!({ "lift_reason": "Mailbox restored by recipient support team" }))
            .await;
        assert_eq!(lift_res.status_code(), 200, "{}", lift_res.text());
        assert_eq!(lift_res.json::<Value>()["active"], false);

        // Repeat lift -> 409 suppression_already_lifted
        let repeat_lift = request
            .post(&format!("/api/v1/admin/email-suppressions/{supp_id}/lift"))
            .add_header(admin_header_name.clone(), admin_header_val.clone())
            .json(&json!({ "lift_reason": "Duplicate lift click" }))
            .await;
        assert_eq!(repeat_lift.status_code(), 409);
        assert_eq!(
            repeat_lift.json::<Value>()["error"],
            "suppression_already_lifted"
        );

        // Replaying the EXACT same provider_event_id must NOT re-suppress!
        let replay_sig = sign_webhook_payload(WEBHOOK_TEST_SECRET, now, batch_body.as_bytes());
        let replay_res = request
            .post("/api/v1/webhooks/email/delivery-events")
            .add_header(
                WEBHOOK_SIGNATURE_HEADER
                    .parse::<header::HeaderName>()
                    .unwrap(),
                replay_sig.parse::<header::HeaderValue>().unwrap(),
            )
            .bytes(batch_body.into_bytes().into())
            .await;
        assert_eq!(replay_res.status_code(), 200);
        assert_eq!(replay_res.json::<Value>()["duplicates"], 2);
        assert!(
            !suppressions_model::Model::is_suppressed(&ctx.db, &member.email)
                .await
                .unwrap()
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn pre_smtp_gates_smtp_5xx_capture_and_ops_breaches() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ops-supp-admin@example.test").await;
        let target = create_user(&ctx, "dead-mailbox@example.test", TEST_PASSWORD, true).await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let (ah_k, ah_v) = auth_header(&admin_token);

        // 1. Synchronous SMTP 5xx capture records hard_bounce with redacted diagnostic.
        record_smtp_permanent_bounce(
            &ctx.db,
            &target.email,
            None,
            None,
            Some("550 5.1.1 <dead-mailbox@example.test> disabled"),
            "test-smtp-1",
        )
        .await
        .unwrap();
        let supp_row = email_suppressions::Entity::find()
            .filter(email_suppressions::Column::EmailNormalized.eq(&target.email))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("suppressed row");
        assert!(supp_row.active);
        assert_eq!(supp_row.source, "smtp_5xx");

        // 2. Public /auth/forgot-password still returns 202 Accepted (zero enumeration), while
        // auth_email::issue_token classifies StaleReason::EmailSuppressed.
        let forgot = request
            .post("/api/v1/auth/forgot-password")
            .json(&json!({ "email": target.email }))
            .await;
        assert_eq!(forgot.status_code(), 202);
        let refreshed = reload(&ctx, target.id).await;
        let outcome = auth_email::issue_token(
            &ctx,
            &AuthEmailArgs {
                user_id: refreshed.id,
                kind: AuthEmailKind::PasswordReset,
                generation: refreshed.password_reset_generation,
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            IssueOutcome::Stale {
                reason: StaleReason::EmailSuppressed,
                ..
            }
        ));

        // 3. recheck_and_render skips with SKIP_EMAIL_SUPPRESSED and API-48 retry returns 409.
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev = event_row(&ctx, &ev_pid).await;
        let pending_row = email_notifications::ActiveModel {
            pid: Set(Uuid::new_v4()),
            notification_type: Set("event_cancelled".to_string()),
            user_id: Set(target.id),
            event_id: Set(Some(ev.id)),
            recipient_email: Set(target.email.clone()),
            dedupe_key: Set(format!("test-recheck:{}", Uuid::new_v4())),
            status: Set("pending".to_string()),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();
        // Cancel event briefly so only suppression check runs after event check on event_cancelled.
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'test cancel' WHERE id = {}",
                ev.id
            ))
            .await
            .unwrap();
        let settings = AppSettings::get(&ctx).unwrap();
        let lease = Uuid::new_v4();
        let claimed = email_svc::claim(&ctx.db, &settings.notifications, pending_row.id, lease)
            .await
            .unwrap()
            .expect("claimed");
        let prep = email_svc::recheck_and_render(&ctx.db, &settings, &claimed)
            .await
            .unwrap();
        assert!(matches!(prep, Prepared::Skip(SKIP_EMAIL_SUPPRESSED)));

        // Failed row retry (`API-48`) + manual resend (`API-106`) + dispatch (`API-105`) -> 409 recipient_email_suppressed
        let failed_row = email_notifications::ActiveModel {
            notification_type: Set("event_cancelled".to_string()),
            user_id: Set(target.id),
            event_id: Set(Some(ev.id)),
            recipient_email: Set(target.email.clone()),
            dedupe_key: Set(format!("test-fail:{}", Uuid::new_v4())),
            status: Set("failed".to_string()),
            failed_at: Set(Some(Utc::now().fixed_offset())),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();
        let failed_pid = failed_row.pid;

        let retry_res = request
            .post(&format!("/api/v1/admin/email-notifications/{failed_pid}/retry"))
            .add_header(ah_k.clone(), ah_v.clone())
            .await;
        assert_eq!(retry_res.status_code(), 409, "retry body: {}", retry_res.text());
        assert_eq!(retry_res.json::<Value>()["error"], "recipient_email_suppressed");

        let resend_res = request
            .post(&format!("/api/v1/admin/email-notifications/{failed_pid}/resend"))
            .add_header(ah_k.clone(), ah_v.clone())
            .await;
        assert_eq!(resend_res.status_code(), 409, "resend body: {}", resend_res.text());
        assert_eq!(resend_res.json::<Value>()["error"], "recipient_email_suppressed");

        let dispatch_res = request
            .post("/api/v1/admin/emails/dispatch")
            .add_header(ah_k.clone(), ah_v.clone())
            .json(&json!({
                "email_type": "password_reset",
                "scope": "single_user",
                "user_id": target.pid
            }))
            .await;
        assert_eq!(dispatch_res.status_code(), 409, "dispatch body: {}", dispatch_res.text());
        assert_eq!(dispatch_res.json::<Value>()["error"], "recipient_email_suppressed");

        // 4. OpsSnapshot reports 24h hard bounces & complaint breaches (>5 bounces and >0 complaints).
        for idx in 0..5 {
            record_smtp_permanent_bounce(
                &ctx.db,
                &format!("bounce-{idx}@example.test"),
                None,
                None,
                Some("550 unknown"),
                &format!("ops-test-b-{idx}"),
            )
            .await
            .unwrap();
        }
        email_delivery_events::ActiveModel {
            pid: Set(Uuid::new_v4()),
            provider_event_id: Set("ops-complaint-1".to_string()),
            event_type: Set("complaint".to_string()),
            email_sha256: Set("a".repeat(64)),
            occurred_at: Set(Utc::now().fixed_offset()),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await
        .unwrap();

        let snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert_eq!(snap.email_bounces_24h, 6);
        assert_eq!(snap.email_complaints_24h, 1);
        let breaches = snap.breaches();
        assert!(breaches.contains(&"email_bounces_24h_gt_5"));
        assert!(breaches.contains(&"email_complaints_24h_gt_0"));

        let total_events = email_delivery_events::Entity::find().count(&ctx.db).await.unwrap();
        assert!(total_events >= 7);
    })
    .await;
}
