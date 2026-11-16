//! Request & MinIO/S3 lifecycle tests for User Avatars (`TC-AV-01..03`, `05`, `07`, `09..11`, `13`).

use std::{
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    body::Bytes,
    http::{header, HeaderName, HeaderValue},
};
use event_platform::{app::App, models::_entities::user_avatars, settings::AppSettings};
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder},
    DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, RgbImage, RgbaImage,
};
use loco_rs::{
    app::{AppContext, Hooks, SharedStore},
    boot::BootResult,
    config::{AwsStorageConfig, StorageConfig},
    controller::middleware::limit_payload::{DefaultBodyLimitKind, LimitPayload},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::Value;
use serial_test::serial;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::support::{
    app_server, auth_header, create_admin, create_manual_verified_user, create_user, execute,
    login, mock_server, reload, TEST_PASSWORD,
};

// ---------------------------------------------------------------------------
// Synthetic image & multipart builders
// ---------------------------------------------------------------------------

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

fn make_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let alpha = if x < w / 2 { 0 } else { 255 };
        *px = image::Rgba([((x * 5) % 255) as u8, ((y * 9) % 255) as u8, 210, alpha]);
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
        .unwrap();
    out
}

fn make_jpeg_with_orientation(w: u32, h: u32, orientation: u16) -> Vec<u8> {
    let mut img = RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let r = if y < h / 2 { 245 } else { 10 };
        let b = if y < h / 2 { 10 } else { 245 };
        *px = image::Rgb([r, ((x * 3) % 255) as u8, b]);
    }
    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 90)
        .encode_image(&DynamicImage::ImageRgb8(img))
        .unwrap();

    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"Exif\0\0II");
    tiff.extend_from_slice(&42_u16.to_le_bytes());
    tiff.extend_from_slice(&8_u32.to_le_bytes());
    tiff.extend_from_slice(&1_u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
    tiff.extend_from_slice(&3_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&0_u16.to_le_bytes());
    tiff.extend_from_slice(&0_u32.to_le_bytes());

    let seg_len = u16::try_from(tiff.len() + 2).unwrap();
    let mut out = Vec::with_capacity(jpg.len() + tiff.len() + 4);
    out.extend_from_slice(&jpg[0..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&jpg[2..]);
    out
}

fn make_webp(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 220])
    });
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
    out
}

/// Pads a valid 64x64 PNG with valid `tEXt` chunks to reach `exact_total_len` bytes.
fn make_exact_size_png(exact_total_len: usize) -> Vec<u8> {
    let base = make_rgb_png(64, 64);
    assert!(exact_total_len > base.len() + 14);
    let iend_pos = base.len() - 12;
    let delta = exact_total_len - base.len();
    // Chunk overhead is 12 bytes (`len + "tEXt" + crc`), minimum data = 2 bytes (`k\0`).
    let payload_len = delta - 12;
    let mut data = Vec::with_capacity(payload_len);
    data.extend_from_slice(b"pad\0");
    data.resize(payload_len, b'a');
    let chunk = png_chunk(b"tEXt", &data);
    let mut out = Vec::with_capacity(exact_total_len);
    out.extend_from_slice(&base[..iend_pos]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&base[iend_pos..]);
    assert_eq!(out.len(), exact_total_len);
    out
}

fn insert_png_chunk_before_idat(png: &[u8], kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let chunk = png_chunk(kind, data);
    let pos = png.windows(4).position(|w| w == b"IDAT").unwrap() - 4;
    let mut out = Vec::with_capacity(png.len() + chunk.len());
    out.extend_from_slice(&png[..pos]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[pos..]);
    out
}

const BOUNDARY: &str = "----AvatarTestBoundary9f8d7c";

fn build_multipart_single(
    field: &str,
    filename: &str,
    content_type: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

fn multipart_content_type() -> String {
    format!("multipart/form-data; boundary={BOUNDARY}")
}

fn assert_webp_clean(bytes: &[u8]) {
    assert!(bytes.len() >= 12);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let mut pos = 12_usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        assert!(
            !matches!(id, b"EXIF" | b"ICCP" | b"XMP " | b"ANIM" | b"ANMF"),
            "unexpected metadata/anim chunk {:?}",
            std::str::from_utf8(id)
        );
        pos = pos + 8 + len + (len % 2);
    }
    assert_eq!(pos, bytes.len());
}

async fn cleanup_user_minio_objects(ctx: &AppContext, user_id: i64) {
    let rows = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user_id))
        .all(&ctx.db)
        .await
        .unwrap_or_default();
    for r in rows {
        if let Some(key) = r.object_key {
            let _ = ctx.storage.delete(Path::new(&key)).await;
        }
    }
}

async fn build_custom_server(
    base: &BootResult,
    mutate_settings: impl FnOnce(&mut AppSettings),
    mutate_storage: Option<AwsStorageConfig>,
    outer_body_limit: Option<usize>,
    mock_transport: bool,
) -> (AppContext, TestServer) {
    let mut ctx = base.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    mutate_settings(&mut settings);
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);
    if let Some(s3) = mutate_storage {
        ctx.config.storage = StorageConfig::Aws(s3);
    }
    if let Some(limit) = outer_body_limit {
        ctx.config.server.middlewares.limit_payload = Some(LimitPayload {
            body_limit: DefaultBodyLimitKind::Limit(limit),
        });
    }
    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("custom router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = if mock_transport {
        TestServer::builder()
            .mock_transport()
            .build(router)
            .expect("mock server")
    } else {
        TestServer::new(router.into_make_service()).expect("http test server")
    };
    (ctx, server)
}

async fn put_avatar_req(
    server: &TestServer,
    token: &str,
    if_match: Option<&str>,
    attempt_id: Option<&str>,
    ct: &str,
    body: Vec<u8>,
) -> axum_test::TestResponse {
    let auth = auth_header(token);
    let mut req = server
        .put("/api/v1/me/avatar")
        .add_header(auth.0, auth.1)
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

// ---------------------------------------------------------------------------
// Mock S3 HTTP server for deterministic 403/500/timeout/delayed-PUT testing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum MockS3Mode {
    Ok,
    Put403,
    Put500,
    PutDelay(Duration),
    Get403,
    Get404,
    Get500,
    GetDelay(Duration),
}

struct MockS3State {
    mode: Mutex<MockS3Mode>,
    objects: Mutex<std::collections::HashMap<String, Vec<u8>>>,
    put_count: AtomicUsize,
}

async fn spawn_mock_s3(
    initial: MockS3Mode,
) -> (String, Arc<MockS3State>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockS3State {
        mode: Mutex::new(initial),
        objects: Mutex::new(std::collections::HashMap::new()),
        put_count: AtomicUsize::new(0),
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
                    ("PUT", MockS3Mode::Ok | MockS3Mode::Get403 | MockS3Mode::Get404 | MockS3Mode::Get500 | MockS3Mode::GetDelay(_)) => {
                        st.put_count.fetch_add(1, Ordering::SeqCst);
                        st.objects.lock().unwrap().insert(key, body);
                        ("200 OK", Vec::new())
                    }
                    ("PUT", MockS3Mode::Put403) => {
                        st.put_count.fetch_add(1, Ordering::SeqCst);
                        (
                            "403 Forbidden",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Denied</Message></Error>"#.to_vec(),
                        )
                    }
                    ("PUT", MockS3Mode::Put500) => {
                        st.put_count.fetch_add(1, Ordering::SeqCst);
                        (
                            "500 Internal Server Error",
                            br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>InternalError</Code><Message>Boom</Message></Error>"#.to_vec(),
                        )
                    }
                    ("PUT", MockS3Mode::PutDelay(d)) => {
                        st.put_count.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(d).await;
                        st.objects.lock().unwrap().insert(key, body);
                        ("200 OK", Vec::new())
                    }
                    ("GET", MockS3Mode::Get403) => (
                        "403 Forbidden",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Denied</Message></Error>"#.to_vec(),
                    ),
                    ("GET", MockS3Mode::Get404) => (
                        "404 Not Found",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>NoSuchKey</Code><Message>Missing</Message></Error>"#.to_vec(),
                    ),
                    ("GET", MockS3Mode::Get500) => (
                        "500 Internal Server Error",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>InternalError</Code><Message>Boom</Message></Error>"#.to_vec(),
                    ),
                    ("GET", MockS3Mode::GetDelay(d)) => {
                        tokio::time::sleep(d).await;
                        ("200 OK", Vec::new())
                    }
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
                        let obj_len = { st.objects.lock().unwrap().get(&key).map(|obj| obj.len()) };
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

// ---------------------------------------------------------------------------
// TC-AV-01: Live MinIO upload JPEG(EXIF), PNG(RGBA), WebP & private GET headers
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_01_live_minio_upload_formats_exif_alpha_and_private_delivery() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = app_server(&boot);

    let user = create_manual_verified_user(ctx, "av01-user@example.test", TEST_PASSWORD).await;
    let token = login(&server, "av01-user@example.test", TEST_PASSWORD).await;

    // 1. JPEG 1024x512 with EXIF Orientation 6 -> 256x512 WebP, stripped metadata
    let jpg = make_jpeg_with_orientation(1024, 512, 6);
    let aid1 = Uuid::new_v4().to_string();
    let res1 = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-0\""),
        Some(&aid1),
        &multipart_content_type(),
        build_multipart_single("file", "../../evil.jpg", "image/jpeg", &jpg),
    )
    .await;
    assert_eq!(res1.status_code(), 200, "{}", res1.text());
    assert_eq!(res1.header(header::ETAG).to_str().unwrap(), "\"avatar-1\"");
    assert_eq!(
        res1.header(header::CACHE_CONTROL).to_str().unwrap(),
        "no-store"
    );
    let view1: Value = serde_json::from_str(&res1.text()).unwrap();
    assert_eq!(view1["avatar_version"], "1");
    let av1 = &view1["avatar"];
    assert_eq!(av1["width"], 256);
    assert_eq!(av1["height"], 512);
    assert_eq!(av1["content_type"], "image/webp");
    let url1 = av1["url"].as_str().unwrap().to_string();
    let av1_pid = Uuid::parse_str(av1["id"].as_str().unwrap()).unwrap();

    // Verify private GET endpoint returns exact bytes + security headers
    let auth = auth_header(&token);
    let get1 = server
        .get(&url1)
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(get1.status_code(), 200);
    assert_eq!(
        get1.header(header::CONTENT_TYPE).to_str().unwrap(),
        "image/webp"
    );
    assert_eq!(
        get1.header(header::X_CONTENT_TYPE_OPTIONS)
            .to_str()
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        get1.header(header::CONTENT_DISPOSITION).to_str().unwrap(),
        "inline; filename=\"avatar.webp\""
    );
    assert_eq!(
        get1.header(header::CACHE_CONTROL).to_str().unwrap(),
        "private, no-store"
    );
    let raw_webp1 = get1.as_bytes();
    assert_webp_clean(raw_webp1);
    let db_row1 = user_avatars::Entity::find()
        .filter(user_avatars::Column::Pid.eq(av1_pid))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_row1.status, "active");
    assert_eq!(
        db_row1.sha256.as_deref(),
        Some(hex::encode(Sha256::digest(raw_webp1)).as_str())
    );
    assert_eq!(db_row1.size_bytes, Some(raw_webp1.len() as i64));
    assert!(
        ctx.storage
            .stat(Path::new(db_row1.object_key.as_deref().unwrap()))
            .await
            .is_ok(),
        "object must exist on live MinIO"
    );

    // 2. Replace with RGBA PNG (80x60 -> no upscaling, preserves alpha)
    let png_rgba = make_rgba_png(80, 60);
    let aid2 = Uuid::new_v4().to_string();
    let res2 = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&aid2),
        &multipart_content_type(),
        build_multipart_single("file", "alpha.png", "image/png", &png_rgba),
    )
    .await;
    assert_eq!(res2.status_code(), 200, "{}", res2.text());
    let view2: Value = serde_json::from_str(&res2.text()).unwrap();
    assert_eq!(view2["avatar_version"], "2");
    assert_eq!(view2["avatar"]["width"], 80);
    assert_eq!(view2["avatar"]["height"], 60);

    // Old avatar URL now returns 404, old DB row retired as `replaced`
    let get_old = server
        .get(&url1)
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(get_old.status_code(), 404);
    let db_row1_after = user_avatars::Entity::find_by_id(db_row1.id)
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db_row1_after.status, "retired");
    assert_eq!(db_row1_after.retired_reason.as_deref(), Some("replaced"));
    assert!(db_row1_after.purge_after.is_some());

    // New avatar preserves alpha pixels
    let url2 = view2["avatar"]["url"].as_str().unwrap();
    let get2 = server
        .get(url2)
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(get2.status_code(), 200);
    let decoded2 = image::load_from_memory_with_format(get2.as_bytes(), ImageFormat::WebP)
        .unwrap()
        .to_rgba8();
    assert_eq!(decoded2.get_pixel(0, 0)[3], 0);
    assert_eq!(decoded2.get_pixel(79, 0)[3], 255);

    // 3. Replace with WebP
    let webp = make_webp(640, 640);
    let aid3 = Uuid::new_v4().to_string();
    let res3 = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-2\""),
        Some(&aid3),
        &multipart_content_type(),
        build_multipart_single("file", "pic.webp", "image/webp", &webp),
    )
    .await;
    assert_eq!(res3.status_code(), 200, "{}", res3.text());
    let view3: Value = serde_json::from_str(&res3.text()).unwrap();
    assert_eq!(view3["avatar_version"], "3");
    assert_eq!(view3["avatar"]["width"], 512);
    assert_eq!(view3["avatar"]["height"], 512);

    cleanup_user_minio_objects(ctx, user.id).await;
}

// ---------------------------------------------------------------------------
// TC-AV-02: Invalid/malicious/animated/oversized images leave active untouched
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_02_rejects_invalid_and_malicious_payloads_preserving_active_avatar() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = mock_server(&boot);

    let user = create_user(ctx, "av02-user@example.test", TEST_PASSWORD, true).await;
    let token = login(&server, "av02-user@example.test", TEST_PASSWORD).await;

    // Seed valid initial active avatar (version 1)
    let ok = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-0\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "ok.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(ok.status_code(), 200);
    let active_pid = reload(ctx, user.id).await.avatar_version;
    assert_eq!(active_pid, 1);

    let rows_before = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user.id))
        .count(&ctx.db)
        .await
        .unwrap();

    // Missing `file` part -> 400 invalid_request
    let r = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("other", "ok.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(r.status_code(), 400);
    assert_eq!(
        serde_json::from_str::<Value>(&r.text()).unwrap()["error"],
        "invalid_request"
    );

    // Unsupported MIME image/gif & image/svg+xml -> 415 unsupported_media_type
    for (ct, payload) in [
        ("image/gif", b"GIF89a".as_slice()),
        (
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".as_slice(),
        ),
    ] {
        let r = put_avatar_req(
            &server,
            &token,
            Some("\"avatar-1\""),
            Some(&Uuid::new_v4().to_string()),
            &multipart_content_type(),
            build_multipart_single("file", "bad.gif", ct, payload),
        )
        .await;
        assert_eq!(r.status_code(), 415, "{}", r.text());
        assert_eq!(
            serde_json::from_str::<Value>(&r.text()).unwrap()["error"],
            "unsupported_media_type"
        );
    }

    // PNG disguised as image/jpeg -> 400 validation_failed errors.file mime_mismatch
    let r_mismatch = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "x.jpg", "image/jpeg", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(r_mismatch.status_code(), 400);
    let b: Value = serde_json::from_str(&r_mismatch.text()).unwrap();
    assert_eq!(b["error"], "validation_failed");
    assert_eq!(b["errors"]["file"][0]["code"], "mime_mismatch");

    // Trailing polyglot bytes -> 400 invalid_image
    let mut poly = make_rgb_png(64, 64);
    poly.extend_from_slice(b"<html>polyglot</html>");
    let r_poly = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "p.png", "image/png", &poly),
    )
    .await;
    assert_eq!(r_poly.status_code(), 400);
    assert_eq!(
        serde_json::from_str::<Value>(&r_poly.text()).unwrap()["errors"]["file"][0]["code"],
        "invalid_image"
    );

    // APNG -> 400 animated_image
    let mut actl = Vec::new();
    actl.extend_from_slice(&2_u32.to_be_bytes());
    actl.extend_from_slice(&0_u32.to_be_bytes());
    let apng = insert_png_chunk_before_idat(&make_rgb_png(64, 64), b"acTL", &actl);
    let r_anim = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &apng),
    )
    .await;
    assert_eq!(r_anim.status_code(), 400);
    assert_eq!(
        serde_json::from_str::<Value>(&r_anim.text()).unwrap()["errors"]["file"][0]["code"],
        "animated_image"
    );

    // Too small 31x64 -> 400 dimensions_out_of_range
    let r_dim = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "tiny.png", "image/png", &make_rgb_png(31, 64)),
    )
    .await;
    assert_eq!(r_dim.status_code(), 400);
    assert_eq!(
        serde_json::from_str::<Value>(&r_dim.text()).unwrap()["errors"]["file"][0]["code"],
        "dimensions_out_of_range"
    );

    // Active avatar and DB rows must remain untouched (pre-insert failures insert 0 rows)
    assert_eq!(reload(ctx, user.id).await.avatar_version, 1);
    let rows_after = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user.id))
        .count(&ctx.db)
        .await
        .unwrap();
    assert_eq!(rows_before, rows_after);

    cleanup_user_minio_objects(ctx, user.id).await;
}

// ---------------------------------------------------------------------------
// TC-AV-03 & TC-AV-09: Post-insert failures retire attempt & immediate retry works
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_03_09_definite_post_insert_failures_retire_attempt_and_allow_immediate_retry() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3(MockS3Mode::Ok).await;
    let s3_cfg = AwsStorageConfig {
        bucket: "test-bucket".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    };
    let (ctx, server) = build_custom_server(
        &boot,
        |s| {
            s.avatars.storage_timeout_seconds = 1;
            s.avatars.handler_budget_ms = 2_500;
        },
        Some(s3_cfg),
        None,
        true,
    )
    .await;

    let user = create_user(&ctx, "av09@example.test", TEST_PASSWORD, true).await;
    let token = login(&server, "av09@example.test", TEST_PASSWORD).await;
    let png = make_rgb_png(64, 64);

    // Commit initial active avatar (version 1)
    let r0 = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-0\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &png),
    )
    .await;
    assert_eq!(r0.status_code(), 200);

    // Case 1..3: PUT returns 403, 500, and timeout (>1s)
    for (label, mode) in [
        ("put-403", MockS3Mode::Put403),
        ("put-500", MockS3Mode::Put500),
        (
            "put-timeout",
            MockS3Mode::PutDelay(Duration::from_millis(1300)),
        ),
    ] {
        *mock_s3.mode.lock().unwrap() = mode;
        let aid = Uuid::new_v4().to_string();
        let resp = put_avatar_req(
            &server,
            &token,
            Some("\"avatar-1\""),
            Some(&aid),
            &multipart_content_type(),
            build_multipart_single("file", "b.png", "image/png", &png),
        )
        .await;
        assert_eq!(resp.status_code(), 503, "{label}: {}", resp.text());
        assert_eq!(resp.header(header::RETRY_AFTER).to_str().unwrap(), "1");
        let b: Value = serde_json::from_str(&resp.text()).unwrap();
        assert_eq!(b["errors"]["upload"]["attempt_id"], aid);
        assert_eq!(b["errors"]["upload"]["state"], "retired");
        assert_eq!(b["errors"]["upload"]["retry"], "new_attempt");

        // Row must be committed as retired (`failed`), version still 1, old active still active
        let row = user_avatars::Model::find_by_user_and_attempt(
            &ctx.db,
            user.id,
            Uuid::parse_str(&aid).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(row.status, "retired");
        assert_eq!(row.retired_reason.as_deref(), Some("failed"));
        assert_eq!(reload(&ctx, user.id).await.avatar_version, 1);
    }

    // Immediate retry with NEW UUID v4 & SAME If-Match "avatar-1" succeeds without waiting for TTL!
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Ok;
    let r_retry = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "c.png", "image/png", &png),
    )
    .await;
    assert_eq!(r_retry.status_code(), 200, "{}", r_retry.text());
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 2);

    // Case 4: DB finalize fails (trigger rejects status='active') while retirement succeeds -> state='retired'
    ctx.db
        .execute_unprepared(
            r"
            CREATE OR REPLACE FUNCTION fail_avatar_activate() RETURNS trigger AS $$
            BEGIN
                IF NEW.status = 'active' THEN
                    RAISE EXCEPTION 'simulated finalize failure';
                END IF;
                RETURN NEW;
            END;
            $$ LANGUAGE plpgsql;
            CREATE TRIGGER trg_fail_avatar_activate
                BEFORE UPDATE ON user_avatars
                FOR EACH ROW EXECUTE FUNCTION fail_avatar_activate();
            ",
        )
        .await
        .unwrap();

    let aid_fin_fail = Uuid::new_v4().to_string();
    let r_fin = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-2\""),
        Some(&aid_fin_fail),
        &multipart_content_type(),
        build_multipart_single("file", "d.png", "image/png", &png),
    )
    .await;
    assert_eq!(r_fin.status_code(), 503, "{}", r_fin.text());
    let b_fin: Value = serde_json::from_str(&r_fin.text()).unwrap();
    assert_eq!(b_fin["errors"]["upload"]["attempt_id"], aid_fin_fail);
    assert_eq!(b_fin["errors"]["upload"]["state"], "retired");
    assert_eq!(reload(&ctx, user.id).await.avatar_version, 2);

    // Case 5: DB retirement ALSO fails (trigger rejects ALL updates) -> 503 WITHOUT state='retired'!
    ctx.db
        .execute_unprepared(
            r"
            CREATE OR REPLACE FUNCTION fail_avatar_activate() RETURNS trigger AS $$
            BEGIN
                RAISE EXCEPTION 'simulated total update outage';
            END;
            $$ LANGUAGE plpgsql;
            ",
        )
        .await
        .unwrap();

    let aid_ret_fail = Uuid::new_v4().to_string();
    let r_ret_fail = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-2\""),
        Some(&aid_ret_fail),
        &multipart_content_type(),
        build_multipart_single("file", "e.png", "image/png", &png),
    )
    .await;
    assert_eq!(r_ret_fail.status_code(), 503, "{}", r_ret_fail.text());
    let b_ret_fail: Value = serde_json::from_str(&r_ret_fail.text()).unwrap();
    assert!(
        b_ret_fail.get("errors").is_none(),
        "failed retirement MUST NOT emit errors.upload.state='retired': {b_ret_fail}"
    );

    ctx.db
        .execute_unprepared(
            "DROP TRIGGER IF EXISTS trg_fail_avatar_activate ON user_avatars;
             DROP FUNCTION IF EXISTS fail_avatar_activate();",
        )
        .await
        .unwrap();
    s3_task.abort();
}

// ---------------------------------------------------------------------------
// TC-AV-05 & TC-AV-11: Preconditions, DELETE, no-op, and version fencing
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_05_11_preconditions_delete_and_abandon_fencing() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = mock_server(&boot);

    let user = create_user(ctx, "av11@example.test", TEST_PASSWORD, true).await;
    let token = login(&server, "av11@example.test", TEST_PASSWORD).await;
    let auth = auth_header(&token);

    // 1. Missing If-Match -> 428 precondition_required
    let missing = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(missing.status_code(), 428);
    assert_eq!(
        serde_json::from_str::<Value>(&missing.text()).unwrap()["error"],
        "precondition_required"
    );

    // 2. Malformed If-Match -> 400 invalid_request errors.if_match[0].code = invalid_precondition
    for bad in [
        "*",
        "W/\"avatar-0\"",
        "\"avatar-00\"",
        "\"avatar-01\"",
        "\"avatar--1\"",
        "\"avatar-0\", \"avatar-1\"",
        "avatar-0",
        "\"avatar-999999999999999999999\"",
    ] {
        let r = server
            .delete("/api/v1/me/avatar")
            .add_header(auth.0.clone(), auth.1.clone())
            .add_header(header::IF_MATCH, HeaderValue::from_str(bad).unwrap())
            .await;
        assert_eq!(r.status_code(), 400, "bad tag {bad}: {}", r.text());
        let b: Value = serde_json::from_str(&r.text()).unwrap();
        assert_eq!(b["error"], "invalid_request");
        assert_eq!(b["errors"]["if_match"][0]["code"], "invalid_precondition");
    }

    // 3. Version mismatch on DELETE when user has NO avatar -> 412 BEFORE no-op!
    let mismatch_noop = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .await;
    assert_eq!(mismatch_noop.status_code(), 412);
    assert_eq!(
        serde_json::from_str::<Value>(&mismatch_noop.text()).unwrap()["error"],
        "avatar_version_conflict"
    );

    // 4. Version matches + no avatar -> 200 no-op, version unchanged (0)
    let ok_noop = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
        .await;
    assert_eq!(ok_noop.status_code(), 200);
    assert_eq!(
        ok_noop.header(header::ETAG).to_str().unwrap(),
        "\"avatar-0\""
    );
    let body_noop: Value = serde_json::from_str(&ok_noop.text()).unwrap();
    assert_eq!(body_noop["avatar_version"], "0");
    assert!(body_noop["avatar"].is_null());

    // 5. Upload avatar (version 0 -> 1)
    let aid_active = Uuid::new_v4().to_string();
    let up = put_avatar_req(
        &server,
        &token,
        Some("\"avatar-0\""),
        Some(&aid_active),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(up.status_code(), 200);
    let up_v: Value = serde_json::from_str(&up.text()).unwrap();
    let url1 = up_v["avatar"]["url"].as_str().unwrap().to_string();

    // Abandoning an ALREADY ACTIVE attempt returns 409 avatar_already_committed and keeps avatar active!
    let abandon_active = server
        .post(&format!("/api/v1/me/avatar/uploads/{aid_active}/abandon"))
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .await;
    assert_eq!(abandon_active.status_code(), 409);
    assert_eq!(
        serde_json::from_str::<Value>(&abandon_active.text()).unwrap()["error"],
        "avatar_already_committed"
    );
    assert_eq!(
        server
            .get(&url1)
            .add_header(auth.0.clone(), auth.1.clone())
            .await
            .status_code(),
        200
    );

    // 6. Stale DELETE with old "avatar-0" fails 412; valid DELETE with "avatar-1" removes -> version 2
    let stale_del = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
        .await;
    assert_eq!(stale_del.status_code(), 412);

    let del = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .await;
    assert_eq!(del.status_code(), 200);
    assert_eq!(del.header(header::ETAG).to_str().unwrap(), "\"avatar-2\"");
    let del_v: Value = serde_json::from_str(&del.text()).unwrap();
    assert_eq!(del_v["avatar_version"], "2");
    assert!(del_v["avatar"].is_null());

    // Repeat DELETE with "avatar-1" -> 412; old URL -> 404
    let repeat_del = server
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .await;
    assert_eq!(repeat_del.status_code(), 412);
    assert_eq!(
        server
            .get(&url1)
            .add_header(auth.0.clone(), auth.1.clone())
            .await
            .status_code(),
        404
    );

    cleanup_user_minio_objects(ctx, user.id).await;
}

// ---------------------------------------------------------------------------
// TC-AV-07: Auth, cross-user isolation, feature flag off, storage GET errors
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_07_auth_isolation_storage_errors_and_feature_flag() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3(MockS3Mode::Ok).await;
    let s3_cfg = AwsStorageConfig {
        bucket: "test-bucket".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    };
    let (ctx, server) = build_custom_server(
        &boot,
        |s| s.avatars.storage_timeout_seconds = 1,
        Some(s3_cfg.clone()),
        None,
        true,
    )
    .await;

    let alice = create_user(&ctx, "alice-av07@example.test", TEST_PASSWORD, true).await;
    let bob = create_user(&ctx, "bob-av07@example.test", TEST_PASSWORD, true).await;
    let unverified = create_user(&ctx, "unver-av07@example.test", TEST_PASSWORD, false).await;
    let admin = create_admin(&ctx, "admin-av07@example.test").await;
    let suspended_admin = create_admin(&ctx, "sadmin-av07@example.test").await;

    let tok_alice = login(&server, &alice.email, TEST_PASSWORD).await;
    let tok_bob = login(&server, &bob.email, TEST_PASSWORD).await;
    let tok_admin = login(&server, &admin.email, TEST_PASSWORD).await;
    let tok_sadmin = login(&server, &suspended_admin.email, TEST_PASSWORD).await;

    execute(
        &ctx,
        "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = $1",
        vec![suspended_admin.id.into()],
    )
    .await;

    // Upload Alice's avatar
    let up = put_avatar_req(
        &server,
        &tok_alice,
        Some("\"avatar-0\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(up.status_code(), 200);
    let url: String = serde_json::from_str::<Value>(&up.text()).unwrap()["avatar"]["url"]
        .as_str()
        .unwrap()
        .to_string();

    // Unverified user: clear verification + ownership columns together (satisfies ck_users_email_ownership_requires_account)
    execute(
        &ctx,
        "UPDATE users SET email_verified_at = NULL, email_ownership_verified_at = NULL, account_verification_method = NULL WHERE id = $1",
        vec![bob.id.into()],
    )
    .await;
    let r_unver = put_avatar_req(
        &server,
        &tok_bob,
        Some("\"avatar-0\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(r_unver.status_code(), 403);
    assert_eq!(
        serde_json::from_str::<Value>(&r_unver.text()).unwrap()["error"],
        "email_not_verified"
    );
    let get_unver = server
        .get(&url)
        .add_header(auth_header(&tok_bob).0, auth_header(&tok_bob).1)
        .await;
    assert_eq!(get_unver.status_code(), 403);

    // Restore bob verified -> bob still gets 404 on Alice's avatar (non-enumerating!)
    execute(
        &ctx,
        "UPDATE users SET email_verified_at = now(), email_ownership_verified_at = now(), account_verification_method = 'email_link' WHERE id = $1",
        vec![bob.id.into()],
    )
    .await;
    let get_bob = server
        .get(&url)
        .add_header(auth_header(&tok_bob).0, auth_header(&tok_bob).1)
        .await;
    assert_eq!(get_bob.status_code(), 404);

    // Guest -> 401
    assert_eq!(server.get(&url).await.status_code(), 401);
    // Suspended admin -> 403 account_suspended
    let get_sadmin = server
        .get(&url)
        .add_header(auth_header(&tok_sadmin).0, auth_header(&tok_sadmin).1)
        .await;
    assert_eq!(get_sadmin.status_code(), 403);
    // Active admin -> 200
    let get_admin = server
        .get(&url)
        .add_header(auth_header(&tok_admin).0, auth_header(&tok_admin).1)
        .await;
    assert_eq!(get_admin.status_code(), 200);

    // Active row with missing S3 object -> 404 avatar_unavailable
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Get404;
    let g404 = server
        .get(&url)
        .add_header(auth_header(&tok_alice).0, auth_header(&tok_alice).1)
        .await;
    assert_eq!(g404.status_code(), 404);
    assert_eq!(
        serde_json::from_str::<Value>(&g404.text()).unwrap()["error"],
        "avatar_unavailable"
    );

    // Storage 403 / 500 / timeout on GET -> 503 service_unavailable
    for mode in [
        MockS3Mode::Get403,
        MockS3Mode::Get500,
        MockS3Mode::GetDelay(Duration::from_millis(1200)),
    ] {
        *mock_s3.mode.lock().unwrap() = mode;
        let g = server
            .get(&url)
            .add_header(auth_header(&tok_alice).0, auth_header(&tok_alice).1)
            .await;
        assert_eq!(g.status_code(), 503, "{}", g.text());
    }

    // Feature flag enabled=false: mutations -> 503, GET avatar & API-61 stay 200!
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Ok;
    let (_ctx_off, server_off) = build_custom_server(
        &boot,
        |s| s.avatars.enabled = false,
        Some(s3_cfg),
        None,
        true,
    )
    .await;
    let r_off_put = put_avatar_req(
        &server_off,
        &tok_alice,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(r_off_put.status_code(), 503);
    let r_off_del = server_off
        .delete("/api/v1/me/avatar")
        .add_header(auth_header(&tok_alice).0, auth_header(&tok_alice).1)
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .await;
    assert_eq!(r_off_del.status_code(), 503);
    assert_eq!(
        server_off
            .get(&url)
            .add_header(auth_header(&tok_alice).0, auth_header(&tok_alice).1)
            .await
            .status_code(),
        200
    );

    // Silence unused unverified variable check
    assert!(unverified.email_verified_at.is_none());
    s3_task.abort();
}

// ---------------------------------------------------------------------------
// TC-AV-10 & Quota 429: Reconciliation (API-61 + API-60 tombstones) & 10/hr quota
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_10_reconciliation_tombstones_and_hourly_quota_429() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = mock_server(&boot);

    let alice = create_user(ctx, "av10-a@example.test", TEST_PASSWORD, true).await;
    let bob = create_user(ctx, "av10-b@example.test", TEST_PASSWORD, true).await;
    let tok_alice = login(&server, &alice.email, TEST_PASSWORD).await;
    let tok_bob = login(&server, &bob.email, TEST_PASSWORD).await;
    let a_auth = auth_header(&tok_alice);
    let b_auth = auth_header(&tok_bob);

    // 1. Pre-insert lost attempt: API-61 -> 404; API-60 -> 200 creates tombstone (object_key NULL), version 0 -> 1
    let lost_aid = Uuid::new_v4().to_string();
    let st_missing = server
        .get(&format!("/api/v1/me/avatar/uploads/{lost_aid}"))
        .add_header(a_auth.0.clone(), a_auth.1.clone())
        .await;
    assert_eq!(st_missing.status_code(), 404);

    let abandon_tomb = server
        .post(&format!("/api/v1/me/avatar/uploads/{lost_aid}/abandon"))
        .add_header(a_auth.0.clone(), a_auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
        .await;
    assert_eq!(abandon_tomb.status_code(), 200, "{}", abandon_tomb.text());
    assert_eq!(
        abandon_tomb.header(header::ETAG).to_str().unwrap(),
        "\"avatar-1\""
    );
    let tomb_v: Value = serde_json::from_str(&abandon_tomb.text()).unwrap();
    assert_eq!(tomb_v["status"], "retired");
    assert_eq!(tomb_v["retired_reason"], "abandoned");
    assert_eq!(tomb_v["avatar_version"], "1");

    // DB tombstone row must have NULL object_key and metadata
    let tomb_row = user_avatars::Model::find_by_user_and_attempt(
        &ctx.db,
        alice.id,
        Uuid::parse_str(&lost_aid).unwrap(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(tomb_row.object_key.is_none());
    assert!(tomb_row.sha256.is_none());

    // Bob cannot view Alice's upload attempt -> 404
    assert_eq!(
        server
            .get(&format!("/api/v1/me/avatar/uploads/{lost_aid}"))
            .add_header(b_auth.0.clone(), b_auth.1.clone())
            .await
            .status_code(),
        404
    );

    // Delayed attempt with tombstoned attempt_id is rejected (412 with old version or 409 with current version)
    let delayed_old_ver = put_avatar_req(
        &server,
        &tok_alice,
        Some("\"avatar-0\""),
        Some(&lost_aid),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(delayed_old_ver.status_code(), 412);
    let delayed_cur_ver = put_avatar_req(
        &server,
        &tok_alice,
        Some("\"avatar-1\""),
        Some(&lost_aid),
        &multipart_content_type(),
        build_multipart_single("file", "a.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(delayed_cur_ver.status_code(), 409);
    assert_eq!(
        serde_json::from_str::<Value>(&delayed_cur_ver.text()).unwrap()["error"],
        "avatar_upload_retired"
    );

    // 2. Quota check (10 inits per hour including tombstones/retired; Alice currently has 1 tombstone).
    // Perform 9 more abandons/uploads to reach 10, then 11th upload gets 429 + Retry-After!
    let mut ver = 1_i64;
    for _ in 0..9 {
        let aid = Uuid::new_v4().to_string();
        let r = server
            .post(&format!("/api/v1/me/avatar/uploads/{aid}/abandon"))
            .add_header(a_auth.0.clone(), a_auth.1.clone())
            .add_header(
                header::IF_MATCH,
                HeaderValue::from_str(&format!("\"avatar-{ver}\"")).unwrap(),
            )
            .await;
        assert_eq!(r.status_code(), 200);
        ver += 1;
    }

    let r_429 = put_avatar_req(
        &server,
        &tok_alice,
        Some(&format!("\"avatar-{ver}\"")),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "q.png", "image/png", &make_rgb_png(64, 64)),
    )
    .await;
    assert_eq!(r_429.status_code(), 429, "{}", r_429.text());
    let retry_after: i64 = r_429
        .header(header::RETRY_AFTER)
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=3600).contains(&retry_after));
    assert_eq!(
        serde_json::from_str::<Value>(&r_429.text()).unwrap()["error"],
        "too_many_requests"
    );
}

// ---------------------------------------------------------------------------
// TC-AV-13: Route-scoped body limits (2,097,152 file / 2,162,688 body vs 1 MB)
// ---------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn tc_av_13_route_scoped_body_limits_and_chunked_transfer() {
    let boot = boot_test::<App>().await.unwrap();
    let (ctx, mock_srv) = build_custom_server(&boot, |_| {}, None, Some(1_000_000), true).await;

    let user = create_user(&ctx, "av13@example.test", TEST_PASSWORD, true).await;
    let token = login(&mock_srv, &user.email, TEST_PASSWORD).await;
    let auth = auth_header(&token);

    // 1. Exact 2,097,152-byte valid PNG -> 200 OK even with outer 1,000,000-byte DefaultBodyLimit!
    let exact_2mib = make_exact_size_png(2_097_152);
    let r_ok = put_avatar_req(
        &mock_srv,
        &token,
        Some("\"avatar-0\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        build_multipart_single("file", "exact.png", "image/png", &exact_2mib),
    )
    .await;
    assert_eq!(r_ok.status_code(), 200, "{}", r_ok.text());

    // 2. 2,097,153-byte file inside <= 2,162,688 total body -> 413 payload_too_large JSON
    let over_file = make_exact_size_png(2_097_153);
    let body_over_file = build_multipart_single("file", "over.png", "image/png", &over_file);
    assert!(body_over_file.len() < 2_162_688);
    let r_over_file = put_avatar_req(
        &mock_srv,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        body_over_file,
    )
    .await;
    assert_eq!(r_over_file.status_code(), 413, "{}", r_over_file.text());
    assert_eq!(
        serde_json::from_str::<Value>(&r_over_file.text()).unwrap()["error"],
        "payload_too_large"
    );

    // 3a. Total body 2,162,689 bytes with explicit Content-Length -> rejected early by RequestBodyLimitLayer with 413 JSON
    let r_over_cl = mock_srv
        .put("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .add_header(
            HeaderName::from_static("upload-attempt-id"),
            HeaderValue::from_str(&Uuid::new_v4().to_string()).unwrap(),
        )
        .add_header(header::CONTENT_LENGTH, HeaderValue::from_static("2162689"))
        .content_type(&multipart_content_type())
        .bytes(Bytes::from(vec![b'x'; 2_162_689]))
        .await;
    assert_eq!(r_over_cl.status_code(), 413, "{}", r_over_cl.text());
    assert_eq!(
        serde_json::from_str::<Value>(&r_over_cl.text()).unwrap()["error"],
        "payload_too_large"
    );

    // 3b. Valid multipart stream WITHOUT Content-Length exceeding max_body_bytes -> 413 payload_too_large JSON
    let over_total_mp =
        build_multipart_single("file", "over-body.png", "image/png", &vec![b'a'; 2_162_689]);
    let r_over_total = put_avatar_req(
        &mock_srv,
        &token,
        Some("\"avatar-1\""),
        Some(&Uuid::new_v4().to_string()),
        &multipart_content_type(),
        over_total_mp,
    )
    .await;
    assert_eq!(r_over_total.status_code(), 413, "{}", r_over_total.text());
    assert_eq!(
        serde_json::from_str::<Value>(&r_over_total.text()).unwrap()["error"],
        "payload_too_large"
    );

    // 4. Non-PUT routes stay at global 1,000,000-byte limit!
    let big_1mb_plus = vec![b'x'; 1_000_001];
    let del_big = mock_srv
        .delete("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .bytes(Bytes::from(big_1mb_plus.clone()))
        .await;
    assert_eq!(del_big.status_code(), 413, "DELETE > 1MB must be 413");

    let abandon_big = mock_srv
        .post(&format!(
            "/api/v1/me/avatar/uploads/{}/abandon",
            Uuid::new_v4()
        ))
        .add_header(auth.0.clone(), auth.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""))
        .bytes(Bytes::from(big_1mb_plus.clone()))
        .await;
    assert_eq!(abandon_big.status_code(), 413, "abandon > 1MB must be 413");

    let login_big = mock_srv
        .post("/api/v1/auth/login")
        .content_type("application/json")
        .bytes(Bytes::from(big_1mb_plus))
        .await;
    assert_eq!(
        login_big.status_code(),
        413,
        "JSON route > 1MB must stay 413"
    );

    // Trailing slash does NOT match PUT /api/v1/me/avatar
    let trailing = mock_srv
        .put("/api/v1/me/avatar/")
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(trailing.status_code(), 404);

    // POST /api/v1/me/avatar is 405 Method Not Allowed
    let post_same = mock_srv
        .post("/api/v1/me/avatar")
        .add_header(auth.0.clone(), auth.1.clone())
        .await;
    assert_eq!(post_same.status_code(), 405);

    // 5. Real TCP Transfer-Encoding: chunked without Content-Length (valid 64x64 + oversized >2,162,688)
    let ctx_tcp = ctx.clone();
    let tcp_router = App::after_routes(
        App::routes(&ctx_tcp)
            .to_router::<App>(ctx_tcp.clone(), axum::Router::new())
            .unwrap(),
        &ctx_tcp,
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        axum::serve(listener, tcp_router).await.unwrap();
    });

    // Valid chunked upload over TCP
    let mp_ok = build_multipart_single("file", "chunk.png", "image/png", &make_rgb_png(64, 64));
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let aid_chunk = Uuid::new_v4().to_string();
    let req_head = format!(
        "PUT /api/v1/me/avatar HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nIf-Match: \"avatar-1\"\r\nUpload-Attempt-ID: {aid_chunk}\r\nContent-Type: {}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        multipart_content_type()
    );
    stream.write_all(req_head.as_bytes()).await.unwrap();
    for (idx, part) in mp_ok.chunks(4096).enumerate() {
        if idx > 0 {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        stream
            .write_all(format!("{:x}\r\n", part.len()).as_bytes())
            .await
            .unwrap();
        stream.write_all(part).await.unwrap();
        stream.write_all(b"\r\n").await.unwrap();
    }
    stream.write_all(b"0\r\n\r\n").await.unwrap();
    let mut resp_buf = Vec::new();
    stream.read_to_end(&mut resp_buf).await.unwrap();
    let resp_str = String::from_utf8_lossy(&resp_buf);
    assert!(resp_str.starts_with("HTTP/1.1 200 OK"), "{resp_str}");

    // Oversized chunked multipart body > 2,162,688 over TCP -> 413 JSON payload_too_large
    let stream2 = tokio::net::TcpStream::connect(addr).await.unwrap();
    let (mut rx2, mut tx2) = stream2.into_split();
    let aid_chunk_over = Uuid::new_v4().to_string();
    let req_head2 = format!(
        "PUT /api/v1/me/avatar HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nIf-Match: \"avatar-2\"\r\nUpload-Attempt-ID: {aid_chunk_over}\r\nContent-Type: {}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        multipart_content_type()
    );
    let part_prefix = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"big.png\"\r\nContent-Type: image/png\r\n\r\n"
    );
    let write_task = tokio::spawn(async move {
        if tx2.write_all(req_head2.as_bytes()).await.is_err() {
            return;
        }
        let prefix_hdr = format!("{:x}\r\n", part_prefix.len());
        if tx2.write_all(prefix_hdr.as_bytes()).await.is_err()
            || tx2.write_all(part_prefix.as_bytes()).await.is_err()
            || tx2.write_all(b"\r\n").await.is_err()
        {
            return;
        }
        let chunk_data = vec![b'x'; 65_536];
        let mut sent = 0_usize;
        while sent <= 2_162_688 {
            let piece = format!("{:x}\r\n", chunk_data.len());
            if tx2.write_all(piece.as_bytes()).await.is_err()
                || tx2.write_all(&chunk_data).await.is_err()
                || tx2.write_all(b"\r\n").await.is_err()
            {
                break;
            }
            sent += chunk_data.len();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let _ = tx2.write_all(b"0\r\n\r\n").await;
    });
    let mut resp_buf2 = Vec::new();
    let _ = rx2.read_to_end(&mut resp_buf2).await;
    write_task.abort();
    let resp_str2 = String::from_utf8_lossy(&resp_buf2);
    assert!(resp_str2.starts_with("HTTP/1.1 413 "), "{resp_str2}");
    assert!(resp_str2.contains("payload_too_large"), "{resp_str2}");

    // Verify nginx config template retains route-scoped directives (design 13.6.1)
    let nginx_tmpl = std::fs::read_to_string("deploy/nginx/nginx.conf.template").unwrap();
    assert!(nginx_tmpl.contains("client_max_body_size 1m;"));
    assert!(nginx_tmpl.contains("location = /api/v1/me/avatar"));
    assert!(nginx_tmpl.contains("client_max_body_size 2162688;"));
    assert!(nginx_tmpl.contains("proxy_request_buffering on;"));

    srv_handle.abort();
    ctx_tcp.db.close().await.ok();
    cleanup_user_minio_objects(&ctx, user.id).await;
}
