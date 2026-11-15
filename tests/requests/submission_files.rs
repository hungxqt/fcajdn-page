//! Live local MinIO object-storage integration tests (Task 4, design 4.5 & 8.8).
//!
//! Connects to the real MinIO service at `http://127.0.0.1:9000` (bucket `event-platform-test`,
//! credentials `minioadmin` / `minioadmin`) and exercises the full presentation-file lifecycle:
//! upload init -> HTTP PUT to MinIO -> completion verification -> presigned GET download ->
//! replace/supersede -> delete -> BOLA/authz -> error paths -> scheduled cleanup & probe.

use std::{env, net::TcpListener, path::Path};

use axum::http::header::{CACHE_CONTROL, RETRY_AFTER};
use event_platform::{
    app::App,
    models::_entities::{
        speaker_submission_files::{
            self, Column as SubmissionFileColumn, Entity as SubmissionFileEntity,
        },
        users,
    },
    services::submission_files::{
        self, classify_storage_error, CleanupSummary, ProbeOutcome, StorageFailureKind,
    },
};
use loco_rs::{app::AppContext, boot::run_task, task, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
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
