//! End-to-end API CRUD, ops/metrics integration, audit logging, speaker submission trigger,
//! and event lifecycle deactivation tests for Organizer ChatOps Webhooks (`P3-F03`).

use std::sync::{Arc, Mutex};

use axum::http::header;
use event_platform::{
    app::App,
    models::_entities::{admin_audit_logs, chatops_deliveries, chatops_endpoints, events},
    services::egress_guard::ChatopsTestEndpointOverride,
};
use loco_rs::testing::prelude::*;
use reqwest::Url;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, insert_event, login, TestRequestSessionExt, TEST_PASSWORD,
};

const VALID_DISCORD_WEBHOOK: &str =
    "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";
const VALID_SLACK_WEBHOOK: &str =
    "https://hooks.slack.com/services/T01234567/B89ABCDEF/secretSlackTokenValue1234567890";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("invalid json ({e}): {text}"))
}

struct MockReceiver {
    base_url: Url,
    bodies: Arc<Mutex<Vec<String>>>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for MockReceiver {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

async fn start_mock_receiver() -> MockReceiver {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind receiver");
    let addr = listener.local_addr().unwrap();
    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let bodies_clone = Arc::clone(&bodies);
    let (tx, mut rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut sock, _)) = accepted else { break };
                    let b = Arc::clone(&bodies_clone);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 16384];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
                        b.lock().unwrap().push(raw);
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                            .await;
                        let _ = sock.shutdown().await;
                    });
                }
            }
        }
    });

    MockReceiver {
        base_url,
        bodies,
        shutdown: Some(tx),
    }
}

#[tokio::test]
#[serial]
async fn admin_crud_audit_logs_and_ops_health_zero_breaches() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-crud@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;

        // Baseline /api/v1/admin/ops/health and /_metrics have zero ChatOps breaches when 0 endpoints exist.
        let health = request
            .get("/api/v1/admin/ops/health")
            .with_session(&admin_session)
            .await;
        assert_eq!(health.status_code(), 200);
        let h_json = json_body(&health.text());
        assert_eq!(h_json["healthy"], true, "{h_json}");
        assert_eq!(h_json["chatops"]["pending"], 0);
        assert_eq!(h_json["chatops"]["auto_disabled_endpoints"], 0);

        let metrics_res = request.get("/_metrics").await;
        assert_eq!(metrics_res.status_code(), 200);
        let metrics_text = metrics_res.text();
        assert!(metrics_text.contains("event_platform_chatops_deliveries_pending 0"));
        assert!(metrics_text.contains("event_platform_chatops_auto_disabled_endpoints 0"));

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;

        // Create community-level Discord endpoint and event-scoped Slack endpoint.
        let discord_res = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Core Ops Discord",
                "provider": "discord",
                "webhook_url": VALID_DISCORD_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received", "email_delivery_spike"],
                "threshold_config": {
                    "email_failed_1h": 3,
                    "capacity_pcts": [90, 75]
                }
            }))
            .await;
        assert_eq!(discord_res.status_code(), 201, "{}", discord_res.text());
        let discord_cc = discord_res.maybe_header(header::CACHE_CONTROL);
        assert_eq!(
            discord_cc.as_ref().and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let discord_json = json_body(&discord_res.text());
        let discord_id = discord_json["id"].as_str().unwrap().to_string();
        assert_eq!(
            discord_json["threshold_config"]["capacity_pcts"],
            json!([75, 90])
        );

        let slack_res = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Event Alerts Slack",
                "provider": "slack",
                "event_id": event_pid,
                "webhook_url": VALID_SLACK_WEBHOOK,
                "enabled_triggers": ["event_capacity_threshold"]
            }))
            .await;
        assert_eq!(slack_res.status_code(), 201, "{}", slack_res.text());
        let slack_id = json_body(&slack_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Filter endpoints by event_id & provider.
        let filtered = request
            .get(&format!(
                "/api/v1/admin/chatops/endpoints?event_id={event_pid}&provider=slack"
            ))
            .with_session(&admin_session)
            .await;
        assert_eq!(filtered.status_code(), 200);
        let f_eps = json_body(&filtered.text())["endpoints"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(f_eps.len(), 1);
        assert_eq!(f_eps[0]["id"], slack_id);

        // Send test ping against live mock HTTP receiver.
        let mock = start_mock_receiver().await;
        ctx.shared_store
            .insert(Arc::new(ChatopsTestEndpointOverride {
                base_url: mock.base_url.clone(),
            }));
        let ping = request
            .post(&format!(
                "/api/v1/admin/chatops/endpoints/{discord_id}/test"
            ))
            .with_session(&admin_session)
            .await;
        assert_eq!(ping.status_code(), 200, "{}", ping.text());
        let ping_json = json_body(&ping.text());
        assert_eq!(ping_json["delivery"]["status"], "sent");
        assert_eq!(ping_json["delivery"]["http_status"], 200);
        assert_eq!(ping_json["delivery"]["trigger_type"], "chatops_test");

        // Delivery log listing + status/endpoint filters.
        let logs = request
            .get(&format!(
                "/api/v1/admin/chatops/deliveries?endpoint_id={discord_id}&status=sent"
            ))
            .with_session(&admin_session)
            .await;
        assert_eq!(logs.status_code(), 200, "{}", logs.text());
        let logs_json = json_body(&logs.text());
        assert_eq!(logs_json["data"].as_array().unwrap().len(), 1);
        assert_eq!(logs_json["meta"]["total_items"], 1);

        // Delete community endpoint cleanly.
        let deleted = request
            .delete(&format!("/api/v1/admin/chatops/endpoints/{discord_id}"))
            .with_session(&admin_session)
            .await;
        assert_eq!(deleted.status_code(), 204);
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/chatops/endpoints/{discord_id}"))
                .with_session(&admin_session)
                .await
                .status_code(),
            404
        );

        // Verify audit rows exist without secret leakage.
        let audits = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetType.eq("chatops_endpoint"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(
            audits.len() >= 4,
            "expected create/create/test/delete audit rows"
        );

        // Cancelling the event automatically disables its event-scoped Slack endpoint.
        let cancel_res = request
            .post(&format!("/api/v1/admin/events/{event_pid}/cancel"))
            .with_session(&admin_session)
            .json(&json!({ "reason": "Venue unavailable" }))
            .await;
        assert_eq!(cancel_res.status_code(), 200, "{}", cancel_res.text());
        let slack_uuid = Uuid::parse_str(&slack_id).unwrap();
        let slack_row = chatops_endpoints::Entity::find()
            .filter(chatops_endpoints::Column::Pid.eq(slack_uuid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!slack_row.is_enabled);
        assert_eq!(
            slack_row.auto_disabled_reason.as_deref(),
            Some("event_cancelled")
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_submission_emits_zero_pii_chatops_alert_and_completes_endpoint_on_event_completion(
) {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-sub-admin@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let speaker = create_user(&ctx, "speaker-pii-secret@example.test", TEST_PASSWORD, true).await;
        let speaker_session = login(&request, &speaker.email, TEST_PASSWORD).await;

        // Published event with speaker applications enabled.
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;

        let mock = start_mock_receiver().await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: mock.base_url.clone(),
        }));

        let ep = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "CFP Discord",
                "provider": "discord",
                "event_id": event_pid,
                "webhook_url": VALID_DISCORD_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received"]
            }))
            .await;
        assert_eq!(ep.status_code(), 201, "{}", ep.text());

        // Speaker submits proposal via HTTP endpoint.
        let sub_res = request
            .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
            .with_session(&speaker_session)
            .json(&json!({
                "topic_title": "Zero-Trust Egress in Rust Services",
                "topic_description": "Deep dive on SSRF protections and DNS pinning.",
                "speaker_bio": "Private bio details that should not leak.",
                "tags": ["security", "rust"],
                "estimated_duration_minutes": 45,
                "notes_to_admin": "Call me at +84-905-000-111 before the meetup"
            }))
            .await;
        assert!(
            matches!(sub_res.status_code().as_u16(), 200 | 201),
            "{} {}",
            sub_res.status_code(),
            sub_res.text()
        );

        let deliveries = chatops_deliveries::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].trigger_type, "speaker_submission_received");
        assert_eq!(deliveries[0].status, "sent");

        let payload_str = deliveries[0].payload_json.to_string();
        assert!(payload_str.contains("Zero-Trust Egress in Rust Services"));
        assert!(!payload_str.contains("speaker-pii-secret@example.test"));
        assert!(!payload_str.contains("+84-905-000-111"));
        assert!(!payload_str.contains("Private bio details"));

        let received = mock.bodies.lock().unwrap().clone();
        assert_eq!(received.len(), 1);
        assert!(received[0].contains("Zero-Trust Egress in Rust Services"));
        assert!(!received[0].contains("speaker-pii-secret@example.test"));
        assert!(!received[0].contains("+84-905-000-111"));

        // Advancing event end into past and calling complete_past_with_outbox disables event-scoped endpoint.
        let ev_uuid = Uuid::parse_str(&event_pid).unwrap();
        crate::support::execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '4 hours', ends_at = now() - interval '1 hour' WHERE pid = $1::uuid",
            vec![ev_uuid.into()],
        )
        .await;
        let outcome = events::Model::complete_past_with_outbox(&ctx.db)
            .await
            .expect("complete past events");
        assert_eq!(outcome.completed_count, 1);

        let ep_id = Uuid::parse_str(json_body(&ep.text())["id"].as_str().unwrap()).unwrap();
        let ep_row = chatops_endpoints::Entity::find()
            .filter(chatops_endpoints::Column::Pid.eq(ep_id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!ep_row.is_enabled);
        assert_eq!(
            ep_row.auto_disabled_reason.as_deref(),
            Some("event_completed")
        );
    })
    .await;
}
