//! Integration tests for Finding 7:
//! - `API-89`: `PUT /api/v1/admin/events/{event_id}/banner`
//! - `API-90`: `DELETE /api/v1/admin/events/{event_id}/banner`
//! - `API-91`: `GET /api/v1/events/{event_id}/banner/{banner_id}`
//! - `API-14` / `API-15` public `EventSummaryView` & `EventView` banner attachment
//! - `API-33` draft delete banner retirement (`retired_reason = 'event_deleted'`)

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    body::Bytes,
    http::{header, HeaderName, HeaderValue},
};
use event_platform::{app::App, models::_entities::event_banners, settings::AppSettings};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbImage};
use loco_rs::{
    app::{AppContext, Hooks, SharedStore},
    boot::BootResult,
    config::{AwsStorageConfig, StorageConfig},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, fetch_guest_csrf, insert_event, login, row, TestRequestSessionExt,
    TestSession, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn make_rgb_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgb([((x * 7) % 255) as u8, ((y * 11) % 255) as u8, 130]);
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

const BOUNDARY: &str = "----BannerTestBoundary1a2b3c";

fn multipart_file(filename: &str, content_type: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

#[derive(Clone, Copy)]
enum MockS3Mode {
    Ok,
    Put403,
}

struct MockS3State {
    mode: Mutex<MockS3Mode>,
    objects: Mutex<HashMap<String, Vec<u8>>>,
}

async fn spawn_mock_s3() -> (String, Arc<MockS3State>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockS3State {
        mode: Mutex::new(MockS3Mode::Ok),
        objects: Mutex::new(HashMap::new()),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state_clone = Arc::clone(&state);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let st = Arc::clone(&state_clone);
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
                let mode = *st.mode.lock().unwrap();
                let key = path.trim_start_matches('/').to_string();

                let (status, resp_body) = match (method, mode) {
                    ("PUT", MockS3Mode::Ok) => {
                        st.objects.lock().unwrap().insert(key, body);
                        ("200 OK", Vec::new())
                    }
                    ("PUT", MockS3Mode::Put403) => (
                        "403 Forbidden",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Denied</Message></Error>"#.to_vec(),
                    ),
                    ("GET", _) => {
                        if let Some(obj) = st.objects.lock().unwrap().get(&key).cloned() {
                            ("200 OK", obj)
                        } else {
                            (
                                "404 Not Found",
                                br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>NoSuchKey</Code><Message>Missing</Message></Error>"#.to_vec(),
                            )
                        }
                    }
                    ("HEAD", _) => {
                        let obj_len = st.objects.lock().unwrap().get(&key).map(|v| v.len());
                        if let Some(len) = obj_len {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(hdr.as_bytes()).await;
                            return;
                        }
                        ("404 Not Found", Vec::new())
                    }
                    ("DELETE", _) => {
                        st.objects.lock().unwrap().remove(&key);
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

async fn build_banner_server(base: &BootResult, endpoint: String) -> (AppContext, TestServer) {
    let mut ctx = base.app_context.clone();
    let settings = (*AppSettings::get(&ctx).unwrap()).clone();
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);
    ctx.config.storage = StorageConfig::Aws(AwsStorageConfig {
        bucket: "test-banners".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("banner test router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("mock server");
    (ctx, server)
}

async fn put_banner_req(
    server: &TestServer,
    token: &TestSession,
    event_pid: &str,
    if_match: Option<&str>,
    attempt_id: Option<&str>,
    ct: &str,
    body: Vec<u8>,
) -> axum_test::TestResponse {
    let mut req = server
        .put(&format!("/api/v1/admin/events/{event_pid}/banner"))
        .with_session(token)
        .content_type(ct);
    if let Some(tag) = if_match {
        req = req.add_header(header::IF_MATCH, HeaderValue::from_str(tag).unwrap());
    }
    if let Some(aid) = attempt_id {
        req = req.add_header(
            HeaderName::from_static("upload-attempt-id"),
            HeaderValue::from_str(aid).unwrap(),
        );
    }
    req.bytes(Bytes::from(body)).await
}

#[tokio::test]
#[serial]
async fn api84_85_86_banner_upload_preconditions_public_draft_delivery_replace_delete_and_draft_event_retirement(
) {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3().await;
    let (ctx, server) = build_banner_server(&boot, endpoint).await;

    let admin = create_admin(&ctx, "banner-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let member = create_user(&ctx, "banner-member@example.test", TEST_PASSWORD, true).await;
    let member_tok = login(&server, &member.email, TEST_PASSWORD).await;

    let draft_pid = insert_event(
        &ctx,
        admin.id,
        "draft",
        &[("title", "'Banner Lifecycle Event'")],
    )
    .await;

    let (ct_valid, body_valid) = multipart_file("hero.png", "image/png", &make_rgb_png(1600, 900));

    // 1. Auth & precondition checks.
    let guest = fetch_guest_csrf(&server).await;
    assert_eq!(
        server
            .put(&format!("/api/v1/admin/events/{draft_pid}/banner"))
            .with_guest_csrf(&guest)
            .content_type(&ct_valid)
            .bytes(Bytes::from(body_valid.clone()))
            .await
            .status_code(),
        401
    );
    assert_eq!(
        put_banner_req(
            &server,
            &member_tok,
            &draft_pid,
            Some("\"banner-0\""),
            Some(&Uuid::new_v4().to_string()),
            &ct_valid,
            body_valid.clone(),
        )
        .await
        .status_code(),
        403
    );
    assert_eq!(
        put_banner_req(
            &server,
            &admin_tok,
            &draft_pid,
            None,
            Some(&Uuid::new_v4().to_string()),
            &ct_valid,
            body_valid.clone(),
        )
        .await
        .status_code(),
        428
    );
    assert_eq!(
        put_banner_req(
            &server,
            &admin_tok,
            &draft_pid,
            Some("banner-0"), // missing quotes -> malformed If-Match
            Some(&Uuid::new_v4().to_string()),
            &ct_valid,
            body_valid.clone(),
        )
        .await
        .status_code(),
        400
    );
    assert_eq!(
        put_banner_req(
            &server,
            &admin_tok,
            &draft_pid,
            Some("\"banner-99\""),
            Some(&Uuid::new_v4().to_string()),
            &ct_valid,
            body_valid.clone(),
        )
        .await
        .status_code(),
        412
    );
    // Too small dimensions (< 320x180) -> 400 validation_failed.
    let (ct_small, body_small) = multipart_file("tiny.png", "image/png", &make_rgb_png(100, 100));
    assert_eq!(
        put_banner_req(
            &server,
            &admin_tok,
            &draft_pid,
            Some("\"banner-0\""),
            Some(&Uuid::new_v4().to_string()),
            &ct_small,
            body_small,
        )
        .await
        .status_code(),
        400
    );

    // 2. Valid PUT upload normalizes 1600x900 PNG -> 1280x720 lossless WebP, version 1.
    let attempt1 = Uuid::new_v4().to_string();
    let up1 = put_banner_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some("\"banner-0\""),
        Some(&attempt1),
        &ct_valid,
        body_valid.clone(),
    )
    .await;
    assert_eq!(up1.status_code(), 200, "{}", up1.text());
    assert_eq!(up1.header(header::ETAG).to_str().unwrap(), "\"banner-1\"");
    assert_eq!(
        up1.header(header::CACHE_CONTROL).to_str().unwrap(),
        "no-store"
    );
    let view1 = json_body(&up1.text());
    assert_eq!(view1["banner_version"], "1");
    let b1 = &view1["banner"];
    assert_eq!(b1["content_type"], "image/webp");
    assert_eq!(b1["width"], 1280);
    assert_eq!(b1["height"], 720);
    let b1_url = b1["url"].as_str().unwrap().to_string();
    let b1_id = Uuid::parse_str(b1["id"].as_str().unwrap()).unwrap();

    // Idempotent replay with same Upload-Attempt-ID & initial If-Match returns the active banner without incrementing version.
    let replay1 = put_banner_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some("\"banner-0\""),
        Some(&attempt1),
        &ct_valid,
        body_valid.clone(),
    )
    .await;
    assert_eq!(replay1.status_code(), 200, "{}", replay1.text());
    assert_eq!(json_body(&replay1.text())["banner_version"], "1");
    assert_eq!(
        json_body(&replay1.text())["banner"]["id"],
        b1_id.to_string()
    );

    // 3. While event is still draft: guest & member get 404; admin gets private no-store + Vary: Cookie.
    assert_eq!(server.get(&b1_url).await.status_code(), 404);
    assert_eq!(
        server
            .get(&b1_url)
            .with_session(&member_tok)
            .await
            .status_code(),
        404
    );

    let draft_get = server.get(&b1_url).with_session(&admin_tok).await;
    assert_eq!(draft_get.status_code(), 200);
    assert_eq!(
        draft_get.header(header::CONTENT_TYPE).to_str().unwrap(),
        "image/webp"
    );
    assert_eq!(
        draft_get
            .header(header::X_CONTENT_TYPE_OPTIONS)
            .to_str()
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        draft_get
            .header(header::CONTENT_DISPOSITION)
            .to_str()
            .unwrap(),
        "inline; filename=\"event-banner.webp\""
    );
    assert_eq!(
        draft_get.header(header::CACHE_CONTROL).to_str().unwrap(),
        "private, no-store"
    );
    let draft_vary = draft_get.header(header::VARY);
    let draft_vary = draft_vary.to_str().unwrap();
    assert!(
        draft_vary
            .split(',')
            .any(|v| v.trim().eq_ignore_ascii_case("cookie")),
        "expected Vary to include Cookie, got {draft_vary}"
    );
    let draft_etag = draft_get.header(header::ETAG).to_str().unwrap().to_string();
    assert!(
        draft_etag.starts_with('"')
            && draft_etag.ends_with('"')
            && draft_etag.len() == 66
            && draft_etag[1..65].chars().all(|c| c.is_ascii_hexdigit()),
        "expected quoted 64-hex sha256 ETag, got {draft_etag}"
    );
    assert!(draft_get.as_bytes().starts_with(b"RIFF"));

    // Admin conditional GET -> 304 Not Modified.
    let draft_304 = server
        .get(&b1_url)
        .with_session(&admin_tok)
        .add_header(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(&draft_etag).unwrap(),
        )
        .await;
    assert_eq!(draft_304.status_code(), 304);

    // 4. Publish event -> guest sees banner in API-14 list, API-15 detail, and gets immutable public cache on API-91.
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{draft_pid}/publish"))
            .with_session(&admin_tok)
            .await
            .status_code(),
        200
    );

    let list_res = server.get("/api/v1/events?page_size=20").await;
    assert_eq!(list_res.status_code(), 200);
    let list_items = json_body(&list_res.text())["data"]
        .as_array()
        .unwrap()
        .clone();
    let summary_ev = list_items
        .iter()
        .find(|e| e["id"] == draft_pid)
        .expect("published event in summary list");
    assert_eq!(summary_ev["banner_version"], "1");
    assert_eq!(summary_ev["banner"]["id"], b1_id.to_string());

    let detail_res = server.get(&format!("/api/v1/events/{draft_pid}")).await;
    assert_eq!(detail_res.status_code(), 200);
    let detail_json = json_body(&detail_res.text());
    assert_eq!(detail_json["banner_version"], "1");
    assert_eq!(detail_json["banner"]["url"], b1_url);

    let pub_get = server.get(&b1_url).await;
    assert_eq!(pub_get.status_code(), 200);
    assert_eq!(
        pub_get.header(header::CACHE_CONTROL).to_str().unwrap(),
        "public, max-age=86400, immutable"
    );
    assert_eq!(pub_get.header(header::ETAG).to_str().unwrap(), draft_etag);
    assert!(
        pub_get
            .maybe_header(header::VARY)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .is_none_or(|s| !s
                .split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
        "public banner must not vary on Cookie"
    );
    let cached_objects = std::mem::take(&mut *mock_s3.objects.lock().unwrap());
    let pub_304 = server
        .get(&b1_url)
        .add_header(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(&draft_etag).unwrap(),
        )
        .await;
    assert_eq!(pub_304.status_code(), 304);
    assert_eq!(pub_304.header(header::ETAG).to_str().unwrap(), draft_etag);
    assert_eq!(
        pub_304.header(header::CACHE_CONTROL).to_str().unwrap(),
        "public, max-age=86400, immutable"
    );
    *mock_s3.objects.lock().unwrap() = cached_objects;

    let stale_session = server
        .get(&b1_url)
        .add_header("cookie", "eh_session=")
        .await;
    assert_eq!(stale_session.status_code(), 200);
    assert!(stale_session.maybe_header(header::SET_COOKIE).is_none());

    // 5. Storage outage during replacement -> 503 retires failed pending attempt without incrementing banner_version.
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Put403;
    let fail_up = put_banner_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some("\"banner-1\""),
        Some(&Uuid::new_v4().to_string()),
        &ct_valid,
        body_valid.clone(),
    )
    .await;
    assert_eq!(fail_up.status_code(), 503, "{}", fail_up.text());
    assert_eq!(row(&ctx, &draft_pid).await.banner_version, 1);

    // 6. Replace with valid 640x360 image -> version 2, old banner retired with reason 'replaced', old URL returns 404.
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Ok;
    let (ct_small_ok, body_small_ok) =
        multipart_file("banner2.png", "image/png", &make_rgb_png(640, 360));
    let up2 = put_banner_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some("\"banner-1\""),
        Some(&Uuid::new_v4().to_string()),
        &ct_small_ok,
        body_small_ok,
    )
    .await;
    assert_eq!(up2.status_code(), 200, "{}", up2.text());
    assert_eq!(up2.header(header::ETAG).to_str().unwrap(), "\"banner-2\"");
    let view2 = json_body(&up2.text());
    assert_eq!(view2["banner_version"], "2");
    assert_eq!(view2["banner"]["width"], 640);
    assert_eq!(view2["banner"]["height"], 360);
    let b2_url = view2["banner"]["url"].as_str().unwrap().to_string();

    assert_eq!(server.get(&b1_url).await.status_code(), 404);
    assert_eq!(server.get(&b2_url).await.status_code(), 200);

    let b1_db = event_banners::Entity::find()
        .filter(event_banners::Column::Pid.eq(b1_id))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(b1_db.status, "retired");
    assert_eq!(b1_db.retired_reason.as_deref(), Some("replaced"));

    // 7. DELETE /banner with wrong If-Match -> 412; valid If-Match -> 200, version 3, banner null.
    let del_bad = server
        .delete(&format!("/api/v1/admin/events/{draft_pid}/banner"))
        .with_session(&admin_tok)
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"banner-1\""))
        .await;
    assert_eq!(del_bad.status_code(), 412);

    let del_ok = server
        .delete(&format!("/api/v1/admin/events/{draft_pid}/banner"))
        .with_session(&admin_tok)
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"banner-2\""))
        .await;
    assert_eq!(del_ok.status_code(), 200, "{}", del_ok.text());
    assert_eq!(
        del_ok.header(header::ETAG).to_str().unwrap(),
        "\"banner-3\""
    );
    let del_view = json_body(&del_ok.text());
    assert_eq!(del_view["banner_version"], "3");
    assert!(del_view["banner"].is_null());
    assert_eq!(server.get(&b2_url).await.status_code(), 404);

    // Cancelled event rejects banner mutations -> 409 invalid_state_transition.
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{draft_pid}/cancel"))
            .with_session(&admin_tok)
            .json(&json!({ "reason": "Closed" }))
            .await
            .status_code(),
        200
    );
    let mut_cancelled = put_banner_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some("\"banner-3\""),
        Some(&Uuid::new_v4().to_string()),
        &ct_valid,
        body_valid.clone(),
    )
    .await;
    assert_eq!(mut_cancelled.status_code(), 409, "{}", mut_cancelled.text());
    assert_eq!(
        json_body(&mut_cancelled.text())["error"],
        "invalid_state_transition"
    );

    // 8. API-33 deleting a draft event retires its active banner with retired_reason='event_deleted' and unlinks event_id.
    let draft2_pid =
        insert_event(&ctx, admin.id, "draft", &[("title", "'Draft With Banner'")]).await;
    let draft2_up = put_banner_req(
        &server,
        &admin_tok,
        &draft2_pid,
        Some("\"banner-0\""),
        Some(&Uuid::new_v4().to_string()),
        &ct_valid,
        body_valid,
    )
    .await;
    assert_eq!(draft2_up.status_code(), 200);
    let draft2_banner_id = Uuid::parse_str(
        json_body(&draft2_up.text())["banner"]["id"]
            .as_str()
            .unwrap(),
    )
    .unwrap();

    let draft_del = server
        .delete(&format!("/api/v1/admin/events/{draft2_pid}"))
        .with_session(&admin_tok)
        .await;
    assert_eq!(draft_del.status_code(), 204, "{}", draft_del.text());

    let retired_banner = event_banners::Entity::find()
        .filter(event_banners::Column::Pid.eq(draft2_banner_id))
        .order_by_desc(event_banners::Column::Id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retired_banner.status, "retired");
    assert_eq!(
        retired_banner.retired_reason.as_deref(),
        Some("event_deleted")
    );
    assert!(retired_banner.event_id.is_none());

    s3_task.abort();
}
