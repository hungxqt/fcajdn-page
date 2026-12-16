use std::{env, io::Cursor, path::Path};

use axum::{
    body::Bytes,
    http::{
        header::{
            self, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, VARY, X_CONTENT_TYPE_OPTIONS,
        },
        HeaderName, HeaderValue,
    },
};
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::{speaker_submission_files::Entity as SubmissionFileEntity, user_avatars},
};
use image::{codecs::png::PngEncoder, ColorType, ImageEncoder};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::*;

const MINIO_ENDPOINT: &str = "http://127.0.0.1:9000";
const MINIO_BUCKET: &str = "event-platform-test";
const MINIO_REGION: &str = "us-east-1";
const MINIO_KEY: &str = "minioadmin";
const BOUNDARY: &str = "----F18SpeakerAvatarBoundary7a6b5c";

struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    fn minio_test() -> Self {
        let pairs = [
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some(MINIO_KEY)),
            ("STORAGE_SECRET_ACCESS_KEY", Some(MINIO_KEY)),
        ];
        let mut saved = Vec::with_capacity(pairs.len());
        for (key, val) in pairs {
            saved.push((key, env::var(key).ok()));
            match val {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
        Self(saved)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.0.drain(..) {
            match prev {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
    }
}

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header_str(resp: &axum_test::TestResponse, name: HeaderName) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(ToString::to_string))
}

fn make_rgb_png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for (idx, chunk) in rgb.chunks_exact_mut(3).enumerate() {
        chunk[0] = ((idx as u8).wrapping_add(seed)).wrapping_mul(17);
        chunk[1] = 140;
        chunk[2] = 220;
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgb, w, h, ColorType::Rgb8.into())
        .unwrap();
    out
}

fn build_multipart_avatar(filename: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn upload_speaker_avatar(
    request: &TestServer,
    session: &TestSession,
    if_match: &str,
    seed: u8,
) -> Value {
    let attempt_id = Uuid::new_v4().to_string();
    let png = make_rgb_png(64, 64, seed);
    let body = build_multipart_avatar("avatar.png", &png);
    let resp = request
        .put("/api/v1/me/avatar")
        .with_session(session)
        .add_header(header::IF_MATCH, HeaderValue::from_str(if_match).unwrap())
        .add_header(
            HeaderName::from_static("upload-attempt-id"),
            HeaderValue::from_str(&attempt_id).unwrap(),
        )
        .content_type(&format!("multipart/form-data; boundary={BOUNDARY}"))
        .bytes(Bytes::from(body))
        .await;
    assert_eq!(resp.status_code(), 200, "avatar upload: {}", resp.text());
    json_body(&resp.text())
}

fn valid_pdf_bytes(marker: &str) -> Vec<u8> {
    format!("%PDF-1.7\n% {marker}\n1 0 obj <<>> endobj\n%%EOF\n").into_bytes()
}

async fn upload_active_pdf(
    server: &TestServer,
    http: &reqwest::Client,
    speaker_token: &TestSession,
    submission_pid: &str,
    filename: &str,
    marker: &str,
) -> String {
    let bytes = valid_pdf_bytes(marker);
    let init = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files"
        ))
        .with_session(speaker_token)
        .json(&json!({
            "filename": filename,
            "content_type": "application/pdf",
            "size_bytes": bytes.len()
        }))
        .await;
    assert_eq!(init.status_code(), 201, "init upload: {}", init.text());
    let init_body = json_body(&init.text());
    let file_pid = init_body["file"]["id"].as_str().unwrap().to_string();
    let upload = &init_body["upload"];

    let mut put = http.put(upload["url"].as_str().unwrap());
    for (k, v) in upload["headers"].as_object().unwrap() {
        put = put.header(k.as_str(), v.as_str().unwrap());
    }
    let put_res = put.body(bytes).send().await.expect("HTTP PUT to MinIO");
    assert!(put_res.status().is_success(), "MinIO PUT failed");

    let complete = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files/{file_pid}/complete"
        ))
        .with_session(speaker_token)
        .await;
    assert_eq!(
        complete.status_code(),
        200,
        "complete upload: {}",
        complete.text()
    );
    file_pid
}

async fn cleanup_user_avatars(ctx: &AppContext, user_id: i64) {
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

async fn cleanup_submission_objects(ctx: &AppContext) {
    let files = SubmissionFileEntity::find()
        .all(&ctx.db)
        .await
        .unwrap_or_default();
    for f in files {
        let _ = ctx.storage.delete(Path::new(&f.object_key)).await;
    }
}

fn assert_webp_clean(bytes: &[u8]) {
    assert!(bytes.len() >= 12);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let _ = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).unwrap();
    let _ = Cursor::new(bytes);
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn api105_public_portfolio_contract_ordering_zero_pii_and_anti_enumeration() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let admin = create_admin(&ctx, "f18-p105-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk1 = create_user(&ctx, "f18-p105-spk1@example.test", TEST_PASSWORD, true).await;
        let spk1_token = login(&request, &spk1.email, TEST_PASSWORD).await;

        let attendee =
            create_user(&ctx, "f18-p105-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, &attendee.email, TEST_PASSWORD).await;

        let draft_only_spk =
            create_user(&ctx, "f18-p105-draft@example.test", TEST_PASSWORD, true).await;
        let draft_spk_token = login(&request, &draft_only_spk.email, TEST_PASSWORD).await;

        let pending_only_spk =
            create_user(&ctx, "f18-p105-pend@example.test", TEST_PASSWORD, true).await;
        let pend_spk_token = login(&request, &pending_only_spk.email, TEST_PASSWORD).await;

        let cancelled_only_spk =
            create_user(&ctx, "f18-p105-canc@example.test", TEST_PASSWORD, true).await;
        let canc_spk_token = login(&request, &cancelled_only_spk.email, TEST_PASSWORD).await;

        let me_with_av = upload_speaker_avatar(&request, &spk1_token, "\"avatar-0\"", 11).await;
        let av_pid = me_with_av["avatar"]["id"].as_str().unwrap().to_string();

        request
            .patch("/api/v1/me")
            .with_session(&spk1_token)
            .json(&json!({
                "headline": "Distributed Systems Lead",
                "default_speaker_bio": "Speaker default portfolio bio.",
                "github_url": "https://github.com/dist-lead",
                "linkedin_url": "https://linkedin.com/in/dist-lead",
                "website_url": "https://dist-lead.dev"
            }))
            .await
            .assert_status_ok();

        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let now = Utc::now();

        // Published event starting 2 days from now, then backdated to `-1h` so shared slides are unlocked.
        let ev_pub = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Future Rust Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(2)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(3)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_pub_row = row(&ctx, &ev_pub).await;

        // Completed event 10 days ago.
        let ev_comp_seed = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Past Async Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(1)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(2)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_comp_row = row(&ctx, &ev_comp_seed).await;

        // Cancelled event (must NOT appear in API-110 portfolio).
        let ev_canc = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Cancelled Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(5)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(6)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_canc_row = row(&ctx, &ev_canc).await;

        // Draft event (never public).
        let ev_draft = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hidden Draft Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(8)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(9)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_draft_row = row(&ctx, &ev_draft).await;

        // Confirm attendee on ev_pub for shared slide `can_download` check.
        execute(
            &ctx,
            &registration_insert_sql(ev_pub_row.id, attendee.id, &[("status", "'registered'")]),
            vec![],
        )
        .await;

        async fn submit_and_approve(
            request: &TestServer,
            admin_token: &TestSession,
            ev_id_str: &str,
            tok: &TestSession,
            title: &str,
            share: bool,
        ) -> String {
            let res = request
                .post(&format!("/api/v1/events/{ev_id_str}/speaker-submissions"))
                .with_session(tok)
                .json(&json!({
                    "topic_title": title,
                    "notes_to_admin": "PRIVATE_ADMIN_NOTE_SECRET",
                    "speaker_share_slides": share
                }))
                .await;
            assert_eq!(res.status_code(), 201, "{}", res.text());
            let sub_pid = json_body(&res.text())["id"].as_str().unwrap().to_string();
            let app = request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
                ))
                .with_session(admin_token)
                .json(&json!({ "review_note": "PRIVATE_REVIEW_NOTE_SECRET" }))
                .await;
            assert_eq!(app.status_code(), 200, "{}", app.text());
            sub_pid
        }

        let sub_pub = submit_and_approve(
            &request,
            &admin_token,
            &ev_pub,
            &spk1_token,
            "Published Rust Talk",
            true,
        )
        .await;
        let sub_comp = submit_and_approve(
            &request,
            &admin_token,
            &ev_comp_seed,
            &spk1_token,
            "Completed Async Talk",
            false,
        )
        .await;
        let _sub_canc = submit_and_approve(
            &request,
            &admin_token,
            &ev_canc,
            &spk1_token,
            "Cancelled Talk",
            false,
        )
        .await;
        let _sub_draft = submit_and_approve(
            &request,
            &admin_token,
            &ev_draft,
            &spk1_token,
            "Draft Talk",
            false,
        )
        .await;

        // Edge users who must return 404 on API-110:
        let _draft_only_sub = submit_and_approve(
            &request,
            &admin_token,
            &ev_draft,
            &draft_spk_token,
            "Draft Only",
            false,
        )
        .await;
        let _canc_only_sub = submit_and_approve(
            &request,
            &admin_token,
            &ev_canc,
            &canc_spk_token,
            "Canc Only",
            false,
        )
        .await;
        // Pending submission on published event:
        request
            .post(&format!("/api/v1/events/{ev_pub}/speaker-submissions"))
            .with_session(&pend_spk_token)
            .json(&json!({ "topic_title": "Pending Talk" }))
            .await
            .assert_status(axum::http::StatusCode::CREATED);

        // Upload slide for `sub_pub` and approve admin slide sharing.
        let _file_pid = upload_active_pdf(
            &request,
            &http,
            &spk1_token,
            &sub_pub,
            "portfolio-deck.pdf",
            "PORTFOLIO-PDF",
        )
        .await;
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub_pub}/schedule"))
            .with_session(&admin_token)
            .json(&json!({ "admin_share_slides_approved": true }))
            .await
            .assert_status_ok();

        // Transition event timestamps/statuses cleanly in DB.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '4 hours' WHERE id = $1",
            vec![ev_pub_row.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() - interval '9 days', starts_at = now() - interval '10 days', ends_at = now() - interval '9 days' WHERE id = $1",
            vec![ev_comp_row.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Cancelled for test' WHERE id = $1",
            vec![ev_canc_row.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'draft', published_at = NULL WHERE id = $1",
            vec![ev_draft_row.id.into()],
        )
        .await;

        // 1. Guest GET /api/v1/speakers/{spk1.pid} -> 200 OK, Cache-Control: no-store, 2 talks ordered newest first, can_download: false
        let guest_res = request
            .get(&format!("/api/v1/speakers/{}", spk1.pid))
            .await;
        assert_eq!(guest_res.status_code(), 200, "{}", guest_res.text());
        assert_eq!(
            header_str(&guest_res, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        assert!(
            header_str(&guest_res, VARY)
                .as_deref()
                .is_some_and(|s| s.split(',').any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
            "expected Vary to include Cookie, got {:?}",
            header_str(&guest_res, VARY)
        );
        let guest_raw = guest_res.text();
        assert!(!guest_raw.contains(&spk1.email), "PII leak: email");
        assert!(!guest_raw.contains("PRIVATE_ADMIN_NOTE_SECRET"), "PII leak: notes_to_admin");
        assert!(!guest_raw.contains("PRIVATE_REVIEW_NOTE_SECRET"), "PII leak: review_note");
        assert!(!guest_raw.contains("object_key"), "leak: object_key");

        let body = json_body(&guest_raw);
        assert_eq!(body["total_talks"], 2);
        assert_eq!(body["speaker"]["id"], spk1.pid.to_string());
        assert_eq!(body["speaker"]["headline"], "Distributed Systems Lead");
        assert_eq!(body["speaker"]["bio"], "Speaker default portfolio bio.");
        assert_eq!(
            body["speaker"]["avatar_url"],
            format!("/api/v1/speakers/{}/avatar/{}", spk1.pid, av_pid)
        );
        assert_eq!(body["speaker"]["github_url"], "https://github.com/dist-lead");
        assert_eq!(
            body["speaker"]["linkedin_url"],
            "https://www.linkedin.com/in/dist-lead"
        );
        assert_eq!(body["speaker"]["website_url"], "https://dist-lead.dev");

        let talks = body["talks"].as_array().unwrap();
        assert_eq!(talks.len(), 2);
        assert_eq!(talks[0]["submission_id"], sub_pub);
        assert_eq!(talks[0]["event"]["status"], "published");
        assert_eq!(
            talks[0]["shared_slide"]["original_filename"],
            "portfolio-deck.pdf"
        );
        assert_eq!(talks[0]["shared_slide"]["can_download"], false);
        assert_eq!(talks[1]["submission_id"], sub_comp);
        assert_eq!(talks[1]["event"]["status"], "completed");

        execute(
            &ctx,
            "UPDATE users SET linkedin_url = 'https://n/a' WHERE id = $1",
            vec![spk1.id.into()],
        )
        .await;
        let legacy = request.get(&format!("/api/v1/speakers/{}", spk1.pid)).await;
        assert_eq!(legacy.status_code(), 200);
        assert_eq!(json_body(&legacy.text())["speaker"]["linkedin_url"], Value::Null);

        // Confirmed attendee sees `can_download: true`.
        let att_res = request
            .get(&format!("/api/v1/speakers/{}", spk1.pid))
            .with_session(&att_token)
            .await;
        assert_eq!(att_res.status_code(), 200);
        assert_eq!(
            json_body(&att_res.text())["talks"][0]["shared_slide"]["can_download"],
            true
        );

        // 2. Anti-enumeration 404 cases:
        for (label, target) in [
            ("malformed_uuid", "not-a-uuid".to_string()),
            ("unknown_uuid", Uuid::new_v4().to_string()),
            ("attendee_only", attendee.pid.to_string()),
            ("draft_only", draft_only_spk.pid.to_string()),
            ("pending_only", pending_only_spk.pid.to_string()),
            ("cancelled_only", cancelled_only_spk.pid.to_string()),
        ] {
            let r = request.get(&format!("/api/v1/speakers/{target}")).await;
            assert_eq!(r.status_code(), 404, "{label}: {}", r.text());
            assert_eq!(json_body(&r.text())["error"], "not_found", "{label}");
        }

        // 3. Suspend spk1 -> 404 (never 403); reactivate -> 200; deactivate -> 404.
        request
            .post(&format!("/api/v1/admin/users/{}/suspend", spk1.pid))
            .with_session(&admin_token)
            .json(&json!({ "reason": "moderation check" }))
            .await
            .assert_status_ok();
        let susp_r = request.get(&format!("/api/v1/speakers/{}", spk1.pid)).await;
        assert_eq!(susp_r.status_code(), 404, "{}", susp_r.text());
        assert_eq!(json_body(&susp_r.text())["error"], "not_found");

        request
            .post(&format!("/api/v1/admin/users/{}/reactivate", spk1.pid))
            .with_session(&admin_token)
            .json(&json!({}))
            .await
            .assert_status_ok();
        let spk1_token_re = login(&request, &spk1.email, TEST_PASSWORD).await;
        let react_r = request.get(&format!("/api/v1/speakers/{}", spk1.pid)).await;
        assert_eq!(react_r.status_code(), 200, "{}", react_r.text());

        request
            .post("/api/v1/me/deactivate")
            .with_session(&spk1_token_re)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await
            .assert_status_ok();
        let deact_r = request.get(&format!("/api/v1/speakers/{}", spk1.pid)).await;
        assert_eq!(deact_r.status_code(), 404, "{}", deact_r.text());
        assert_eq!(json_body(&deact_r.text())["error"], "not_found");

        cleanup_user_avatars(&ctx, spk1.id).await;
        cleanup_submission_objects(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api105_portfolio_bio_falls_back_to_newest_qualifying_talk_when_default_bio_empty() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f18-p105-fb-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk = create_user(&ctx, "f18-p105-fb-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, &spk.email, TEST_PASSWORD).await;

        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let now = Utc::now();

        let ev_old_comp = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Older Completed Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(1)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(2)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_old_comp_row = row(&ctx, &ev_old_comp).await;

        let ev_mid_pub = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Mid Qualifying Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(3)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(4)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;

        let ev_new_blank = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Newer Blank Bio Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(5)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(6)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;

        let ev_new_canc = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Newer Cancelled Conf'"),
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(7)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(8)))),
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_new_canc_row = row(&ctx, &ev_new_canc).await;

        async fn submit_with_bio(
            request: &TestServer,
            admin_token: &TestSession,
            ev_pid: &str,
            spk_token: &TestSession,
            title: &str,
            bio: &str,
        ) {
            let res = request
                .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
                .with_session(spk_token)
                .json(&json!({
                    "topic_title": title,
                    "speaker_bio": bio
                }))
                .await;
            assert_eq!(res.status_code(), 201, "{}", res.text());
            let sub_pid = json_body(&res.text())["id"].as_str().unwrap().to_string();
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sub_pid}/approve"))
                .with_session(admin_token)
                .json(&json!({}))
                .await
                .assert_status_ok();
        }

        submit_with_bio(
            &request,
            &admin_token,
            &ev_old_comp,
            &spk_token,
            "Old Talk",
            "Older completed bio",
        )
        .await;
        submit_with_bio(
            &request,
            &admin_token,
            &ev_mid_pub,
            &spk_token,
            "Mid Talk",
            "  Newest qualifying bio  ",
        )
        .await;
        submit_with_bio(
            &request,
            &admin_token,
            &ev_new_blank,
            &spk_token,
            "Blank Talk",
            "   ",
        )
        .await;
        submit_with_bio(
            &request,
            &admin_token,
            &ev_new_canc,
            &spk_token,
            "Cancelled Talk",
            "Cancelled newer bio",
        )
        .await;

        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() - interval '9 days', starts_at = now() - interval '10 days', ends_at = now() - interval '9 days' WHERE id = $1",
            vec![ev_old_comp_row.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Cancelled for fallback test' WHERE id = $1",
            vec![ev_new_canc_row.id.into()],
        )
        .await;

        let res = request.get(&format!("/api/v1/speakers/{}", spk.pid)).await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let body = json_body(&res.text());
        assert_eq!(body["speaker"]["bio"], "Newest qualifying bio");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api106_public_speaker_avatar_cache_headers_and_anti_enumeration() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "f18-p106-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk = create_user(&ctx, "f18-p106-spk@example.test", TEST_PASSWORD, true).await;
        let spk_token = login(&request, &spk.email, TEST_PASSWORD).await;

        let non_spk = create_user(&ctx, "f18-p106-nonspk@example.test", TEST_PASSWORD, true).await;
        let non_spk_token = login(&request, &non_spk.email, TEST_PASSWORD).await;

        let draft_spk = create_user(&ctx, "f18-p106-drf@example.test", TEST_PASSWORD, true).await;
        let draft_spk_token = login(&request, &draft_spk.email, TEST_PASSWORD).await;

        // Upload avatar 1 then replace with avatar 2 -> avatar 1 is retired, avatar 2 is active.
        let av1_me = upload_speaker_avatar(&request, &spk_token, "\"avatar-0\"", 1).await;
        let av1_pid = av1_me["avatar"]["id"].as_str().unwrap().to_string();
        let ver1 = av1_me["avatar_version"].as_str().unwrap().to_string();
        let av2_me =
            upload_speaker_avatar(&request, &spk_token, &format!("\"avatar-{ver1}\""), 2).await;
        let av2_pid = av2_me["avatar"]["id"].as_str().unwrap().to_string();

        let non_spk_av_pid = upload_speaker_avatar(&request, &non_spk_token, "\"avatar-0\"", 3)
            .await["avatar"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let draft_av_pid = upload_speaker_avatar(&request, &draft_spk_token, "\"avatar-0\"", 4)
            .await["avatar"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let ev_canc = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let ev_canc_row = row(&ctx, &ev_canc).await;
        let sub_res = request
            .post(&format!("/api/v1/events/{ev_canc}/speaker-submissions"))
            .with_session(&spk_token)
            .json(&json!({ "topic_title": "Avatar Cache Talk" }))
            .await;
        assert_eq!(sub_res.status_code(), 201);
        let sub_pid = json_body(&sub_res.text())["id"].as_str().unwrap().to_string();
        request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_pid}/approve"))
            .with_session(&admin_token)
            .json(&json!({}))
            .await
            .assert_status_ok();
        // Cancel event: API-111 still serves active avatar for approved talks on non-draft (cancelled) events!
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Cancelled for avatar test' WHERE id = $1",
            vec![ev_canc_row.id.into()],
        )
        .await;

        // Draft-only approved speaker:
        let ev_draft = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let ev_draft_row = row(&ctx, &ev_draft).await;
        let drf_sub_pid = request
            .post(&format!("/api/v1/events/{ev_draft}/speaker-submissions"))
            .with_session(&draft_spk_token)
            .json(&json!({ "topic_title": "Draft Avatar Talk" }))
            .await
            .json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{drf_sub_pid}/approve"
            ))
            .with_session(&admin_token)
            .json(&json!({}))
            .await
            .assert_status_ok();
        execute(
            &ctx,
            "UPDATE events SET status = 'draft', published_at = NULL WHERE id = $1",
            vec![ev_draft_row.id.into()],
        )
        .await;

        // 1. Valid active speaker + active avatar -> 200 OK with public immutable cache & clean WebP bytes.
        let ok_res = request
            .get(&format!("/api/v1/speakers/{}/avatar/{}", spk.pid, av2_pid))
            .await;
        assert_eq!(ok_res.status_code(), 200, "{}", ok_res.text());
        assert_eq!(
            header_str(&ok_res, CONTENT_TYPE).as_deref(),
            Some("image/webp")
        );
        assert_eq!(
            header_str(&ok_res, X_CONTENT_TYPE_OPTIONS).as_deref(),
            Some("nosniff")
        );
        assert_eq!(
            header_str(&ok_res, CONTENT_DISPOSITION).as_deref(),
            Some("inline; filename=\"speaker-avatar.webp\"")
        );
        assert_eq!(
            header_str(&ok_res, CACHE_CONTROL).as_deref(),
            Some("public, max-age=86400, immutable")
        );
        assert_webp_clean(ok_res.as_bytes());

        // 2. Anti-enumeration 404 cases ALWAYS carry `Cache-Control: no-store`:
        for (label, path) in [
            ("malformed_speaker", format!("/api/v1/speakers/not-a-uuid/avatar/{av2_pid}")),
            ("malformed_avatar", format!("/api/v1/speakers/{}/avatar/not-a-uuid", spk.pid)),
            ("unknown_speaker", format!("/api/v1/speakers/{}/avatar/{av2_pid}", Uuid::new_v4())),
            ("unknown_avatar", format!("/api/v1/speakers/{}/avatar/{}", spk.pid, Uuid::new_v4())),
            ("retired_avatar", format!("/api/v1/speakers/{}/avatar/{av1_pid}", spk.pid)),
            ("cross_user_avatar", format!("/api/v1/speakers/{}/avatar/{non_spk_av_pid}", spk.pid)),
            ("non_speaker_user", format!("/api/v1/speakers/{}/avatar/{non_spk_av_pid}", non_spk.pid)),
            ("draft_only_speaker", format!("/api/v1/speakers/{}/avatar/{draft_av_pid}", draft_spk.pid)),
        ] {
            let r = request.get(&path).await;
            assert_eq!(r.status_code(), 404, "{label}: {}", r.text());
            assert_eq!(json_body(&r.text())["error"], "not_found", "{label}");
            assert_eq!(
                header_str(&r, CACHE_CONTROL).as_deref(),
                Some("no-store"),
                "{label} must never cache errors"
            );
        }

        // 3. Suspend speaker -> 404 + no-store.
        request
            .post(&format!("/api/v1/admin/users/{}/suspend", spk.pid))
            .with_session(&admin_token)
            .json(&json!({ "reason": "suspend avatar check" }))
            .await
            .assert_status_ok();
        let susp_av = request
            .get(&format!("/api/v1/speakers/{}/avatar/{}", spk.pid, av2_pid))
            .await;
        assert_eq!(susp_av.status_code(), 404);
        assert_eq!(
            header_str(&susp_av, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );

        cleanup_user_avatars(&ctx, spk.id).await;
        cleanup_user_avatars(&ctx, non_spk.id).await;
        cleanup_user_avatars(&ctx, draft_spk.id).await;
    })
    .await;
}
