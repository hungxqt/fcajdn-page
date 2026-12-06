//! Backend security, SSRF egress guard, AES-256-GCM encryption, RBAC `403`, rate limit `429`,
//! and Telegram token redaction integration tests for Organizer ChatOps Webhooks (`P3-F03`).

use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
};

use axum::http::header;
use event_platform::{
    app::App,
    models::_entities::{chatops_deliveries, chatops_endpoints},
    services::{
        chatops::crypto::{open_secret, ChatopsEncryptionKey},
        egress_guard::{
            build_telegram_send_url, dispatch_json, validate_resolved_addrs,
            ChatopsTestEndpointOverride, EgressProvider,
        },
    },
    settings::{AppSettings, BucketRule, Secret},
};
use loco_rs::{testing::prelude::*, TestServer};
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
    create_admin, create_user, execute, insert_event, log_capture, login, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

const VALID_DISCORD_WEBHOOK: &str =
    "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";
const VALID_SLACK_WEBHOOK: &str =
    "https://hooks.slack.com/services/T01234567/B89ABCDEF/secretSlackTokenValue1234567890";
const VALID_TG_TOKEN: &str = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("invalid json ({e}): {text}"))
}

struct ScriptedMockServer {
    base_url: Url,
    #[allow(dead_code)]
    captured_requests: Arc<Mutex<Vec<String>>>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for ScriptedMockServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

async fn start_scripted_server(raw_http_response: &str) -> ScriptedMockServer {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock listener");
    let addr = listener.local_addr().expect("mock local_addr");
    let base_url = Url::parse(&format!("http://{addr}")).expect("mock url");
    let captured_requests = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = Arc::clone(&captured_requests);
    let resp_bytes: Arc<[u8]> = raw_http_response.as_bytes().into();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((mut sock, _)) = accepted else { break };
                    let cap = Arc::clone(&captured_clone);
                    let resp = Arc::clone(&resp_bytes);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 8192];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req_text = String::from_utf8_lossy(&buf[..n]).into_owned();
                        cap.lock().expect("mock cap").push(req_text);
                        let _ = sock.write_all(&resp).await;
                        let _ = sock.shutdown().await;
                    });
                }
            }
        }
    });

    ScriptedMockServer {
        base_url,
        captured_requests,
        shutdown: Some(shutdown_tx),
    }
}

async fn assign_event_staff(
    request: &TestServer,
    admin: &TestSession,
    event_pid: &str,
    user_pid: Uuid,
    staff_role: &str,
) {
    let resp = request
        .post(&format!("/api/v1/admin/events/{event_pid}/staff"))
        .with_session(admin)
        .json(&json!({ "user_id": user_pid, "staff_role": staff_role }))
        .await;
    assert!(
        matches!(resp.status_code().as_u16(), 200 | 201),
        "staff assign failed: {} {}",
        resp.status_code(),
        resp.text()
    );
}

#[tokio::test]
#[serial]
async fn rbac_enforces_active_admin_only_for_all_chatops_routes() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-sec-admin@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;

        let member = create_user(&ctx, "chatops-member@example.test", TEST_PASSWORD, true).await;
        let member_session = login(&request, &member.email, TEST_PASSWORD).await;

        let co_org = create_user(&ctx, "chatops-coorg@example.test", TEST_PASSWORD, true).await;
        let co_org_session = login(&request, &co_org.email, TEST_PASSWORD).await;

        let check_in = create_user(&ctx, "chatops-checkin@example.test", TEST_PASSWORD, true).await;
        let check_in_session = login(&request, &check_in.email, TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        assign_event_staff(
            &request,
            &admin_session,
            &event_pid,
            co_org.pid,
            "co_organizer",
        )
        .await;
        assign_event_staff(
            &request,
            &admin_session,
            &event_pid,
            check_in.pid,
            "check_in_staff",
        )
        .await;

        let created = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "RBAC Endpoint",
                "provider": "discord",
                "webhook_url": VALID_DISCORD_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received"]
            }))
            .await;
        assert_eq!(created.status_code(), 201, "{}", created.text());
        let ep_id = json_body(&created.text())["id"]
            .as_str()
            .expect("endpoint uuid")
            .to_string();

        // Anonymous calls rejected with 401.
        assert_eq!(
            request
                .get("/api/v1/admin/chatops/endpoints")
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get("/api/v1/admin/chatops/deliveries")
                .await
                .status_code(),
            401
        );

        // Regular user, event co_organizer, and check_in_staff all rejected with 403 on every route.
        for non_admin in [&member_session, &co_org_session, &check_in_session] {
            assert_eq!(
                request
                    .get("/api/v1/admin/chatops/endpoints")
                    .with_session(non_admin)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .post("/api/v1/admin/chatops/endpoints")
                    .with_session(non_admin)
                    .json(&json!({
                        "name": "Unauthorized",
                        "provider": "slack",
                        "webhook_url": VALID_SLACK_WEBHOOK,
                        "enabled_triggers": ["speaker_submission_received"]
                    }))
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get(&format!("/api/v1/admin/chatops/endpoints/{ep_id}"))
                    .with_session(non_admin)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .patch(&format!("/api/v1/admin/chatops/endpoints/{ep_id}"))
                    .with_session(non_admin)
                    .json(&json!({ "name": "Hacked" }))
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .post(&format!("/api/v1/admin/chatops/endpoints/{ep_id}/test"))
                    .with_session(non_admin)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .delete(&format!("/api/v1/admin/chatops/endpoints/{ep_id}"))
                    .with_session(non_admin)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get("/api/v1/admin/chatops/deliveries")
                    .with_session(non_admin)
                    .await
                    .status_code(),
                403
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn ssrf_matrix_and_encryption_at_rest_and_no_secret_echo() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-ssrf-admin@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;

        // 1. All disallowed schemes, non-443 ports, userinfo, raw IP literals, and foreign hosts fail 400 chatops_egress_blocked.
        let blocked_urls = [
            "http://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD",
            "https://discord.com:8443/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD",
            "https://127.0.0.1/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD",
            "https://169.254.169.254/latest/meta-data/",
            "https://[::1]/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD",
            "https://discord.com@evil.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD",
            "https://evil.com/hooks.slack.com/services/T01234567/B89ABCDEF/secretSlackTokenValue1234567890",
        ];
        for bad_url in blocked_urls {
            let res = request
                .post("/api/v1/admin/chatops/endpoints")
                .with_session(&admin_session)
                .json(&json!({
                    "name": "SSRF Reject",
                    "provider": "discord",
                    "webhook_url": bad_url,
                    "enabled_triggers": ["speaker_submission_received"]
                }))
                .await;
            assert_eq!(res.status_code(), 400, "url={bad_url}: {}", res.text());
            assert_eq!(
                json_body(&res.text())["error"],
                "chatops_egress_blocked",
                "url={bad_url}"
            );
        }

        // 2. DNS mock / IP blocklist validation rejects RFC1918, Docker bridge, CGNAT, IMDS, loopback, ULA, IPv4-mapped.
        for bad_ip_str in [
            "10.0.0.5",
            "172.17.0.2",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "127.0.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:169.254.169.254",
        ] {
            let ip: IpAddr = bad_ip_str.parse().unwrap();
            assert!(
                validate_resolved_addrs(&[SocketAddr::new(ip, 443)]).is_err(),
                "must reject {bad_ip_str}"
            );
        }

        // 3. Valid endpoint encrypts secret at rest and never returns plaintext in list/detail.
        let created = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Core Discord",
                "provider": "discord",
                "webhook_url": VALID_DISCORD_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received", "email_delivery_spike"]
            }))
            .await;
        assert_eq!(created.status_code(), 201, "{}", created.text());
        let created_text = created.text();
        assert!(!created_text.contains("abcdefghijklmnopqrstuvwxyz1234567890ABCD"));
        let created_json = json_body(&created_text);
        let ep_pid = Uuid::parse_str(created_json["id"].as_str().unwrap()).unwrap();
        assert_eq!(
            created_json["secret_hint"],
            "https://discord.com/api/webhooks/1234…/••••"
        );

        let db_row = chatops_endpoints::Entity::find()
            .filter(chatops_endpoints::Column::Pid.eq(ep_pid))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("endpoint stored in db");
        assert_eq!(db_row.secret_nonce.len(), 12);
        assert_ne!(db_row.secret_ciphertext, VALID_DISCORD_WEBHOOK.as_bytes());

        // Cross-row ciphertext transplantation fails AAD check.
        let settings = AppSettings::get(&ctx).unwrap();
        let key = ChatopsEncryptionKey::from_settings(&settings.chatops).unwrap();
        assert_eq!(
            open_secret(&key, ep_pid, &db_row.secret_ciphertext, &db_row.secret_nonce)
                .unwrap()
                .expose(),
            VALID_DISCORD_WEBHOOK
        );
        assert!(open_secret(
            &key,
            Uuid::new_v4(),
            &db_row.secret_ciphertext,
            &db_row.secret_nonce
        )
        .is_err());

        // Detail & list responses never leak plaintext URL.
        let list_res = request
            .get("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .await;
        assert_eq!(list_res.status_code(), 200);
        assert!(!list_res.text().contains("abcdefghijklmnopqrstuvwxyz1234567890ABCD"));

        let detail_res = request
            .get(&format!("/api/v1/admin/chatops/endpoints/{ep_pid}"))
            .with_session(&admin_session)
            .await;
        assert_eq!(detail_res.status_code(), 200);
        assert!(!detail_res.text().contains("abcdefghijklmnopqrstuvwxyz1234567890ABCD"));

        // Rotate secret generates a fresh nonce and ciphertext.
        let new_discord =
            "https://discord.com/api/webhooks/999988887777666655/rotatedSecretTokenValue1234567890ABC";
        let rotated = request
            .patch(&format!("/api/v1/admin/chatops/endpoints/{ep_pid}"))
            .with_session(&admin_session)
            .json(&json!({ "webhook_url": new_discord }))
            .await;
        assert_eq!(rotated.status_code(), 200, "{}", rotated.text());
        assert!(!rotated.text().contains("rotatedSecretTokenValue"));
        let db_row_after = chatops_endpoints::Entity::find()
            .filter(chatops_endpoints::Column::Pid.eq(ep_pid))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(db_row_after.secret_nonce, db_row.secret_nonce);
        assert_ne!(db_row_after.secret_ciphertext, db_row.secret_ciphertext);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn telegram_token_redacted_from_logs_and_redirect_ssrf_blocked() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-tg-redact@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;

        // 1. Egress guard unit + real loopback 302 redirect test: redirect to IMDS must be refused.
        let redirect_target = start_scripted_server(
            "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        let redirect_override = ChatopsTestEndpointOverride {
            base_url: redirect_target.base_url.clone(),
        };
        let err = dispatch_json(
            EgressProvider::Discord,
            VALID_DISCORD_WEBHOOK,
            &json!({ "content": "ping" }),
            std::time::Duration::from_secs(2),
            std::time::Duration::from_secs(3),
            Some(&redirect_override),
        )
        .await
        .expect_err("302 redirect must be blocked");
        assert_eq!(err.0, "redirect_blocked");

        // 2. Echoed Telegram token error body and logs never contain raw bot token!
        let leaking_url = build_telegram_send_url(VALID_TG_TOKEN).unwrap();
        let err_payload = format!("Not Found at {leaking_url}");
        let err_http = format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err_payload}",
            err_payload.len()
        );
        let error_mock = start_scripted_server(&err_http).await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: error_mock.base_url.clone(),
        }));

        log_capture::start();
        let created = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Telegram Ops",
                "provider": "telegram",
                "telegram_bot_token": VALID_TG_TOKEN,
                "telegram_chat_id": -1001234567890i64,
                "telegram_thread_id": 12,
                "enabled_triggers": ["speaker_submission_received"]
            }))
            .await;
        assert_eq!(created.status_code(), 201, "{}", created.text());
        let ep_pid = json_body(&created.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let ping = request
            .post(&format!("/api/v1/admin/chatops/endpoints/{ep_pid}/test"))
            .with_session(&admin_session)
            .await;
        let captured = log_capture::stop();
        assert_eq!(ping.status_code(), 200, "{}", ping.text());

        let ping_text = ping.text();
        assert!(!ping_text.contains(VALID_TG_TOKEN), "{ping_text}");
        assert!(!ping_text.contains("AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
        assert!(!captured.contains(VALID_TG_TOKEN), "bot token leaked into logs!");
        assert!(!captured.contains("AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));

        let deliv_row = chatops_deliveries::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("delivery persisted");
        let err_sum = deliv_row.error_summary.unwrap_or_default();
        assert!(!err_sum.contains(VALID_TG_TOKEN), "{err_sum}");
        assert!(!err_sum.contains("AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn rate_limit_endpoint_cap_disabled_ping_and_missing_key_guards() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-limits@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;

        // Event-scoped endpoint must reject community-only email_delivery_spike trigger.
        let bad_scope = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Bad Event Spike",
                "provider": "slack",
                "event_id": event_pid,
                "webhook_url": VALID_SLACK_WEBHOOK,
                "enabled_triggers": ["email_delivery_spike"]
            }))
            .await;
        assert_eq!(bad_scope.status_code(), 400, "{}", bad_scope.text());

        // Disabled endpoint returns 409 chatops_endpoint_disabled on test-ping.
        let disabled_ep = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "Paused Slack",
                "provider": "slack",
                "webhook_url": VALID_SLACK_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received"],
                "is_enabled": false
            }))
            .await;
        assert_eq!(disabled_ep.status_code(), 201, "{}", disabled_ep.text());
        let disabled_pid = json_body(&disabled_ep.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let ping_disabled = request
            .post(&format!("/api/v1/admin/chatops/endpoints/{disabled_pid}/test"))
            .with_session(&admin_session)
            .await;
        assert_eq!(ping_disabled.status_code(), 409);
        assert_eq!(
            json_body(&ping_disabled.text())["error"],
            "chatops_endpoint_disabled"
        );

        // Enforce max 20 endpoints -> 21st returns 409 chatops_endpoint_limit_reached.
        for i in 1..20 {
            let pid = Uuid::new_v4();
            execute(
                &ctx,
                "INSERT INTO chatops_endpoints (pid, name, provider, secret_ciphertext, secret_nonce, secret_hint, enabled_triggers, created_by)
                 VALUES ($1, $2, 'slack', '\\xdeadbeef', '\\x0102030405060708090a0b0c', 'https://hooks.slack.com/services/T01…/••••/••••', ARRAY['speaker_submission_received'], $3)",
                vec![pid.into(), format!("Filler {i}").into(), admin.id.into()],
            )
            .await;
        }
        let twenty_first = request
            .post("/api/v1/admin/chatops/endpoints")
            .with_session(&admin_session)
            .json(&json!({
                "name": "21st Endpoint",
                "provider": "slack",
                "webhook_url": VALID_SLACK_WEBHOOK,
                "enabled_triggers": ["speaker_submission_received"]
            }))
            .await;
        assert_eq!(twenty_first.status_code(), 409, "{}", twenty_first.text());
        assert_eq!(
            json_body(&twenty_first.text())["error"],
            "chatops_endpoint_limit_reached"
        );

        // Tighten test-ping rate limit in shared settings and re-enable endpoint #1 -> 3rd rapid ping gets 429.
        let mut custom = (*AppSettings::get(&ctx).unwrap()).clone();
        custom.http_rate_limit.chatops_test_ping = BucketRule::new(2, 2);
        ctx.shared_store.insert(Arc::new(custom.clone()));

        let ok_mock = start_scripted_server(
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
        )
        .await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: ok_mock.base_url.clone(),
        }));

        let re_enabled = request
            .patch(&format!("/api/v1/admin/chatops/endpoints/{disabled_pid}"))
            .with_session(&admin_session)
            .json(&json!({ "is_enabled": true }))
            .await;
        assert_eq!(re_enabled.status_code(), 200);

        for _ in 0..2 {
            let res = request
                .post(&format!("/api/v1/admin/chatops/endpoints/{disabled_pid}/test"))
                .with_session(&admin_session)
                .await;
            assert_eq!(res.status_code(), 200, "{}", res.text());
        }
        let limited = request
            .post(&format!("/api/v1/admin/chatops/endpoints/{disabled_pid}/test"))
            .with_session(&admin_session)
            .await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert!(limited.maybe_header(header::RETRY_AFTER).is_some());
        assert_eq!(json_body(&limited.text())["error"], "rate_limited");

        // Missing encryption key yields 503 chatops_encryption_not_configured.
        execute(&ctx, "DELETE FROM http_rate_limits", vec![]).await;
        let mut no_key = custom;
        no_key.http_rate_limit.chatops_test_ping = BucketRule::new(50, 50);
        no_key.chatops.encryption_key = Secret::default();
        ctx.shared_store.insert(Arc::new(no_key));
        let unconfigured = request
            .post(&format!("/api/v1/admin/chatops/endpoints/{disabled_pid}/test"))
            .with_session(&admin_session)
            .await;
        assert_eq!(unconfigured.status_code(), 503, "{}", unconfigured.text());
        assert_eq!(
            json_body(&unconfigured.text())["error"],
            "chatops_encryption_not_configured"
        );
    })
    .await;
}
