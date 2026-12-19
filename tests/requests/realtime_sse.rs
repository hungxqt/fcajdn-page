//! Integration tests for system-wide SSE real-time updates:
//! - Post-commit event delivery & rollback silence
//! - Resource audience authorization & kiosk isolation
//! - Connection limits (`429`) & deterministic disconnect counter decrement
//! - Heartbeats, `Last-Event-ID` replay + gap `resync`, broadcast lag `resync`, and session invalidation

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use event_platform::{
    app::App,
    authz::EventStaffRole,
    services::{
        begin_locking_tx,
        realtime::{
            self, hub::ReplayResult, EventAudience, RealtimeFeatureConfig, RealtimeHub,
            RealtimeModule,
        },
    },
    settings::{AppSettings, RealtimeSettings},
};
use loco_rs::{app::AppContext, boot::BootResult, testing::prelude::*};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::time::{sleep, timeout};

use crate::support::{
    app_server, create_admin, create_session_for_user, create_user, execute, insert_event, login,
    row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

#[derive(Debug, Clone, Default)]
struct SseFrame {
    id: Option<String>,
    event: Option<String>,
    data: String,
    comments: Vec<String>,
}

struct SseReader {
    resp: reqwest::Response,
    buf: String,
}

impl SseReader {
    fn new(resp: reqwest::Response) -> Self {
        Self {
            resp,
            buf: String::new(),
        }
    }

    async fn next_raw_frame(&mut self, wait: Duration) -> Result<Option<SseFrame>, &'static str> {
        let mut deadline_left = wait;
        loop {
            if let Some(frame) = self.pop_frame() {
                return Ok(Some(frame));
            }
            let started = tokio::time::Instant::now();
            match timeout(deadline_left, self.resp.chunk()).await {
                Err(_) => return Err("timed out waiting for SSE chunk"),
                Ok(Err(_)) => return Err("reqwest stream error"),
                Ok(Ok(None)) => return Ok(None),
                Ok(Ok(Some(bytes))) => {
                    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                    self.buf.push_str(&text);
                }
            }
            let elapsed = started.elapsed();
            deadline_left = deadline_left.saturating_sub(elapsed);
            if deadline_left.is_zero() && self.pop_frame_peek().is_none() {
                return Err("timed out waiting for SSE frame delimiter");
            }
        }
    }

    async fn next_event(&mut self, event_name: &str, wait: Duration) -> Option<SseFrame> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return None;
            }
            match self.next_raw_frame(deadline - now).await {
                Ok(Some(frame)) => {
                    if frame.event.as_deref() == Some(event_name) {
                        return Some(frame);
                    }
                }
                Ok(None) | Err(_) => return None,
            }
        }
    }

    async fn next_invalidate_matching<F>(&mut self, wait: Duration, mut pred: F) -> Option<Value>
    where
        F: FnMut(&Value) -> bool,
    {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return None;
            }
            match self.next_raw_frame(deadline - now).await {
                Ok(Some(frame)) if frame.event.as_deref() == Some("invalidate") => {
                    if let Ok(val) = serde_json::from_str::<Value>(&frame.data) {
                        if pred(&val) {
                            return Some(val);
                        }
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        }
    }

    async fn expect_no_invalidate_matching<F>(&mut self, wait: Duration, mut pred: F)
    where
        F: FnMut(&Value) -> bool,
    {
        let deadline = tokio::time::Instant::now() + wait;
        while tokio::time::Instant::now() < deadline {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.next_raw_frame(left).await {
                Ok(Some(frame)) if frame.event.as_deref() == Some("invalidate") => {
                    if let Ok(val) = serde_json::from_str::<Value>(&frame.data) {
                        assert!(
                            !pred(&val),
                            "unexpected authorized leak SSE invalidate payload: {val}"
                        );
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return,
            }
        }
    }

    fn pop_frame_peek(&self) -> Option<usize> {
        self.buf.find("\n\n")
    }

    fn pop_frame(&mut self) -> Option<SseFrame> {
        while let Some(idx) = self.buf.find("\n\n") {
            let raw = self.buf[..idx].to_string();
            self.buf.drain(..idx + 2);
            if raw.trim().is_empty() {
                continue;
            }
            let mut frame = SseFrame::default();
            let mut data_lines = Vec::new();
            for line in raw.lines() {
                if let Some(comment) = line.strip_prefix(':') {
                    frame.comments.push(comment.trim().to_string());
                } else if let Some(ev) = line.strip_prefix("event:") {
                    frame.event = Some(ev.trim().to_string());
                } else if let Some(id) = line.strip_prefix("id:") {
                    frame.id = Some(id.trim().to_string());
                } else if let Some(data) = line.strip_prefix("data:") {
                    data_lines.push(data.trim_start().to_string());
                }
            }
            frame.data = data_lines.join("\n");
            if frame.event.is_some()
                || frame.id.is_some()
                || !frame.data.is_empty()
                || !frame.comments.is_empty()
            {
                return Some(frame);
            }
        }
        None
    }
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
    last_event_id: Option<u64>,
) -> reqwest::Response {
    open_sse_with_ip(client, addr, session, last_event_id, None).await
}

async fn open_sse_with_ip(
    client: &reqwest::Client,
    addr: SocketAddr,
    session: Option<&TestSession>,
    last_event_id: Option<u64>,
    x_forwarded_for: Option<&str>,
) -> reqwest::Response {
    let mut req = client.get(format!("http://{addr}/api/v1/events/stream"));
    if let Some(s) = session {
        req = req.header("cookie", s.cookie_value());
    }
    if let Some(id) = last_event_id {
        req = req.header("Last-Event-ID", id.to_string());
    }
    if let Some(xff) = x_forwarded_for {
        req = req.header("X-Forwarded-For", xff);
    }
    req.send().await.expect("GET /api/v1/events/stream")
}

async fn enable_global_realtime(ctx: &AppContext) {
    execute(
        ctx,
        "UPDATE system_feature_flags SET enabled = TRUE WHERE key = 'realtime.enabled'",
        vec![],
    )
    .await;
    ctx.shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .expect("RealtimeFeatureConfig")
        .reload_from_db(&ctx.db)
        .await
        .expect("reload realtime config");
}

fn hub_latest_version(ctx: &AppContext) -> u64 {
    let hub = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .expect("RealtimeHub");
    match hub.replay_since(0) {
        ReplayResult::Events(ev) => ev.last().map_or(0, |n| n.wire.version),
        ReplayResult::ResyncRequired { latest_version } => latest_version,
    }
}

#[tokio::test]
#[serial]
async fn sse_post_commit_headers_and_rollback_silence() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let admin = create_admin(ctx, "sse-commit-admin@example.test").await;
    let admin_session = login(&server, &admin.email, TEST_PASSWORD).await;
    let attendee = create_user(ctx, "sse-commit-user@example.test", TEST_PASSWORD, true).await;
    let attendee_session = login(&server, &attendee.email, TEST_PASSWORD).await;

    let guest_resp = open_sse(&client, addr, None, None).await;
    assert_eq!(guest_resp.status().as_u16(), 200);
    assert!(guest_resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream")));
    let cc = guest_resp
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_lowercase();
    assert!(cc.contains("no-store") && cc.contains("no-cache"));
    assert_eq!(
        guest_resp
            .headers()
            .get("x-accel-buffering")
            .and_then(|v| v.to_str().ok()),
        Some("no")
    );
    let mut guest_stream = SseReader::new(guest_resp);

    // 1. Draft creation emits admin notification, NOT public event invalidation yet.
    let starts = chrono::Utc::now() + chrono::Duration::days(7);
    let ends = starts + chrono::Duration::hours(2);
    let create_resp = server
        .post("/api/v1/admin/events")
        .with_session(&admin_session)
        .json(&json!({
            "title": "SSE Commit Test Event",
            "description": "Verifying post-commit publication only.",
            "starts_at": starts.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "ends_at": ends.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "timezone": "Asia/Ho_Chi_Minh",
            "location": {
                "type": "in_person",
                "venue_name": "Main Hall",
                "venue_address": "123 Le Loi"
            },
            "capacity": 25
        }))
        .await;
    assert_eq!(create_resp.status_code(), 201, "{}", create_resp.text());
    let created: Value = serde_json::from_str(&create_resp.text()).unwrap();
    let event_pid = created["id"].as_str().unwrap().to_string();

    guest_stream
        .expect_no_invalidate_matching(Duration::from_millis(250), |v| {
            v["topic"].as_str() == Some("public:events")
        })
        .await;

    // 2. Failing registration on unpublished draft event rolls back / aborts without emitting SSE.
    let ver_before_fail = hub_latest_version(ctx);
    let bad_reg = server
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(&attendee_session)
        .json(&json!({ "reason": "Should fail because event is still draft" }))
        .await;
    assert!(bad_reg.status_code().as_u16() >= 400);
    let hub = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .expect("RealtimeHub");
    assert!(
        matches!(hub.replay_since(ver_before_fail), ReplayResult::Events(ev) if ev.is_empty()),
        "failed / rolled back request must not publish realtime notifications"
    );

    // Explicitly verify a rolled-back DB transaction never notifies subscribers.
    {
        let tx = begin_locking_tx(&ctx.db).await.expect("begin tx");
        tx.rollback().await.expect("rollback tx");
        assert!(
            matches!(hub.replay_since(ver_before_fail), ReplayResult::Events(ev) if ev.is_empty())
        );
    }

    // 3. Publish event -> commits -> Guest SSE receives public:events invalidation (zero PII).
    let pub_resp = server
        .post(&format!("/api/v1/admin/events/{event_pid}/publish"))
        .with_session(&admin_session)
        .await;
    assert_eq!(pub_resp.status_code(), 200, "{}", pub_resp.text());

    let ev = guest_stream
        .next_invalidate_matching(Duration::from_secs(3), |v| {
            v["module"] == "realtime.public_events" && v["topic"] == "public:events"
        })
        .await
        .expect("guest should receive post-commit public:events invalidation");
    assert!(ev["event_id"].as_str().is_some());
    assert!(ev["version"].as_u64().is_some());
    assert!(ev["timestamp"].as_str().is_some());
    assert!(ev.get("email").is_none() && ev.get("user_id").is_none());

    srv.abort();
}

#[tokio::test]
#[serial]
async fn sse_enforces_audience_isolation_and_kiosk_lock_scoping() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let admin = create_admin(ctx, "sse-authz-admin@example.test").await;
    let admin_session = login(&server, &admin.email, TEST_PASSWORD).await;
    let attendee_a = create_user(ctx, "sse-att-a@example.test", TEST_PASSWORD, true).await;
    let att_a_session = login(&server, &attendee_a.email, TEST_PASSWORD).await;
    let user_b = create_user(ctx, "sse-user-b@example.test", TEST_PASSWORD, true).await;
    let user_b_session = login(&server, &user_b.email, TEST_PASSWORD).await;
    let staff = create_user(ctx, "sse-staff@example.test", TEST_PASSWORD, true).await;
    let staff_session = login(&server, &staff.email, TEST_PASSWORD).await;

    let event1_pid_str = insert_event(ctx, admin.id, "published", &[]).await;
    let event2_pid_str = insert_event(ctx, admin.id, "published", &[]).await;
    let event1 = row(ctx, &event1_pid_str).await;
    let event2 = row(ctx, &event2_pid_str).await;

    // Assign CheckInStaff on Event 1 for `staff`, and create kiosk-locked session for Event 1.
    let assign_resp = server
        .post(&format!("/api/v1/admin/events/{event1_pid_str}/staff"))
        .with_session(&admin_session)
        .json(&json!({
            "user_id": staff.pid,
            "staff_role": "check_in_staff"
        }))
        .await;
    assert_eq!(assign_resp.status_code(), 201, "{}", assign_resp.text());

    let cfg_resp = server
        .put(&format!(
            "/api/v1/admin/events/{event1_pid_str}/kiosk/config"
        ))
        .with_session(&admin_session)
        .json(&json!({
            "exit_pin": "123456",
            "auto_reset_seconds": 5,
            "allow_manual_lookup": true,
            "allow_badge_print": true,
            "default_badge_layout": "a4_8up"
        }))
        .await;
    assert_eq!(cfg_resp.status_code(), 200, "{}", cfg_resp.text());

    let kiosk_session = create_session_for_user(ctx, &admin).await;
    let lock_resp = server
        .post(&format!("/api/v1/admin/events/{event1_pid_str}/kiosk/lock"))
        .with_session(&kiosk_session)
        .await;
    assert_eq!(lock_resp.status_code(), 200, "{}", lock_resp.text());

    // Attendee A registers and is approved for Event 1 BEFORE connecting to SSE (participant snapshot).
    let reg_resp = server
        .post(&format!("/api/v1/events/{event1_pid_str}/registrations"))
        .with_session(&att_a_session)
        .json(&json!({ "reason": "Audience isolation check on Event 1 attendee participation." }))
        .await;
    assert_eq!(reg_resp.status_code(), 201, "{}", reg_resp.text());
    let reg_json: Value = serde_json::from_str(&reg_resp.text()).unwrap();
    let reg_pid = reg_json["id"].as_str().unwrap();
    let app_resp = server
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(&admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(app_resp.status_code(), 200, "{}", app_resp.text());

    // Connect all 5 streams concurrently.
    let mut guest_stream = SseReader::new(open_sse(&client, addr, None, None).await);
    let mut att_a_stream =
        SseReader::new(open_sse(&client, addr, Some(&att_a_session), None).await);
    let mut user_b_stream =
        SseReader::new(open_sse(&client, addr, Some(&user_b_session), None).await);
    let mut staff_stream =
        SseReader::new(open_sse(&client, addr, Some(&staff_session), None).await);
    let mut kiosk_stream =
        SseReader::new(open_sse(&client, addr, Some(&kiosk_session), None).await);
    let mut admin_stream =
        SseReader::new(open_sse(&client, addr, Some(&admin_session), None).await);

    sleep(Duration::from_millis(50)).await;

    // 1. User-targeted notification for Attendee A.
    realtime::notify_registration_changed(ctx, event1.pid, &[attendee_a.id], true, false);

    assert!(att_a_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| {
            v["topic"] == "me:registrations"
        })
        .await
        .is_some());
    assert!(admin_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| {
            v["topic"] == "admin:registrations"
        })
        .await
        .is_some());

    // User B, Guest, and Kiosk-locked session must NOT see Attendee A's registration notification.
    user_b_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| {
            v["topic"] == "me:registrations" || v["topic"] == "admin:registrations"
        })
        .await;
    guest_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| {
            v["topic"] == "me:registrations" || v["topic"] == "admin:registrations"
        })
        .await;
    kiosk_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| {
            v["module"] == "realtime.attendee_registration"
        })
        .await;

    // 2. EventParticipants announcement on Event 1 -> Attendee A & Staff & Admin get it; User B / Guest / Kiosk do NOT.
    let ann_topic = format!("event:{}:announcements", event1.pid);
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Announcements,
        event1.pid,
        ann_topic.clone(),
        EventAudience::EventParticipants {
            event_pid: event1.pid,
        },
    );
    assert!(att_a_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| v["topic"] == ann_topic)
        .await
        .is_some());
    assert!(staff_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| v["topic"] == ann_topic)
        .await
        .is_some());
    user_b_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| v["topic"] == ann_topic)
        .await;
    guest_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| v["topic"] == ann_topic)
        .await;
    kiosk_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| v["topic"] == ann_topic)
        .await;

    // 3. CheckIn on Event 1 (CheckInStaff) vs CheckIn on Event 2 vs CoOrganizer-only ReviewQueue.
    realtime::notify_check_in_recorded(ctx, event1.pid, &[attendee_a.id]);
    realtime::notify_check_in_recorded(ctx, event2.pid, &[]);
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::ReviewQueue,
        event1.pid,
        format!("event:{}:submissions", event1.pid),
        EventAudience::EventStaff {
            event_pid: event1.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );

    let e1_checkin_topic = format!("event:{}:checkins", event1.pid);
    let e2_checkin_topic = format!("event:{}:checkins", event2.pid);
    assert!(staff_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| v["topic"] == e1_checkin_topic)
        .await
        .is_some());
    assert!(kiosk_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| v["topic"] == e1_checkin_topic)
        .await
        .is_some());
    assert!(admin_stream
        .next_invalidate_matching(Duration::from_secs(2), |v| v["topic"] == e2_checkin_topic)
        .await
        .is_some());

    // CheckInStaff must NOT see Event 2 checkins or CoOrganizer review_queue; Kiosk on Event 1 must NOT see Event 2 checkins.
    staff_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| {
            v["topic"] == e2_checkin_topic || v["module"] == "realtime.review_queue"
        })
        .await;
    kiosk_stream
        .expect_no_invalidate_matching(Duration::from_millis(200), |v| {
            v["topic"] == e2_checkin_topic || v["module"] == "realtime.review_queue"
        })
        .await;

    srv.abort();
}

#[tokio::test]
#[serial]
async fn sse_connection_limits_and_disconnect_cleanup() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    let server = app_server(&boot);

    let hub = Arc::new(RealtimeHub::new(&RealtimeSettings {
        channel_capacity: 64,
        replay_buffer_size: 16,
        heartbeat_seconds: 20,
        max_stream_lifetime_seconds: 60,
        max_total_connections: 2,
        max_connections_per_user: 1,
        max_connections_per_ip: 10,
    }));
    ctx.shared_store.insert(Arc::clone(&hub));

    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let u1 = create_user(ctx, "sse-limit-1@example.test", TEST_PASSWORD, true).await;
    let s1 = login(&server, &u1.email, TEST_PASSWORD).await;
    let u2 = create_user(ctx, "sse-limit-2@example.test", TEST_PASSWORD, true).await;
    let s2 = login(&server, &u2.email, TEST_PASSWORD).await;

    assert_eq!(hub.active_connections(), 0);

    let r1 = open_sse(&client, addr, Some(&s1), None).await;
    assert_eq!(r1.status().as_u16(), 200);
    assert_eq!(hub.active_connections(), 1);

    // Per-user limit = 1 -> second stream for user 1 fails with 429.
    let r1_dup = open_sse(&client, addr, Some(&s1), None).await;
    assert_eq!(r1_dup.status().as_u16(), 429);
    assert_eq!(
        r1_dup
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()),
        Some("5")
    );
    let err_json: Value = r1_dup.json().await.unwrap();
    assert_eq!(err_json["error"], "too_many_requests");

    // Second connection from Guest hits total_connections == 2.
    let r_guest = open_sse(&client, addr, None, None).await;
    assert_eq!(r_guest.status().as_u16(), 200);
    assert_eq!(hub.active_connections(), 2);

    // Third user rejected because max_total_connections == 2.
    let r2_blocked = open_sse(&client, addr, Some(&s2), None).await;
    assert_eq!(r2_blocked.status().as_u16(), 429);

    // Dropping Guest stream closes TCP socket -> axum drops ConnectionGuard -> counter decrements to 1.
    drop(r_guest);
    let mut cleaned = false;
    for _ in 0..30 {
        if hub.active_connections() == 1 {
            cleaned = true;
            break;
        }
        sleep(Duration::from_millis(50)).await;
    }
    assert!(cleaned, "disconnect did not drop active_connections to 1");

    // User 2 can now connect cleanly.
    let r2_ok = open_sse(&client, addr, Some(&s2), None).await;
    assert_eq!(r2_ok.status().as_u16(), 200);
    assert_eq!(hub.active_connections(), 2);

    drop(r1);
    drop(r2_ok);
    srv.abort();
}

#[tokio::test]
#[serial]
async fn sse_heartbeat_replay_lag_and_session_invalidation() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    let server = app_server(&boot);

    let mut custom_settings = (*AppSettings::get(ctx).expect("settings")).clone();
    custom_settings.realtime = RealtimeSettings {
        channel_capacity: 64,
        replay_buffer_size: 3,
        heartbeat_seconds: 1,
        max_stream_lifetime_seconds: 60,
        max_total_connections: 20,
        max_connections_per_user: 10,
        max_connections_per_ip: 20,
    };
    let hub = Arc::new(RealtimeHub::new(&custom_settings.realtime));
    ctx.shared_store.insert(Arc::new(custom_settings));
    ctx.shared_store.insert(Arc::clone(&hub));

    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    // 1. Heartbeat comment arrives cleanly within ~2s on idle stream.
    let mut idle_stream = SseReader::new(open_sse(&client, addr, None, None).await);
    let hb = idle_stream
        .next_raw_frame(Duration::from_secs(3))
        .await
        .expect("heartbeat frame")
        .expect("non-EOF heartbeat");
    assert!(
        hb.comments.iter().any(|c| c.contains("heartbeat")),
        "expected heartbeat comment frame, got {hb:?}"
    );
    drop(idle_stream);

    // 2. Last-Event-ID replay + ring overflow `resync`.
    for idx in 1..=3 {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            format!("public:events:{idx}"),
            EventAudience::Public,
        );
    }
    let mut replay_stream = SseReader::new(open_sse(&client, addr, None, Some(1)).await);
    let f2 = replay_stream
        .next_event("invalidate", Duration::from_secs(2))
        .await
        .expect("replay v2");
    let f3 = replay_stream
        .next_event("invalidate", Duration::from_secs(2))
        .await
        .expect("replay v3");
    assert_eq!(f2.id.as_deref(), Some("2"));
    assert_eq!(f3.id.as_deref(), Some("3"));
    drop(replay_stream);

    // Push 5 more so v1 drops out of the size-3 ring buffer -> gap triggers `resync`.
    for idx in 4..=8 {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            format!("public:events:{idx}"),
            EventAudience::Public,
        );
    }
    let mut gap_stream = SseReader::new(open_sse(&client, addr, None, Some(1)).await);
    let resync = gap_stream
        .next_event("resync", Duration::from_secs(2))
        .await
        .expect("replay_gap resync");
    let resync_json: Value = serde_json::from_str(&resync.data).unwrap();
    assert_eq!(resync_json["reason"], "replay_gap");
    assert_eq!(resync_json["latest_version"], 8);
    drop(gap_stream);

    // 3. Broadcast lag (`channel_capacity == 64`): publish 90 events before reading -> `resync(lagged)`.
    let mut slow_stream = SseReader::new(open_sse(&client, addr, None, None).await);
    sleep(Duration::from_millis(50)).await;
    for i in 0..90 {
        realtime::publish(
            ctx,
            RealtimeModule::PublicEvents,
            format!("public:burst:{i}"),
            EventAudience::Public,
        );
    }
    let lagged = slow_stream
        .next_event("resync", Duration::from_secs(2))
        .await
        .expect("lagged resync frame");
    let lagged_json: Value = serde_json::from_str(&lagged.data).unwrap();
    assert_eq!(lagged_json["reason"], "lagged");
    drop(slow_stream);

    // 4. Logout terminates the session's active SSE stream.
    let u = create_user(ctx, "sse-logout@example.test", TEST_PASSWORD, true).await;
    let sess = login(&server, &u.email, TEST_PASSWORD).await;
    let mut auth_stream = SseReader::new(open_sse(&client, addr, Some(&sess), None).await);
    sleep(Duration::from_millis(50)).await;

    let logout_resp = server.post("/api/v1/auth/logout").with_session(&sess).await;
    assert_eq!(logout_resp.status_code(), 204, "{}", logout_resp.text());

    // Stream must terminate cleanly (EOF = Ok(None)) shortly after logout control signal.
    let next = auth_stream.next_raw_frame(Duration::from_secs(2)).await;
    assert!(
        matches!(next, Ok(None)),
        "expected SSE stream EOF after session logout, got {next:?}"
    );

    srv.abort();
}

#[tokio::test]
#[serial]
async fn sse_defaults_to_disabled_until_admin_enables_flag() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let cfg_res = server.get("/api/v1/config/realtime").await;
    assert_eq!(cfg_res.status_code(), 200);
    let cfg_json: Value = serde_json::from_str(&cfg_res.text()).unwrap();
    assert_eq!(cfg_json["enabled"], false);

    let sse_res = open_sse(&client, addr, None, None).await;
    assert_eq!(sse_res.status().as_u16(), 503);
    let err_json: Value = sse_res.json().await.unwrap();
    assert_eq!(err_json["error"], "realtime_disabled");

    enable_global_realtime(ctx).await;
    let ok_res = open_sse(&client, addr, None, None).await;
    assert_eq!(ok_res.status().as_u16(), 200);

    drop(ok_res);
    srv.abort();
}

#[tokio::test]
#[serial]
async fn sse_isolates_ip_buckets_from_rightmost_x_forwarded_for() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;

    let hub = Arc::new(RealtimeHub::new(&RealtimeSettings {
        channel_capacity: 64,
        replay_buffer_size: 16,
        heartbeat_seconds: 20,
        max_stream_lifetime_seconds: 60,
        max_total_connections: 10,
        max_connections_per_user: 10,
        max_connections_per_ip: 1,
    }));
    ctx.shared_store.insert(Arc::clone(&hub));

    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let r_ip_a = open_sse_with_ip(&client, addr, None, None, Some("198.51.100.10")).await;
    assert_eq!(r_ip_a.status().as_u16(), 200);

    // Same rightmost IP -> hits `max_connections_per_ip = 1` despite differing spoofed left value.
    let r_ip_a_dup = open_sse_with_ip(
        &client,
        addr,
        None,
        None,
        Some("203.0.113.99, 198.51.100.10"),
    )
    .await;
    assert_eq!(r_ip_a_dup.status().as_u16(), 429);

    // Different rightmost IP gets its own independent bucket and succeeds.
    let r_ip_b = open_sse_with_ip(&client, addr, None, None, Some("203.0.113.20")).await;
    assert_eq!(r_ip_b.status().as_u16(), 200);
    assert_eq!(hub.active_connections(), 2);

    drop(r_ip_a);
    drop(r_ip_b);
    srv.abort();
}

#[tokio::test]
#[serial]
async fn reject_and_revoke_enforce_expected_status_against_concurrent_transition() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    let server = app_server(&boot);

    let admin = create_admin(ctx, "reg-drift-admin@example.test").await;
    let admin_session = login(&server, &admin.email, TEST_PASSWORD).await;
    let attendee = create_user(ctx, "reg-drift-user@example.test", TEST_PASSWORD, true).await;
    let att_session = login(&server, &attendee.email, TEST_PASSWORD).await;
    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;

    let reg_res = server
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(&att_session)
        .json(&json!({ "reason": "Testing optimistic expected_status guard on moderation." }))
        .await;
    assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
    let reg_json: Value = serde_json::from_str(&reg_res.text()).unwrap();
    let reg_pid = reg_json["id"].as_str().unwrap();

    // Concurrent admin approves (`pending` -> `registered`).
    let app_res = server
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(&admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(app_res.status_code(), 200, "{}", app_res.text());

    // Admin with stale modal snapshot (`expected_status: "pending"`) must get 409 on both reject and revoke.
    let stale_reject = server
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/reject"))
        .with_session(&admin_session)
        .json(&json!({
            "review_note": "Stale reject from pending modal",
            "expected_status": "pending"
        }))
        .await;
    assert_eq!(stale_reject.status_code(), 409, "{}", stale_reject.text());
    let reject_err: Value = serde_json::from_str(&stale_reject.text()).unwrap();
    assert_eq!(reject_err["error"], "invalid_state_transition");

    let stale_revoke = server
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/revoke"))
        .with_session(&admin_session)
        .json(&json!({
            "review_note": "Stale revoke from pending modal",
            "expected_status": "pending"
        }))
        .await;
    assert_eq!(stale_revoke.status_code(), 409, "{}", stale_revoke.text());
    let revoke_err: Value = serde_json::from_str(&stale_revoke.text()).unwrap();
    assert_eq!(revoke_err["error"], "invalid_state_transition");

    // Registration remains `registered` with seat untouched.
    let detail_res = server
        .get(&format!("/api/v1/admin/registrations/{reg_pid}"))
        .with_session(&admin_session)
        .await;
    assert_eq!(detail_res.status_code(), 200, "{}", detail_res.text());
    let detail_json: Value = serde_json::from_str(&detail_res.text()).unwrap();
    assert_eq!(detail_json["status"], "registered");
}

/// MA-T3-07: the stream reads `account_context` from the query string; another account's pid
/// answers 409 without a stream, the session's own pid opens it.
#[tokio::test]
#[serial]
async fn ma_t3_07_event_stream_with_another_account_context_is_409() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let a = create_user(ctx, "ma-t3-07-a@example.test", TEST_PASSWORD, true).await;
    let b = create_user(ctx, "ma-t3-07-b@example.test", TEST_PASSWORD, true).await;
    let b_sess = create_session_for_user(ctx, &b).await;

    let refused = client
        .get(format!(
            "http://{addr}/api/v1/events/stream?account_context={}",
            a.pid
        ))
        .header("cookie", b_sess.cookie_value())
        .send()
        .await
        .expect("GET stream with A's context");
    assert_eq!(refused.status().as_u16(), 409);
    assert_ne!(
        refused
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );
    let body: Value = refused.json().await.expect("json error body");
    assert_eq!(body["error"], "account_context_mismatch");
    assert_eq!(body["errors"]["reason"], "identity_changed");

    let malformed = client
        .get(format!(
            "http://{addr}/api/v1/events/stream?account_context=x"
        ))
        .header("cookie", b_sess.cookie_value())
        .send()
        .await
        .expect("GET stream with a malformed context");
    assert_eq!(malformed.status().as_u16(), 400);

    let ok = client
        .get(format!(
            "http://{addr}/api/v1/events/stream?account_context={}",
            b.pid
        ))
        .header("cookie", b_sess.cookie_value())
        .send()
        .await
        .expect("GET stream with B's context");
    assert_eq!(ok.status().as_u16(), 200);
    assert!(ok
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream")));
    assert!(ok.headers().get("x-account-resolved").is_none());

    drop(ok);
    srv.abort();
}

/// MA-T4-11, MA-T8-05 (stream part): a switch closes the departing session's stream
/// (`InvalidateSession`), and Logout All Accounts closes the stream of the account it signed out.
#[tokio::test]
#[serial]
async fn ma_t4_11_switch_closes_the_departing_stream() {
    use event_platform::{
        models::{
            account_session_group_members as members_model, account_session_groups as groups_model,
            user_sessions as sessions_model,
        },
        services::csrf,
    };
    use sea_orm::TransactionTrait;

    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    enable_global_realtime(ctx).await;
    execute(
        ctx,
        "INSERT INTO system_feature_flags (key, enabled, description) \
         VALUES ('multi_account_enabled', TRUE, 'test') \
         ON CONFLICT (key) DO UPDATE SET enabled = TRUE",
        vec![],
    )
    .await;
    let server = app_server(&boot);
    let (addr, srv) = spawn_http_router(&boot).await;
    let client = reqwest::Client::new();

    let a = create_user(ctx, "ma-t4-11-a@example.test", TEST_PASSWORD, true).await;
    let b = create_user(ctx, "ma-t4-11-b@example.test", TEST_PASSWORD, true).await;
    let tx = ctx.db.begin().await.unwrap();
    let (group, group_token) = groups_model::create_in_tx(&tx, 604_800).await.unwrap();
    let a_created = sessions_model::create(&tx, a.id, 86_400).await.unwrap();
    let b_created = sessions_model::create(&tx, b.id, 86_400).await.unwrap();
    members_model::insert_in_tx(&tx, group.id, a.id, a_created.session.id, 1)
        .await
        .unwrap();
    let b_member = members_model::insert_in_tx(&tx, group.id, b.id, b_created.session.id, 2)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let secret = AppSettings::get(ctx)
        .unwrap()
        .auth_session
        .csrf_secret
        .expose()
        .to_string();
    let a_sess = TestSession {
        cookie_name: "eh_session".to_string(),
        secret: a_created.raw_token.expose().to_string(),
        csrf_token: csrf::issue_session_token(&secret, a_created.session.pid),
    };

    let mut a_stream = SseReader::new(open_sse(&client, addr, Some(&a_sess), None).await);
    sleep(Duration::from_millis(50)).await;
    let switched = server
        .post("/api/v1/auth/accounts/switch")
        .add_header("origin", "http://localhost:3000")
        .add_header(
            "cookie",
            format!(
                "eh_session={}; eh_session_group={}",
                a_sess.secret,
                group_token.expose()
            ),
        )
        .add_header("x-csrf-token", a_sess.csrf_token.clone())
        .json(&json!({ "account_id": b_member.pid }))
        .await;
    assert_eq!(switched.status_code(), 200, "{}", switched.text());
    let next = a_stream.next_raw_frame(Duration::from_secs(2)).await;
    assert!(
        matches!(next, Ok(None)),
        "the departing stream must end after the switch, got {next:?}"
    );

    let b_secret = crate::support::extract_cookie_value(
        &crate::support::all_set_cookies(&switched),
        "eh_session",
    )
    .expect("switched session cookie");
    let b_body: Value = serde_json::from_str(&switched.text()).unwrap();
    let b_sess = TestSession {
        cookie_name: "eh_session".to_string(),
        secret: b_secret,
        csrf_token: b_body["csrf_token"].as_str().unwrap().to_string(),
    };
    let mut b_stream = SseReader::new(open_sse(&client, addr, Some(&b_sess), None).await);
    sleep(Duration::from_millis(50)).await;
    let out = server
        .post("/api/v1/auth/accounts/logout-all")
        .add_header("origin", "http://localhost:3000")
        .add_header(
            "cookie",
            format!(
                "eh_session={}; eh_session_group={}",
                b_sess.secret,
                group_token.expose()
            ),
        )
        .add_header("x-csrf-token", b_sess.csrf_token.clone())
        .await;
    assert_eq!(out.status_code(), 200, "{}", out.text());
    let next = b_stream.next_raw_frame(Duration::from_secs(2)).await;
    assert!(
        matches!(next, Ok(None)),
        "Logout All Accounts must end the active stream, got {next:?}"
    );
    srv.abort();
}
