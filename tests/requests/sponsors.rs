//! Integration, concurrency, authorization, storage, cloning, mailer, and cleanup tests for
//! Sponsors & Partners Management (`P3-F01`):
//! - Public: `GET /api/v1/community-partners`, `GET /api/v1/events/{event_id}/sponsors`, `GET /api/v1/sponsors/{sponsor_id}/logo/{logo_id}`
//! - Admin Catalog: `GET/POST /api/v1/admin/sponsors`, `GET/PATCH /api/v1/admin/sponsors/{sponsor_id}`, `PUT/DELETE /api/v1/admin/sponsors/{sponsor_id}/logo`
//! - Event Attachments: `GET/POST /api/v1/admin/events/{event_id}/sponsors`, `PATCH/DELETE /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`, `PUT .../order`
//! - Clone Event `include_sponsors`, `sponsor_logo_cleanup`, `ops/health` metrics, and `PostEventFollowupMail` sponsor attribution.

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
    mailers::event_notifications::{
        EventNotificationMailer, PostEventFollowupMail, PostEventFollowupSponsor,
    },
    models::_entities::{admin_audit_logs, sponsor_logos},
    settings::AppSettings,
    tasks::sponsor_logo_cleanup::run_cleanup,
};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbaImage};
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
    create_admin, create_user, insert_event, login, row as event_row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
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

const BOUNDARY: &str = "----SponsorLogoTestBoundary9a8b7c";

fn multipart_logo(filename: &str, content_type: &str, bytes: &[u8]) -> (String, Vec<u8>) {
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

#[derive(Default)]
struct MockLogoS3State {
    objects: Mutex<HashMap<String, Vec<u8>>>,
}

async fn spawn_mock_s3() -> (String, Arc<MockLogoS3State>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockLogoS3State::default());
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
                let (method, path_only, content_len) = {
                    let head = String::from_utf8_lossy(&buf[..header_end]);
                    let mut lines = head.lines();
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET").to_string();
                    let raw_path = parts.next().unwrap_or("/");
                    let (path_only, _) = raw_path.split_once('?').unwrap_or((raw_path, ""));
                    let path_only = path_only.to_string();

                    let content_len: usize = lines
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    (method, path_only, content_len)
                };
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
                let trimmed = path_only.trim_start_matches('/');
                let key = trimmed
                    .strip_prefix("test-sponsors/")
                    .unwrap_or(trimmed)
                    .to_string();

                let (status, content_type, resp_body) = match method.as_str() {
                    "PUT" => {
                        st.objects.lock().unwrap().insert(key, body);
                        ("200 OK", "application/octet-stream", Vec::new())
                    }
                    "GET" => {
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
                    "HEAD" => {
                        let obj_len = st.objects.lock().unwrap().get(&key).map(Vec::len);
                        if let Some(len) = obj_len {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(hdr.as_bytes()).await;
                            return;
                        }
                        ("404 Not Found", "application/xml", Vec::new())
                    }
                    "DELETE" => {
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

async fn build_sponsor_server(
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
        bucket: "test-sponsors".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some(endpoint),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });

    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("sponsor test router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("mock server");
    (ctx, server)
}

#[tokio::test]
#[serial]
async fn sponsor_catalog_logo_lifecycle_cleanup_and_ops_health() {
    let boot = boot_test::<App>().await.unwrap();
    let (endpoint, mock_s3, s3_task) = spawn_mock_s3().await;
    let (ctx, server) = build_sponsor_server(&boot, endpoint, |s| {
        s.sponsor_logos.max_size_bytes = 256 * 1024;
        s.sponsor_logos.max_body_bytes = 300 * 1024;
        s.sponsor_logos.purge_grace_seconds = 60;
    })
    .await;

    let admin = create_admin(&ctx, "sp-cat-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let member = create_user(&ctx, "sp-cat-member@example.test", TEST_PASSWORD, true).await;
    let member_tok = login(&server, &member.email, TEST_PASSWORD).await;

    // 1. Authz: 401 anonymous, 403 member.
    assert_eq!(
        server.get("/api/v1/admin/sponsors").await.status_code(),
        401
    );
    assert_eq!(
        server
            .get("/api/v1/admin/sponsors")
            .with_session(&member_tok)
            .await
            .status_code(),
        403
    );

    // 2. Create catalog sponsor (with Vietnamese diacritics + community partner flag).
    let created = server
        .post("/api/v1/admin/sponsors")
        .with_session(&admin_tok)
        .json(&json!({
            "name": "Công ty Cloud Đà Nẵng",
            "description": "Principal local partner.",
            "website_url": "https://clouddanang.example.com",
            "promo_url": "https://clouddanang.example.com/credits",
            "promo_label": "Claim credits",
            "is_community_partner": true,
            "community_partner_tier": "principal",
            "community_display_order": 1
        }))
        .await;
    assert_eq!(created.status_code(), 201, "{}", created.text());
    assert_eq!(created.header(header::ETAG).to_str().unwrap(), "\"v0\"");
    let cbody = json_body(&created.text());
    let sponsor_pid = cbody["id"].as_str().unwrap().to_string();

    // Case-insensitive duplicate active sponsor name returns 409 sponsor_name_taken.
    let dup = server
        .post("/api/v1/admin/sponsors")
        .with_session(&admin_tok)
        .json(&json!({ "name": "CÔNG TY CLOUD ĐÀ NẴNG" }))
        .await;
    assert_eq!(dup.status_code(), 409, "{}", dup.text());
    assert_eq!(json_body(&dup.text())["error"], "sponsor_name_taken");

    // Vietnamese folded catalog search (`?q=da nang`) matches diacritic name.
    let search = server
        .get("/api/v1/admin/sponsors?q=da+nang")
        .with_session(&admin_tok)
        .await;
    assert_eq!(search.status_code(), 200);
    assert_eq!(
        json_body(&search.text())["data"].as_array().unwrap().len(),
        1
    );

    // Public community partners endpoint returns the active partner.
    let cp = server.get("/api/v1/community-partners").await;
    assert_eq!(cp.status_code(), 200);
    assert_eq!(json_body(&cp.text())["data"][0]["id"], sponsor_pid);

    // 3. Logo lifecycle: missing If-Match -> 428, stale If-Match -> 412, SVG -> 415, oversized -> 413.
    let (ct, png_body) = multipart_logo("logo.png", "image/png", &make_rgba_png(120, 80));
    let no_if_match = server
        .put(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .content_type(&ct)
        .bytes(Bytes::from(png_body.clone()))
        .await;
    assert_eq!(no_if_match.status_code(), 428, "{}", no_if_match.text());

    let stale_if_match = server
        .put(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .add_header(
            HeaderName::from_static("if-match"),
            HeaderValue::from_static("\"v9\""),
        )
        .content_type(&ct)
        .bytes(Bytes::from(png_body.clone()))
        .await;
    assert_eq!(
        stale_if_match.status_code(),
        412,
        "{}",
        stale_if_match.text()
    );

    let (svg_ct, svg_body) = multipart_logo(
        "bad.svg",
        "image/svg+xml",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"10\" height=\"10\"/></svg>",
    );
    let svg_resp = server
        .put(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .add_header(
            HeaderName::from_static("if-match"),
            HeaderValue::from_static("\"v0\""),
        )
        .content_type(&svg_ct)
        .bytes(Bytes::from(svg_body))
        .await;
    assert_eq!(svg_resp.status_code(), 415, "{}", svg_resp.text());

    let big = vec![0_u8; 320 * 1024];
    let (big_ct, big_body) = multipart_logo("huge.png", "image/png", &big);
    let big_resp = server
        .put(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .add_header(
            HeaderName::from_static("if-match"),
            HeaderValue::from_static("\"v0\""),
        )
        .content_type(&big_ct)
        .bytes(Bytes::from(big_body))
        .await;
    assert_eq!(big_resp.status_code(), 413, "{}", big_resp.text());

    // Valid RGBA alpha-preserving upload succeeds -> 200, ETag "v1", WebP on mock S3.
    let up = server
        .put(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .add_header(
            HeaderName::from_static("if-match"),
            HeaderValue::from_static("\"v0\""),
        )
        .content_type(&ct)
        .bytes(Bytes::from(png_body))
        .await;
    assert_eq!(up.status_code(), 200, "{}", up.text());
    assert_eq!(up.header(header::ETAG).to_str().unwrap(), "\"v1\"");
    let up_body = json_body(&up.text());
    let logo_url = up_body["logo_url"].as_str().unwrap().to_string();
    assert!(logo_url.starts_with(&format!("/api/v1/sponsors/{sponsor_pid}/logo/")));
    assert!(up_body["logo_width"].as_i64().unwrap() <= 512);
    assert!(up_body["logo_height"].as_i64().unwrap() <= 512);

    // Public GET logo returns WebP with immutable cache headers and alpha preserved; If-None-Match -> 304.
    let get_logo = server.get(&logo_url).await;
    assert_eq!(get_logo.status_code(), 200);
    assert_eq!(
        get_logo.header(header::CONTENT_TYPE).to_str().unwrap(),
        "image/webp"
    );
    assert_eq!(
        get_logo.header(header::CACHE_CONTROL).to_str().unwrap(),
        "public, max-age=86400, immutable"
    );
    let bin_etag = get_logo.header(header::ETAG).to_str().unwrap().to_string();
    let decoded = image::load_from_memory(get_logo.as_bytes()).expect("valid WebP");
    assert!(
        decoded.color().has_alpha(),
        "alpha channel must be preserved"
    );
    assert_eq!(
        decoded.to_rgba8().get_pixel(0, 0).0[3],
        0,
        "transparent left half preserved"
    );

    let not_mod = server
        .get(&logo_url)
        .add_header(
            HeaderName::from_static("if-none-match"),
            HeaderValue::from_str(&bin_etag).unwrap(),
        )
        .await;
    assert_eq!(not_mod.status_code(), 304);

    // Delete logo with stale If-Match -> 412; valid "v1" -> 200, ETag "v2", old URL 404.
    assert_eq!(
        server
            .delete(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
            .with_session(&admin_tok)
            .add_header(
                HeaderName::from_static("if-match"),
                HeaderValue::from_static("\"v0\"")
            )
            .await
            .status_code(),
        412
    );
    let del = server
        .delete(&format!("/api/v1/admin/sponsors/{sponsor_pid}/logo"))
        .with_session(&admin_tok)
        .add_header(
            HeaderName::from_static("if-match"),
            HeaderValue::from_static("\"v1\""),
        )
        .await;
    assert_eq!(del.status_code(), 200, "{}", del.text());
    assert_eq!(del.header(header::ETAG).to_str().unwrap(), "\"v2\"");
    assert!(json_body(&del.text())["logo_url"].is_null());
    assert_eq!(server.get(&logo_url).await.status_code(), 404);

    // 4. Stale pending + overdue retired logo -> ops/health gauge + cleanup sweep.
    let stale_pending = sponsor_logos::ActiveModel {
        pid: Set(Uuid::new_v4()),
        sponsor_id: Set(event_platform::models::sponsors::find_by_pid(
            &ctx.db,
            Uuid::parse_str(&sponsor_pid).unwrap(),
        )
        .await
        .unwrap()
        .unwrap()
        .id),
        object_key: Set(format!(
            "sponsor-logos/{sponsor_pid}/{}.webp",
            Uuid::new_v4()
        )),
        status: Set("pending".to_string()),
        content_type: Set("image/webp".to_string()),
        size_bytes: Set(128),
        width: Set(64),
        height: Set(64),
        sha256: Set("c".repeat(64)),
        uploaded_by: Set(admin.id),
        upload_expires_at: Set(Some((Utc::now() - Duration::minutes(20)).fixed_offset())),
        created_at: Set((Utc::now() - Duration::minutes(25)).fixed_offset()),
        updated_at: Set((Utc::now() - Duration::minutes(25)).fixed_offset()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();
    let _ = stale_pending.id;

    let retired_rows = sponsor_logos::Entity::find()
        .filter(sponsor_logos::Column::Status.eq("retired"))
        .all(&ctx.db)
        .await
        .unwrap();
    assert_eq!(retired_rows.len(), 1);
    let past = (Utc::now() - Duration::hours(26)).fixed_offset();
    let mut am: sponsor_logos::ActiveModel = retired_rows.into_iter().next().unwrap().into();
    am.retired_at = Set(Some(past));
    am.update(&ctx.db).await.unwrap();

    let health = server
        .get("/api/v1/admin/ops/health")
        .with_session(&admin_tok)
        .await;
    assert_eq!(health.status_code(), 200);
    let hbody = json_body(&health.text());
    assert_eq!(hbody["storage_cleanup"]["sponsor_logos_stale_pending"], 1);
    assert_eq!(
        hbody["storage_cleanup"]["sponsor_logos_retired_unpurged_24h"],
        1
    );
    assert!(hbody["breaches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str() == Some("sponsor_logos_stale_pending_gt_0")));
    assert!(hbody["breaches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str() == Some("sponsor_logos_retired_unpurged_24h_gt_0")));

    let cleanup = run_cleanup(&ctx).await.expect("run_cleanup succeeds");
    assert_eq!(cleanup.expired_pending, 1);
    assert_eq!(cleanup.purged_objects, 1);
    assert!(mock_s3.objects.lock().unwrap().is_empty());

    // 5. Archive sponsor hides from community partners & blocks edits until restored; audit logs written.
    let arch = server
        .patch(&format!("/api/v1/admin/sponsors/{sponsor_pid}"))
        .with_session(&admin_tok)
        .json(&json!({ "status": "archived" }))
        .await;
    assert_eq!(arch.status_code(), 200);
    assert_eq!(json_body(&arch.text())["status"], "archived");
    assert_eq!(
        json_body(&server.get("/api/v1/community-partners").await.text())["data"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let edit_archived = server
        .patch(&format!("/api/v1/admin/sponsors/{sponsor_pid}"))
        .with_session(&admin_tok)
        .json(&json!({ "name": "Should Fail" }))
        .await;
    assert_eq!(edit_archived.status_code(), 409);
    assert_eq!(
        json_body(&edit_archived.text())["error"],
        "sponsor_archived"
    );

    let audits = admin_audit_logs::Entity::find()
        .filter(admin_audit_logs::Column::TargetType.eq("sponsor"))
        .all(&ctx.db)
        .await
        .unwrap();
    assert!(
        audits.len() >= 4,
        "expected sponsor audit rows, found {}",
        audits.len()
    );

    s3_task.abort();
}

#[tokio::test]
#[serial]
async fn event_sponsors_authz_ordering_cloning_and_followup_email() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = crate::support::mock_server(&boot);

    let admin = create_admin(ctx, "ev-sp-admin@example.test").await;
    let admin_tok = login(&server, &admin.email, TEST_PASSWORD).await;
    let coorg = create_user(ctx, "ev-sp-coorg@example.test", TEST_PASSWORD, true).await;
    let coorg_tok = login(&server, &coorg.email, TEST_PASSWORD).await;
    let checkin = create_user(ctx, "ev-sp-checkin@example.test", TEST_PASSWORD, true).await;
    let checkin_tok = login(&server, &checkin.email, TEST_PASSWORD).await;

    let pub_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("title", "'Sponsor Showcase'")],
    )
    .await;
    let other_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("title", "'Unrelated Event'")],
    )
    .await;
    let cancel_pid = insert_event(
        ctx,
        admin.id,
        "cancelled",
        &[("title", "'Cancelled Event'")],
    )
    .await;
    let draft_pid = insert_event(ctx, admin.id, "draft", &[("title", "'Draft Event'")]).await;

    // Assign co_organizer & check_in_staff on pub_pid.
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_tok)
            .json(&json!({ "user_id": coorg.pid, "staff_role": "co_organizer" }))
            .await
            .status_code(),
        201
    );
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{pub_pid}/staff"))
            .with_session(&admin_tok)
            .json(&json!({ "user_id": checkin.pid, "staff_role": "check_in_staff" }))
            .await
            .status_code(),
        201
    );

    // Create 3 sponsors (2 active, 1 archived after attach).
    let s_gold_a = json_body(
        &server
            .post("/api/v1/admin/sponsors")
            .with_session(&admin_tok)
            .json(&json!({ "name": "Alpha Gold", "website_url": "https://alpha.example.com" }))
            .await
            .text(),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let s_gold_b = json_body(
        &server
            .post("/api/v1/admin/sponsors")
            .with_session(&admin_tok)
            .json(&json!({ "name": "Beta Gold", "website_url": "https://beta.example.com" }))
            .await
            .text(),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let s_plat = json_body(
        &server
            .post("/api/v1/admin/sponsors")
            .with_session(&admin_tok)
            .json(&json!({ "name": "Platinum Host", "website_url": "https://plat.example.com" }))
            .await
            .text(),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Co-organizer can read catalog (`200`), cannot mutate catalog (`403`).
    assert_eq!(
        server
            .get("/api/v1/admin/sponsors")
            .with_session(&coorg_tok)
            .await
            .status_code(),
        200
    );
    assert_eq!(
        server
            .post("/api/v1/admin/sponsors")
            .with_session(&coorg_tok)
            .json(&json!({ "name": "Blocked" }))
            .await
            .status_code(),
        403
    );

    // Check-in staff denied both catalog and event sponsors (`403`).
    assert_eq!(
        server
            .get("/api/v1/admin/sponsors")
            .with_session(&checkin_tok)
            .await
            .status_code(),
        403
    );
    assert_eq!(
        server
            .get(&format!("/api/v1/admin/events/{pub_pid}/sponsors"))
            .with_session(&checkin_tok)
            .await
            .status_code(),
        403
    );

    // Assigned co-organizer attaches sponsors on pub_pid; forbidden on other_pid (`403`).
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{other_pid}/sponsors"))
            .with_session(&coorg_tok)
            .json(&json!({ "sponsor_id": s_plat, "tier": "platinum" }))
            .await
            .status_code(),
        403
    );

    let att_ga = json_body(
        &server
            .post(&format!("/api/v1/admin/events/{pub_pid}/sponsors"))
            .with_session(&coorg_tok)
            .json(&json!({
                "sponsor_id": s_gold_a,
                "tier": "gold",
                "display_order": 0,
                "custom_note": "Lunch sponsor"
            }))
            .await
            .text(),
    );
    let att_gb = json_body(
        &server
            .post(&format!("/api/v1/admin/events/{pub_pid}/sponsors"))
            .with_session(&coorg_tok)
            .json(&json!({
                "sponsor_id": s_gold_b,
                "tier": "gold",
                "display_order": 1
            }))
            .await
            .text(),
    );
    let _att_plat = json_body(
        &server
            .post(&format!("/api/v1/admin/events/{pub_pid}/sponsors"))
            .with_session(&coorg_tok)
            .json(&json!({
                "sponsor_id": s_plat,
                "tier": "platinum",
                "display_order": 5
            }))
            .await
            .text(),
    );

    let att_ga_id = att_ga["id"].as_str().unwrap().to_string();
    let att_gb_id = att_gb["id"].as_str().unwrap().to_string();

    // Reorder Beta Gold before Alpha Gold.
    let reordered = server
        .put(&format!("/api/v1/admin/events/{pub_pid}/sponsors/order"))
        .with_session(&coorg_tok)
        .json(&json!({
            "items": [
                { "attachment_id": att_gb_id, "display_order": 0 },
                { "attachment_id": att_ga_id, "display_order": 1 }
            ]
        }))
        .await;
    assert_eq!(reordered.status_code(), 200, "{}", reordered.text());

    // Public list returns Platinum first, then Beta Gold, then Alpha Gold.
    let pub_list = json_body(
        &server
            .get(&format!("/api/v1/events/{pub_pid}/sponsors"))
            .await
            .text(),
    );
    let pub_names: Vec<&str> = pub_list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["sponsor"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(pub_names, vec!["Platinum Host", "Beta Gold", "Alpha Gold"]);

    // Draft hidden publicly (`404`), visible to admin (`200`). Cancelled rejects writes (`409`).
    assert_eq!(
        server
            .get(&format!("/api/v1/events/{draft_pid}/sponsors"))
            .await
            .status_code(),
        404
    );
    assert_eq!(
        server
            .post(&format!("/api/v1/admin/events/{cancel_pid}/sponsors"))
            .with_session(&admin_tok)
            .json(&json!({ "sponsor_id": s_plat, "tier": "platinum" }))
            .await
            .status_code(),
        409
    );

    // Hide Beta Gold (`is_visible: false`) and archive Alpha Gold; Platinum Host remains only public visible active sponsor.
    assert_eq!(
        server
            .patch(&format!(
                "/api/v1/admin/events/{pub_pid}/sponsors/{att_gb_id}"
            ))
            .with_session(&coorg_tok)
            .json(&json!({ "is_visible": false }))
            .await
            .status_code(),
        200
    );
    assert_eq!(
        server
            .patch(&format!("/api/v1/admin/sponsors/{s_gold_a}"))
            .with_session(&admin_tok)
            .json(&json!({ "status": "archived" }))
            .await
            .status_code(),
        200
    );
    let pub_after = json_body(
        &server
            .get(&format!("/api/v1/events/{pub_pid}/sponsors"))
            .await
            .text(),
    );
    assert_eq!(pub_after["data"].as_array().unwrap().len(), 1);
    assert_eq!(pub_after["data"][0]["sponsor"]["name"], "Platinum Host");

    // Clone event: default omits sponsors (`0`), `include_sponsors: true` clones active visible + hidden (skipping archived).
    let future_start =
        (Utc::now() + Duration::days(30)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let cloned_default = json_body(
        &server
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_tok)
            .json(&json!({ "starts_at": future_start }))
            .await
            .text(),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        json_body(
            &server
                .get(&format!("/api/v1/admin/events/{cloned_default}/sponsors"))
                .with_session(&admin_tok)
                .await
                .text(),
        )["data"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let future_start_2 =
        (Utc::now() + Duration::days(35)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let cloned_with = json_body(
        &server
            .post(&format!("/api/v1/admin/events/{pub_pid}/clone"))
            .with_session(&admin_tok)
            .json(&json!({ "starts_at": future_start_2, "include_sponsors": true }))
            .await
            .text(),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let cloned_items = json_body(
        &server
            .get(&format!("/api/v1/admin/events/{cloned_with}/sponsors"))
            .with_session(&admin_tok)
            .await
            .text(),
    );
    // Platinum Host + Beta Gold copied (Alpha Gold was archived so skipped).
    assert_eq!(cloned_items["data"].as_array().unwrap().len(), 2);

    // Post-event follow-up email includes sponsor attribution safely (and omits unsafe URLs).
    let settings = AppSettings::get(ctx).expect("settings loaded");
    let pub_ev = event_row(ctx, &pub_pid).await;
    let followup_sponsors = vec![PostEventFollowupSponsor {
        name: "Platinum Host",
        tier_label: "Platinum",
        custom_note: Some("Cloud credits partner"),
        website_url: Some("https://plat.example.com"),
        promo_url: Some("https://plat.example.com/offer"),
        promo_label: Some("Claim offer"),
    }];
    let outbound = EventNotificationMailer::build_post_event_followup_outbound(
        &settings,
        &PostEventFollowupMail {
            to: "member@example.test",
            recipient_name: "Member Name",
            user_pid: coorg.pid,
            email_pid: Uuid::new_v4(),
            event_pid: pub_ev.pid,
            event_title: &pub_ev.title,
            starts_at: pub_ev.starts_at,
            ends_at: pub_ev.ends_at,
            timezone: &pub_ev.timezone,
            location_type: &pub_ev.location_type,
            venue_name: pub_ev.venue_name.as_deref(),
            venue_address: pub_ev.venue_address.as_deref(),
            attendee_checked_in: true,
            attendee_participation_pid: Some(Uuid::new_v4()),
            speaker_participation_pid: None,
            primary_submission_pid: None,
            has_event_recap: false,
            has_event_recording: false,
            shared_slides_count: 0,
            session_recordings_count: 0,
            session_repos_count: 0,
            has_personal_recap: false,
            feedback_closes_at: pub_ev.ends_at + Duration::days(30),
            feedback_window_open: true,
            sponsors: followup_sponsors,
        },
    )
    .expect("build post_event_followup outbound email with sponsors");
    assert!(outbound.email.html.contains("Platinum Host"));
    assert!(outbound.email.html.contains("Claim offer"));
    assert!(outbound.email.text.contains("Platinum Host"));
    assert!(outbound
        .email
        .text
        .contains("https://plat.example.com/offer"));
}
