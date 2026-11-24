//! Concurrency, barrier race, late-PUT, and auth-revocation tests for User Avatars
//! (`TC-AV-04`, `TC-AV-12`, `TC-AV-14`, design 5.9, 8.18.6).

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::_entities::user_avatars,
    services::avatars,
    settings::AppSettings,
};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbImage};
use loco_rs::{
    app::{AppContext, Hooks, SharedStore},
    boot::BootResult,
    config::{AwsStorageConfig, StorageConfig},
    testing::prelude::*,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement, TransactionTrait,
};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{oneshot, Barrier, Notify},
};
use uuid::Uuid;

use crate::support::{create_user, execute, reload, TEST_ORIGIN, TEST_PASSWORD};

fn make_png(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 77])
    });
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

const BOUNDARY: &str = "----AvatarConBoundary";

fn build_multipart(png: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(png.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(png);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

struct GateMockS3 {
    objects: Mutex<HashMap<String, Vec<u8>>>,
    put_count: AtomicUsize,
    put_started: Arc<Notify>,
    put_gate: Mutex<Option<oneshot::Receiver<()>>>,
}

async fn spawn_gated_s3() -> (String, Arc<GateMockS3>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(GateMockS3 {
        objects: Mutex::new(HashMap::new()),
        put_count: AtomicUsize::new(0),
        put_started: Arc::new(Notify::new()),
        put_gate: Mutex::new(None),
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let st = Arc::clone(&state);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let s = Arc::clone(&st);
            tokio::spawn(async move {
                let mut buf = Vec::with_capacity(4096);
                let mut tmp = [0_u8; 2048];
                let header_end = loop {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let mut lines = head.lines();
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");
                let content_len: usize = lines
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body = buf[header_end..].to_vec();
                let key = path.trim_start_matches('/').to_string();

                let (status, resp_body) = match method {
                    "PUT" => {
                        s.put_count.fetch_add(1, Ordering::SeqCst);
                        s.put_started.notify_waiters();
                        let rx = { s.put_gate.lock().unwrap().take() };
                        if let Some(gate) = rx {
                            let _ = gate.await;
                        }
                        s.objects.lock().unwrap().insert(key, body);
                        ("200 OK", Vec::new())
                    }
                    "GET" if path.contains("list-type=2") => {
                        let items: Vec<(String, usize)> = {
                            let map = s.objects.lock().unwrap();
                            map.iter()
                                .filter_map(|(k, v)| {
                                    let rel = k.strip_prefix("test-bucket/").unwrap_or(k.as_str());
                                    rel.starts_with("avatars/")
                                        .then(|| (rel.to_string(), v.len()))
                                })
                                .collect()
                        };
                        let mut xml = String::from(
                            r#"<?xml version="1.0" encoding="UTF-8"?><ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>test-bucket</Name><Prefix>avatars/</Prefix><IsTruncated>false</IsTruncated>"#,
                        );
                        xml.push_str(&format!("<KeyCount>{}</KeyCount>", items.len()));
                        for (rel, len) in items {
                            xml.push_str(&format!(
                                "<Contents><Key>{rel}</Key><LastModified>2026-11-16T00:00:00.000Z</LastModified><ETag>\"0\"</ETag><Size>{len}</Size></Contents>"
                            ));
                        }
                        xml.push_str("</ListBucketResult>");
                        ("200 OK", xml.into_bytes())
                    }
                    "GET" => {
                        if let Some(obj) = s.objects.lock().unwrap().get(&key).cloned() {
                            ("200 OK", obj)
                        } else {
                            ("404 Not Found", Vec::new())
                        }
                    }
                    "DELETE" => {
                        s.objects.lock().unwrap().remove(&key);
                        ("204 No Content", Vec::new())
                    }
                    _ => ("400 Bad Request", Vec::new()),
                };

                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(&resp_body).await;
            });
        }
    });

    (endpoint, state, handle)
}

async fn spawn_gated_http_app(
    base: &BootResult,
    endpoint: String,
) -> (AppContext, String, tokio::task::JoinHandle<()>) {
    let mut ctx = base.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    settings.avatars.storage_timeout_seconds = 3;
    settings.avatars.handler_budget_ms = 8_000;
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);
    ctx.config.storage = StorageConfig::Aws(AwsStorageConfig {
        bucket: "test-bucket".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });
    let router = App::after_routes(
        App::routes(&ctx)
            .to_router::<App>(ctx.clone(), axum::Router::new())
            .unwrap(),
        &ctx,
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (ctx, base_url, handle)
}

#[derive(Clone)]
struct HttpSession {
    cookie: String,
    csrf_token: String,
}

fn cookie_pair_from_headers(
    headers: &reqwest::header::HeaderMap,
    name_fragment: &str,
) -> Option<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .find_map(|v| {
            let s = v.to_str().ok()?;
            let pair = s.split(';').next()?.trim();
            pair.contains(name_fragment).then(|| pair.to_string())
        })
}

async fn login_http(client: &reqwest::Client, base_url: &str, email: &str) -> HttpSession {
    let csrf_res = client
        .get(format!("{base_url}/api/v1/auth/csrf"))
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_res.status().as_u16(), 200);
    let pre_cookie = cookie_pair_from_headers(csrf_res.headers(), "eh_csrf_pre=")
        .expect("pre-auth csrf Set-Cookie header");
    let csrf_body: Value = csrf_res.json().await.unwrap();
    let pre_token = csrf_body["csrf_token"].as_str().unwrap();

    let res = client
        .post(format!("{base_url}/api/v1/auth/login"))
        .header(reqwest::header::ORIGIN, TEST_ORIGIN)
        .header(reqwest::header::COOKIE, &pre_cookie)
        .header("x-csrf-token", pre_token)
        .json(&json!({ "email": email, "password": TEST_PASSWORD }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    let session_cookie =
        cookie_pair_from_headers(res.headers(), "eh_session=").expect("session Set-Cookie header");
    let body: Value = res.json().await.unwrap();
    let session_csrf = if let Some(tok) = body.get("csrf_token").and_then(Value::as_str) {
        tok.to_string()
    } else {
        let csrf_res2 = client
            .get(format!("{base_url}/api/v1/auth/csrf"))
            .header(reqwest::header::COOKIE, &session_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(csrf_res2.status().as_u16(), 200);
        let csrf_body2: Value = csrf_res2.json().await.unwrap();
        csrf_body2["csrf_token"].as_str().unwrap().to_string()
    };
    HttpSession {
        cookie: session_cookie,
        csrf_token: session_csrf,
    }
}

async fn put_avatar_http(
    client: &reqwest::Client,
    base_url: &str,
    session: &HttpSession,
    if_match: &str,
    attempt_id: &str,
    ct: &str,
    body: Vec<u8>,
) -> (u16, Value) {
    let res = client
        .put(format!("{base_url}/api/v1/me/avatar"))
        .header(reqwest::header::ORIGIN, TEST_ORIGIN)
        .header(reqwest::header::COOKIE, &session.cookie)
        .header("x-csrf-token", &session.csrf_token)
        .header("if-match", if_match)
        .header("upload-attempt-id", attempt_id)
        .header("content-type", ct)
        .body(body)
        .send()
        .await
        .unwrap();
    let status = res.status().as_u16();
    let val: Value = res.json().await.unwrap_or(Value::Null);
    (status, val)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_av_14_concurrent_retries_serialized_by_user_lock_and_unblocked_via_abandon() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, gate_s3, s3_task) = spawn_gated_s3().await;
    let (ctx, base_url, app_task) = spawn_gated_http_app(&boot, endpoint).await;
    let client = reqwest::Client::new();

    let user = create_user(&ctx, "av14-race@example.test", TEST_PASSWORD, true).await;
    let token = login_http(&client, &base_url, &user.email).await;
    let body = build_multipart(&make_png(64, 64));
    let ct = format!("multipart/form-data; boundary={BOUNDARY}");

    // Hold PUT #1 on a gate after Tx1 commits `pending`!
    let (tx_gate, rx_gate) = oneshot::channel();
    *gate_s3.put_gate.lock().unwrap() = Some(rx_gate);

    let aid1 = Uuid::new_v4().to_string();
    let aid2 = Uuid::new_v4().to_string();

    let c1 = client.clone();
    let url1 = base_url.clone();
    let tok1 = token.clone();
    let aid1_c = aid1.clone();
    let ct1 = ct.clone();
    let body1 = body.clone();
    let handle1 = tokio::spawn(async move {
        put_avatar_http(&c1, &url1, &tok1, "\"avatar-0\"", &aid1_c, &ct1, body1).await
    });

    // Wait deterministically until PUT #1 reaches mock S3 (Tx1 committed pending!)
    tokio::time::timeout(Duration::from_secs(5), gate_s3.put_started.notified())
        .await
        .expect("PUT #1 reached S3");

    // Attempt #2 arrives concurrently with a different UUID and same If-Match -> 409 avatar_upload_in_progress
    let (st2, b2) = put_avatar_http(
        &client,
        &base_url,
        &token,
        "\"avatar-0\"",
        &aid2,
        &ct,
        body.clone(),
    )
    .await;
    assert_eq!(st2, 409, "{b2}");
    assert_eq!(b2["error"], "avatar_upload_in_progress");
    let conflict_aid = b2["errors"]["upload"]["attempt_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(conflict_aid, aid1);

    // Owner resolves conflict by abandoning `conflict_aid` via API-60 (version 0 -> 1)
    let ab = client
        .post(format!(
            "{base_url}/api/v1/me/avatar/uploads/{conflict_aid}/abandon"
        ))
        .header(reqwest::header::ORIGIN, TEST_ORIGIN)
        .header(reqwest::header::COOKIE, &token.cookie)
        .header("x-csrf-token", &token.csrf_token)
        .header("if-match", "\"avatar-0\"")
        .send()
        .await
        .unwrap();
    assert_eq!(ab.status().as_u16(), 200);
    assert_eq!(
        ab.headers().get("etag").unwrap().to_str().unwrap(),
        "\"avatar-1\""
    );

    // Release PUT #1 (late PUT completing after abandon): Tx2 MUST reject cleanly (409), version stays 1!
    let _ = tx_gate.send(());
    let (st1, b1) = handle1.await.unwrap();
    assert_eq!(st1, 409, "late PUT #1 must not finalize: {b1}");
    assert_eq!(b1["error"], "avatar_upload_retired");
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 1);

    // Retry with NEW UUID #3 and version "avatar-1" succeeds!
    let aid3 = Uuid::new_v4().to_string();
    let (st3, b3) =
        put_avatar_http(&client, &base_url, &token, "\"avatar-1\"", &aid3, &ct, body).await;
    assert_eq!(st3, 200, "{b3}");
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 2);

    // Same `attempt_id` re-sent must NEVER trigger another PUT!
    let puts_before = gate_s3.put_count.load(Ordering::SeqCst);
    let (st_rep, _) = put_avatar_http(
        &client,
        &base_url,
        &token,
        "\"avatar-2\"",
        &aid1,
        &ct,
        build_multipart(&make_png(64, 64)),
    )
    .await;
    assert_eq!(st_rep, 409);
    assert_eq!(gate_s3.put_count.load(Ordering::SeqCst), puts_before);

    let rows = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user.id))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(rows.iter().filter(|r| r.status == "active").count(), 1);
    assert_eq!(rows.iter().filter(|r| r.status == "pending").count(), 0);

    app_task.abort();
    s3_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_av_04_12_late_put_after_delete_expire_and_suspend_never_activates() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, gate_s3, s3_task) = spawn_gated_s3().await;
    let (ctx, base_url, app_task) = spawn_gated_http_app(&boot, endpoint).await;
    let client = reqwest::Client::new();

    let user = create_user(&ctx, "av12-late@example.test", TEST_PASSWORD, true).await;
    let token = login_http(&client, &base_url, &user.email).await;
    let ct = format!("multipart/form-data; boundary={BOUNDARY}");
    let body = build_multipart(&make_png(64, 64));

    // Seed active avatar #1 (version 1)
    let (st0, b0) = put_avatar_http(
        &client,
        &base_url,
        &token,
        "\"avatar-0\"",
        &Uuid::new_v4().to_string(),
        &ct,
        body.clone(),
    )
    .await;
    assert_eq!(st0, 200, "{b0}");

    // Scenario A: Gate PUT during replace, then DELETE concurrently -> late PUT must not activate
    let (tx_a, rx_a) = oneshot::channel();
    *gate_s3.put_gate.lock().unwrap() = Some(rx_a);
    let aid_a = Uuid::new_v4().to_string();
    let ca = client.clone();
    let ua = base_url.clone();
    let ta = token.clone();
    let cta = ct.clone();
    let ba = body.clone();
    let h_a = tokio::spawn(async move {
        put_avatar_http(&ca, &ua, &ta, "\"avatar-1\"", &aid_a, &cta, ba).await
    });
    tokio::time::timeout(Duration::from_secs(5), gate_s3.put_started.notified())
        .await
        .unwrap();

    let del = client
        .delete(format!("{base_url}/api/v1/me/avatar"))
        .header(reqwest::header::ORIGIN, TEST_ORIGIN)
        .header(reqwest::header::COOKIE, &token.cookie)
        .header("x-csrf-token", &token.csrf_token)
        .header("if-match", "\"avatar-1\"")
        .send()
        .await
        .unwrap();
    assert_eq!(del.status().as_u16(), 200);
    let _ = tx_a.send(());
    let (st_a, body_a) = h_a.await.unwrap();
    assert_eq!(st_a, 409, "{body_a}");
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 2);

    // Scenario B: Gate PUT, expire row & run cleanup past purge_after, release PUT -> inventory deletes object
    let (tx_b, rx_b) = oneshot::channel();
    *gate_s3.put_gate.lock().unwrap() = Some(rx_b);
    let aid_b = Uuid::new_v4();
    let cb = client.clone();
    let ub = base_url.clone();
    let tb = token.clone();
    let ctb = ct.clone();
    let bb = body.clone();
    let aid_b_str = aid_b.to_string();
    let h_b = tokio::spawn(async move {
        put_avatar_http(&cb, &ub, &tb, "\"avatar-2\"", &aid_b_str, &ctb, bb).await
    });
    tokio::time::timeout(Duration::from_secs(5), gate_s3.put_started.notified())
        .await
        .unwrap();

    execute(
        &ctx,
        "UPDATE user_avatars SET upload_expires_at = now() - interval '1 minute' WHERE attempt_id = $1",
        vec![aid_b.into()],
    )
    .await;
    avatars::run_cleanup(&ctx).await.unwrap();
    execute(
        &ctx,
        "UPDATE user_avatars SET retired_at = now() - interval '2 hours', purge_after = now() - interval '1 hour', object_deleted_at = now() WHERE attempt_id = $1",
        vec![aid_b.into()],
    )
    .await;

    let _ = tx_b.send(());
    let (st_b, body_b) = h_b.await.unwrap();
    assert_eq!(st_b, 409, "{body_b}");
    assert_eq!(body_b["error"], "avatar_upload_expired");

    let key_b = user_avatars::Model::find_by_user_and_attempt(&ctx.db, user.id, aid_b)
        .await
        .unwrap()
        .unwrap()
        .object_key
        .unwrap();
    let prefixed_b = format!("test-bucket/{key_b}");
    assert!(
        gate_s3.objects.lock().unwrap().contains_key(&prefixed_b)
            || gate_s3.objects.lock().unwrap().contains_key(&key_b),
        "late PUT wrote object after cleanup"
    );

    let inv = avatars::run_inventory_sweep(&ctx).await.unwrap();
    assert!(inv.re_deleted_retired >= 1);
    assert!(
        !gate_s3.objects.lock().unwrap().contains_key(&prefixed_b)
            && !gate_s3.objects.lock().unwrap().contains_key(&key_b)
    );

    // Scenario C: Gate PUT, suspend user mid-flight -> finalize sees suspension -> retires failed & returns 403/401!
    let (tx_c, rx_c) = oneshot::channel();
    *gate_s3.put_gate.lock().unwrap() = Some(rx_c);
    let aid_c = Uuid::new_v4();
    let cc = client.clone();
    let uc = base_url.clone();
    let tc = token.clone();
    let aid_c_str = aid_c.to_string();
    let h_c = tokio::spawn(async move {
        put_avatar_http(&cc, &uc, &tc, "\"avatar-2\"", &aid_c_str, &ct, body).await
    });
    tokio::time::timeout(Duration::from_secs(5), gate_s3.put_started.notified())
        .await
        .unwrap();

    execute(
        &ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'banned', token_version = token_version + 1 WHERE id = $1",
        vec![user.id.into()],
    )
    .await;
    let _ = tx_c.send(());
    let (st_c, _) = h_c.await.unwrap();
    assert!(matches!(st_c, 401 | 403), "unexpected status {st_c}");

    let row_c = user_avatars::Model::find_by_user_and_attempt(&ctx.db, user.id, aid_c)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row_c.status, "retired");
    assert_eq!(row_c.retired_reason.as_deref(), Some("failed"));
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 2);

    app_task.abort();
    s3_task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn tc_av_04_two_barrier_puts_and_cleanup_skip_locked_under_pg_blocking_pids() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, _gate_s3, s3_task) = spawn_gated_s3().await;
    let (ctx, base_url, app_task) = spawn_gated_http_app(&boot, endpoint).await;
    let client = reqwest::Client::new();

    // 1. Two Barrier-synchronized concurrent PUTs with identical If-Match `"avatar-0"`
    let user = create_user(&ctx, "av04-barrier@example.test", TEST_PASSWORD, true).await;
    let token = login_http(&client, &base_url, &user.email).await;
    let ct = format!("multipart/form-data; boundary={BOUNDARY}");
    let body = build_multipart(&make_png(64, 64));

    let barrier = Arc::new(Barrier::new(2));
    let (b1, b2) = (Arc::clone(&barrier), Arc::clone(&barrier));
    let (c1, c2) = (client.clone(), client.clone());
    let (u1, u2) = (base_url.clone(), base_url.clone());
    let (t1, t2) = (token.clone(), token.clone());
    let (ct1, ct2) = (ct.clone(), ct.clone());
    let (body1, body2) = (body.clone(), body.clone());

    let h1 = tokio::spawn(async move {
        b1.wait().await;
        put_avatar_http(
            &c1,
            &u1,
            &t1,
            "\"avatar-0\"",
            &Uuid::new_v4().to_string(),
            &ct1,
            body1,
        )
        .await
    });
    let h2 = tokio::spawn(async move {
        b2.wait().await;
        put_avatar_http(
            &c2,
            &u2,
            &t2,
            "\"avatar-0\"",
            &Uuid::new_v4().to_string(),
            &ct2,
            body2,
        )
        .await
    });

    let (r1, r2) = tokio::join!(h1, h2);
    let (st1, p1) = r1.unwrap();
    let (st2, p2) = r2.unwrap();
    let mut statuses = [st1, st2];
    statuses.sort_unstable();
    assert_eq!(
        statuses[0], 200,
        "one request must succeed: ({st1}:{p1}, {st2}:{p2})"
    );
    assert!(
        matches!(statuses[1], 409 | 412),
        "loser must get 409/412, got {statuses:?}"
    );
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 1);

    let rows = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user.id))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(rows.iter().filter(|r| r.status == "active").count(), 1);
    assert_eq!(rows.iter().filter(|r| r.status == "pending").count(), 0);

    // 2. Deterministic pg_blocking_pids + SKIP LOCKED proof:
    // Plant an expired pending row on a fresh user, hold `users FOR UPDATE`, launch `remove_avatar`
    // (proven blocked on `users` lock), verify `run_cleanup` skips the locked user immediately,
    // then commit holder with version bump so blocked `remove_avatar` sees committed state -> 412!
    let user2 = create_user(&ctx, "av04-lock@example.test", TEST_PASSWORD, true).await;
    execute(
        &ctx,
        "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, status, base_version, content_type, size_bytes, width, height, sha256, upload_expires_at)
         VALUES ($1, $2, $3, $4, 'pending', 0, 'image/webp', 64, 32, 32, $5, now() - interval '1 minute')",
        vec![
            Uuid::new_v4().into(),
            user2.id.into(),
            Uuid::new_v4().into(),
            format!("avatars/{}/{}.webp", user2.pid, Uuid::new_v4()).into(),
            "0".repeat(64).into(),
        ],
    )
    .await;

    let holder = ctx.db.begin().await.unwrap();
    let holder_pid: i32 = holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_backend_pid() AS pid FROM users WHERE id = $1 FOR UPDATE",
            [user2.id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap();

    let ctx_waiter = ctx.clone();
    let actor2 = Actor {
        id: user2.id,
        pid: user2.pid,
        role: Role::User,
        status: AccountStatus::Active,
    };
    let tv2 = user2.token_version;
    let waiter =
        tokio::spawn(async move { avatars::remove_avatar(&ctx_waiter, &actor2, tv2, 0).await });

    // Poll `pg_blocking_pids` until Postgres confirms `waiter` is blocked on `holder_pid`.
    let mut blocked = 0_i64;
    for _ in 0..40 {
        blocked = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT count(*)::bigint AS n FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND $1 = ANY(pg_blocking_pids(pid))",
                [holder_pid.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "n")
            .unwrap();
        if blocked > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        blocked > 0,
        "remove_avatar must wait on users FOR UPDATE lock"
    );
    assert!(!waiter.is_finished());

    // Cleanup runs `FOR UPDATE OF u SKIP LOCKED`: completes fast without blocking or retiring user2!
    let t0 = std::time::Instant::now();
    let sum_locked = avatars::run_cleanup(&ctx).await.unwrap();
    assert!(t0.elapsed() < Duration::from_secs(1));
    assert_eq!(sum_locked.expired_pending, 0);

    // Mutate version in holder tx and commit; blocked waiter unblocks & rejects stale version 0 -> 412!
    holder
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET avatar_version = 1 WHERE id = $1",
            [user2.id.into()],
        ))
        .await
        .unwrap();
    holder.commit().await.unwrap();

    let waiter_res = waiter.await.unwrap();
    assert!(matches!(waiter_res, Err(AppError::AvatarVersionConflict)));

    // Now that lock is free, cleanup retires user2's expired pending row without touching version!
    let sum_after = avatars::run_cleanup(&ctx).await.unwrap();
    assert_eq!(sum_after.expired_pending, 1);
    assert_eq!(reload(&ctx, user2.id).await.avatar_version, 1);

    app_task.abort();
    s3_task.abort();
}
