//! Integration, concurrency, authorization, rate-limit, and cleanup tests for Event Photo Gallery (`P1-F01`):
//! - `GET  /api/v1/events/{event_id}/photos`
//! - `GET  /api/v1/events/{event_id}/photos/{photo_id}/{variant}`
//! - `POST /api/v1/events/{event_id}/photos/{photo_id}/takedown-requests`
//! - `GET  /api/v1/admin/events/{event_id}/photos`
//! - `PATCH /api/v1/admin/events/{event_id}/photo-album`
//! - `POST /api/v1/admin/events/{event_id}/photos`
//! - `PATCH /api/v1/admin/events/{event_id}/photos/{photo_id}`
//! - `PUT  /api/v1/admin/events/{event_id}/photos/order`
//! - `DELETE /api/v1/admin/events/{event_id}/photos/{photo_id}`
//! - `GET  /api/v1/admin/events/{event_id}/photo-takedown-requests`
//! - `POST /api/v1/admin/events/{event_id}/photo-takedown-requests/{request_id}/resolve`
//! - `event_photo_cleanup` scheduled task + `mode:inventory` + `f_hard_delete_event` + `data-export`

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    body::Bytes,
    http::{header, HeaderName, HeaderValue},
};
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::_entities::{admin_audit_logs, event_photo_albums, event_photos},
    settings::{AppSettings, BucketRule},
    tasks::event_photo_cleanup::{run_cleanup, run_inventory_sweep},
};
use image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, RgbImage,
};
use loco_rs::{
    app::{AppContext, Hooks, SharedStore},
    boot::BootResult,
    config::{AwsStorageConfig, StorageConfig},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, fetch_guest_csrf, insert_event, login, row as event_row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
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

fn make_exif_oriented_jpeg_with_secret(w: u32, h: u32, orientation: u16) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| {
        let r = if y < h / 2 { 235 } else { 20 };
        let b = if y < h / 2 { 15 } else { 235 };
        image::Rgb([r, ((x * 3) % 255) as u8, b])
    });
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&DynamicImage::ImageRgb8(img))
        .unwrap();

    // Inject APP1 EXIF Orientation tag + COM segment containing sensitive GPS marker text.
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"Exif\0\0");
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42_u16.to_le_bytes());
    tiff.extend_from_slice(&8_u32.to_le_bytes());
    tiff.extend_from_slice(&1_u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
    tiff.extend_from_slice(&3_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&0_u16.to_le_bytes());
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    let app1_len = u16::try_from(tiff.len() + 2).unwrap();

    let comment = b"GPS_LAT_SECRET=16.0544N_108.2022E";
    let com_len = u16::try_from(comment.len() + 2).unwrap();

    let mut out = Vec::with_capacity(jpeg.len() + tiff.len() + comment.len() + 16);
    out.extend_from_slice(&jpeg[0..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&app1_len.to_be_bytes());
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&[0xFF, 0xFE]);
    out.extend_from_slice(&com_len.to_be_bytes());
    out.extend_from_slice(comment);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn assert_webp_stripped_without_exif(webp: &[u8]) {
    assert!(webp.len() >= 12);
    assert_eq!(&webp[0..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    assert!(
        !webp.windows(4).any(|w| w == b"EXIF" || w == b"Exif"),
        "WebP output must not contain EXIF chunk"
    );
    assert!(
        !webp.windows(14).any(|w| w == b"GPS_LAT_SECRET"),
        "WebP output must strip JPEG comment / GPS secrets"
    );
    let mut pos = 12_usize;
    while pos + 8 <= webp.len() {
        let id = &webp[pos..pos + 4];
        let len = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        assert!(
            !matches!(id, b"EXIF" | b"ICCP" | b"XMP " | b"ANIM" | b"ANMF"),
            "disallowed WebP chunk {:?}",
            String::from_utf8_lossy(id)
        );
        pos += 8 + len + (len & 1);
    }
}

const BOUNDARY: &str = "----EventPhotoTestBoundary9z8y7x";

fn multipart_photo(
    filename: &str,
    content_type: &str,
    bytes: &[u8],
    caption: Option<&str>,
    alt_text: Option<&str>,
    is_featured: Option<bool>,
) -> (String, Vec<u8>) {
    let mut body = Vec::with_capacity(bytes.len() + 512);
    if let Some(c) = caption {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"caption\"\r\n\r\n{c}\r\n"
            )
            .as_bytes(),
        );
    }
    if let Some(a) = alt_text {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"alt_text\"\r\n\r\n{a}\r\n"
            )
            .as_bytes(),
        );
    }
    if let Some(f) = is_featured {
        body.extend_from_slice(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"is_featured\"\r\n\r\n{f}\r\n")
                .as_bytes(),
        );
    }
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
    put_count: Mutex<usize>,
    objects: Mutex<HashMap<String, Vec<u8>>>,
}

async fn spawn_mock_s3() -> (String, Arc<MockS3State>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockS3State {
        mode: Mutex::new(MockS3Mode::Ok),
        put_count: Mutex::new(0),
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
                let raw_path = parts.next().unwrap_or("/");
                let (path_only, query_str) = raw_path.split_once('?').unwrap_or((raw_path, ""));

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
                let trimmed = path_only.trim_start_matches('/');
                let key = trimmed
                    .strip_prefix("test-photos/")
                    .unwrap_or(trimmed)
                    .to_string();

                let (status, content_type, resp_body) = match (method, mode) {
                    ("PUT", MockS3Mode::Ok) => {
                        *st.put_count.lock().unwrap() += 1;
                        st.objects.lock().unwrap().insert(key, body);
                        ("200 OK", "application/octet-stream", Vec::new())
                    }
                    ("PUT", MockS3Mode::Put403) => (
                        "403 Forbidden",
                        "application/xml",
                        br#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>AccessDenied</Code><Message>Denied</Message></Error>"#.to_vec(),
                    ),
                    ("GET", _) if query_str.contains("list-type=2") => {
                        let objs = st.objects.lock().unwrap();
                        let mut contents = String::new();
                        for (k, v) in objs.iter() {
                            if k.starts_with("event-photos/") {
                                contents.push_str(&format!(
                                    "<Contents><Key>{k}</Key><LastModified>2026-12-01T00:00:00.000Z</LastModified><Size>{}</Size></Contents>",
                                    v.len()
                                ));
                            }
                        }
                        let xml = format!(
                            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>test-photos</Name><Prefix>event-photos/</Prefix><IsTruncated>false</IsTruncated>{contents}</ListBucketResult>"
                        );
                        ("200 OK", "application/xml", xml.into_bytes())
                    }
                    ("GET", _) => {
                        if let Some(obj) = st.objects.lock().unwrap().get(&key).cloned() {
                            ("200 OK", "image/webp", obj)
                        } else {
                            (
                                "404 Not Found",
                                "application/xml",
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
                        ("404 Not Found", "application/xml", Vec::new())
                    }
                    ("DELETE", _) => {
                        st.objects.lock().unwrap().remove(&key);
                        ("204 No Content", "application/octet-stream", Vec::new())
                    }
                    _ => ("400 Bad Request", "text/plain", Vec::new()),
                };

                let hdr = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(hdr.as_bytes()).await;
                let _ = stream.write_all(&resp_body).await;
            });
        }
    });

    (endpoint, state, handle)
}

async fn build_photo_server_with(
    base: &BootResult,
    endpoint: String,
    mutate: impl FnOnce(&mut AppSettings),
) -> (AppContext, TestServer) {
    let mut ctx = base.app_context.clone();
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    mutate(&mut settings);
    let store = SharedStore::default();
    store.insert(Arc::new(settings));
    ctx.shared_store = Arc::new(store);
    ctx.config.storage = StorageConfig::Aws(AwsStorageConfig {
        bucket: "test-photos".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("photo test router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("mock server");
    (ctx, server)
}

async fn upload_photo_req(
    server: &TestServer,
    session: &TestSession,
    event_pid: &str,
    attempt_id: Option<&str>,
    ct: &str,
    body: Vec<u8>,
) -> axum_test::TestResponse {
    let mut req = server
        .post(&format!("/api/v1/admin/events/{event_pid}/photos"))
        .with_session(session)
        .content_type(ct);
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
async fn event_photos_upload_idempotency_exif_strip_etag_download_and_visibility() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3().await;
    let (ctx, server) = build_photo_server_with(&boot, endpoint, |s| {
        s.event_photos.max_size_bytes = 256 * 1024;
        s.event_photos.max_body_bytes = 300 * 1024;
    })
    .await;

    let admin = create_admin(&ctx, "photo-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let participant = create_user(&ctx, "photo-part@example.test", TEST_PASSWORD, true).await;
    let part_tok = login(&server, &participant.email, TEST_PASSWORD).await;
    let outsider = create_user(&ctx, "photo-out@example.test", TEST_PASSWORD, true).await;
    let out_tok = login(&server, &outsider.email, TEST_PASSWORD).await;

    let event_pid = insert_event(&ctx, admin.id, "published", &[("title", "'Photo Gala'")]).await;
    let other_event_pid =
        insert_event(&ctx, admin.id, "completed", &[("title", "'Other Event'")]).await;

    // Approve participant on event 1 while published, then mark completed.
    let reg = server
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(&part_tok)
        .json(&json!({ "reason": "Confirmed attendee joining the event." }))
        .await;
    assert_eq!(reg.status_code(), 201, "{}", reg.text());
    let reg_pid = reg.json::<Value>()["id"].as_str().unwrap().to_string();
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(&admin_tok)
            .json(&json!({}))
            .await
            .status_code(),
        200
    );
    execute(
        &ctx,
        "UPDATE events SET status = 'completed', completed_at = now() WHERE pid = $1::uuid",
        vec![event_pid.clone().into()],
    )
    .await;

    // 1. Default visibility = hidden -> public & attendee get 404 without leaking album.
    assert_eq!(
        server
            .get(&format!("/api/v1/events/{event_pid}/photos"))
            .await
            .status_code(),
        404
    );
    assert_eq!(
        server
            .get(&format!("/api/v1/events/{event_pid}/photos"))
            .with_session(&part_tok)
            .await
            .status_code(),
        404
    );

    // 2. Upload PNG -> 201 Created; idempotent retry with SAME Upload-Attempt-ID -> 200 OK without duplicate S3 PUTs.
    let png = make_rgb_png(640, 480);
    let (ct1, body1) = multipart_photo(
        "stage.png",
        "image/png",
        &png,
        Some("Opening stage"),
        Some("Stage lights"),
        Some(true),
    );
    let attempt1 = Uuid::new_v4().to_string();
    let up1 = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&attempt1),
        &ct1,
        body1.clone(),
    )
    .await;
    assert_eq!(up1.status_code(), 201, "{}", up1.text());
    let up1_json = json_body(&up1.text());
    let photo1_pid = up1_json["id"].as_str().unwrap().to_string();
    assert_eq!(*mock_s3.put_count.lock().unwrap(), 2); // thumb + full

    let up1_retry = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&attempt1),
        &ct1,
        body1,
    )
    .await;
    assert_eq!(up1_retry.status_code(), 200, "{}", up1_retry.text());
    assert_eq!(json_body(&up1_retry.text())["id"], photo1_pid);
    assert_eq!(*mock_s3.put_count.lock().unwrap(), 2);

    // 3. Upload rotated JPEG with EXIF Orientation=6 (1200x800 -> portrait 800x1200) and GPS marker.
    let rot_jpeg = make_exif_oriented_jpeg_with_secret(1200, 800, 6);
    let (ct2, body2) = multipart_photo(
        "portrait.jpg",
        "image/jpeg",
        &rot_jpeg,
        None,
        None,
        Some(false),
    );
    let up2 = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct2,
        body2,
    )
    .await;
    assert_eq!(up2.status_code(), 201, "{}", up2.text());
    let up2_json = json_body(&up2.text());
    let photo2_pid = up2_json["id"].as_str().unwrap().to_string();
    assert_eq!(up2_json["thumb_width"], 427);
    assert_eq!(up2_json["thumb_height"], 640);
    assert_eq!(up2_json["full_width"], 800);
    assert_eq!(up2_json["full_height"], 1200);

    // 4. Switch album to `participants_only` + set cover photo -> attendee accesses private no-store + ETag/304/download.
    let patch_album = server
        .patch(&format!("/api/v1/admin/events/{event_pid}/photo-album"))
        .with_session(&admin_tok)
        .json(&json!({
            "visibility": "participants_only",
            "cover_photo_id": photo1_pid,
            "album_note": "Meetup snapshots",
            "photographer_credit": "FCAJ Photo Crew"
        }))
        .await;
    assert_eq!(patch_album.status_code(), 200, "{}", patch_album.text());

    // Outsider & unauthenticated still get 404.
    assert_eq!(
        server
            .get(&format!("/api/v1/events/{event_pid}/photos"))
            .with_session(&out_tok)
            .await
            .status_code(),
        404
    );
    assert_eq!(
        server
            .get(&format!(
                "/api/v1/events/{event_pid}/photos/{photo2_pid}/full"
            ))
            .with_session(&out_tok)
            .await
            .status_code(),
        404
    );

    // Cross-event photo_id guess returns 404.
    assert_eq!(
        server
            .get(&format!(
                "/api/v1/events/{other_event_pid}/photos/{photo2_pid}/full"
            ))
            .with_session(&admin_tok)
            .await
            .status_code(),
        404
    );

    // Participant fetches gallery + rotated full WebP + checks stripped EXIF/GPS + ETag 304 + ?download=1.
    let list_res = server
        .get(&format!("/api/v1/events/{event_pid}/photos"))
        .with_session(&part_tok)
        .await;
    assert_eq!(list_res.status_code(), 200);
    assert_eq!(list_res.header(header::CACHE_CONTROL), "no-store");

    let img_res = server
        .get(&format!(
            "/api/v1/events/{event_pid}/photos/{photo2_pid}/full"
        ))
        .with_session(&part_tok)
        .await;
    assert_eq!(img_res.status_code(), 200);
    assert_eq!(img_res.header(header::CONTENT_TYPE), "image/webp");
    assert_eq!(img_res.header(header::CACHE_CONTROL), "private, no-store");
    assert!(img_res
        .header(header::VARY)
        .to_str()
        .unwrap()
        .contains("Cookie"));
    assert_eq!(img_res.header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    assert_eq!(
        img_res.header(header::CONTENT_SECURITY_POLICY),
        "default-src 'none'"
    );
    let etag = img_res.header(header::ETAG).to_str().unwrap().to_string();
    let streamed_bytes = img_res.as_bytes().to_vec();
    assert_webp_stripped_without_exif(&streamed_bytes);
    let decoded = image::load_from_memory_with_format(&streamed_bytes, ImageFormat::WebP).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (800, 1200));

    let cond_res = server
        .get(&format!(
            "/api/v1/events/{event_pid}/photos/{photo2_pid}/full"
        ))
        .with_session(&part_tok)
        .add_header(header::IF_NONE_MATCH, HeaderValue::from_str(&etag).unwrap())
        .await;
    assert_eq!(cond_res.status_code(), 304);

    let dl_res = server
        .get(&format!(
            "/api/v1/events/{event_pid}/photos/{photo2_pid}/full"
        ))
        .add_query_param("download", "1")
        .with_session(&part_tok)
        .add_header(header::IF_NONE_MATCH, HeaderValue::from_str(&etag).unwrap())
        .await;
    assert_eq!(dl_res.status_code(), 200);
    let disp = dl_res
        .header(header::CONTENT_DISPOSITION)
        .to_str()
        .unwrap()
        .to_string();
    assert!(disp.starts_with("attachment; filename=\"fcaj-photo-"));

    // 5. Switch album to `public` -> guest gets public immutable cache-control.
    assert_eq!(
        server
            .patch(&format!("/api/v1/admin/events/{event_pid}/photo-album"))
            .with_session(&admin_tok)
            .json(&json!({ "visibility": "public" }))
            .await
            .status_code(),
        200
    );
    let pub_img = server
        .get(&format!(
            "/api/v1/events/{event_pid}/photos/{photo1_pid}/thumb"
        ))
        .await;
    assert_eq!(pub_img.status_code(), 200);
    assert_eq!(
        pub_img.header(header::CACHE_CONTROL),
        "public, max-age=86400, immutable"
    );

    // 6. Reorder + edit photo metadata.
    let reordered = server
        .put(&format!("/api/v1/admin/events/{event_pid}/photos/order"))
        .with_session(&admin_tok)
        .json(&json!({ "photo_ids": [photo2_pid, photo1_pid] }))
        .await;
    assert_eq!(reordered.status_code(), 200, "{}", reordered.text());
    assert_eq!(json_body(&reordered.text())["items"][0]["id"], photo2_pid);

    let edited = server
        .patch(&format!(
            "/api/v1/admin/events/{event_pid}/photos/{photo2_pid}"
        ))
        .with_session(&admin_tok)
        .json(&json!({ "caption": "Updated caption", "is_featured": true }))
        .await;
    assert_eq!(edited.status_code(), 200);
    assert_eq!(json_body(&edited.text())["caption"], "Updated caption");
    assert_eq!(json_body(&edited.text())["is_featured"], true);

    // 7. Route-scoped body limit returns 413 JSON on oversized upload, while standard JSON routes keep 1 MiB limit.
    let big_payload = vec![0_u8; 320 * 1024];
    let (ct_big, body_big) =
        multipart_photo("huge.png", "image/png", &big_payload, None, None, None);
    let err_413 = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct_big,
        body_big,
    )
    .await;
    assert_eq!(err_413.status_code(), 413);
    assert_eq!(json_body(&err_413.text())["error"], "payload_too_large");

    let oversized_json = "x".repeat(2_500 * 1024);
    let non_upload_413 = server
        .patch(&format!("/api/v1/admin/events/{event_pid}/photo-album"))
        .with_session(&admin_tok)
        .bytes(Bytes::from(format!(
            r#"{{"album_note":"{oversized_json}"}}"#
        )))
        .content_type("application/json")
        .await;
    assert_eq!(non_upload_413.status_code(), 413);

    s3_task.abort();
}

#[tokio::test]
#[serial]
async fn event_photos_staff_authz_concurrent_quota_and_takedown_lifecycle() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, _mock_s3, s3_task) = spawn_mock_s3().await;
    let (ctx, server) = build_photo_server_with(&boot, endpoint, |s| {
        s.event_photos.max_photos_per_event = 2;
        s.http_rate_limit.photo_takedown_create = BucketRule::new(60, 2);
    })
    .await;

    let admin = create_admin(&ctx, "td-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let co_org = create_user(&ctx, "td-coorg@example.test", TEST_PASSWORD, true).await;
    let co_org_tok = login(&server, &co_org.email, TEST_PASSWORD).await;
    let checkin = create_user(&ctx, "td-checkin@example.test", TEST_PASSWORD, true).await;
    let checkin_tok = login(&server, &checkin.email, TEST_PASSWORD).await;
    let participant = create_user(&ctx, "td-part@example.test", TEST_PASSWORD, true).await;
    let part_tok = login(&server, &participant.email, TEST_PASSWORD).await;
    let outsider = create_user(&ctx, "td-out@example.test", TEST_PASSWORD, true).await;
    let out_tok = login(&server, &outsider.email, TEST_PASSWORD).await;

    let draft_pid = insert_event(&ctx, admin.id, "draft", &[("title", "'Draft Photos'")]).await;
    let event_pid =
        insert_event(&ctx, admin.id, "published", &[("title", "'Public Photos'")]).await;

    // Assign co_organizer & check_in_staff via API while event is published.
    for (uid, role) in [
        (co_org.pid, "co_organizer"),
        (checkin.pid, "check_in_staff"),
    ] {
        for epid in [&draft_pid, &event_pid] {
            assert_eq!(
                server
                    .post(&format!("/api/v1/admin/events/{epid}/staff"))
                    .with_session(&admin_tok)
                    .json(&json!({ "user_id": uid, "staff_role": role }))
                    .await
                    .status_code(),
                201
            );
        }
    }

    // Approve participant while published, then mark event completed.
    let reg = server
        .post(&format!("/api/v1/events/{event_pid}/registrations"))
        .with_session(&part_tok)
        .json(&json!({ "reason": "Verified event participant." }))
        .await;
    assert_eq!(reg.status_code(), 201);
    let reg_pid = reg.json::<Value>()["id"].as_str().unwrap().to_string();
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
            .with_session(&admin_tok)
            .json(&json!({}))
            .await
            .status_code(),
        200
    );
    execute(
        &ctx,
        "UPDATE events SET status = 'completed', completed_at = now() WHERE pid = $1::uuid",
        vec![event_pid.clone().into()],
    )
    .await;

    let png = make_rgb_png(300, 300);
    let (ct, body) = multipart_photo("p.png", "image/png", &png, None, None, None);

    // check_in_staff and outsider -> 403; co_organizer on draft -> 404; admin on draft -> 201.
    assert_eq!(
        upload_photo_req(
            &server,
            &checkin_tok,
            &event_pid,
            Some(&Uuid::new_v4().to_string()),
            &ct,
            body.clone()
        )
        .await
        .status_code(),
        403
    );
    assert_eq!(
        upload_photo_req(
            &server,
            &out_tok,
            &event_pid,
            Some(&Uuid::new_v4().to_string()),
            &ct,
            body.clone()
        )
        .await
        .status_code(),
        403
    );
    assert_eq!(
        upload_photo_req(
            &server,
            &co_org_tok,
            &draft_pid,
            Some(&Uuid::new_v4().to_string()),
            &ct,
            body.clone()
        )
        .await
        .status_code(),
        404
    );
    assert_eq!(
        upload_photo_req(
            &server,
            &admin_tok,
            &draft_pid,
            Some(&Uuid::new_v4().to_string()),
            &ct,
            body.clone()
        )
        .await
        .status_code(),
        201
    );

    // Quota test (max_photos_per_event = 2): co_organizer uploads slot 1/2, then two concurrent uploads compete for slot 2/2.
    let first = upload_photo_req(
        &server,
        &co_org_tok,
        &event_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct,
        body.clone(),
    )
    .await;
    assert_eq!(first.status_code(), 201, "{}", first.text());

    let attempt_a = Uuid::new_v4().to_string();
    let attempt_b = Uuid::new_v4().to_string();
    let (r_a, r_b) = tokio::join!(
        upload_photo_req(
            &server,
            &co_org_tok,
            &event_pid,
            Some(&attempt_a),
            &ct,
            body.clone()
        ),
        upload_photo_req(
            &server,
            &admin_tok,
            &event_pid,
            Some(&attempt_b),
            &ct,
            body.clone()
        )
    );
    let mut statuses = [r_a.status_code().as_u16(), r_b.status_code().as_u16()];
    statuses.sort_unstable();
    assert_eq!(
        statuses,
        [201, 409],
        "concurrent uploads at 1/2 cap must admit 1 and 409 quota 1"
    );
    let conflict_resp = if r_a.status_code() == 409 { r_a } else { r_b };
    assert_eq!(
        json_body(&conflict_resp.text())["error"],
        "photo_quota_exceeded"
    );
    let photo_id = json_body(&first.text())["id"].as_str().unwrap().to_string();

    // Set album to participants_only + set cover photo.
    assert_eq!(
        server
            .patch(&format!("/api/v1/admin/events/{event_pid}/photo-album"))
            .with_session(&co_org_tok)
            .json(&json!({ "visibility": "participants_only", "cover_photo_id": photo_id }))
            .await
            .status_code(),
        200
    );

    // Takedown authz + conflict + data-export + resolution.
    let guest = fetch_guest_csrf(&server).await;
    assert_eq!(
        server
            .post(&format!(
                "/api/v1/events/{event_pid}/photos/{photo_id}/takedown-requests"
            ))
            .with_guest_csrf(&guest)
            .json(&json!({ "reason": "Unauthenticated users cannot submit takedown." }))
            .await
            .status_code(),
        401
    );
    assert_eq!(
        server
            .post(&format!(
                "/api/v1/events/{event_pid}/photos/{photo_id}/takedown-requests"
            ))
            .with_session(&out_tok)
            .json(&json!({ "reason": "Non-participants get 404 on participants_only album." }))
            .await
            .status_code(),
        404
    );

    let td_res = server
        .post(&format!(
            "/api/v1/events/{event_pid}/photos/{photo_id}/takedown-requests"
        ))
        .with_session(&part_tok)
        .json(&json!({ "reason": "Please remove this photo showing me clearly in frame." }))
        .await;
    assert_eq!(td_res.status_code(), 201, "{}", td_res.text());
    let td_pid = json_body(&td_res.text())["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Duplicate pending takedown -> 409 takedown_already_pending.
    let dup = server
        .post(&format!(
            "/api/v1/events/{event_pid}/photos/{photo_id}/takedown-requests"
        ))
        .with_session(&part_tok)
        .json(&json!({ "reason": "Duplicate submission from same participant." }))
        .await;
    assert_eq!(dup.status_code(), 409);
    assert_eq!(json_body(&dup.text())["error"], "takedown_already_pending");

    // 3rd request bursts past rate limit (burst=2) -> 429 + Retry-After header.
    let rl = server
        .post(&format!(
            "/api/v1/events/{event_pid}/photos/{photo_id}/takedown-requests"
        ))
        .with_session(&part_tok)
        .json(&json!({ "reason": "Third request hits per-user takedown burst rate limit." }))
        .await;
    assert_eq!(rl.status_code(), 429);
    assert!(rl.headers().contains_key(header::RETRY_AFTER));

    // Participant data-export includes photo_takedown_requests.
    let export_res = server
        .post("/api/v1/me/data-export")
        .with_session(&part_tok)
        .json(&json!({ "current_password": TEST_PASSWORD }))
        .await;
    assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
    let export_json = json_body(&export_res.text());
    let exported_tds = export_json["photo_takedown_requests"].as_array().unwrap();
    assert_eq!(exported_tds.len(), 1);
    assert_eq!(exported_tds[0]["id"], td_pid);

    // co_organizer approves takedown -> photo immediately 404, cover cleared, purge_next_attempt_at <= now.
    let res_ok = server
        .post(&format!(
            "/api/v1/admin/events/{event_pid}/photo-takedown-requests/{td_pid}/resolve"
        ))
        .with_session(&co_org_tok)
        .json(&json!({
            "decision": "approve_remove",
            "resolution_note": "Approved per attendee privacy request."
        }))
        .await;
    assert_eq!(res_ok.status_code(), 200, "{}", res_ok.text());
    assert_eq!(json_body(&res_ok.text())["status"], "approved_removed");

    assert_eq!(
        server
            .get(&format!(
                "/api/v1/events/{event_pid}/photos/{photo_id}/full"
            ))
            .with_session(&part_tok)
            .await
            .status_code(),
        404
    );
    let photo_row = event_photos::Entity::find()
        .filter(event_photos::Column::Pid.eq(Uuid::parse_str(&photo_id).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(photo_row.status, "retired");
    assert_eq!(
        photo_row.retired_reason.as_deref(),
        Some("takedown_approved")
    );
    assert!(photo_row.purge_after.is_some());

    let ev_row = event_row(&ctx, &event_pid).await;
    let album_row = event_photo_albums::Entity::find()
        .filter(event_photo_albums::Column::EventId.eq(ev_row.id))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(album_row.cover_photo_id.is_none());

    // Re-resolving already resolved takedown -> 409 takedown_already_resolved.
    let re_resolve = server
        .post(&format!(
            "/api/v1/admin/events/{event_pid}/photo-takedown-requests/{td_pid}/resolve"
        ))
        .with_session(&co_org_tok)
        .json(&json!({ "decision": "dismiss" }))
        .await;
    assert_eq!(re_resolve.status_code(), 409);
    assert_eq!(
        json_body(&re_resolve.text())["error"],
        "takedown_already_resolved"
    );

    // Audit trail contains uploaded & takedown_resolved with target_type='event_photo'.
    let audit_rows = admin_audit_logs::Entity::find()
        .filter(admin_audit_logs::Column::TargetType.eq("event_photo"))
        .all(&ctx.db)
        .await
        .unwrap();
    assert!(audit_rows
        .iter()
        .any(|r| r.action == "event_photo.uploaded"));
    assert!(audit_rows
        .iter()
        .any(|r| r.action == "event_photo.takedown_resolved"));

    s3_task.abort();
}

#[tokio::test]
#[serial]
async fn event_photos_s3_outage_cleanup_task_inventory_and_hard_delete() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3().await;
    let (ctx, server) = build_photo_server_with(&boot, endpoint, |_s| {}).await;

    let admin = create_admin(&ctx, "cleanup-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let event_pid =
        insert_event(&ctx, admin.id, "completed", &[("title", "'Cleanup Event'")]).await;
    let ev_row = event_row(&ctx, &event_pid).await;

    let png = make_rgb_png(300, 300);
    let (ct, body) = multipart_photo("ok.png", "image/png", &png, None, None, None);

    // 1. Upload active photo, then simulate S3 Put403 outage on next upload -> 503 + upload_failed retired row.
    let active_res = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct,
        body.clone(),
    )
    .await;
    assert_eq!(active_res.status_code(), 201);
    let active_pid =
        Uuid::parse_str(json_body(&active_res.text())["id"].as_str().unwrap()).unwrap();

    *mock_s3.mode.lock().unwrap() = MockS3Mode::Put403;
    let fail_res = upload_photo_req(
        &server,
        &admin_tok,
        &event_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct,
        body,
    )
    .await;
    assert_eq!(fail_res.status_code(), 503, "{}", fail_res.text());
    *mock_s3.mode.lock().unwrap() = MockS3Mode::Ok;

    let failed_rows = event_photos::Entity::find()
        .filter(event_photos::Column::EventId.eq(ev_row.id))
        .filter(event_photos::Column::RetiredReason.eq("upload_failed"))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(failed_rows.len(), 1);

    // 2. Plant expired pending photo, within-grace retired photo, due retired photo (with S3 objects), and orphan S3 key.
    let now = Utc::now();
    let stale_pending_pid = Uuid::new_v4();
    event_photos::ActiveModel {
        pid: Set(stale_pending_pid),
        event_id: Set(ev_row.id),
        uploaded_by: Set(admin.id),
        upload_attempt_id: Set(Uuid::new_v4()),
        status: Set("pending".to_string()),
        thumb_object_key: Set(format!(
            "event-photos/{event_pid}/{stale_pending_pid}_thumb.webp"
        )),
        full_object_key: Set(format!(
            "event-photos/{event_pid}/{stale_pending_pid}_full.webp"
        )),
        upload_expires_at: Set(Some((now - Duration::minutes(10)).into())),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let grace_pid = Uuid::new_v4();
    let grace_t = format!("event-photos/{event_pid}/{grace_pid}_thumb.webp");
    let grace_f = format!("event-photos/{event_pid}/{grace_pid}_full.webp");
    {
        let mut objs = mock_s3.objects.lock().unwrap();
        objs.insert(grace_t.clone(), b"RIFFgraceT".to_vec());
        objs.insert(grace_f.clone(), b"RIFFgraceF".to_vec());
    }
    event_photos::ActiveModel {
        pid: Set(grace_pid),
        event_id: Set(ev_row.id),
        uploaded_by: Set(admin.id),
        upload_attempt_id: Set(Uuid::new_v4()),
        status: Set("retired".to_string()),
        retired_reason: Set(Some("deleted_by_organizer".to_string())),
        retired_at: Set(Some(now.into())),
        purge_after: Set(Some((now + Duration::hours(1)).into())),
        purge_next_attempt_at: Set(Some((now + Duration::hours(1)).into())),
        thumb_object_key: Set(grace_t.clone()),
        full_object_key: Set(grace_f.clone()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let due_pid = Uuid::new_v4();
    let due_t = format!("event-photos/{event_pid}/{due_pid}_thumb.webp");
    let due_f = format!("event-photos/{event_pid}/{due_pid}_full.webp");
    let orphan_k = format!("event-photos/{event_pid}/orphan_full.webp");
    {
        let mut objs = mock_s3.objects.lock().unwrap();
        objs.insert(due_t.clone(), b"RIFFdueT".to_vec());
        objs.insert(due_f.clone(), b"RIFFdueF".to_vec());
        objs.insert(orphan_k.clone(), b"RIFForphan".to_vec());
    }
    event_photos::ActiveModel {
        pid: Set(due_pid),
        event_id: Set(ev_row.id),
        uploaded_by: Set(admin.id),
        upload_attempt_id: Set(Uuid::new_v4()),
        status: Set("retired".to_string()),
        retired_reason: Set(Some("takedown_approved".to_string())),
        retired_at: Set(Some((now - Duration::minutes(5)).into())),
        purge_after: Set(Some((now - Duration::minutes(1)).into())),
        purge_next_attempt_at: Set(Some((now - Duration::minutes(1)).into())),
        thumb_object_key: Set(due_t.clone()),
        full_object_key: Set(due_f.clone()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    // Run cleanup: expires stale pending, deletes due retired objects + upload_failed row (no objects), keeps grace + active.
    let cleanup = run_cleanup(&ctx).await.expect("run_cleanup succeeds");
    assert_eq!(cleanup.expired_pending, 1);
    assert!(cleanup.purged_photos >= 2); // due_pid + failed_rows[0]

    {
        let objs = mock_s3.objects.lock().unwrap();
        assert!(!objs.contains_key(&due_t));
        assert!(!objs.contains_key(&due_f));
        assert!(objs.contains_key(&grace_t));
        assert!(objs.contains_key(&grace_f));
        assert!(objs.contains_key(&format!("event-photos/{event_pid}/{active_pid}_thumb.webp")));
        assert!(objs.contains_key(&format!("event-photos/{event_pid}/{active_pid}_full.webp")));
    }

    let due_after = event_photos::Entity::find()
        .filter(event_photos::Column::Pid.eq(due_pid))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    assert!(due_after.purged_at.is_some());

    // Inventory sweep finds the unindexed orphan key while leaving active & in-grace keys intact.
    let inv = run_inventory_sweep(&ctx)
        .await
        .expect("inventory sweep succeeds");
    assert_eq!(inv.quarantined_orphans, 1);

    // 3. Hard-deleting a draft event cleans DB child rows and triggers best-effort S3 purge.
    let draft_pid =
        insert_event(&ctx, admin.id, "draft", &[("title", "'Hard Delete Draft'")]).await;
    let up_draft = upload_photo_req(
        &server,
        &admin_tok,
        &draft_pid,
        Some(&Uuid::new_v4().to_string()),
        &ct,
        make_rgb_png(300, 300)
            .pipe(|b| multipart_photo("d.png", "image/png", &b, None, None, None).1),
    )
    .await;
    assert_eq!(up_draft.status_code(), 201);
    let draft_photo_pid = json_body(&up_draft.text())["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        server
            .patch(&format!("/api/v1/admin/events/{draft_pid}/photo-album"))
            .with_session(&admin_tok)
            .json(&json!({ "cover_photo_id": draft_photo_pid }))
            .await
            .status_code(),
        200
    );
    assert_eq!(
        server
            .delete(&format!("/api/v1/admin/events/{draft_pid}"))
            .with_session(&admin_tok)
            .await
            .status_code(),
        204
    );

    let draft_t = format!("event-photos/{draft_pid}/{draft_photo_pid}_thumb.webp");
    let draft_f = format!("event-photos/{draft_pid}/{draft_photo_pid}_full.webp");
    {
        let objs = mock_s3.objects.lock().unwrap();
        assert!(!objs.contains_key(&draft_t));
        assert!(!objs.contains_key(&draft_f));
    }

    execute(
        &ctx,
        "SELECT * FROM public.f_hard_delete_event($1)",
        vec![ev_row.id.into()],
    )
    .await;
    let remaining_photos = event_photos::Entity::find()
        .filter(event_photos::Column::EventId.eq(ev_row.id))
        .all(&ctx.db)
        .await
        .unwrap();
    assert!(remaining_photos.is_empty());

    s3_task.abort();
}

trait PipeExt: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<U> PipeExt for U {}
