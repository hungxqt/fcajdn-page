//! Live local MinIO object-storage integration tests (Task 4, design 4.5 & 8.8).
//!
//! Connects to the real MinIO service at `http://127.0.0.1:9000` (bucket `event-platform-test`,
//! credentials `minioadmin` / `minioadmin`) and exercises the full presentation-file lifecycle:
//! upload init -> HTTP PUT to MinIO -> completion verification -> presigned GET download ->
//! replace/supersede -> delete -> BOLA/authz -> error paths -> scheduled cleanup & probe.

use std::{env, net::TcpListener, path::Path, sync::Arc};

use axum::http::header::{CACHE_CONTROL, RETRY_AFTER};
use chrono::{DateTime, NaiveDateTime, Utc};
use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::_entities::{
        events,
        speaker_submission_files::{
            self, Column as SubmissionFileColumn, Entity as SubmissionFileEntity,
        },
        speaker_submissions, users,
    },
    services::{
        speaker_submissions as speaker_submission_service,
        submission_files::{
            self, classify_storage_error, CleanupSummary, InitUploadInput, ProbeOutcome,
            StorageFailureKind,
        },
    },
    settings::{AppSettings, SubmissionFilesSettings},
};
use hmac::{Hmac, Mac};
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*, TestServer};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement, TransactionTrait,
};
use serde_json::{json, Value};
use serial_test::serial;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Barrier,
};
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, log_capture, login, TEST_PASSWORD,
};

const MINIO_ENDPOINT: &str = "http://127.0.0.1:9000";
const MINIO_BUCKET: &str = "event-platform-test";
const MINIO_REGION: &str = "us-east-1";
const MINIO_KEY: &str = "minioadmin";
const PDF_CONTENT_TYPE: &str = "application/pdf";
const PPTX_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const PROBE_SENTINEL_KEY: &str = "submission-files/_probe/sentinel";

struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    fn set(pairs: &[(&'static str, Option<&str>)]) -> Self {
        let mut saved = Vec::with_capacity(pairs.len());
        for &(key, val) in pairs {
            saved.push((key, env::var(key).ok()));
            match val {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
        Self(saved)
    }

    fn minio_test() -> Self {
        Self::set(&[
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some(MINIO_KEY)),
            ("STORAGE_SECRET_ACCESS_KEY", Some(MINIO_KEY)),
        ])
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.0.drain(..).rev() {
            match prev {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
    }
}

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("expected JSON ({e}): {text}"))
}

fn valid_pdf_bytes() -> Vec<u8> {
    b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n".to_vec()
}

fn valid_pptx_bytes() -> Vec<u8> {
    let mut bytes = b"PK\x03\x04\x14\x00\x00\x00\x08\x00".to_vec();
    bytes.extend_from_slice(b"[Content_Types].xml ppt/presentation.xml");
    bytes
}

async fn create_submission(
    ctx: &AppContext,
    server: &TestServer,
    admin_id: i64,
    speaker_token: &str,
    title: &str,
) -> String {
    let event_pid = insert_event(ctx, admin_id, "published", &[]).await;
    let res = server
        .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
        .authorization_bearer(speaker_token)
        .json(&json!({ "topic_title": title }))
        .await;
    assert_eq!(
        res.status_code(),
        201,
        "create submission failed: {}",
        res.text()
    );
    json_body(&res.text())["id"]
        .as_str()
        .expect("submission id")
        .to_string()
}

async fn setup_actor_and_submission(
    ctx: &AppContext,
    server: &TestServer,
    suffix: &str,
) -> (users::Model, String, users::Model, String, String) {
    let speaker = create_user(
        ctx,
        &format!("spk-{suffix}@example.test"),
        TEST_PASSWORD,
        true,
    )
    .await;
    let admin = create_admin(ctx, &format!("adm-{suffix}@example.test")).await;
    let speaker_token = login(server, &speaker.email, TEST_PASSWORD).await;
    let admin_token = login(server, &admin.email, TEST_PASSWORD).await;
    let submission_pid = create_submission(
        ctx,
        server,
        admin.id,
        &speaker_token,
        &format!("Live MinIO Presentation {suffix}"),
    )
    .await;
    (speaker, speaker_token, admin, admin_token, submission_pid)
}

async fn init_upload_via_api(
    server: &TestServer,
    token: &str,
    submission_pid: &str,
    filename: &str,
    content_type: &str,
    size_bytes: usize,
) -> (u16, Value) {
    let res = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files"
        ))
        .authorization_bearer(token)
        .json(&json!({
            "filename": filename,
            "content_type": content_type,
            "size_bytes": i64::try_from(size_bytes).expect("size fits i64"),
        }))
        .await;
    (res.status_code().as_u16(), json_body(&res.text()))
}

fn response_header(
    res: &axum_test::TestResponse,
    name: axum::http::header::HeaderName,
) -> Option<String> {
    res.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(ToString::to_string))
}

async fn complete_upload_via_api(
    server: &TestServer,
    token: &str,
    submission_pid: &str,
    file_pid: &str,
) -> (u16, Value, Option<String>) {
    let res = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files/{file_pid}/complete"
        ))
        .authorization_bearer(token)
        .await;
    let retry_after = response_header(&res, RETRY_AFTER);
    (
        res.status_code().as_u16(),
        json_body(&res.text()),
        retry_after,
    )
}

async fn put_to_presigned_url(
    http: &reqwest::Client,
    upload: &Value,
    bytes: Vec<u8>,
    origin: Option<&str>,
    override_content_type: Option<&str>,
) -> reqwest::Response {
    let url = upload["url"].as_str().expect("upload.url");
    let mut req = http.put(url);
    if let Some(headers) = upload["headers"].as_object() {
        for (name, val) in headers {
            let value = val.as_str().expect("header string value");
            if override_content_type.is_some() && name.eq_ignore_ascii_case("content-type") {
                continue;
            }
            req = req.header(name.as_str(), value);
        }
    }
    if let Some(ct) = override_content_type {
        req = req.header("Content-Type", ct);
    }
    if let Some(orig) = origin {
        req = req.header("Origin", orig);
    }
    req.body(bytes).send().await.expect("HTTP PUT to MinIO")
}

async fn find_file_row(ctx: &AppContext, file_pid: &str) -> speaker_submission_files::Model {
    let pid = Uuid::parse_str(file_pid).expect("valid file uuid");
    SubmissionFileEntity::find()
        .filter(SubmissionFileColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await
        .expect("query speaker_submission_files")
        .expect("file row exists")
}

async fn best_effort_delete_objects(ctx: &AppContext, keys: &[&str]) {
    for key in keys {
        let _ = ctx.storage.delete(Path::new(key)).await;
    }
}

fn assert_url_targets_minio_key(url: &str, key: &str) {
    let expected_prefix = format!("{MINIO_ENDPOINT}/{MINIO_BUCKET}/{key}");
    assert!(
        url.starts_with(&expected_prefix),
        "expected presigned URL to start with {expected_prefix}, got {url}"
    );
    assert!(
        url.contains("X-Amz-Signature="),
        "expected SigV4 signature query param in {url}"
    );
}

#[tokio::test]
#[serial]
async fn minio_live_full_lifecycle_pdf_and_pptx_end_to_end() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "lifecycle").await;

        let pdf_bytes = valid_pdf_bytes();
        let pptx_bytes = valid_pptx_bytes();

        // 1. Init PDF upload & verify presigned PUT URL points at real local MinIO
        let (status, init_pdf) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "talk-slides.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(status, 201, "init pdf upload: {init_pdf}");
        let pdf_pid = init_pdf["file"]["id"].as_str().expect("pdf file id");
        let pdf_key = format!("submission-files/{pdf_pid}");
        assert_eq!(init_pdf["file"]["status"], "pending");
        assert_eq!(init_pdf["file"]["file_kind"], "pdf");
        assert_eq!(init_pdf["upload"]["method"], "PUT");
        assert_eq!(
            init_pdf["upload"]["headers"]["Content-Type"],
            PDF_CONTENT_TYPE
        );
        assert_url_targets_minio_key(init_pdf["upload"]["url"].as_str().unwrap(), &pdf_key);

        // 2. Actual HTTP PUT directly to MinIO using upload.url + upload.headers + Origin
        let put_pdf = put_to_presigned_url(
            &http,
            &init_pdf["upload"],
            pdf_bytes.clone(),
            Some("http://localhost:5150"),
            None,
        )
        .await;
        assert_eq!(
            put_pdf.status().as_u16(),
            200,
            "MinIO PUT failed: {}",
            put_pdf.text().await.unwrap_or_default()
        );

        // 3. Complete upload against live MinIO (stat + download_stream magic bytes + DB promotion)
        let (complete_status, completed_pdf, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, pdf_pid).await;
        assert_eq!(complete_status, 200, "complete pdf: {completed_pdf}");
        assert_eq!(completed_pdf["status"], "active");
        assert_eq!(
            completed_pdf["size_bytes"],
            i64::try_from(pdf_bytes.len()).unwrap()
        );
        assert!(completed_pdf["completed_at"].is_string());

        let pdf_row = find_file_row(&ctx, pdf_pid).await;
        assert_eq!(pdf_row.status, "active");
        assert_eq!(pdf_row.object_key, pdf_key);
        assert_eq!(pdf_row.size_bytes, i64::try_from(pdf_bytes.len()).ok());
        assert!(pdf_row.completed_at.is_some());

        let minio_meta = ctx
            .storage
            .stat(Path::new(&pdf_key))
            .await
            .expect("MinIO stat after upload");
        assert_eq!(
            minio_meta.content_length,
            Some(u64::try_from(pdf_bytes.len()).unwrap())
        );

        // 4. Presigned GET download-url & real HTTP GET byte verification
        let dl_res = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{pdf_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(dl_res.status_code(), 200, "download-url: {}", dl_res.text());
        assert_eq!(
            response_header(&dl_res, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        let dl_json = json_body(&dl_res.text());
        let dl_url = dl_json["download_url"].as_str().expect("download_url");
        assert_eq!(dl_json["url"], dl_url);
        assert_url_targets_minio_key(dl_url, &pdf_key);

        let get_pdf = http
            .get(dl_url)
            .header("Origin", "http://localhost:5173")
            .send()
            .await
            .expect("HTTP GET PDF from MinIO");
        assert_eq!(get_pdf.status().as_u16(), 200);
        assert_eq!(
            get_pdf
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:5173")
        );
        let downloaded_pdf = get_pdf.bytes().await.expect("PDF body bytes");
        assert_eq!(downloaded_pdf.as_ref(), pdf_bytes.as_slice());

        // 5. Upload & complete PPTX replacement -> supersedes previous active PDF
        let (pptx_init_status, init_pptx) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "talk-deck.pptx",
            PPTX_CONTENT_TYPE,
            pptx_bytes.len(),
        )
        .await;
        assert_eq!(pptx_init_status, 201, "init pptx upload: {init_pptx}");
        let pptx_pid = init_pptx["file"]["id"].as_str().expect("pptx file id");
        let pptx_key = format!("submission-files/{pptx_pid}");
        assert_eq!(init_pptx["file"]["file_kind"], "pptx");
        assert_url_targets_minio_key(init_pptx["upload"]["url"].as_str().unwrap(), &pptx_key);

        let put_pptx = put_to_presigned_url(
            &http,
            &init_pptx["upload"],
            pptx_bytes.clone(),
            Some("http://localhost:5150"),
            None,
        )
        .await;
        assert_eq!(put_pptx.status().as_u16(), 200);

        let (pptx_complete_status, completed_pptx, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, pptx_pid).await;
        assert_eq!(pptx_complete_status, 200, "complete pptx: {completed_pptx}");
        assert_eq!(completed_pptx["status"], "active");
        assert_eq!(completed_pptx["file_kind"], "pptx");

        let superseded_pdf = find_file_row(&ctx, pdf_pid).await;
        assert_eq!(superseded_pdf.status, "superseded");
        assert!(superseded_pdf.ended_at.is_some());

        // Verify PPTX download from MinIO matches uploaded bytes
        let pptx_dl_res = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{pptx_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(pptx_dl_res.status_code(), 200);
        let pptx_dl_url = json_body(&pptx_dl_res.text())["download_url"]
            .as_str()
            .expect("pptx download_url")
            .to_string();
        let get_pptx = http
            .get(&pptx_dl_url)
            .send()
            .await
            .expect("HTTP GET PPTX from MinIO");
        assert_eq!(get_pptx.status().as_u16(), 200);
        assert_eq!(
            get_pptx.bytes().await.expect("PPTX body").as_ref(),
            pptx_bytes.as_slice()
        );

        // 6. Author deletes active PPTX -> status becomes 'deleted', download URL returns 404
        let del_res = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{pptx_pid}"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(
            del_res.status_code(),
            204,
            "delete file: {}",
            del_res.text()
        );

        let deleted_pptx = find_file_row(&ctx, pptx_pid).await;
        assert_eq!(deleted_pptx.status, "deleted");
        assert!(deleted_pptx.ended_at.is_some());

        let after_del_dl = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{pptx_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(after_del_dl.status_code(), 404);

        best_effort_delete_objects(&ctx, &[&pdf_key, &pptx_key]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_cors_preflight_and_signed_content_type_enforcement() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "cors").await;

        let pdf_bytes = valid_pdf_bytes();
        let (status, init) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "cors-check.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(status, 201, "init failed: {init}");
        let file_pid = init["file"]["id"].as_str().expect("file id");
        let object_key = format!("submission-files/{file_pid}");
        let presigned_put_url = init["upload"]["url"].as_str().expect("upload.url");

        // Preflight OPTIONS for PUT & GET with both frontend dev/server origins
        for (origin, method, req_headers) in [
            ("http://localhost:5150", "PUT", Some("content-type")),
            ("http://localhost:5173", "PUT", Some("content-type")),
            ("http://localhost:5150", "GET", None),
            ("http://localhost:5173", "GET", None),
        ] {
            let mut preflight = http
                .request(reqwest::Method::OPTIONS, presigned_put_url)
                .header("Origin", origin)
                .header("Access-Control-Request-Method", method);
            if let Some(hdr) = req_headers {
                preflight = preflight.header("Access-Control-Request-Headers", hdr);
            }
            let resp = preflight.send().await.expect("MinIO OPTIONS preflight");
            assert_eq!(
                resp.status().as_u16(),
                204,
                "preflight failed for {origin} {method}"
            );
            assert_eq!(
                resp.headers()
                    .get("access-control-allow-origin")
                    .and_then(|v| v.to_str().ok()),
                Some(origin),
                "missing Allow-Origin for {origin}"
            );
            let allowed_methods = resp
                .headers()
                .get("access-control-allow-methods")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                allowed_methods.contains(method),
                "expected {method} in Access-Control-Allow-Methods, got {allowed_methods}"
            );
        }

        // SigV4 signed Content-Type check: mismatched Content-Type must be rejected by MinIO (403)
        let wrong_ct = put_to_presigned_url(
            &http,
            &init["upload"],
            pdf_bytes.clone(),
            Some("http://localhost:5150"),
            Some("text/plain"),
        )
        .await;
        assert_eq!(
            wrong_ct.status().as_u16(),
            403,
            "expected MinIO to reject mismatched signed Content-Type"
        );

        // Actual PUT with exact signed headers + Origin succeeds and echoes CORS Allow-Origin
        let ok_put = put_to_presigned_url(
            &http,
            &init["upload"],
            pdf_bytes.clone(),
            Some("http://localhost:5173"),
            None,
        )
        .await;
        assert_eq!(ok_put.status().as_u16(), 200);
        assert_eq!(
            ok_put
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("http://localhost:5173")
        );

        let (complete_status, _, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, file_pid).await;
        assert_eq!(complete_status, 200);

        best_effort_delete_objects(&ctx, &[&object_key]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_authorization_bola_and_admin_download_access() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (_speaker, speaker_token, _admin, admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "authz").await;
        let intruder = create_user(&ctx, "intruder-authz@example.test", TEST_PASSWORD, true).await;
        let intruder_token = login(&request, &intruder.email, TEST_PASSWORD).await;

        let pdf_bytes = valid_pdf_bytes();
        let (status, init) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "authz-slides.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(status, 201);
        let file_pid = init["file"]["id"].as_str().expect("file id");
        let object_key = format!("submission-files/{file_pid}");

        let put_resp =
            put_to_presigned_url(&http, &init["upload"], pdf_bytes.clone(), None, None).await;
        assert_eq!(put_resp.status().as_u16(), 200);
        let (complete_status, _, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, file_pid).await;
        assert_eq!(complete_status, 200);

        // BOLA: unrelated user cannot init, complete, download-url, or delete (404 not_found)
        let (other_init, _) = init_upload_via_api(
            &request,
            &intruder_token,
            &sub_pid,
            "hijack.pdf",
            PDF_CONTENT_TYPE,
            100,
        )
        .await;
        assert_eq!(other_init, 404);

        let (other_complete, _, _) =
            complete_upload_via_api(&request, &intruder_token, &sub_pid, file_pid).await;
        assert_eq!(other_complete, 404);

        let other_dl = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{file_pid}/download-url"
            ))
            .authorization_bearer(&intruder_token)
            .await;
        assert_eq!(other_dl.status_code(), 404);

        let other_del = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{file_pid}"
            ))
            .authorization_bearer(&intruder_token)
            .await;
        assert_eq!(other_del.status_code(), 404);

        // Admin cannot mutate/manage via speaker `/me/*` routes (404)
        let (admin_me_init, _) = init_upload_via_api(
            &request,
            &admin_token,
            &sub_pid,
            "admin-hijack.pdf",
            PDF_CONTENT_TYPE,
            100,
        )
        .await;
        assert_eq!(admin_me_init, 404);

        let (admin_me_complete, _, _) =
            complete_upload_via_api(&request, &admin_token, &sub_pid, file_pid).await;
        assert_eq!(admin_me_complete, 404);

        let admin_me_del = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{file_pid}"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(admin_me_del.status_code(), 404);

        // Admin CAN download active file via admin endpoint (both while pending review and approved)
        let approve_res = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            approve_res.status_code(),
            200,
            "admin approve failed: {}",
            approve_res.text()
        );

        let admin_dl = request
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/files/{file_pid}/download-url"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(
            admin_dl.status_code(),
            200,
            "admin download: {}",
            admin_dl.text()
        );
        assert_eq!(
            response_header(&admin_dl, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        let admin_url = json_body(&admin_dl.text())["download_url"]
            .as_str()
            .expect("admin download_url")
            .to_string();
        assert_url_targets_minio_key(&admin_url, &object_key);

        let fetched = http.get(&admin_url).send().await.expect("admin GET MinIO");
        assert_eq!(fetched.status().as_u16(), 200);
        assert_eq!(
            fetched.bytes().await.expect("bytes").as_ref(),
            pdf_bytes.as_slice()
        );

        // Non-admin user gets 403 on admin download route
        let non_admin_route = request
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/files/{file_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(non_admin_route.status_code(), 403);

        best_effort_delete_objects(&ctx, &[&object_key]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_missing_magic_and_size_mismatch_rejections() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (_speaker, speaker_token, admin, _admin_token, _sub0) =
            setup_actor_and_submission(&ctx, &request, "reject").await;

        // Case A: Missing object on MinIO (client never PUTs) -> 400 validation_failed (file_missing)
        let sub_missing =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Missing Obj").await;
        let (s1, init_missing) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_missing,
            "missing.pdf",
            PDF_CONTENT_TYPE,
            128,
        )
        .await;
        assert_eq!(s1, 201);
        let missing_pid = init_missing["file"]["id"].as_str().expect("missing pid");

        let (c_missing, body_missing, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_missing, missing_pid).await;
        assert_eq!(c_missing, 400, "missing complete: {body_missing}");
        assert_eq!(body_missing["error"], "validation_failed");
        assert_eq!(body_missing["errors"]["file"][0]["code"], "file_missing");

        let missing_row = find_file_row(&ctx, missing_pid).await;
        assert_eq!(missing_row.status, "rejected");
        assert_eq!(
            missing_row.rejection_reason.as_deref(),
            Some("file_missing")
        );
        assert!(missing_row.ended_at.is_some());

        // Case B: Magic-byte mismatch (plain text disguised as .pdf) -> 400 file_signature_mismatch
        let sub_magic =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Bad Magic").await;
        let fake_pdf_bytes = b"PLAIN TEXT NOT ACTUALLY A PDF FILE!".to_vec();
        let (s2, init_magic) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_magic,
            "disguised.pdf",
            PDF_CONTENT_TYPE,
            fake_pdf_bytes.len(),
        )
        .await;
        assert_eq!(s2, 201);
        let magic_pid = init_magic["file"]["id"].as_str().expect("magic pid");
        let magic_key = format!("submission-files/{magic_pid}");

        let put_fake = put_to_presigned_url(
            &http,
            &init_magic["upload"],
            fake_pdf_bytes.clone(),
            None,
            None,
        )
        .await;
        assert_eq!(put_fake.status().as_u16(), 200);

        let (c_magic, body_magic, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_magic, magic_pid).await;
        assert_eq!(c_magic, 400, "magic complete: {body_magic}");
        assert_eq!(body_magic["error"], "validation_failed");
        assert_eq!(
            body_magic["errors"]["file"][0]["code"],
            "file_signature_mismatch"
        );

        let magic_row = find_file_row(&ctx, magic_pid).await;
        assert_eq!(magic_row.status, "rejected");
        assert_eq!(
            magic_row.rejection_reason.as_deref(),
            Some("file_signature_mismatch")
        );
        assert_eq!(
            magic_row.size_bytes,
            i64::try_from(fake_pdf_bytes.len()).ok()
        );
        assert!(magic_row.ended_at.is_some());

        // Case C: Size mismatch (PUT wrong byte length) -> 400 file_size_mismatch + 409 on retry
        let sub_size =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Wrong Size").await;
        let actual_pdf = valid_pdf_bytes();
        let declared_wrong_len = actual_pdf.len() + 250;
        let (s3, init_size) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_size,
            "mismatch.pdf",
            PDF_CONTENT_TYPE,
            declared_wrong_len,
        )
        .await;
        assert_eq!(s3, 201);
        let size_pid = init_size["file"]["id"].as_str().expect("size pid");
        let size_key = format!("submission-files/{size_pid}");

        let put_wrong_size =
            put_to_presigned_url(&http, &init_size["upload"], actual_pdf.clone(), None, None).await;
        assert_eq!(put_wrong_size.status().as_u16(), 200);

        let (c_size, body_size, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_size, size_pid).await;
        assert_eq!(c_size, 400, "size complete: {body_size}");
        assert_eq!(body_size["error"], "validation_failed");
        assert_eq!(body_size["errors"]["file"][0]["code"], "file_size_mismatch");

        let size_row = find_file_row(&ctx, size_pid).await;
        assert_eq!(size_row.status, "rejected");
        assert_eq!(
            size_row.rejection_reason.as_deref(),
            Some("file_size_mismatch")
        );
        assert_eq!(size_row.size_bytes, i64::try_from(actual_pdf.len()).ok());
        assert!(size_row.ended_at.is_some());

        // Re-completing a rejected upload returns 409 upload_not_pending
        let (retry_status, retry_body, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_size, size_pid).await;
        assert_eq!(retry_status, 409, "retry rejected: {retry_body}");
        assert_eq!(retry_body["error"], "upload_not_pending");

        best_effort_delete_objects(&ctx, &[&magic_key, &size_key]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_invalid_credentials_permission_denied_and_probe() {
    let _env = EnvGuard::set(&[
        ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
        ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
        ("STORAGE_REGION", Some(MINIO_REGION)),
        ("STORAGE_ACCESS_KEY_ID", Some("invalid-access-key")),
        ("STORAGE_SECRET_ACCESS_KEY", Some("invalid-secret-key")),
    ]);

    request::<App, _, _>(|request, ctx| async move {
        let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "badcreds").await;

        // `init_upload` only signs locally and persists the pending row
        let (s, init) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "creds.pdf",
            PDF_CONTENT_TYPE,
            64,
        )
        .await;
        assert_eq!(s, 201, "init with local signer: {init}");
        let file_pid = init["file"]["id"].as_str().expect("file id");
        let object_key = format!("submission-files/{file_pid}");

        // Direct stat error classification against MinIO with invalid credentials -> PermissionDenied
        let err = ctx
            .storage
            .stat(Path::new(&object_key))
            .await
            .expect_err("MinIO must reject invalid credentials");
        assert_eq!(
            classify_storage_error(&err),
            StorageFailureKind::PermissionDenied,
            "unexpected classification for MinIO error: {err}"
        );

        // `complete_upload` surfaces 503 service_unavailable with Retry-After: 5 and leaves row pending
        log_capture::start();
        let (c_status, c_body, retry_after) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, file_pid).await;
        let probe = submission_files::probe_storage(&ctx).await;
        let logs = log_capture::stop();

        assert_eq!(c_status, 503, "complete body: {c_body}");
        assert_eq!(c_body["error"], "service_unavailable");
        assert_eq!(retry_after.as_deref(), Some("5"));
        assert_eq!(probe, ProbeOutcome::Failed("read_write"));
        assert!(
            logs.contains("storage_permission_denied"),
            "expected storage_permission_denied log: {logs}"
        );
        assert!(
            logs.contains("storage_probe_failed"),
            "expected storage_probe_failed log: {logs}"
        );

        let row = find_file_row(&ctx, file_pid).await;
        assert_eq!(row.status, "pending");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_unavailable_endpoint_and_signing_failure() {
    // Part 1: Unavailable storage endpoint -> 503 Retry-After: 1 and ProbeOutcome::Unavailable
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let dead_port = listener.local_addr().expect("local addr").port();
    drop(listener);
    let dead_endpoint = format!("http://127.0.0.1:{dead_port}");

    {
        let _env = EnvGuard::set(&[
            ("STORAGE_ENDPOINT", Some(&dead_endpoint)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some(MINIO_KEY)),
            ("STORAGE_SECRET_ACCESS_KEY", Some(MINIO_KEY)),
        ]);

        request::<App, _, _>(|request, ctx| async move {
            let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
                setup_actor_and_submission(&ctx, &request, "unavail").await;

            let (s, init) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_pid,
                "outage.pdf",
                PDF_CONTENT_TYPE,
                64,
            )
            .await;
            assert_eq!(s, 201);
            let file_pid = init["file"]["id"].as_str().expect("file id");

            log_capture::start();
            let (c_status, c_body, retry_after) =
                complete_upload_via_api(&request, &speaker_token, &sub_pid, file_pid).await;
            let probe = submission_files::probe_storage(&ctx).await;
            let logs = log_capture::stop();

            assert_eq!(c_status, 503, "outage complete: {c_body}");
            assert_eq!(c_body["error"], "service_unavailable");
            assert_eq!(retry_after.as_deref(), Some("1"));
            assert_eq!(probe, ProbeOutcome::Unavailable);
            assert!(
                logs.contains("storage_probe_unavailable"),
                "expected storage_probe_unavailable log: {logs}"
            );

            let row = find_file_row(&ctx, file_pid).await;
            assert_eq!(row.status, "pending");
        })
        .await;
    }

    // Part 2: Presign signing failure when credentials are missing (and EC2 IMDS disabled) -> 500
    {
        let _env = EnvGuard::set(&[
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some("")),
            ("STORAGE_SECRET_ACCESS_KEY", Some("")),
            ("AWS_ACCESS_KEY_ID", None),
            ("AWS_SECRET_ACCESS_KEY", None),
            ("AWS_SESSION_TOKEN", None),
            ("AWS_PROFILE", None),
            ("AWS_CONFIG_FILE", Some("nonexistent-aws-config")),
            ("AWS_SHARED_CREDENTIALS_FILE", Some("nonexistent-aws-creds")),
            ("AWS_EC2_METADATA_DISABLED", Some("true")),
        ]);

        request::<App, _, _>(|request, ctx| async move {
            let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
                setup_actor_and_submission(&ctx, &request, "signfail").await;

            let (status, body) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_pid,
                "nosign.pdf",
                PDF_CONTENT_TYPE,
                64,
            )
            .await;
            assert_eq!(status, 500, "expected 500 on signing failure: {body}");
            assert_eq!(body["error"], "internal_server_error");
        })
        .await;
    }
}

#[tokio::test]
#[serial]
async fn minio_cleanup_task_probes_expires_pending_and_purges_real_objects() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (_speaker, speaker_token, admin, admin_token, sub_main) =
            setup_actor_and_submission(&ctx, &request, "cleanup").await;

        let pdf_bytes = valid_pdf_bytes();
        let pptx_bytes = valid_pptx_bytes();

        // Remove prior probe sentinel so probe_storage exercises live write+read against MinIO
        best_effort_delete_objects(&ctx, &[PROBE_SENTINEL_KEY]).await;
        assert_eq!(
            submission_files::probe_storage(&ctx).await,
            ProbeOutcome::Ok
        );
        ctx.storage
            .stat(Path::new(PROBE_SENTINEL_KEY))
            .await
            .expect("probe sentinel created on live MinIO");

        // 1. Superseded file (`old.pdf`) followed by Active replacement (`active.pptx`)
        let (_, init_old) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_main,
            "old.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        let old_pid = init_old["file"]["id"].as_str().expect("old pid");
        let old_key = format!("submission-files/{old_pid}");
        assert_eq!(
            put_to_presigned_url(&http, &init_old["upload"], pdf_bytes.clone(), None, None)
                .await
                .status()
                .as_u16(),
            200
        );
        assert_eq!(
            complete_upload_via_api(&request, &speaker_token, &sub_main, old_pid)
                .await
                .0,
            200
        );

        let (_, init_active) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_main,
            "active.pptx",
            PPTX_CONTENT_TYPE,
            pptx_bytes.len(),
        )
        .await;
        let active_pid = init_active["file"]["id"].as_str().expect("active pid");
        let active_key = format!("submission-files/{active_pid}");
        assert_eq!(
            put_to_presigned_url(
                &http,
                &init_active["upload"],
                pptx_bytes.clone(),
                None,
                None
            )
            .await
            .status()
            .as_u16(),
            200
        );
        assert_eq!(
            complete_upload_via_api(&request, &speaker_token, &sub_main, active_pid)
                .await
                .0,
            200
        );

        // 2. Soft-deleted file on its own submission (`deleted.pdf`)
        let sub_deleted =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Deleted Sub").await;
        let (_, init_deleted) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_deleted,
            "deleted.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        let deleted_pid = init_deleted["file"]["id"].as_str().expect("deleted pid");
        let deleted_key = format!("submission-files/{deleted_pid}");
        assert_eq!(
            put_to_presigned_url(
                &http,
                &init_deleted["upload"],
                pdf_bytes.clone(),
                None,
                None
            )
            .await
            .status()
            .as_u16(),
            200
        );
        assert_eq!(
            complete_upload_via_api(&request, &speaker_token, &sub_deleted, deleted_pid)
                .await
                .0,
            200
        );
        let del_resp = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_deleted}/files/{deleted_pid}"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(del_resp.status_code(), 204);

        // 3. Rejected file (`bad.pdf`, magic-byte mismatch)
        let sub_rejected = create_submission(
            &ctx,
            &request,
            admin.id,
            &speaker_token,
            "Rejected File Sub",
        )
        .await;
        let fake_bytes = b"NOT A VALID PDF MAGIC HEADER!!".to_vec();
        let (_, init_rejected) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_rejected,
            "bad.pdf",
            PDF_CONTENT_TYPE,
            fake_bytes.len(),
        )
        .await;
        let rejected_pid = init_rejected["file"]["id"].as_str().expect("rejected pid");
        let rejected_key = format!("submission-files/{rejected_pid}");
        assert_eq!(
            put_to_presigned_url(&http, &init_rejected["upload"], fake_bytes, None, None)
                .await
                .status()
                .as_u16(),
            200
        );
        assert_eq!(
            complete_upload_via_api(&request, &speaker_token, &sub_rejected, rejected_pid)
                .await
                .0,
            400
        );

        // 4. Abandoned pending upload (`abandoned.pdf`, PUT to MinIO, never completed)
        let sub_abandoned =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Abandoned Sub").await;
        let (_, init_abandoned) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_abandoned,
            "abandoned.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        let abandoned_pid = init_abandoned["file"]["id"]
            .as_str()
            .expect("abandoned pid");
        let abandoned_key = format!("submission-files/{abandoned_pid}");
        assert_eq!(
            put_to_presigned_url(
                &http,
                &init_abandoned["upload"],
                pdf_bytes.clone(),
                None,
                None
            )
            .await
            .status()
            .as_u16(),
            200
        );

        // 5. Post-rejection retention expired active file (`retention.pdf`)
        let sub_retention =
            create_submission(&ctx, &request, admin.id, &speaker_token, "Retention Sub").await;
        let (_, init_retention) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_retention,
            "retention.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        let retention_pid = init_retention["file"]["id"]
            .as_str()
            .expect("retention pid");
        let retention_key = format!("submission-files/{retention_pid}");
        assert_eq!(
            put_to_presigned_url(
                &http,
                &init_retention["upload"],
                pdf_bytes.clone(),
                None,
                None
            )
            .await
            .status()
            .as_u16(),
            200
        );
        assert_eq!(
            complete_upload_via_api(&request, &speaker_token, &sub_retention, retention_pid)
                .await
                .0,
            200
        );
        let reject_sub_resp = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_retention}/reject"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Outside conference track" }))
            .await;
        assert_eq!(reject_sub_resp.status_code(), 200);

        // Backdate timestamps so retention/grace/url-expiry windows have elapsed
        for pid_str in [old_pid, deleted_pid, rejected_pid] {
            execute(
                &ctx,
                "UPDATE speaker_submission_files
                    SET upload_expires_at = now() - interval '2 hours',
                        ended_at = now() - interval '2 hours'
                  WHERE pid = $1::uuid",
                vec![pid_str.into()],
            )
            .await;
        }
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET upload_expires_at = now() - interval '2 hours'
              WHERE pid = $1::uuid",
            vec![abandoned_pid.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE speaker_submissions
                SET reviewed_at = now() - interval '31 days'
              WHERE pid = $1::uuid",
            vec![sub_retention.as_str().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET upload_expires_at = now() - interval '31 days'
              WHERE pid = $1::uuid",
            vec![retention_pid.into()],
        )
        .await;

        // Verify all 6 objects physically exist in MinIO before cleanup runs
        for key in [
            &active_key,
            &old_key,
            &deleted_key,
            &rejected_key,
            &abandoned_key,
            &retention_key,
        ] {
            ctx.storage
                .stat(Path::new(key))
                .await
                .unwrap_or_else(|e| panic!("expected {key} in MinIO before cleanup: {e}"));
        }

        // Run cleanup service directly and assert exact summary metrics
        let summary: CleanupSummary = submission_files::run_cleanup(&ctx)
            .await
            .expect("run_cleanup succeeds");
        assert_eq!(summary.probe, Some(ProbeOutcome::Ok));
        assert_eq!(summary.expired_pending, 1);
        assert_eq!(summary.soft_deleted_retention, 1);
        assert_eq!(summary.purged_objects, 5);
        assert_eq!(summary.failed_purge_objects, 0);

        // Verify PostgreSQL transitions + `object_deleted_at` population
        for (pid_str, expected_status) in [
            (old_pid, "superseded"),
            (deleted_pid, "deleted"),
            (rejected_pid, "rejected"),
            (abandoned_pid, "expired"),
            (retention_pid, "deleted"),
        ] {
            let row = find_file_row(&ctx, pid_str).await;
            assert_eq!(row.status, expected_status, "pid={pid_str}");
            assert!(
                row.object_deleted_at.is_some(),
                "expected object_deleted_at for pid={pid_str}"
            );
        }

        // Verify all 5 purged objects are physically gone from MinIO (`stat` -> `NotFound`)
        for key in [
            &old_key,
            &deleted_key,
            &rejected_key,
            &abandoned_key,
            &retention_key,
        ] {
            let err = ctx
                .storage
                .stat(Path::new(key))
                .await
                .expect_err("expected purged object to be absent from MinIO");
            assert_eq!(
                classify_storage_error(&err),
                StorageFailureKind::NotFound,
                "expected NotFound for purged {key}, got {err}"
            );
        }

        // Verify still-active file was untouched in both DB and MinIO
        let active_row = find_file_row(&ctx, active_pid).await;
        assert_eq!(active_row.status, "active");
        assert!(active_row.object_deleted_at.is_none());
        ctx.storage
            .stat(Path::new(&active_key))
            .await
            .expect("active object must remain in MinIO");

        // Also invoke the registered Loco `submission_file_cleanup` task end-to-end
        run_task::<App>(
            &ctx,
            Some(&"submission_file_cleanup".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("submission_file_cleanup task runs cleanly");

        best_effort_delete_objects(&ctx, &[&active_key, PROBE_SENTINEL_KEY]).await;
    })
    .await;
}

fn actor_for(user: &users::Model) -> Actor {
    let role = if user.role == "admin" {
        Role::Admin
    } else {
        Role::User
    };
    Actor {
        id: user.id,
        pid: user.pid,
        role,
        status: AccountStatus::Active,
    }
}

fn override_submission_files_settings(
    ctx: &AppContext,
    change: impl FnOnce(&mut SubmissionFilesSettings),
) {
    let mut settings = (*AppSettings::get(ctx).expect("load settings")).clone();
    change(&mut settings.submission_files);
    ctx.shared_store.insert(Arc::new(settings));
}

async fn create_submission_for_event(
    server: &TestServer,
    speaker_token: &str,
    event_pid: &str,
    title: &str,
) -> String {
    let res = server
        .post(&format!("/api/v1/events/{event_pid}/speaker-submissions"))
        .authorization_bearer(speaker_token)
        .json(&json!({ "topic_title": title }))
        .await;
    assert_eq!(res.status_code(), 201, "create submission: {}", res.text());
    json_body(&res.text())["id"]
        .as_str()
        .expect("submission id")
        .to_string()
}

async fn upload_valid_pdf_via_api(
    server: &TestServer,
    http: &reqwest::Client,
    token: &str,
    submission_pid: &str,
    filename: &str,
) -> (String, String, Value) {
    let pdf_bytes = valid_pdf_bytes();
    let (status, init) = init_upload_via_api(
        server,
        token,
        submission_pid,
        filename,
        PDF_CONTENT_TYPE,
        pdf_bytes.len(),
    )
    .await;
    assert_eq!(status, 201, "init {filename}: {init}");
    let file_pid = init["file"]["id"].as_str().expect("file id").to_string();
    let object_key = format!("submission-files/{file_pid}");
    let put_res = put_to_presigned_url(http, &init["upload"], pdf_bytes, None, None).await;
    assert!(
        put_res.status().is_success(),
        "MinIO PUT {filename} failed: {}",
        put_res.status()
    );
    let (c_status, c_body, _) =
        complete_upload_via_api(server, token, submission_pid, &file_pid).await;
    assert_eq!(c_status, 200, "complete {filename}: {c_body}");
    (file_pid, object_key, c_body)
}

fn parse_presign_query_param(url: &str, key: &str) -> String {
    let query = url.split_once('?').expect("presigned url query").1;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| panic!("missing query parameter {key} in {url}"))
}

fn parse_amz_date(raw: &str) -> DateTime<Utc> {
    NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%SZ")
        .unwrap_or_else(|e| panic!("invalid X-Amz-Date {raw}: {e}"))
        .and_utc()
}

fn split_http_target(url: &str) -> (String, String) {
    let rest = url
        .strip_prefix("http://")
        .unwrap_or_else(|| panic!("expected plain HTTP MinIO URL, got {url}"));
    let (host_port, path_and_query) = rest
        .split_once('/')
        .unwrap_or_else(|| panic!("missing URL path in {url}"));
    (host_port.to_string(), format!("/{path_and_query}"))
}

async fn send_slow_put_first_chunk(
    addr: &str,
    target: &str,
    content_type: &str,
    total_len: usize,
    first_chunk: &[u8],
) -> TcpStream {
    let mut stream = TcpStream::connect(addr)
        .await
        .unwrap_or_else(|e| panic!("connect {addr}: {e}"));
    let head = format!(
        "PUT {target} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: {content_type}\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(head.as_bytes())
        .await
        .expect("write slow PUT headers");
    stream
        .write_all(first_chunk)
        .await
        .expect("write slow PUT opening bytes");
    stream.flush().await.expect("flush slow PUT opening bytes");
    stream
}

async fn finish_slow_put(mut stream: TcpStream, rest: &[u8]) -> (u16, String) {
    stream
        .write_all(rest)
        .await
        .expect("write slow PUT remaining bytes");
    stream
        .flush()
        .await
        .expect("flush slow PUT remaining bytes");

    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stream.read_to_end(&mut raw),
    )
    .await
    .expect("timed out reading MinIO slow PUT response")
    .expect("read MinIO slow PUT response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("unparseable HTTP status from MinIO: {text:?}"));
    (status, text)
}

async fn count_user_event_file_inits_last_hour(
    ctx: &AppContext,
    user_id: i64,
    event_id: i64,
) -> i64 {
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT count(*)::bigint AS cnt
               FROM speaker_submission_files f
               JOIN speaker_submissions s ON s.id = f.submission_id
               JOIN event_participations p ON p.id = s.participation_id
              WHERE p.user_id = $1
                AND p.event_id = $2
                AND f.created_at >= now() - interval '1 hour'",
            [user_id.into(), event_id.into()],
        ))
        .await
        .expect("query user/event file init count")
        .expect("count row");
    row.try_get::<i64>("", "cnt").expect("cnt")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn minio_upload_quota_enforced_across_withdraw_resubmit_and_concurrency() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "quota-admin@example.test").await;
        let u1 = create_user(&ctx, "quota-u1@example.test", TEST_PASSWORD, true).await;
        let u3 = create_user(&ctx, "quota-u3@example.test", TEST_PASSWORD, true).await;
        let u4 = create_user(&ctx, "quota-u4@example.test", TEST_PASSWORD, true).await;
        let u5 = create_user(&ctx, "quota-u5@example.test", TEST_PASSWORD, true).await;
        let u6 = create_user(&ctx, "quota-u6@example.test", TEST_PASSWORD, true).await;

        let t1 = login(&request, &u1.email, TEST_PASSWORD).await;
        let t4 = login(&request, &u4.email, TEST_PASSWORD).await;
        let t5 = login(&request, &u5.email, TEST_PASSWORD).await;

        let e1_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let e2_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let e1_id = events::Entity::find()
            .filter(events::Column::Pid.eq(Uuid::parse_str(&e1_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("e1")
            .id;
        let e2_id = events::Entity::find()
            .filter(events::Column::Pid.eq(Uuid::parse_str(&e2_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("e2")
            .id;

        // TC-FILE-16 (1): 5 sequential inits succeed (even after deleting a pending row via API-28);
        // 6th call returns 409 upload_limit_reached with errors.limit = 5, errors.window_seconds = 3600.
        let s1 = create_submission_for_event(&request, &t1, &e1_pid, "S1 topic").await;
        let mut first_file_pid = String::new();
        for idx in 0..5 {
            let (status, body) = init_upload_via_api(
                &request,
                &t1,
                &s1,
                &format!("deck-{idx}.pdf"),
                PDF_CONTENT_TYPE,
                1024,
            )
            .await;
            assert_eq!(status, 201, "init #{idx} should succeed: {body}");
            if idx == 0 {
                first_file_pid = body["file"]["id"].as_str().unwrap().to_string();
            }
        }
        let del_res = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{s1}/files/{first_file_pid}"
            ))
            .authorization_bearer(&t1)
            .await;
        assert_eq!(del_res.status_code(), 204);

        let (sixth_status, sixth_body) =
            init_upload_via_api(&request, &t1, &s1, "deck-5.pdf", PDF_CONTENT_TYPE, 1024).await;
        assert_eq!(sixth_status, 409, "6th init must hit quota: {sixth_body}");
        assert_eq!(sixth_body["error"], "upload_limit_reached");
        assert_eq!(sixth_body["errors"]["limit"], 5);
        assert_eq!(sixth_body["errors"]["window_seconds"], 3600);
        assert_eq!(
            count_user_event_file_inits_last_hour(&ctx, u1.id, e1_id).await,
            5
        );

        // TC-FILE-16 (2): Quota is strictly (user, event) scoped (Q47), not global per user.
        let s2 = create_submission_for_event(&request, &t1, &e2_pid, "S2 topic").await;
        let (other_event_status, other_event_body) = init_upload_via_api(
            &request,
            &t1,
            &s2,
            "other-event.pdf",
            PDF_CONTENT_TYPE,
            1024,
        )
        .await;
        assert_eq!(
            other_event_status, 201,
            "different event must have its own quota: {other_event_body}"
        );
        assert_eq!(
            count_user_event_file_inits_last_hour(&ctx, u1.id, e2_id).await,
            1
        );

        // TC-FILE-16 (3): Sliding 1-hour window — aging the oldest row past 61 min frees one slot.
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET created_at = now() - interval '61 minutes'
              WHERE pid = $1",
            vec![Uuid::parse_str(&first_file_pid).unwrap().into()],
        )
        .await;
        let (reopened_status, reopened_body) = init_upload_via_api(
            &request,
            &t1,
            &s1,
            "after-window.pdf",
            PDF_CONTENT_TYPE,
            1024,
        )
        .await;
        assert_eq!(reopened_status, 201, "slot after 61m: {reopened_body}");
        assert_eq!(
            count_user_event_file_inits_last_hour(&ctx, u1.id, e1_id).await,
            5
        );

        // TC-FILE-16 (4): 10 concurrent init_upload calls behind a Barrier -> exact 5 Ok + 5 UploadLimitReached.
        let t3 = login(&request, &u3.email, TEST_PASSWORD).await;
        let s3 = create_submission_for_event(&request, &t3, &e1_pid, "S3 topic").await;
        let actor3 = actor_for(&u3);
        let barrier4 = Arc::new(Barrier::new(10));
        let mut handles4 = Vec::with_capacity(10);
        for idx in 0..10 {
            let ctx_c = ctx.clone();
            let actor_c = actor3.clone();
            let s3_c = s3.clone();
            let barrier_c = Arc::clone(&barrier4);
            handles4.push(tokio::spawn(async move {
                barrier_c.wait().await;
                submission_files::init_upload(
                    &ctx_c,
                    &actor_c,
                    &s3_c,
                    InitUploadInput {
                        filename: format!("race-{idx}.pdf"),
                        content_type: PDF_CONTENT_TYPE.to_string(),
                        size_bytes: 1024,
                    },
                )
                .await
            }));
        }
        let mut ok_count = 0usize;
        let mut limit_count = 0usize;
        for h in handles4 {
            match h.await.expect("join init task") {
                Ok(_) => ok_count += 1,
                Err(AppError::UploadLimitReached {
                    limit: 5,
                    window_seconds: 3600,
                }) => limit_count += 1,
                Err(other) => panic!("unexpected error in concurrent quota race: {other:?}"),
            }
        }
        assert_eq!(ok_count, 5, "exactly 5 concurrent inits should succeed");
        assert_eq!(
            limit_count, 5,
            "exactly 5 concurrent inits should hit quota"
        );
        assert_eq!(
            count_user_event_file_inits_last_hour(&ctx, u3.id, e1_id).await,
            5
        );

        // TC-FILE-16 (5): Withdrawing and re-submitting on the SAME (user, event) does NOT reset quota.
        let s4 = create_submission_for_event(&request, &t4, &e1_pid, "S4 topic").await;
        for idx in 0..5 {
            let (st, body) = init_upload_via_api(
                &request,
                &t4,
                &s4,
                &format!("u4-{idx}.pdf"),
                PDF_CONTENT_TYPE,
                512,
            )
            .await;
            assert_eq!(st, 201, "u4 init #{idx}: {body}");
        }
        let withdraw_res = request
            .post(&format!("/api/v1/me/speaker-submissions/{s4}/withdraw"))
            .authorization_bearer(&t4)
            .await;
        assert_eq!(withdraw_res.status_code(), 200, "withdraw s4");
        let s4_prime = create_submission_for_event(&request, &t4, &e1_pid, "S4-resubmit").await;
        let (resubmit_init_status, resubmit_init_body) = init_upload_via_api(
            &request,
            &t4,
            &s4_prime,
            "bypass-attempt.pdf",
            PDF_CONTENT_TYPE,
            512,
        )
        .await;
        assert_eq!(
            resubmit_init_status, 409,
            "withdraw+resubmit must stay blocked: {resubmit_init_body}"
        );
        assert_eq!(resubmit_init_body["error"], "upload_limit_reached");
        let s4_prime_sub =
            speaker_submissions::Model::find_by_pid(&ctx.db, Uuid::parse_str(&s4_prime).unwrap())
                .await
                .unwrap()
                .expect("s4_prime");
        let s4_prime_files = SubmissionFileEntity::find()
            .filter(SubmissionFileColumn::SubmissionId.eq(s4_prime_sub.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(
            s4_prime_files.is_empty(),
            "rejected resubmit init must not create any file rows"
        );

        // TC-FILE-16 (6): 3 prior inits on withdrawn submission + 4 concurrent inits on new submission
        // -> exact 2 Ok + 2 UploadLimitReached, total 5 rows for (u5, e1).
        let s5 = create_submission_for_event(&request, &t5, &e1_pid, "S5-old").await;
        for idx in 0..3 {
            let (st, body) = init_upload_via_api(
                &request,
                &t5,
                &s5,
                &format!("u5-{idx}.pdf"),
                PDF_CONTENT_TYPE,
                512,
            )
            .await;
            assert_eq!(st, 201, "u5 init #{idx}: {body}");
        }
        let w5 = request
            .post(&format!("/api/v1/me/speaker-submissions/{s5}/withdraw"))
            .authorization_bearer(&t5)
            .await;
        assert_eq!(w5.status_code(), 200);
        let s5_prime = create_submission_for_event(&request, &t5, &e1_pid, "S5-new").await;
        let actor5 = actor_for(&u5);
        let barrier6 = Arc::new(Barrier::new(4));
        let mut handles6 = Vec::with_capacity(4);
        for idx in 0..4 {
            let ctx_c = ctx.clone();
            let actor_c = actor5.clone();
            let s5_c = s5_prime.clone();
            let barrier_c = Arc::clone(&barrier6);
            handles6.push(tokio::spawn(async move {
                barrier_c.wait().await;
                submission_files::init_upload(
                    &ctx_c,
                    &actor_c,
                    &s5_c,
                    InitUploadInput {
                        filename: format!("s5-race-{idx}.pdf"),
                        content_type: PDF_CONTENT_TYPE.to_string(),
                        size_bytes: 512,
                    },
                )
                .await
            }));
        }
        let mut ok6 = 0usize;
        let mut limit6 = 0usize;
        for h in handles6 {
            match h.await.expect("join s5 task") {
                Ok(_) => ok6 += 1,
                Err(AppError::UploadLimitReached { .. }) => limit6 += 1,
                Err(other) => panic!("unexpected error in s5 concurrency test: {other:?}"),
            }
        }
        assert_eq!(ok6, 2, "u5 had 3 prior inits -> only 2 of 4 should succeed");
        assert_eq!(limit6, 2, "remaining 2 of 4 should hit UploadLimitReached");
        assert_eq!(
            count_user_event_file_inits_last_hour(&ctx, u5.id, e1_id).await,
            5
        );

        // V32 proof: competing init_upload for the same (user, event) honors Postgres lock_timeout = '3s'
        // and surfaces 503 ServiceUnavailable instead of hanging forever.
        let t6 = login(&request, &u6.email, TEST_PASSWORD).await;
        let s6 = create_submission_for_event(&request, &t6, &e1_pid, "S6-lock").await;
        let holder = ctx.db.begin().await.expect("begin quota lock holder tx");
        let lock_key = format!("submission_file_quota:{}:{e1_id}", u6.id);
        holder
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
                [lock_key.into()],
            ))
            .await
            .expect("acquire advisory xact lock in holder");
        let err = submission_files::init_upload(
            &ctx,
            &actor_for(&u6),
            &s6,
            InitUploadInput {
                filename: "blocked-by-advisory.pdf".to_string(),
                content_type: PDF_CONTENT_TYPE.to_string(),
                size_bytes: 512,
            },
        )
        .await
        .expect_err("held advisory lock must trigger 55P03 lock_timeout");
        assert!(
            matches!(err, AppError::ServiceUnavailable(_)),
            "expected 503 ServiceUnavailable on 3s lock_timeout, got {err:?}"
        );
        holder.rollback().await.expect("release holder lock");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_presign_remaining_ttl_and_cleanup_purge_grace_boundary() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        override_submission_files_settings(&ctx, |sf| {
            sf.upload_url_ttl_seconds = 60;
            sf.pending_upload_grace_seconds = 3600;
        });

        let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "ttl-grace").await;
        let http = reqwest::Client::new();

        // BL-03 / V37 / TC-FILE-23: presigned PUT X-Amz-Expires reflects remaining TTL <= upload_expires_at - now()
        let before = Utc::now();
        let (st, init) =
            init_upload_via_api(&request, &speaker_token, &sub_pid, "ttl.pdf", PDF_CONTENT_TYPE, 64)
                .await;
        assert_eq!(st, 201, "init ttl.pdf: {init}");
        let file_pid = init["file"]["id"].as_str().expect("file id").to_string();
        let row = find_file_row(&ctx, &file_pid).await;
        let url = init["upload"]["url"].as_str().expect("upload.url");
        let amz_expires: i64 = parse_presign_query_param(url, "X-Amz-Expires")
            .parse()
            .expect("numeric X-Amz-Expires");
        let amz_date = parse_amz_date(&parse_presign_query_param(url, "X-Amz-Date"));
        let max_budget = (row.upload_expires_at.to_utc().timestamp() - before.timestamp()).max(1);
        assert!(
            (1..=max_budget).contains(&amz_expires),
            "X-Amz-Expires ({amz_expires}) must be within 1..={max_budget}s"
        );
        assert!(
            amz_expires <= 60,
            "X-Amz-Expires ({amz_expires}) must never exceed configured 60s TTL"
        );
        assert!(
            amz_date + chrono::Duration::seconds(amz_expires) <= row.upload_expires_at.to_utc(),
            "presigned URL expiry ({} + {amz_expires}s) must never outlive DB upload_expires_at ({})",
            amz_date,
            row.upload_expires_at
        );

        // Clean up this pending row before testing purge boundaries on 4 ended objects in MinIO.
        execute(
            &ctx,
            "DELETE FROM speaker_submission_files WHERE id = $1",
            vec![row.id.into()],
        )
        .await;

        // BL-02 / V36 / TC-FILE-23: claim_purge_batch & run_cleanup obey greatest(ended_at, upload_expires_at + grace) <= now()
        let pdf_bytes = valid_pdf_bytes();
        let mut keys = Vec::new();
        let mut pids = Vec::new();
        for idx in 0..4 {
            let (s_init, init_resp) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_pid,
                &format!("purge-{idx}.pdf"),
                PDF_CONTENT_TYPE,
                pdf_bytes.len(),
            )
            .await;
            assert_eq!(s_init, 201);
            let f_pid = init_resp["file"]["id"].as_str().unwrap().to_string();
            let put = put_to_presigned_url(&http, &init_resp["upload"], pdf_bytes.clone(), None, None)
                .await;
            assert!(put.status().is_success());
            keys.push(format!("submission-files/{f_pid}"));
            pids.push(f_pid);
        }

        // Case 0: deleted early (ended_at in past) BUT upload_expires_at + grace (3600s) is STILL in future -> DO NOT PURGE
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET status = 'deleted',
                    ended_at = now() - interval '100 seconds',
                    upload_expires_at = now() - interval '1800 seconds'
              WHERE pid = $1",
            vec![Uuid::parse_str(&pids[0]).unwrap().into()],
        )
        .await;
        // Case 1: rejected early (ended_at in past) AND upload_expires_at in future -> DO NOT PURGE
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET status = 'rejected',
                    rejection_reason = 'file_size_mismatch',
                    ended_at = now() - interval '100 seconds',
                    upload_expires_at = now() + interval '300 seconds'
              WHERE pid = $1",
            vec![Uuid::parse_str(&pids[1]).unwrap().into()],
        )
        .await;
        // Case 2: expired past upload_expires_at + grace, BUT ended_at itself is in future -> DO NOT PURGE (greatest >= ended_at > now)
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET status = 'expired',
                    ended_at = now() + interval '300 seconds',
                    upload_expires_at = now() - interval '7200 seconds'
              WHERE pid = $1",
            vec![Uuid::parse_str(&pids[2]).unwrap().into()],
        )
        .await;
        // Case 3: superseded AND BOTH ended_at and upload_expires_at + 3600s <= now() -> PURGE NOW
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET status = 'superseded',
                    ended_at = now() - interval '10 seconds',
                    upload_expires_at = now() - interval '3700 seconds'
              WHERE pid = $1",
            vec![Uuid::parse_str(&pids[3]).unwrap().into()],
        )
        .await;

        let pass1 = submission_files::run_cleanup(&ctx).await.expect("cleanup pass 1");
        assert_eq!(pass1.purged_objects, 1, "only case 3 should purge in pass 1");
        for idx in 0..3 {
            let r = find_file_row(&ctx, &pids[idx]).await;
            assert!(
                r.object_deleted_at.is_none(),
                "case {idx} must NOT be purged before greatest(ended_at, upload_expires_at + grace) <= now()"
            );
            assert!(
                ctx.storage.stat(Path::new(&keys[idx])).await.is_ok(),
                "case {idx} object must still exist in MinIO"
            );
        }
        let r3 = find_file_row(&ctx, &pids[3]).await;
        assert!(r3.object_deleted_at.is_some(), "case 3 must have object_deleted_at");
        let err3 = ctx.storage.stat(Path::new(&keys[3])).await.unwrap_err();
        assert_eq!(classify_storage_error(&err3), StorageFailureKind::NotFound);

        // Move cases 0, 1, 2 past greatest(ended_at, upload_expires_at + 3600s) and re-run cleanup
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET ended_at = now() - interval '10 seconds',
                    upload_expires_at = now() - interval '3700 seconds'
              WHERE pid IN ($1, $2, $3)",
            vec![
                Uuid::parse_str(&pids[0]).unwrap().into(),
                Uuid::parse_str(&pids[1]).unwrap().into(),
                Uuid::parse_str(&pids[2]).unwrap().into(),
            ],
        )
        .await;

        let pass2 = submission_files::run_cleanup(&ctx).await.expect("cleanup pass 2");
        assert_eq!(pass2.purged_objects, 3, "cases 0, 1, 2 should now all purge");
        for idx in 0..3 {
            let r = find_file_row(&ctx, &pids[idx]).await;
            assert!(r.object_deleted_at.is_some(), "case {idx} should be purged");
            let err = ctx.storage.stat(Path::new(&keys[idx])).await.unwrap_err();
            assert_eq!(classify_storage_error(&err), StorageFailureKind::NotFound);
        }

        let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        best_effort_delete_objects(&ctx, &key_refs).await;
    })
    .await;
}

/// TC-FILE-22 / V35: Tests a real slow HTTP PUT spanning `upload_expires_at` against **MinIO**
/// (local `127.0.0.1:9000` only; does NOT assert AWS S3 behavior).
#[tokio::test]
#[serial]
async fn minio_slow_put_spanning_expiry_and_grace_purge_behavior() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        override_submission_files_settings(&ctx, |sf| {
            sf.upload_url_ttl_seconds = 3;
            sf.pending_upload_grace_seconds = 4;
        });

        let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "slowput").await;
        let pdf_bytes = valid_pdf_bytes();
        let (st, init) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "slow-put.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(st, 201, "init slow-put: {init}");
        let file_pid = init["file"]["id"].as_str().unwrap().to_string();
        let object_key = format!("submission-files/{file_pid}");
        let url = init["upload"]["url"].as_str().unwrap().to_string();
        let row = find_file_row(&ctx, &file_pid).await;
        let expires_at = row.upload_expires_at.to_utc();

        // Start HTTP/1.1 PUT well inside the 3s presign TTL with the opening chunk (`%PDF-...`),
        // leaving the body open across `upload_expires_at`.
        let (addr, target) = split_http_target(&url);
        let split_at = 16usize.min(pdf_bytes.len() / 2);
        let stream = send_slow_put_first_chunk(
            &addr,
            &target,
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
            &pdf_bytes[..split_at],
        )
        .await;

        // Wait just past `upload_expires_at` (+500ms) while still before `upload_expires_at + 4s` grace.
        let past_expiry = expires_at + chrono::Duration::milliseconds(500);
        if let Ok(wait_dur) = (past_expiry - Utc::now()).to_std() {
            tokio::time::sleep(wait_dur).await;
        }

        // A *fresh* HTTP PUT using the same expired presigned URL must be rejected by MinIO with 403.
        let http = reqwest::Client::new();
        let late_fresh_put =
            put_to_presigned_url(&http, &init["upload"], pdf_bytes.clone(), None, None).await;
        assert_eq!(
            late_fresh_put.status().as_u16(),
            403,
            "MinIO (not AWS S3) must reject a fresh PUT started after X-Amz-Expires"
        );

        // Cleanup #1 (between `upload_expires_at` and `upload_expires_at + grace`) must NOT expire or purge.
        let cleanup_mid = submission_files::run_cleanup(&ctx)
            .await
            .expect("mid-grace cleanup");
        assert_eq!(cleanup_mid.expired_pending, 0);
        assert_eq!(cleanup_mid.purged_objects, 0);
        let mid_row = find_file_row(&ctx, &file_pid).await;
        assert_eq!(mid_row.status, "pending");
        assert!(mid_row.object_deleted_at.is_none());

        // Now finish streaming the already-authorized slow PUT body AFTER `upload_expires_at`.
        let (slow_status, slow_resp) = finish_slow_put(stream, &pdf_bytes[split_at..]).await;
        eprintln!(
            "[TC-FILE-22 / V35 MinIO only (not AWS S3)] slow PUT started before X-Amz-Expires and finished after upload_expires_at returned HTTP {slow_status}"
        );
        assert!(
            (200..300).contains(&slow_status) || slow_status == 403,
            "unexpected MinIO slow PUT status {slow_status}: {slow_resp}"
        );
        let object_present_after_slow_put = ctx.storage.stat(Path::new(&object_key)).await.is_ok();
        eprintln!(
            "[TC-FILE-22 / V35 MinIO only (not AWS S3)] MinIO stat present immediately after slow PUT = {object_present_after_slow_put}"
        );

        // Wait past `upload_expires_at + pending_upload_grace_seconds` (4s grace + 500ms buffer).
        let past_grace = expires_at + chrono::Duration::seconds(4) + chrono::Duration::milliseconds(500);
        if let Ok(wait_dur) = (past_grace - Utc::now()).to_std() {
            tokio::time::sleep(wait_dur).await;
        }

        // Cleanup #2 after the grace boundary must mark the abandoned row `expired` and purge its MinIO object.
        let cleanup_after = submission_files::run_cleanup(&ctx)
            .await
            .expect("post-grace cleanup");
        assert!(cleanup_after.expired_pending >= 1);
        let after_row = find_file_row(&ctx, &file_pid).await;
        assert_eq!(after_row.status, "expired");
        assert!(after_row.ended_at.is_some());
        assert!(
            after_row.object_deleted_at.is_some(),
            "post-grace cleanup must set object_deleted_at"
        );
        let stat_err = ctx.storage.stat(Path::new(&object_key)).await.unwrap_err();
        assert_eq!(classify_storage_error(&stat_err), StorageFailureKind::NotFound);

        // V35 / TC-FILE-22: Measure 25 MiB (`max_size_bytes`) upload + verification timing
        // against local MinIO (`127.0.0.1:9000` ONLY — NOT AWS S3) under default TTL/grace.
        override_submission_files_settings(&ctx, |sf| {
            let defaults = SubmissionFilesSettings::default();
            sf.upload_url_ttl_seconds = defaults.upload_url_ttl_seconds;
            sf.pending_upload_grace_seconds = defaults.pending_upload_grace_seconds;
        });
        let sf_settings = event_platform::settings::AppSettings::get(&ctx)
            .expect("load settings")
            .submission_files
            .clone();
        let max_size_bytes = usize::try_from(sf_settings.max_size_bytes).expect("max_size_bytes usize");
        assert_eq!(max_size_bytes, 26_214_400);

        let mut max_pdf = vec![b' '; max_size_bytes];
        max_pdf[..9].copy_from_slice(b"%PDF-1.7\n");
        max_pdf[max_size_bytes - 7..].copy_from_slice(b"\n%%EOF\n");

        let (st_25, init_25) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "max-25mib.pdf",
            PDF_CONTENT_TYPE,
            max_size_bytes,
        )
        .await;
        assert_eq!(st_25, 201, "init 25 MiB upload: {init_25}");
        let file_25_pid = init_25["file"]["id"].as_str().unwrap();
        let key_25 = format!("submission-files/{file_25_pid}");

        let put_start = std::time::Instant::now();
        let put_25 = put_to_presigned_url(&http, &init_25["upload"], max_pdf, None, None).await;
        assert_eq!(put_25.status().as_u16(), 200, "MinIO 25 MiB PUT failed");
        let put_elapsed = put_start.elapsed();

        let complete_start = std::time::Instant::now();
        let (comp_25_st, comp_25_body, _) =
            complete_upload_via_api(&request, &speaker_token, &sub_pid, file_25_pid).await;
        let complete_elapsed = complete_start.elapsed();
        assert_eq!(comp_25_st, 200, "complete 25 MiB upload: {comp_25_body}");
        assert_eq!(comp_25_body["status"], "active");
        assert_eq!(
            comp_25_body["size_bytes"],
            i64::try_from(max_size_bytes).unwrap()
        );

        let dl_25 = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{file_25_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(dl_25.status_code(), 200);
        let dl_25_url = json_body(&dl_25.text())["url"].as_str().unwrap().to_string();
        let get_25 = http.get(&dl_25_url).send().await.expect("GET 25 MiB file");
        assert_eq!(get_25.status().as_u16(), 200);
        assert_eq!(
            get_25.bytes().await.expect("read 25 MiB body").len(),
            max_size_bytes
        );

        assert!(
            put_elapsed.as_secs() < sf_settings.upload_url_ttl_seconds,
            "local MinIO 25 MiB PUT exceeded upload_url_ttl_seconds: {put_elapsed:?}"
        );
        assert!(
            put_elapsed.as_secs() < sf_settings.pending_upload_grace_seconds,
            "local MinIO 25 MiB PUT exceeded pending_upload_grace_seconds: {put_elapsed:?}"
        );
        eprintln!(
            "TC-FILE-22 [MinIO only, not AWS S3]: 25 MiB ({max_size_bytes} bytes) PUT={}ms, complete_upload={}ms (ttl={}s, grace={}s)",
            put_elapsed.as_millis(),
            complete_elapsed.as_millis(),
            sf_settings.upload_url_ttl_seconds,
            sf_settings.pending_upload_grace_seconds
        );

        best_effort_delete_objects(&ctx, &[&object_key, &key_25]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_completed_event_pending_submission_retention_and_approved_kept() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "ret-admin@example.test").await;
        let spk_p = create_user(&ctx, "ret-pending@example.test", TEST_PASSWORD, true).await;
        let spk_a = create_user(&ctx, "ret-approved@example.test", TEST_PASSWORD, true).await;

        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let token_p = login(&request, &spk_p.email, TEST_PASSWORD).await;
        let token_a = login(&request, &spk_a.email, TEST_PASSWORD).await;
        let http = reqwest::Client::new();

        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let sub_p =
            create_submission_for_event(&request, &token_p, &event_pid, "Pending Talk").await;
        let sub_a =
            create_submission_for_event(&request, &token_a, &event_pid, "Approved Talk").await;

        // Approve sub_a while event is published, and upload active files on BOTH sub_p and sub_a.
        let approve_res = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_a}/approve"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "See you on stage" }))
            .await;
        assert_eq!(approve_res.status_code(), 200, "approve sub_a");

        let (file_p_pid, key_p, _) =
            upload_valid_pdf_via_api(&request, &http, &token_p, &sub_p, "pending-slides.pdf").await;
        let (file_a_pid, key_a, _) =
            upload_valid_pdf_via_api(&request, &http, &token_a, &sub_a, "approved-slides.pdf")
                .await;

        // Backdate ends_at past now() (clearing deadline columns to satisfy ck_events_deadlines) and run complete_past_events.
        execute(
            &ctx,
            "UPDATE events
                SET starts_at = now() - interval '3 hours',
                    ends_at = now() - interval '1 hour',
                    registration_closes_at = NULL,
                    cancellation_deadline = NULL,
                    speaker_application_closes_at = NULL,
                    speaker_materials_closes_at = NULL
              WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        )
        .await;
        run_task::<App>(
            &ctx,
            Some(&"complete_past_events".to_string()),
            &task::Vars::default(),
        )
        .await
        .expect("complete_past_events task succeeds");

        // TC-FILE-24 (1): API-23 shows effective_status = event_completed & can_manage_files = false;
        // write endpoints (API-25, API-26, API-28, API-40, API-41) return 409 event_not_open_for_speaker_applications.
        let show_p = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_p}"))
            .authorization_bearer(&token_p)
            .await;
        assert_eq!(show_p.status_code(), 200);
        let show_p_json = json_body(&show_p.text());
        assert_eq!(show_p_json["status"], "pending");
        assert_eq!(show_p_json["effective_status"], "event_completed");
        assert_eq!(show_p_json["can_manage_files"], false);

        let w_res = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_p}/withdraw"))
            .authorization_bearer(&token_p)
            .await;
        assert_eq!(w_res.status_code(), 409);
        assert_eq!(
            json_body(&w_res.text())["error"],
            "event_not_open_for_speaker_applications"
        );

        let (init_completed_status, init_completed_body) =
            init_upload_via_api(&request, &token_p, &sub_p, "late.pdf", PDF_CONTENT_TYPE, 64).await;
        assert_eq!(init_completed_status, 409);
        assert_eq!(
            init_completed_body["error"],
            "event_not_open_for_speaker_applications"
        );

        let del_completed = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_p}/files/{file_p_pid}"
            ))
            .authorization_bearer(&token_p)
            .await;
        assert_eq!(del_completed.status_code(), 409);
        assert_eq!(
            json_body(&del_completed.text())["error"],
            "event_not_open_for_speaker_applications"
        );

        let approve_completed = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_p}/approve"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({}))
            .await;
        assert_eq!(approve_completed.status_code(), 409);
        assert_eq!(
            json_body(&approve_completed.text())["error"],
            "event_not_open_for_speaker_applications"
        );

        let reject_completed = request
            .post(&format!("/api/v1/admin/speaker-submissions/{sub_p}/reject"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "review_note": "Too late" }))
            .await;
        assert_eq!(reject_completed.status_code(), 409);
        assert_eq!(
            json_body(&reject_completed.text())["error"],
            "event_not_open_for_speaker_applications"
        );

        // TC-FILE-24 (2): Downloads remain available (API-29 & API-42 return 200) before retention expires.
        let dl_me = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_p}/files/{file_p_pid}/download-url"
            ))
            .authorization_bearer(&token_p)
            .await;
        assert_eq!(dl_me.status_code(), 200);
        let dl_adm = request
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_p}/files/{file_p_pid}/download-url"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(dl_adm.status_code(), 200);

        // TC-FILE-24 (3): At day 29 (< 30d Q48), both files remain active; at day 31, completed+pending
        // is soft-deleted (`status = 'deleted'`), API-29 returns 404, and subsequent cleanup purges MinIO object.
        execute(
            &ctx,
            "UPDATE events SET completed_at = now() - interval '29 days' WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        )
        .await;
        submission_files::run_cleanup(&ctx)
            .await
            .expect("day 29 cleanup");
        assert_eq!(find_file_row(&ctx, &file_p_pid).await.status, "active");
        assert_eq!(find_file_row(&ctx, &file_a_pid).await.status, "active");

        execute(
            &ctx,
            "UPDATE events SET completed_at = now() - interval '31 days' WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET upload_expires_at = now() - interval '31 days'
              WHERE pid IN ($1, $2)",
            vec![
                Uuid::parse_str(&file_p_pid).unwrap().into(),
                Uuid::parse_str(&file_a_pid).unwrap().into(),
            ],
        )
        .await;

        let day31_pass1 = submission_files::run_cleanup(&ctx)
            .await
            .expect("day 31 cleanup pass 1");
        assert_eq!(day31_pass1.soft_deleted_retention, 1);

        let fp_after = find_file_row(&ctx, &file_p_pid).await;
        assert_eq!(fp_after.status, "deleted");
        assert!(fp_after.ended_at.is_some());

        let dl_after_retention = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_p}/files/{file_p_pid}/download-url"
            ))
            .authorization_bearer(&token_p)
            .await;
        assert_eq!(dl_after_retention.status_code(), 404);

        // Participation status of the completed+pending submission stays `pending`.
        let part_p_row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT p.status
                   FROM event_participations p
                   JOIN speaker_submissions s ON s.participation_id = p.id
                  WHERE s.pid = $1",
                [Uuid::parse_str(&sub_p).unwrap().into()],
            ))
            .await
            .unwrap()
            .expect("part_p");
        assert_eq!(
            part_p_row.try_get::<String>("", "status").unwrap(),
            "pending"
        );

        // Second cleanup ensures object purge has completed (`object_deleted_at` IS NOT NULL, MinIO NotFound).
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET ended_at = now() - interval '10 seconds'
              WHERE pid = $1 AND ended_at > now() - interval '1 second'",
            vec![Uuid::parse_str(&file_p_pid).unwrap().into()],
        )
        .await;
        submission_files::run_cleanup(&ctx)
            .await
            .expect("day 31 cleanup pass 2");
        let fp_purged = find_file_row(&ctx, &file_p_pid).await;
        assert!(fp_purged.object_deleted_at.is_some());
        let p_stat_err = ctx.storage.stat(Path::new(&key_p)).await.unwrap_err();
        assert_eq!(
            classify_storage_error(&p_stat_err),
            StorageFailureKind::NotFound
        );

        // TC-FILE-24 (4): Even at day 400, completed+approved submission file MUST stay active & downloadable!
        execute(
            &ctx,
            "UPDATE events SET completed_at = now() - interval '400 days' WHERE pid = $1",
            vec![Uuid::parse_str(&event_pid).unwrap().into()],
        )
        .await;
        let day400 = submission_files::run_cleanup(&ctx)
            .await
            .expect("day 400 cleanup");
        assert_eq!(day400.soft_deleted_retention, 0);
        let fa_after = find_file_row(&ctx, &file_a_pid).await;
        assert_eq!(fa_after.status, "active");
        assert!(fa_after.ended_at.is_none());
        assert!(fa_after.object_deleted_at.is_none());
        assert!(ctx.storage.stat(Path::new(&key_a)).await.is_ok());

        let dl_a_me = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_a}/files/{file_a_pid}/download-url"
            ))
            .authorization_bearer(&token_a)
            .await;
        assert_eq!(dl_a_me.status_code(), 200);
        let dl_a_adm = request
            .get(&format!(
                "/api/v1/admin/speaker-submissions/{sub_a}/files/{file_a_pid}/download-url"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(dl_a_adm.status_code(), 200);

        best_effort_delete_objects(&ctx, &[&key_p, &key_a]).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn minio_admin_me_download_blocked_and_mixed_ids_return_404() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        let (spk1, tok1, admin, admin_token, sub1) =
            setup_actor_and_submission(&ctx, &request, "v43-s1").await;
        let spk2 = create_user(&ctx, "spk-v43-s2@example.test", TEST_PASSWORD, true).await;
        let tok2 = login(&request, &spk2.email, TEST_PASSWORD).await;
        let event2 = insert_event(&ctx, admin.id, "published", &[]).await;
        let sub2 = create_submission_for_event(&request, &tok2, &event2, "Sub 2").await;
        let http = reqwest::Client::new();

        let (file1, key1, _) =
            upload_valid_pdf_via_api(&request, &http, &tok1, &sub1, "s1.pdf").await;
        let (file2, key2, _) =
            upload_valid_pdf_via_api(&request, &http, &tok2, &sub2, "s2.pdf").await;

        let fake_id = Uuid::new_v4();
        let nonexistent_res = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{fake_id}/files/{fake_id}/download"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(nonexistent_res.status_code(), 404);
        let nonexistent_json = json_body(&nonexistent_res.text());
        assert_eq!(nonexistent_json["error"], "not_found");

        // V43: Admin calling /me or alias download endpoints on another speaker's submission gets 404
        // indistinguishable from nonexistent resources.
        for path in [
            format!("/api/v1/me/speaker-submissions/{sub1}/files/{file1}/download"),
            format!("/api/v1/me/speaker-submissions/{sub1}/files/{file1}/download-url"),
            format!("/api/v1/speaker-submissions/{sub1}/files/{file1}/download"),
            format!("/api/v1/speaker-submissions/{sub1}/files/{file1}/download-url"),
        ] {
            let res = request.get(&path).authorization_bearer(&admin_token).await;
            assert_eq!(res.status_code(), 404, "admin on {path} must get 404");
            assert_eq!(json_body(&res.text()), nonexistent_json);
        }

        // Admin calling /me mutation endpoints on spk1's submission also returns 404 (not 403).
        let (admin_init_me, _) = init_upload_via_api(
            &request,
            &admin_token,
            &sub1,
            "adm.pdf",
            PDF_CONTENT_TYPE,
            64,
        )
        .await;
        assert_eq!(admin_init_me, 404);
        let (admin_comp_me, _, _) =
            complete_upload_via_api(&request, &admin_token, &sub1, &file1).await;
        assert_eq!(admin_comp_me, 404);
        let admin_del_me = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub1}/files/{file1}"
            ))
            .authorization_bearer(&admin_token)
            .await;
        assert_eq!(admin_del_me.status_code(), 404);

        // Admin API-42 succeeds and serves real PDF bytes from MinIO.
        for admin_path in [
            format!("/api/v1/admin/speaker-submissions/{sub1}/files/{file1}/download-url"),
            format!("/api/v1/admin/speaker-submissions/{sub1}/files/{file1}/download"),
        ] {
            let res = request
                .get(&admin_path)
                .authorization_bearer(&admin_token)
                .await;
            assert_eq!(res.status_code(), 200, "API-42 {admin_path}");
            let body = json_body(&res.text());
            let dl_url = body["url"].as_str().expect("download url");
            let fetched = http
                .get(dl_url)
                .send()
                .await
                .expect("GET MinIO download url");
            assert_eq!(fetched.status().as_u16(), 200);
            assert_eq!(
                fetched.bytes().await.unwrap().as_ref(),
                valid_pdf_bytes().as_slice()
            );
        }

        // Mixed (submission_id, file_id) from different submissions must always return 404 on API-29 & API-42.
        assert_ne!(spk1.id, spk2.id);
        for (tok, path) in [
            (
                &tok1,
                format!("/api/v1/me/speaker-submissions/{sub1}/files/{file2}/download"),
            ),
            (
                &tok1,
                format!("/api/v1/me/speaker-submissions/{sub1}/files/{file2}/download-url"),
            ),
            (
                &admin_token,
                format!("/api/v1/admin/speaker-submissions/{sub1}/files/{file2}/download"),
            ),
            (
                &admin_token,
                format!("/api/v1/admin/speaker-submissions/{sub2}/files/{file1}/download-url"),
            ),
            (
                &admin_token,
                format!("/api/v1/me/speaker-submissions/{sub1}/files/{file2}/download"),
            ),
        ] {
            let res = request.get(&path).authorization_bearer(tok).await;
            assert_eq!(res.status_code(), 404, "mixed IDs on {path} must get 404");
        }

        best_effort_delete_objects(&ctx, &[&key1, &key2]).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn minio_complete_and_delete_barrier_concurrency_races() {
    let _env = EnvGuard::minio_test();

    request::<App, _, _>(|request, ctx| async move {
        override_submission_files_settings(&ctx, |sf| {
            sf.max_upload_inits_per_hour = 50;
        });

        let (speaker, speaker_token, _admin, _admin_token, sub_pid) =
            setup_actor_and_submission(&ctx, &request, "races").await;
        let actor = actor_for(&speaker);
        let http = reqwest::Client::new();
        let pdf_bytes = valid_pdf_bytes();
        let mut keys_to_clean = Vec::new();

        // Race 1 (TC-FILE-05g): Two concurrent failing `complete_upload` calls after a Barrier
        // -> exactly one ValidationFailed (400 file_missing) and one UploadNotPending (409).
        let (st1, init1) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "r1.pdf",
            PDF_CONTENT_TYPE,
            64,
        )
        .await;
        assert_eq!(st1, 201);
        let f1 = init1["file"]["id"].as_str().unwrap().to_string();
        let b1 = Arc::new(Barrier::new(2));
        let mut h1 = Vec::with_capacity(2);
        for _ in 0..2 {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f1.clone(),
                Arc::clone(&b1),
            );
            h1.push(tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            }));
        }
        let mut val_err = 0usize;
        let mut not_pending = 0usize;
        for h in h1 {
            match h.await.unwrap() {
                Err(AppError::ValidationFailed(_)) => val_err += 1,
                Err(AppError::UploadNotPending) => not_pending += 1,
                other => panic!("unexpected TC-FILE-05(g) result: {other:?}"),
            }
        }
        assert_eq!((val_err, not_pending), (1, 1), "TC-FILE-05(g) outcome");
        let r1 = find_file_row(&ctx, &f1).await;
        assert_eq!(r1.status, "rejected");
        assert_eq!(r1.rejection_reason.as_deref(), Some("file_missing"));
        assert!(r1.ended_at.is_some());
        assert!(r1.completed_at.is_none());

        // Race 2 (TC-FILE-05h): Failing `complete_upload` racing with `init_upload` (re-init on same submission).
        let (st2, init2) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "r2.pdf",
            PDF_CONTENT_TYPE,
            64,
        )
        .await;
        assert_eq!(st2, 201);
        let f2 = init2["file"]["id"].as_str().unwrap().to_string();
        let b2 = Arc::new(Barrier::new(2));
        let t_comp2 = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f2.clone(),
                Arc::clone(&b2),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_init2 = {
            let (ctx_c, actor_c, sub_c, b_c) =
                (ctx.clone(), actor.clone(), sub_pid.clone(), Arc::clone(&b2));
            let pdf_len = pdf_bytes.len() as i64;
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::init_upload(
                    &ctx_c,
                    &actor_c,
                    &sub_c,
                    InitUploadInput {
                        filename: "r2-next.pdf".to_string(),
                        content_type: PDF_CONTENT_TYPE.to_string(),
                        size_bytes: pdf_len,
                    },
                )
                .await
            })
        };
        let comp2_res = t_comp2.await.unwrap();
        let init2_res = t_init2.await.unwrap().expect("re-init must succeed");
        let r2_row = find_file_row(&ctx, &f2).await;
        match comp2_res {
            Err(AppError::UploadNotPending) => {
                assert_eq!(r2_row.status, "deleted");
                assert!(r2_row.rejection_reason.is_none());
            }
            Err(AppError::ValidationFailed(_)) => {
                assert_eq!(r2_row.status, "rejected");
                assert!(r2_row.ended_at.is_some());
            }
            other => panic!("unexpected TC-FILE-05(h) complete outcome: {other:?}"),
        }
        keys_to_clean.push(init2_res.file.object_key.clone());

        // Race 3 (TC-FILE-07): Replace existing active F1 with valid uploaded F2, racing two
        // concurrent `complete_upload` calls for F2 -> BOTH return Ok(active), F1 superseded.
        let (f1_active_pid, f1_active_key, _) =
            upload_valid_pdf_via_api(&request, &http, &speaker_token, &sub_pid, "f1-active.pdf")
                .await;
        keys_to_clean.push(f1_active_key);
        let (st3, init3) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "f2-replace.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(st3, 201);
        let f2_pid = init3["file"]["id"].as_str().unwrap().to_string();
        keys_to_clean.push(format!("submission-files/{f2_pid}"));
        let put3 =
            put_to_presigned_url(&http, &init3["upload"], pdf_bytes.clone(), None, None).await;
        assert!(put3.status().is_success());

        let b3 = Arc::new(Barrier::new(2));
        let mut h3 = Vec::with_capacity(2);
        for _ in 0..2 {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f2_pid.clone(),
                Arc::clone(&b3),
            );
            h3.push(tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            }));
        }
        for h in h3 {
            let completed = h
                .await
                .unwrap()
                .expect("concurrent TC-FILE-07 complete must return Ok");
            assert_eq!(completed.status, "active");
        }
        let old_f1 = find_file_row(&ctx, &f1_active_pid).await;
        let new_f2 = find_file_row(&ctx, &f2_pid).await;
        assert_eq!(old_f1.status, "superseded");
        assert!(old_f1.ended_at.is_some());
        assert_eq!(new_f2.status, "active");

        let dl_f1 = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{f1_active_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(dl_f1.status_code(), 404);
        let dl_f2 = request
            .get(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{f2_pid}/download-url"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(dl_f2.status_code(), 200);

        // Race 4 (`complete_upload` vs `delete_file` on valid uploaded pending row)
        let (st4, init4) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "comp-vs-del.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(st4, 201);
        let f4 = init4["file"]["id"].as_str().unwrap().to_string();
        keys_to_clean.push(format!("submission-files/{f4}"));
        assert!(
            put_to_presigned_url(&http, &init4["upload"], pdf_bytes.clone(), None, None)
                .await
                .status()
                .is_success()
        );
        let b4 = Arc::new(Barrier::new(2));
        let t_comp4 = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f4.clone(),
                Arc::clone(&b4),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_del4 = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f4.clone(),
                Arc::clone(&b4),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::delete_file(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let comp4_res = t_comp4.await.unwrap();
        t_del4
            .await
            .unwrap()
            .expect("delete_file succeeds in comp vs delete");
        assert!(
            matches!(comp4_res, Ok(_) | Err(AppError::UploadNotPending)),
            "unexpected comp vs del outcome: {comp4_res:?}"
        );
        assert_eq!(find_file_row(&ctx, &f4).await.status, "deleted");

        // Race 5 (`complete_upload` vs `run_cleanup` across expiry + grace)
        override_submission_files_settings(&ctx, |sf| {
            sf.pending_upload_grace_seconds = 0;
        });
        let (st5, init5) = init_upload_via_api(
            &request,
            &speaker_token,
            &sub_pid,
            "comp-vs-cleanup.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(st5, 201);
        let f5 = init5["file"]["id"].as_str().unwrap().to_string();
        keys_to_clean.push(format!("submission-files/{f5}"));
        assert!(
            put_to_presigned_url(&http, &init5["upload"], pdf_bytes.clone(), None, None)
                .await
                .status()
                .is_success()
        );
        execute(
            &ctx,
            "UPDATE speaker_submission_files
                SET upload_expires_at = now() - interval '2 seconds'
              WHERE pid = $1",
            vec![Uuid::parse_str(&f5).unwrap().into()],
        )
        .await;
        let b5 = Arc::new(Barrier::new(2));
        let t_comp5 = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f5.clone(),
                Arc::clone(&b5),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_clean5 = {
            let (ctx_c, b_c) = (ctx.clone(), Arc::clone(&b5));
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::run_cleanup(&ctx_c).await
            })
        };
        let comp5_res = t_comp5.await.unwrap();
        t_clean5.await.unwrap().expect("cleanup finishes cleanly");
        assert!(
            matches!(
                comp5_res,
                Err(AppError::UploadExpired | AppError::UploadNotPending)
            ),
            "expired complete vs cleanup must yield UploadExpired/UploadNotPending: {comp5_res:?}"
        );

        // Race 6 (`delete_file` vs `delete_file` and `delete_file` vs `init_upload`)
        let (f6, key6, _) =
            upload_valid_pdf_via_api(&request, &http, &speaker_token, &sub_pid, "del-del.pdf")
                .await;
        keys_to_clean.push(key6);
        let b6 = Arc::new(Barrier::new(2));
        let mut h6 = Vec::with_capacity(2);
        for _ in 0..2 {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f6.clone(),
                Arc::clone(&b6),
            );
            h6.push(tokio::spawn(async move {
                b_c.wait().await;
                submission_files::delete_file(&ctx_c, &actor_c, &sub_c, &f_c).await
            }));
        }
        for h in h6 {
            h.await
                .unwrap()
                .expect("concurrent delete_file must stay idempotent Ok");
        }
        assert_eq!(find_file_row(&ctx, &f6).await.status, "deleted");

        let (f7, key7, _) =
            upload_valid_pdf_via_api(&request, &http, &speaker_token, &sub_pid, "del-init.pdf")
                .await;
        keys_to_clean.push(key7);
        let b7 = Arc::new(Barrier::new(2));
        let t_del7 = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor.clone(),
                sub_pid.clone(),
                f7.clone(),
                Arc::clone(&b7),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::delete_file(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_init7 = {
            let (ctx_c, actor_c, sub_c, b_c) =
                (ctx.clone(), actor.clone(), sub_pid.clone(), Arc::clone(&b7));
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::init_upload(
                    &ctx_c,
                    &actor_c,
                    &sub_c,
                    InitUploadInput {
                        filename: "del-init-new.pdf".to_string(),
                        content_type: PDF_CONTENT_TYPE.to_string(),
                        size_bytes: 512,
                    },
                )
                .await
            })
        };
        t_del7.await.unwrap().expect("delete vs init succeeds");
        let new7 = t_init7.await.unwrap().expect("init vs delete succeeds");
        keys_to_clean.push(new7.file.object_key.clone());
        assert_eq!(find_file_row(&ctx, &f7).await.status, "deleted");

        // Race 7 (`complete_upload` vs `withdraw_proposal`) and Race 8 (`delete_file` vs `withdraw_proposal`)
        let (_spk_w, tok_w, adm_w, _adm_tok_w, sub_w1) =
            setup_actor_and_submission(&ctx, &request, "race-w1").await;
        let spk_w_row = users::Entity::find()
            .filter(users::Column::Email.eq("spk-race-w1@example.test"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let actor_w = actor_for(&spk_w_row);
        let (st_w1, init_w1) = init_upload_via_api(
            &request,
            &tok_w,
            &sub_w1,
            "comp-vs-withdraw.pdf",
            PDF_CONTENT_TYPE,
            pdf_bytes.len(),
        )
        .await;
        assert_eq!(st_w1, 201);
        let fw1 = init_w1["file"]["id"].as_str().unwrap().to_string();
        keys_to_clean.push(format!("submission-files/{fw1}"));
        assert!(
            put_to_presigned_url(&http, &init_w1["upload"], pdf_bytes.clone(), None, None)
                .await
                .status()
                .is_success()
        );
        let bw1 = Arc::new(Barrier::new(2));
        let t_comp_w = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor_w.clone(),
                sub_w1.clone(),
                fw1.clone(),
                Arc::clone(&bw1),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::complete_upload(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_with_w = {
            let (ctx_c, actor_c, sub_c, b_c) = (
                ctx.clone(),
                actor_w.clone(),
                sub_w1.clone(),
                Arc::clone(&bw1),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                speaker_submission_service::withdraw_proposal(&ctx_c, &actor_c, &sub_c).await
            })
        };
        let comp_w_res = t_comp_w.await.unwrap();
        t_with_w.await.unwrap().expect("withdraw_proposal succeeds");
        assert!(
            matches!(
                comp_w_res,
                Ok(_) | Err(AppError::SubmissionNotPending { .. })
            ),
            "unexpected complete vs withdraw outcome: {comp_w_res:?}"
        );

        let ev_w2 = insert_event(&ctx, adm_w.id, "published", &[]).await;
        let sub_w2 = create_submission_for_event(&request, &tok_w, &ev_w2, "W2 topic").await;
        let (fw2, key_w2, _) =
            upload_valid_pdf_via_api(&request, &http, &tok_w, &sub_w2, "del-vs-withdraw.pdf").await;
        keys_to_clean.push(key_w2);
        let bw2 = Arc::new(Barrier::new(2));
        let t_del_w = {
            let (ctx_c, actor_c, sub_c, f_c, b_c) = (
                ctx.clone(),
                actor_w.clone(),
                sub_w2.clone(),
                fw2.clone(),
                Arc::clone(&bw2),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                submission_files::delete_file(&ctx_c, &actor_c, &sub_c, &f_c).await
            })
        };
        let t_with_w2 = {
            let (ctx_c, actor_c, sub_c, b_c) = (
                ctx.clone(),
                actor_w.clone(),
                sub_w2.clone(),
                Arc::clone(&bw2),
            );
            tokio::spawn(async move {
                b_c.wait().await;
                speaker_submission_service::withdraw_proposal(&ctx_c, &actor_c, &sub_c).await
            })
        };
        let del_w_res = t_del_w.await.unwrap();
        t_with_w2
            .await
            .unwrap()
            .expect("withdraw_proposal #2 succeeds");
        assert!(
            matches!(
                del_w_res,
                Ok(()) | Err(AppError::SubmissionNotPending { .. })
            ),
            "unexpected delete vs withdraw outcome: {del_w_res:?}"
        );

        let refs: Vec<&str> = keys_to_clean.iter().map(String::as_str).collect();
        best_effort_delete_objects(&ctx, &refs).await;
    })
    .await;
}

/// V28 / TC-FILE-17(b)(c) / TC-FILE-19 MinIO bad-credential verification (local MinIO at
/// `127.0.0.1:9000` only; NOT AWS S3 and NOT a partial IAM policy—see
/// `minio_sts_policy_b_without_list_bucket_v28` below for scoped MinIO STS Policy B): checks
/// `opendal::ErrorKind` `NotFound` vs bad-credential `PermissionDenied`,
/// `missing_object_reported_as_not_found = false`, expiry checked before storage I/O, and log levels.
#[tokio::test]
#[serial]
async fn minio_reduced_privilege_and_not_found_semantics_v28() {
    let pdf_bytes = valid_pdf_bytes();
    let pdf_len = pdf_bytes.len();
    let mut planted_file_pid = String::new();
    let mut planted_key = String::new();

    // Phase 1 (valid MinIO credentials): plant a real PDF object in MinIO while leaving its DB row unused.
    {
        let _env = EnvGuard::minio_test();
        let pid_slot = &mut planted_file_pid;
        let key_slot = &mut planted_key;
        request::<App, _, _>(|request, ctx| async move {
            let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
                setup_actor_and_submission(&ctx, &request, "v28-seed").await;
            let (st, init) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_pid,
                "v28-seed.pdf",
                PDF_CONTENT_TYPE,
                pdf_len,
            )
            .await;
            assert_eq!(st, 201);
            let f_pid = init["file"]["id"].as_str().unwrap().to_string();
            let key = format!("submission-files/{f_pid}");
            let http = reqwest::Client::new();
            assert!(
                put_to_presigned_url(&http, &init["upload"], pdf_bytes, None, None)
                    .await
                    .status()
                    .is_success()
            );

            // Also verify MinIO with valid credentials reports NotFound on missing object & probe succeeds.
            let missing_err = ctx
                .storage
                .stat(Path::new(&format!("submission-files/{}", Uuid::new_v4())))
                .await
                .unwrap_err();
            assert_eq!(
                classify_storage_error(&missing_err),
                StorageFailureKind::NotFound,
                "MinIO (not AWS S3) with ListBucket must return NotFound"
            );
            assert_eq!(
                submission_files::probe_storage(&ctx).await,
                ProbeOutcome::Ok
            );

            *pid_slot = f_pid;
            *key_slot = key;
        })
        .await;
    }

    // Phase 2 (invalid MinIO secret key / bad-creds check + missing_object_reported_as_not_found = false):
    // Verify PermissionDenied maps to 503 Retry-After: 5 (never file_missing), WARN logs,
    // and expired rows return 409 upload_expired BEFORE hitting storage.
    {
        let _env = EnvGuard::set(&[
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some("missing-get-object-key")),
            (
                "STORAGE_SECRET_ACCESS_KEY",
                Some("missing-get-object-secret"),
            ),
        ]);
        let target_pid = planted_file_pid.clone();
        let target_key = planted_key.clone();
        request::<App, _, _>(|request, ctx| async move {
            override_submission_files_settings(&ctx, |sf| {
                sf.missing_object_reported_as_not_found = false;
                sf.pending_upload_grace_seconds = 60;
            });
            assert_eq!(
                submission_files::probe_storage(&ctx).await,
                ProbeOutcome::Failed("read_write"),
                "probe must flag Failed(\"read_write\") when credentials fail PermissionDenied"
            );

            let (_speaker, speaker_token, _admin, _admin_token, sub_pid) =
                setup_actor_and_submission(&ctx, &request, "v28-denied").await;
            let (st, init) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_pid,
                "v28-check.pdf",
                PDF_CONTENT_TYPE,
                pdf_len,
            )
            .await;
            assert_eq!(st, 201);
            let local_pid = init["file"]["id"].as_str().unwrap();

            // Point the pending DB row to the real MinIO object uploaded in Phase 1.
            execute(
                &ctx,
                "UPDATE speaker_submission_files
                    SET pid = $1,
                        object_key = $2
                  WHERE pid = $3",
                vec![
                    Uuid::parse_str(&target_pid).unwrap().into(),
                    target_key.clone().into(),
                    Uuid::parse_str(local_pid).unwrap().into(),
                ],
            )
            .await;

            // Four consecutive complete attempts before expiry: always 503 + Retry-After: 5, never file_missing,
            // row stays `pending`, logs carry `storage_permission_denied` at WARN (because missing_object_reported_as_not_found=false).
            log_capture::start();
            for attempt in 0..4 {
                let (c_st, c_body, retry_after) =
                    complete_upload_via_api(&request, &speaker_token, &sub_pid, &target_pid).await;
                assert_eq!(c_st, 503, "attempt {attempt}: {c_body}");
                assert_eq!(retry_after.as_deref(), Some("5"));
                assert_eq!(c_body["error"], "service_unavailable");
            }
            let pre_expiry_logs = log_capture::stop();
            assert!(
                pre_expiry_logs.contains("storage_permission_denied"),
                "expected storage_permission_denied log: {pre_expiry_logs}"
            );
            assert!(
                pre_expiry_logs.contains("WARN"),
                "missing_object_reported_as_not_found=false should log permission denied at WARN: {pre_expiry_logs}"
            );
            let row_pending = find_file_row(&ctx, &target_pid).await;
            assert_eq!(row_pending.status, "pending");
            assert!(row_pending.rejection_reason.is_none());

            // Advance past upload_expires_at + grace: complete_upload must return 409 upload_expired BEFORE touching MinIO!
            execute(
                &ctx,
                "UPDATE speaker_submission_files
                    SET upload_expires_at = now() - interval '120 seconds'
                  WHERE pid = $1",
                vec![Uuid::parse_str(&target_pid).unwrap().into()],
            )
            .await;
            log_capture::start();
            let (exp_st, exp_body, _) =
                complete_upload_via_api(&request, &speaker_token, &sub_pid, &target_pid).await;
            let expired_logs = log_capture::stop();
            assert_eq!(
                exp_st, 409,
                "expired complete must check expiry before storage: {exp_body}"
            );
            assert_eq!(exp_body["error"], "upload_expired");
            assert_eq!(exp_body["errors"]["reason"], "expired");
            assert!(
                !expired_logs.contains("storage_permission_denied"),
                "expired complete must NOT call storage: {expired_logs}"
            );

            // Running cleanup marks the abandoned row `expired` despite bad creds (`storage_probe_failed` logged).
            log_capture::start();
            let summary = submission_files::run_cleanup(&ctx)
                .await
                .expect("cleanup with bad creds");
            let cleanup_logs = log_capture::stop();
            assert_eq!(summary.probe, Some(ProbeOutcome::Failed("read_write")));
            assert_eq!(summary.expired_pending, 1);
            assert!(cleanup_logs.contains("storage_probe_failed"));
            let row_expired = find_file_row(&ctx, &target_pid).await;
            assert_eq!(row_expired.status, "expired");
            assert!(row_expired.rejection_reason.is_none());
        })
        .await;
    }

    // Phase 3 (valid MinIO credentials): remove the planted object cleanly from MinIO.
    {
        let _env = EnvGuard::minio_test();
        let cleanup_key = planted_key.clone();
        request::<App, _, _>(|_request, ctx| async move {
            best_effort_delete_objects(&ctx, &[&cleanup_key, PROBE_SENTINEL_KEY]).await;
        })
        .await;
    }
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml
        .find(&open)
        .unwrap_or_else(|| panic!("missing <{tag}> in STS response: {xml}"))
        + open.len();
    let end = xml[start..]
        .find(&close)
        .unwrap_or_else(|| panic!("missing </{tag}> in STS response: {xml}"))
        + start;
    &xml[start..end]
}

async fn assume_minio_sts_role(
    http: &reqwest::Client,
    session_name: &str,
    policy_json: &str,
) -> (String, String, String) {
    let body = format!(
        "Action=AssumeRole&DurationSeconds=900&Policy={}&RoleSessionName={}&Version=2011-06-15",
        url_encode_component(policy_json),
        url_encode_component(session_name),
    );
    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let host = MINIO_ENDPOINT
        .strip_prefix("http://")
        .expect("MINIO_ENDPOINT http scheme");
    let payload_hash = hex::encode(Sha256::digest(body.as_bytes()));
    let canonical_headers = format!(
        "content-type:application/x-www-form-urlencoded\nhost:{host}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "content-type;host;x-amz-date";
    let canonical_request =
        format!("POST\n/\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
    let scope = format!("{date_stamp}/{MINIO_REGION}/sts/aws4_request");
    let canonical_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_hash}");
    let k_date = hmac_sha256(format!("AWS4{MINIO_KEY}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, MINIO_REGION.as_bytes());
    let k_service = hmac_sha256(&k_region, b"sts");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={MINIO_KEY}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    let resp = http
        .post(format!("{MINIO_ENDPOINT}/"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Host", host)
        .header("X-Amz-Date", &amz_date)
        .header("Authorization", &auth)
        .body(body)
        .send()
        .await
        .expect("MinIO STS AssumeRole request");
    let status = resp.status();
    let xml = resp.text().await.expect("STS XML response");
    assert_eq!(status.as_u16(), 200, "MinIO STS AssumeRole failed: {xml}");

    (
        extract_xml_tag(&xml, "AccessKeyId").to_string(),
        extract_xml_tag(&xml, "SecretAccessKey").to_string(),
        extract_xml_tag(&xml, "SessionToken").to_string(),
    )
}

/// V28 real MinIO Policy B verification via STS `AssumeRole` (local MinIO at `127.0.0.1:9000`
/// ONLY; NOT AWS S3):
/// 1. Pure Policy B (`s3:PutObject`/`s3:GetObject`/`s3:DeleteObject` on `submission-files/*`,
///    WITHOUT `s3:ListBucket`): verifies `list` returns `PermissionDenied`, full upload/verify/GET
///    works with temporary STS credentials, and documents empirically that MinIO STILL returns
///    `404 NotFound` on absent keys (unlike AWS S3, which returns `403` without `s3:ListBucket`).
/// 2. Policy B2 (Policy B + explicit `Deny` on `s3:GetObject` for `submission-files/_probe/absent-*`
///    and `submission-files/policy-b-denied-*`): simulates AWS S3 missing-object `403` against MinIO,
///    confirming `probe_storage` passes (`ProbeOutcome::Ok`) ONLY with
///    `missing_object_reported_as_not_found = false`, valid objects still upload & verify (`200`),
///    and missing objects return `503 Retry-After: 5` (`WARN storage_permission_denied`) pre-expiry
///    and `409 upload_expired` post-expiry without hitting storage.
#[tokio::test]
#[serial]
async fn minio_sts_policy_b_without_list_bucket_v28() {
    let http = reqwest::Client::new();

    // 1. Pure Policy B: object CRUD under `submission-files/*`, NO `s3:ListBucket`.
    let policy_b = json!({
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Action": ["s3:PutObject", "s3:GetObject", "s3:DeleteObject"],
            "Resource": [format!("arn:aws:s3:::{MINIO_BUCKET}/submission-files/*")]
        }]
    })
    .to_string();
    let (ak_b, sk_b, tok_b) = assume_minio_sts_role(&http, "policy-b-no-list", &policy_b).await;

    {
        let _env = EnvGuard::set(&[
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some("")),
            ("STORAGE_SECRET_ACCESS_KEY", Some("")),
            ("AWS_ACCESS_KEY_ID", Some(&ak_b)),
            ("AWS_SECRET_ACCESS_KEY", Some(&sk_b)),
            ("AWS_SESSION_TOKEN", Some(&tok_b)),
            ("AWS_EC2_METADATA_DISABLED", Some("true")),
            ("AWS_CONFIG_FILE", Some("nonexistent-aws-config")),
            ("AWS_SHARED_CREDENTIALS_FILE", Some("nonexistent-aws-creds")),
        ]);

        let http = http.clone();
        request::<App, _, _>(|request, ctx| async move {
            best_effort_delete_objects(&ctx, &[PROBE_SENTINEL_KEY]).await;

            // `s3:ListBucket` is withheld by Policy B -> bucket list must fail with 403 PermissionDenied.
            let list_err = ctx
                .storage
                .list(Path::new("submission-files"), false)
                .await
                .unwrap_err();
            assert_eq!(
                classify_storage_error(&list_err),
                StorageFailureKind::PermissionDenied,
                "Policy B must deny s3:ListBucket on MinIO: {list_err}"
            );

            assert_eq!(
                submission_files::probe_storage(&ctx).await,
                ProbeOutcome::Ok,
                "MinIO (unlike AWS S3) returns 404 on missing key even without s3:ListBucket"
            );

            let absent_err = ctx
                .storage
                .stat(Path::new(&format!(
                    "submission-files/policy-b-absent-{}",
                    Uuid::new_v4()
                )))
                .await
                .unwrap_err();
            assert_eq!(
                classify_storage_error(&absent_err),
                StorageFailureKind::NotFound,
                "MinIO-specific behavior: missing key under Policy B without ListBucket returns 404 (not AWS S3's 403): {absent_err}"
            );

            // End-to-end upload, verification, and presigned download succeed with Policy B STS creds.
            let (_speaker, speaker_token, _admin, _admin_token, sub_b1) =
                setup_actor_and_submission(&ctx, &request, "policyb1").await;
            let pdf_bytes = valid_pdf_bytes();
            let (init_st, init_body) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_b1,
                "policy-b-ok.pdf",
                PDF_CONTENT_TYPE,
                pdf_bytes.len(),
            )
            .await;
            assert_eq!(init_st, 201, "Policy B init_upload failed: {init_body}");
            let put_url = init_body["upload"]["url"].as_str().unwrap();
            assert!(
                put_url.contains("X-Amz-Security-Token="),
                "expected STS security token in presigned PUT URL: {put_url}"
            );
            let file_pid = init_body["file"]["id"].as_str().unwrap();
            let object_key = format!("submission-files/{file_pid}");

            let put_resp =
                put_to_presigned_url(&http, &init_body["upload"], pdf_bytes.clone(), None, None)
                    .await;
            assert_eq!(put_resp.status().as_u16(), 200);

            let (comp_st, comp_body, _) =
                complete_upload_via_api(&request, &speaker_token, &sub_b1, file_pid).await;
            assert_eq!(comp_st, 200, "Policy B complete_upload failed: {comp_body}");
            assert_eq!(comp_body["status"], "active");

            let dl_res = request
                .get(&format!(
                    "/api/v1/me/speaker-submissions/{sub_b1}/files/{file_pid}/download-url"
                ))
                .authorization_bearer(&speaker_token)
                .await;
            assert_eq!(dl_res.status_code(), 200);
            let dl_url = json_body(&dl_res.text())["url"].as_str().unwrap().to_string();
            let get_resp = http.get(&dl_url).send().await.expect("Policy B GET");
            assert_eq!(get_resp.status().as_u16(), 200);
            assert_eq!(get_resp.bytes().await.unwrap().as_ref(), pdf_bytes.as_slice());

            best_effort_delete_objects(&ctx, &[&object_key, PROBE_SENTINEL_KEY]).await;
        })
        .await;
    }

    // 2. Policy B2: simulate AWS S3 missing-object 403 without s3:ListBucket against local MinIO.
    let policy_b2 = json!({
        "Version": "2012-10-17",
        "Statement": [
            {
                "Effect": "Allow",
                "Action": ["s3:PutObject", "s3:GetObject", "s3:DeleteObject"],
                "Resource": [format!("arn:aws:s3:::{MINIO_BUCKET}/submission-files/*")]
            },
            {
                "Effect": "Deny",
                "Action": ["s3:GetObject"],
                "Resource": [
                    format!("arn:aws:s3:::{MINIO_BUCKET}/submission-files/_probe/absent-*"),
                    format!("arn:aws:s3:::{MINIO_BUCKET}/submission-files/policy-b-denied-*")
                ]
            }
        ]
    })
    .to_string();
    let (ak_b2, sk_b2, tok_b2) =
        assume_minio_sts_role(&http, "policy-b2-403-absent", &policy_b2).await;

    {
        let _env = EnvGuard::set(&[
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some("")),
            ("STORAGE_SECRET_ACCESS_KEY", Some("")),
            ("AWS_ACCESS_KEY_ID", Some(&ak_b2)),
            ("AWS_SECRET_ACCESS_KEY", Some(&sk_b2)),
            ("AWS_SESSION_TOKEN", Some(&tok_b2)),
            ("AWS_EC2_METADATA_DISABLED", Some("true")),
            ("AWS_CONFIG_FILE", Some("nonexistent-aws-config")),
            ("AWS_SHARED_CREDENTIALS_FILE", Some("nonexistent-aws-creds")),
        ]);

        let http = http.clone();
        request::<App, _, _>(|request, ctx| async move {
            best_effort_delete_objects(&ctx, &[PROBE_SENTINEL_KEY]).await;

            let list_err = ctx
                .storage
                .list(Path::new("submission-files"), false)
                .await
                .unwrap_err();
            assert_eq!(
                classify_storage_error(&list_err),
                StorageFailureKind::PermissionDenied
            );

            // Misconfigured `missing_object_reported_as_not_found = true` must fail probe on
            // missing-object 403 (`not_found_semantics`).
            assert_eq!(
                submission_files::probe_storage(&ctx).await,
                ProbeOutcome::Failed("not_found_semantics")
            );

            // Correctly configured `missing_object_reported_as_not_found = false` passes probe!
            override_submission_files_settings(&ctx, |sf| {
                sf.missing_object_reported_as_not_found = false;
            });
            assert_eq!(
                submission_files::probe_storage(&ctx).await,
                ProbeOutcome::Ok
            );

            // Real upload still succeeds end-to-end under Policy B2.
            let (_speaker, speaker_token, admin, _admin_token, sub_ok) =
                setup_actor_and_submission(&ctx, &request, "policyb2").await;
            let pdf_bytes = valid_pdf_bytes();
            let (st_ok, init_ok) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_ok,
                "policy-b2-ok.pdf",
                PDF_CONTENT_TYPE,
                pdf_bytes.len(),
            )
            .await;
            assert_eq!(st_ok, 201);
            let ok_pid = init_ok["file"]["id"].as_str().unwrap();
            let ok_key = format!("submission-files/{ok_pid}");
            let put_ok =
                put_to_presigned_url(&http, &init_ok["upload"], pdf_bytes, None, None).await;
            assert_eq!(put_ok.status().as_u16(), 200);
            let (comp_ok_st, comp_ok_body, _) =
                complete_upload_via_api(&request, &speaker_token, &sub_ok, ok_pid).await;
            assert_eq!(comp_ok_st, 200, "Policy B2 valid complete: {comp_ok_body}");
            assert_eq!(comp_ok_body["status"], "active");

            // Un-uploaded missing key returning HTTP 403 -> 503 Retry-After: 5 pre-expiry (`WARN`)
            // and 409 upload_expired post-expiry without hitting storage.
            let sub_missing =
                create_submission(&ctx, &request, admin.id, &speaker_token, "Policy B2 Missing")
                    .await;
            let (st_m, init_m) = init_upload_via_api(
                &request,
                &speaker_token,
                &sub_missing,
                "policy-b2-missing.pdf",
                PDF_CONTENT_TYPE,
                64,
            )
            .await;
            assert_eq!(st_m, 201);
            let missing_pid = init_m["file"]["id"].as_str().unwrap();
            let missing_uuid = Uuid::parse_str(missing_pid).expect("missing file uuid");
            let denied_missing_key = format!("submission-files/policy-b-denied-{missing_pid}");
            execute(
                &ctx,
                "UPDATE speaker_submission_files SET object_key = $1 WHERE pid = $2",
                vec![denied_missing_key.into(), missing_uuid.into()],
            )
            .await;

            log_capture::start();
            let (pre_st, pre_body, retry_after) =
                complete_upload_via_api(&request, &speaker_token, &sub_missing, missing_pid).await;
            let pre_logs = log_capture::stop();
            assert_eq!(pre_st, 503, "expected 503 under Policy B2 missing-key 403: {pre_body}");
            assert_eq!(retry_after.as_deref(), Some("5"));
            assert_eq!(pre_body["error"], "service_unavailable");
            assert!(
                pre_logs.contains("storage_permission_denied"),
                "expected storage_permission_denied log: {pre_logs}"
            );
            assert!(
                pre_logs.contains("WARN"),
                "missing_object_reported_as_not_found=false should log WARN: {pre_logs}"
            );
            assert_eq!(find_file_row(&ctx, missing_pid).await.status, "pending");

            execute(
                &ctx,
                "UPDATE speaker_submission_files SET upload_expires_at = NOW() - INTERVAL '2 hours' WHERE pid = $1",
                vec![missing_uuid.into()],
            )
            .await;

            log_capture::start();
            let (exp_st, exp_body, _) =
                complete_upload_via_api(&request, &speaker_token, &sub_missing, missing_pid).await;
            let exp_logs = log_capture::stop();
            assert_eq!(exp_st, 409, "expected 409 upload_expired: {exp_body}");
            assert_eq!(exp_body["error"], "upload_expired");
            assert!(
                !exp_logs.contains("storage_permission_denied"),
                "expired complete_upload must not call storage: {exp_logs}"
            );

            let cleanup = submission_files::run_cleanup(&ctx)
                .await
                .expect("run_cleanup under Policy B2");
            assert_eq!(cleanup.probe, Some(ProbeOutcome::Ok));
            assert!(cleanup.expired_pending >= 1);

            best_effort_delete_objects(&ctx, &[&ok_key, PROBE_SENTINEL_KEY]).await;
        })
        .await;
    }
}
