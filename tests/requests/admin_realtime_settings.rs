//! Integration tests for Centralized Realtime Feature Flags:
//! - Public non-sensitive `GET /api/v1/config/realtime`
//! - Admin RBAC, strict validation, Postgres persistence, and audit logging on `/api/v1/admin/settings/realtime`
//! - Global kill switch closing active SSE streams & returning `503` while REST keeps working
//! - Module-level suppression vs re-enablement & propagation across sessions

use std::{net::SocketAddr, time::Duration};

use axum::http::header::{CACHE_CONTROL, RETRY_AFTER};
use event_platform::{
    app::App,
    services::realtime::{self, EventAudience, RealtimeFeatureConfig, RealtimeModule},
};
use loco_rs::{boot::BootResult, testing::prelude::*};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::time::{sleep, timeout};

use crate::support::{
    app_server, create_admin, create_session_for_user, create_user, execute, insert_event, login,
    row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn spawn_http_router(boot: &BootResult) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral SSE listener");
    let addr = listener.local_addr().expect("listener addr");
    let router = boot.router.clone().expect("boot router");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    (addr, handle)
}

async fn open_sse(
    client: &reqwest::Client,
    addr: SocketAddr,
    session: Option<&TestSession>,
) -> reqwest::Response {
    let mut req = client.get(format!("http://{addr}/api/v1/events/stream"));
    if let Some(s) = session {
        req = req.header("cookie", s.cookie_value());
    }
    req.send().await.expect("GET /api/v1/events/stream")
}

async fn read_sse_event_named(
    resp: &mut reqwest::Response,
    buf: &mut String,
    target_event: &str,
    wait: Duration,
) -> Option<String> {
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        while let Some(idx) = buf.find("\n\n") {
            let raw = buf[..idx].to_string();
            buf.drain(..idx + 2);
            let mut ev_name = None;
            let mut data_lines = Vec::new();
            for line in raw.lines() {
                if let Some(ev) = line.strip_prefix("event:") {
                    ev_name = Some(ev.trim().to_string());
                } else if let Some(d) = line.strip_prefix("data:") {
                    data_lines.push(d.trim_start().to_string());
                }
            }
            if ev_name.as_deref() == Some(target_event) {
                return Some(data_lines.join("\n"));
            }
        }
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match timeout(left, resp.chunk()).await {
            Ok(Ok(Some(bytes))) => {
                buf.push_str(&String::from_utf8_lossy(&bytes).replace("\r\n", "\n"));
            }
            _ => return None,
        }
    }
    None
}

async fn expect_sse_eof(resp: &mut reqwest::Response, buf: &mut String, wait: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match timeout(left, resp.chunk()).await {
            Ok(Ok(None)) => return true,
            Ok(Ok(Some(bytes))) => {
                buf.push_str(&String::from_utf8_lossy(&bytes).replace("\r\n", "\n"));
            }
            _ => return false,
        }
    }
    false
}

#[tokio::test]
#[serial]
async fn public_config_and_admin_realtime_flags_rbac_persistence_and_audit() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "rt-flag-admin@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let regular = create_user(&ctx, "rt-flag-user@example.test", TEST_PASSWORD, true).await;
        let regular_session = login(&request, &regular.email, TEST_PASSWORD).await;

        let unverified_admin =
            create_user(&ctx, "rt-flag-unv-admin@example.test", TEST_PASSWORD, false).await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![unverified_admin.id.into()],
        )
        .await;
        let unverified_session = create_session_for_user(&ctx, &unverified_admin).await;

        // 1. Public config works anonymously, defaults to disabled on fresh boot, returns no-store, and omits admin metadata.
        let pub_res = request.get("/api/v1/config/realtime").await;
        assert_eq!(pub_res.status_code(), 200, "{}", pub_res.text());
        assert_eq!(pub_res.header(CACHE_CONTROL).to_str().unwrap(), "no-store");
        let pub_json = json_body(&pub_res.text());
        assert_eq!(pub_json["enabled"], false);
        let pub_obj = pub_json.as_object().unwrap();
        let mut keys: Vec<&str> = pub_obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["enabled", "modules", "version"]);
        assert_eq!(pub_json["modules"].as_object().unwrap().len(), 14);
        assert!(pub_json["modules"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v == &json!(false)));

        // 2. RBAC enforcement on admin endpoints.
        assert_eq!(
            request
                .get("/api/v1/admin/settings/realtime")
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .get("/api/v1/admin/settings/realtime")
                .with_session(&regular_session)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch("/api/v1/admin/settings/realtime")
                .with_session(&regular_session)
                .json(&json!({ "enabled": false }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch("/api/v1/admin/settings/realtime")
                .with_session(&unverified_session)
                .json(&json!({ "enabled": false }))
                .await
                .status_code(),
            403
        );

        // 3. Payload validation (`AppError::ValidationFailed` -> `400 validation_failed`).
        let empty_patch = request
            .patch("/api/v1/admin/settings/realtime")
            .with_session(&admin_session)
            .json(&json!({}))
            .await;
        assert_eq!(empty_patch.status_code(), 400, "{}", empty_patch.text());
        assert_eq!(json_body(&empty_patch.text())["error"], "validation_failed");

        let bad_key = request
            .patch("/api/v1/admin/settings/realtime")
            .with_session(&admin_session)
            .json(&json!({ "modules": { "realtime.nonexistent": false } }))
            .await;
        assert_eq!(bad_key.status_code(), 400, "{}", bad_key.text());
        assert_eq!(json_body(&bad_key.text())["error"], "validation_failed");

        // 4. Initial GET returns `enabled = false` with 0 effective enabled modules (while all 14 raw module toggles remain true).
        let get_admin = request
            .get("/api/v1/admin/settings/realtime")
            .with_session(&admin_session)
            .await;
        assert_eq!(get_admin.status_code(), 200);
        assert_eq!(
            get_admin.header(CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );
        let initial_view = json_body(&get_admin.text());
        assert_eq!(initial_view["enabled"], false);
        assert_eq!(initial_view["enabled_module_count"], 0);
        assert_eq!(initial_view["disabled_module_count"], 14);
        assert_eq!(initial_view["modules"].as_array().unwrap().len(), 14);
        assert!(initial_view["modules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["enabled"] == true && m["effective_enabled"] == false));

        // 4b. Admin enables global realtime -> all 14 modules become effective.
        let enable_res = request
            .patch("/api/v1/admin/settings/realtime")
            .with_session(&admin_session)
            .json(&json!({ "enabled": true }))
            .await;
        assert_eq!(enable_res.status_code(), 200, "{}", enable_res.text());
        let enabled_view = json_body(&enable_res.text());
        assert_eq!(enabled_view["enabled"], true);
        assert_eq!(enabled_view["enabled_module_count"], 14);
        assert_eq!(enabled_view["disabled_module_count"], 0);

        // 5. Disable `realtime.live_qa` -> persists to Postgres, increments version, logs audit.
        let patch_res = request
            .patch("/api/v1/admin/settings/realtime")
            .with_session(&admin_session)
            .json(&json!({ "modules": { "realtime.live_qa": false } }))
            .await;
        assert_eq!(patch_res.status_code(), 200, "{}", patch_res.text());
        let updated = json_body(&patch_res.text());
        assert_eq!(updated["enabled"], true);
        assert_eq!(updated["enabled_module_count"], 13);
        assert_eq!(updated["disabled_module_count"], 1);
        assert_eq!(
            updated["recent_audits"][0]["changes"],
            json!([{ "key": "realtime.live_qa", "old_value": true, "new_value": false }])
        );

        // Reload fresh config from PostgreSQL (simulating backend restart) -> flag stayed false.
        let reloaded = RealtimeFeatureConfig::load_from_db(&ctx.db)
            .await
            .expect("reload from db");
        assert!(reloaded.is_global_enabled());
        assert!(!reloaded.is_module_effective(RealtimeModule::LiveQa));
        assert!(reloaded.is_module_effective(RealtimeModule::PublicEvents));

        // Verify central audit log endpoint recorded `policy.realtime_feature_flags_updated`.
        let audit_res = request
            .get("/api/v1/admin/audit-logs?action=policy.realtime_feature_flags_updated")
            .with_session(&admin_session)
            .await;
        assert_eq!(audit_res.status_code(), 200, "{}", audit_res.text());
        let audits = json_body(&audit_res.text());
        assert_eq!(audits["data"].as_array().unwrap().len(), 2, "{audits}");
        assert_eq!(
            audits["data"][0]["action"],
            "policy.realtime_feature_flags_updated"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn global_disable_closes_streams_returns_503_and_keeps_rest_functional() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let admin = create_admin(ctx, "rt-killswitch-admin@example.test").await;
    let admin_session = login(&server, &admin.email, TEST_PASSWORD).await;
    let user = create_user(ctx, "rt-killswitch-user@example.test", TEST_PASSWORD, true).await;
    let user_session = login(&server, &user.email, TEST_PASSWORD).await;

    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;

    // Fresh boot refuses SSE with 503 `realtime_disabled` until an Admin enables realtime.
    let initial_sse = open_sse(&client, addr, None).await;
    assert_eq!(initial_sse.status().as_u16(), 503);
    let enable_res = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "enabled": true }))
        .await;
    assert_eq!(enable_res.status_code(), 200, "{}", enable_res.text());

    // Two concurrent clients open live SSE streams.
    let mut guest_resp = open_sse(&client, addr, None).await;
    assert_eq!(guest_resp.status().as_u16(), 200);
    let mut user_resp = open_sse(&client, addr, Some(&user_session)).await;
    assert_eq!(user_resp.status().as_u16(), 200);
    let mut guest_buf = String::new();
    let mut user_buf = String::new();
    sleep(Duration::from_millis(50)).await;

    // Admin flips global switch OFF.
    let off_res = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "enabled": false }))
        .await;
    assert_eq!(off_res.status_code(), 200, "{}", off_res.text());
    let off_view = json_body(&off_res.text());
    assert_eq!(off_view["enabled"], false);
    assert_eq!(off_view["enabled_module_count"], 0);
    assert_eq!(off_view["disabled_module_count"], 14);

    // Active SSE streams receive `config_changed` (enabled=false) and terminate cleanly.
    let g_cfg = read_sse_event_named(
        &mut guest_resp,
        &mut guest_buf,
        "config_changed",
        Duration::from_secs(2),
    )
    .await
    .expect("guest should receive config_changed");
    let g_json: Value = serde_json::from_str(&g_cfg).unwrap();
    assert_eq!(g_json["enabled"], false);
    assert!(
        expect_sse_eof(&mut guest_resp, &mut guest_buf, Duration::from_secs(2)).await,
        "guest stream should close after global disable"
    );

    let u_cfg = read_sse_event_named(
        &mut user_resp,
        &mut user_buf,
        "config_changed",
        Duration::from_secs(2),
    )
    .await
    .expect("user should receive config_changed");
    let u_json: Value = serde_json::from_str(&u_cfg).unwrap();
    assert_eq!(u_json["enabled"], false);
    assert!(
        expect_sse_eof(&mut user_resp, &mut user_buf, Duration::from_secs(2)).await,
        "user stream should close after global disable"
    );

    // New SSE connection returns 503 Service Unavailable with Retry-After: 30.
    let rejected = open_sse(&client, addr, Some(&user_session)).await;
    assert_eq!(rejected.status().as_u16(), 503);
    assert_eq!(
        rejected
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
        Some("30")
    );
    let rej_json: Value = rejected.json().await.unwrap();
    assert_eq!(rej_json["error"], "realtime_disabled");

    // REST APIs continue operating normally while realtime is disabled.
    assert_eq!(server.get("/api/v1/events").await.status_code(), 200);
    let reg_res = server
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(&user_session)
        .json(&json!({ "reason": "Registering while realtime updates are disabled globally." }))
        .await;
    assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());

    // Public config reports disabled.
    let pub_disabled = json_body(&server.get("/api/v1/config/realtime").await.text());
    assert_eq!(pub_disabled["enabled"], false);

    // Re-enabling restores SSE connections immediately.
    let on_res = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "enabled": true }))
        .await;
    assert_eq!(on_res.status_code(), 200, "{}", on_res.text());
    let on_view = json_body(&on_res.text());
    assert_eq!(on_view["enabled"], true, "on_view={on_view}");
    let pub_enabled = json_body(&server.get("/api/v1/config/realtime").await.text());
    assert_eq!(pub_enabled["enabled"], true, "pub_enabled={pub_enabled}");
    let reconnected = open_sse(&client, addr, None).await;
    let rec_status = reconnected.status().as_u16();
    if rec_status != 200 {
        let body = reconnected.text().await.unwrap_or_default();
        panic!("expected 200 after re-enable, got {rec_status}: {body} (on_view={on_view}, pub_enabled={pub_enabled})");
    }

    srv.abort();
}

#[tokio::test]
#[serial]
async fn module_flag_suppression_and_reenable_propagates_live() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let admin = create_admin(ctx, "rt-mod-admin@example.test").await;
    let admin_session = login(&server, &admin.email, TEST_PASSWORD).await;
    let enable_res = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "enabled": true }))
        .await;
    assert_eq!(enable_res.status_code(), 200, "{}", enable_res.text());
    let ev_pid_str = insert_event(ctx, admin.id, "published", &[]).await;
    let ev = row(ctx, &ev_pid_str).await;

    let mut guest_resp = open_sse(&client, addr, None).await;
    assert_eq!(guest_resp.status().as_u16(), 200);
    let mut guest_buf = String::new();
    sleep(Duration::from_millis(50)).await;

    // Disable only `realtime.live_qa`.
    let patch_off = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "modules": { "realtime.live_qa": false } }))
        .await;
    assert_eq!(patch_off.status_code(), 200);

    let cfg_off = read_sse_event_named(
        &mut guest_resp,
        &mut guest_buf,
        "config_changed",
        Duration::from_secs(2),
    )
    .await
    .expect("config_changed off");
    let cfg_off_json: Value = serde_json::from_str(&cfg_off).unwrap();
    assert_eq!(cfg_off_json["enabled"], true);
    assert_eq!(cfg_off_json["modules"]["realtime.live_qa"], false);
    assert_eq!(cfg_off_json["modules"]["realtime.public_events"], true);

    // Publish both LiveQa and PublicEvents -> LiveQa must be suppressed, PublicEvents must arrive.
    let qa_topic = format!("event:{}:qa", ev.pid);
    realtime::publish(
        ctx,
        RealtimeModule::LiveQa,
        qa_topic.clone(),
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:events",
        EventAudience::Public,
    );

    let next_inv = read_sse_event_named(
        &mut guest_resp,
        &mut guest_buf,
        "invalidate",
        Duration::from_secs(2),
    )
    .await
    .expect("public:events invalidate");
    let next_json: Value = serde_json::from_str(&next_inv).unwrap();
    assert_eq!(next_json["module"], "realtime.public_events");
    assert_eq!(next_json["topic"], "public:events");
    // Ensure LiveQa frame did not sneak into buffer beforehand.
    assert!(
        read_sse_event_named(
            &mut guest_resp,
            &mut guest_buf,
            "invalidate",
            Duration::from_millis(200),
        )
        .await
        .is_none(),
        "disabled module LiveQa must not emit invalidate frames"
    );

    // Re-enable `realtime.live_qa` -> config_changed propagates and LiveQa resumes.
    let patch_on = server
        .patch("/api/v1/admin/settings/realtime")
        .with_session(&admin_session)
        .json(&json!({ "modules": { "realtime.live_qa": true } }))
        .await;
    assert_eq!(patch_on.status_code(), 200);

    let cfg_on = read_sse_event_named(
        &mut guest_resp,
        &mut guest_buf,
        "config_changed",
        Duration::from_secs(2),
    )
    .await
    .expect("config_changed on");
    let cfg_on_json: Value = serde_json::from_str(&cfg_on).unwrap();
    assert_eq!(cfg_on_json["modules"]["realtime.live_qa"], true);

    realtime::publish(
        ctx,
        RealtimeModule::LiveQa,
        qa_topic.clone(),
        EventAudience::Public,
    );
    let qa_inv = read_sse_event_named(
        &mut guest_resp,
        &mut guest_buf,
        "invalidate",
        Duration::from_secs(2),
    )
    .await
    .expect("re-enabled LiveQa invalidate");
    let qa_json: Value = serde_json::from_str(&qa_inv).unwrap();
    assert_eq!(qa_json["module"], "realtime.live_qa");
    assert_eq!(qa_json["topic"], qa_topic);

    srv.abort();
}

/// MA-T14-04: only admins read and toggle `multi_account_enabled`; a change writes one
/// `policy.multi_account_updated` row, a no-op none; bodies are strict (400).
#[tokio::test]
#[serial]
async fn ma_t14_04_multi_account_flag_toggle_is_admin_only_and_audited() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ma-t14-04-admin@example.test").await;
        let user = create_user(&ctx, "ma-t14-04-user@example.test", TEST_PASSWORD, true).await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let user_sess = login(&request, &user.email, TEST_PASSWORD).await;
        let path = "/api/v1/admin/settings/multi-account";

        let denied_get = request.get(path).with_session(&user_sess).await;
        assert_eq!(denied_get.status_code(), 403, "{}", denied_get.text());
        let denied_patch = request
            .patch(path)
            .with_session(&user_sess)
            .json(&json!({ "enabled": true }))
            .await;
        assert_eq!(denied_patch.status_code(), 403, "{}", denied_patch.text());

        let current = request.get(path).with_session(&admin_sess).await;
        assert_eq!(current.status_code(), 200, "{}", current.text());
        assert_eq!(current.header(CACHE_CONTROL).to_str().unwrap(), "no-store");
        assert_eq!(json_body(&current.text())["enabled"], false);

        let count = |ctx: loco_rs::app::AppContext| async move {
            use sea_orm::ConnectionTrait;
            ctx.db
                .query_one_raw(sea_orm::Statement::from_string(
                    sea_orm::DbBackend::Postgres,
                    "SELECT count(*) AS n FROM admin_audit_logs \
                     WHERE action = 'policy.multi_account_updated'",
                ))
                .await
                .unwrap()
                .unwrap()
                .try_get::<i64>("", "n")
                .unwrap()
        };

        let enabled = request
            .patch(path)
            .with_session(&admin_sess)
            .json(&json!({ "enabled": true }))
            .await;
        assert_eq!(enabled.status_code(), 200, "{}", enabled.text());
        let body = json_body(&enabled.text());
        assert_eq!(body["enabled"], true);
        assert!(body["updated_at"].is_string());
        assert_eq!(count(ctx.clone()).await, 1);

        let noop = request
            .patch(path)
            .with_session(&admin_sess)
            .json(&json!({ "enabled": true }))
            .await;
        assert_eq!(noop.status_code(), 200, "{}", noop.text());
        assert_eq!(count(ctx.clone()).await, 1, "a no-op writes no audit row");

        for bad in [
            json!({ "enabled": "yes" }),
            json!({ "enabled": true, "x": 1 }),
            json!({}),
        ] {
            let resp = request
                .patch(path)
                .with_session(&admin_sess)
                .json(&bad)
                .await;
            assert_eq!(resp.status_code(), 400, "{bad}: {}", resp.text());
        }

        let disabled = request
            .patch(path)
            .with_session(&admin_sess)
            .json(&json!({ "enabled": false }))
            .await;
        assert_eq!(disabled.status_code(), 200, "{}", disabled.text());
        assert_eq!(json_body(&disabled.text())["enabled"], false);
        assert_eq!(count(ctx.clone()).await, 2);
    })
    .await;
}
