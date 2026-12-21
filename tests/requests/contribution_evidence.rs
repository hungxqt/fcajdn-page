//! Contribution evidence upload and download (ADR-056, FEAT-003; design 2.4 AC 35, 4.7
//! "Upload", 5.2; plan R3-2 and R3-5), plus the deploy and runbook wiring of the
//! `contribution-evidence/` prefix.

use std::path::Path;

use axum::{body::Bytes, http::header};
use event_platform::app::App;
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbImage};
use loco_rs::{
    app::{AppContext, Hooks},
    config::{AwsStorageConfig, StorageConfig},
    testing::prelude::*,
    TestServer,
};
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::admin_contributions::{
        admin_with, json_body, key, pending_evidence, proof, special, write, BASE,
    },
    services::contributions_reconcile::scalar_i64,
    support::{
        create_user, execute, mock_server, TestRequestSessionExt, TestSession, TEST_PASSWORD,
    },
};

const BOUNDARY: &str = "----ContributionEvidenceBoundary4f2a";

fn multipart_file(filename: &str, content_type: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r
Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r
Content-Type: {content_type}\r
\r
"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(
        format!(
            "\r
--{BOUNDARY}--\r
"
        )
        .as_bytes(),
    );
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// A PNG of pseudo-random pixels: noise barely compresses, so the file is about `w * h * 3`.
fn noise_png(w: u32, h: u32) -> Vec<u8> {
    let mut state: u32 = 0x9E37_79B9;
    let img = RgbImage::from_fn(w, h, |_, _| {
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state & 0xFF) as u8
        };
        image::Rgb([next(), next(), next()])
    });
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

async fn upload(
    server: &TestServer,
    session: &TestSession,
    content_type: &str,
    body: Vec<u8>,
) -> axum_test::TestResponse {
    server
        .post(&format!("{BASE}/evidence"))
        .with_session(session)
        .content_type(content_type)
        .bytes(Bytes::from(body))
        .await
}

fn header_str(response: &axum_test::TestResponse, name: header::HeaderName) -> String {
    response
        .maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
        .unwrap_or_default()
}

async fn evidence_row(ctx: &AppContext, pid: &str) -> Value {
    let row = ctx
        .db
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "SELECT status, content_type, size_bytes, sha256, object_key, original_filename,
                    expires_at > now() + interval '55 minutes' AS expires_in_an_hour
               FROM contribution_evidence WHERE pid = $1::uuid",
            [pid.into()],
        ))
        .await
        .unwrap()
        .expect("evidence row");
    json!({
        "status": row.try_get::<String>("", "status").unwrap(),
        "content_type": row.try_get::<String>("", "content_type").unwrap(),
        "size_bytes": row.try_get::<i64>("", "size_bytes").unwrap(),
        "sha256": row.try_get::<String>("", "sha256").unwrap(),
        "object_key": row.try_get::<String>("", "object_key").unwrap(),
        "original_filename": row.try_get::<Option<String>>("", "original_filename").unwrap(),
        "expires_in_an_hour": row.try_get::<bool>("", "expires_in_an_hour").unwrap(),
    })
}

// ---------------------------------------------------------------------------------------------
// AC 35: upload, normalization, limits and download.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac35_a_large_png_is_stored_as_a_bounded_webp_and_downloads_as_an_attachment() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = mock_server(&boot);
    let (_admin, session) = admin_with(
        &server,
        &ctx,
        "lb-ev-a@example.test",
        &["contributions.manage"],
    )
    .await;

    let png = noise_png(2560, 700);
    assert!(png.len() > 5 * 1024 * 1024, "{} bytes", png.len());
    let (ct, body) = multipart_file("receipt.png", "image/png", &png);
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 201, "{}", response.text());
    assert_eq!(header_str(&response, header::CACHE_CONTROL), "no-store");
    let view = json_body(&response.text());
    assert_eq!(view["status"], "pending");
    assert_eq!(view["content_type"], "image/webp");
    assert_eq!(view["original_filename"], "receipt.webp");
    let pid = view["id"].as_str().unwrap().to_string();

    let row = evidence_row(&ctx, &pid).await;
    assert_eq!(row["status"], "pending");
    assert_eq!(row["content_type"], "image/webp");
    assert_eq!(row["object_key"], format!("contribution-evidence/{pid}"));
    assert_eq!(row["expires_in_an_hour"], true);

    let stored: Vec<u8> = ctx
        .storage
        .download(Path::new(row["object_key"].as_str().unwrap()))
        .await
        .expect("stored object");
    assert_eq!(&stored[0..4], b"RIFF");
    assert_eq!(&stored[8..12], b"WEBP");
    assert_eq!(i64::try_from(stored.len()).unwrap(), row["size_bytes"]);
    let decoded = image::load_from_memory(&stored).expect("decode the stored WebP");
    assert!(decoded.width().max(decoded.height()) <= 1920);
    assert_eq!(decoded.width(), 1920);

    // The download needs `view`; the uploader holds `manage`, which includes it.
    let download = server
        .get(&format!("{BASE}/evidence/{pid}"))
        .with_session(&session)
        .await;
    assert_eq!(download.status_code(), 200);
    assert_eq!(header_str(&download, header::CONTENT_TYPE), "image/webp");
    assert_eq!(
        header_str(&download, header::CONTENT_DISPOSITION),
        format!("attachment; filename=\"evidence-{pid}.webp\"; filename*=UTF-8''receipt.webp")
    );
    assert_eq!(
        header_str(&download, header::X_CONTENT_TYPE_OPTIONS),
        "nosniff"
    );
    assert_eq!(
        header_str(&download, header::CACHE_CONTROL),
        "private, no-store"
    );
    assert_eq!(download.as_bytes().to_vec(), stored);

    // A pending file is visible to its uploader only; unknown ids are not probeable.
    let (_other, other_session) = admin_with(
        &server,
        &ctx,
        "lb-ev-a2@example.test",
        &["contributions.view"],
    )
    .await;
    let foreign = server
        .get(&format!("{BASE}/evidence/{pid}"))
        .with_session(&other_session)
        .await;
    assert_eq!(foreign.status_code(), 404);
    assert_eq!(json_body(&foreign.text())["error"], "evidence_not_found");
    let bogus = server
        .get(&format!("{BASE}/evidence/not-a-uuid"))
        .with_session(&other_session)
        .await;
    assert_eq!(bogus.status_code(), 404);
}

#[tokio::test]
#[serial]
async fn ac35_a_fake_pdf_is_refused_and_a_real_one_is_kept_as_uploaded() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = mock_server(&boot);
    let (_admin, session) = admin_with(
        &server,
        &ctx,
        "lb-ev-b@example.test",
        &["contributions.manage"],
    )
    .await;

    let (ct, body) = multipart_file("minutes.pdf", "application/pdf", b"<html>not a pdf</html>");
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 400, "{}", response.text());
    let err = json_body(&response.text());
    assert_eq!(err["errors"]["file"][0]["code"], "invalid_content");

    let (ct, body) = multipart_file("notes.txt", "text/plain", b"hello");
    assert_eq!(
        upload(&server, &session, &ct, body).await.status_code(),
        415
    );

    let pdf = b"%PDF-1.7
%test evidence
"
    .to_vec();
    let (ct, body) = multipart_file("C:\\fakepath\\minutes.pdf", "application/pdf", &pdf);
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 201, "{}", response.text());
    let view = json_body(&response.text());
    assert_eq!(view["content_type"], "application/pdf");
    assert_eq!(view["original_filename"], "minutes.pdf");
    let row = evidence_row(&ctx, view["id"].as_str().unwrap()).await;
    let stored: Vec<u8> = ctx
        .storage
        .download(Path::new(row["object_key"].as_str().unwrap()))
        .await
        .unwrap();
    assert_eq!(stored, pdf);
    assert_eq!(
        row["sha256"],
        hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&pdf))
    );
}

#[tokio::test]
#[serial]
async fn ac35_an_11_mib_body_answers_413_with_the_evidence_code() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = mock_server(&boot);
    let (_admin, session) = admin_with(
        &server,
        &ctx,
        "lb-ev-c@example.test",
        &["contributions.manage"],
    )
    .await;

    let (ct, body) = multipart_file("big.pdf", "application/pdf", &vec![b'%'; 11 * 1024 * 1024]);
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 413);
    assert_eq!(
        json_body(&response.text())["error"],
        "contribution_evidence_payload_too_large"
    );

    // A part over 10 MiB inside a body under the route limit gets the same code.
    let (ct, body) = multipart_file("big.pdf", "application/pdf", &vec![b'%'; 10_485_761]);
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 413);
    assert_eq!(
        json_body(&response.text())["error"],
        "contribution_evidence_payload_too_large"
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM contribution_evidence",
            Vec::new()
        )
        .await,
        0
    );
}

#[tokio::test]
#[serial]
async fn uploads_need_manage_and_downloads_need_view() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = mock_server(&boot);
    let (ct, body) = multipart_file("m.pdf", "application/pdf", b"%PDF-1.4");
    let guest = server
        .get(&format!("{BASE}/evidence/{}", Uuid::nil()))
        .await;
    assert_eq!(guest.status_code(), 401);

    let (viewer_user, viewer) = admin_with(
        &server,
        &ctx,
        "lb-ev-d@example.test",
        &["contributions.view"],
    )
    .await;
    let response = upload(&server, &viewer, &ct, body.clone()).await;
    assert_eq!(response.status_code(), 403);
    assert_eq!(
        json_body(&response.text())["error"],
        "contribution_capability_required"
    );

    let (_none, none) = admin_with(&server, &ctx, "lb-ev-e@example.test", &[]).await;
    let pid = pending_evidence(&ctx, viewer_user.id, 30).await;
    let response = server
        .get(&format!("{BASE}/evidence/{pid}"))
        .with_session(&none)
        .await;
    assert_eq!(response.status_code(), 403);
}

// ---------------------------------------------------------------------------------------------
// R3-2: the row is written before the object; a failed put leaves an expired row and a 503.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn r3_2_a_failed_put_leaves_an_expired_row_and_answers_503() {
    let boot = boot_test::<App>().await.unwrap();
    let mut ctx = boot.app_context.clone();
    // Nothing listens on port 1: every storage call is refused.
    ctx.config.storage = StorageConfig::Aws(AwsStorageConfig {
        bucket: "event-platform-test".to_string(),
        region: "us-east-1".to_string(),
        endpoint: Some("http://127.0.0.1:1".to_string()),
        access_key_id: Some("ak".to_string()),
        secret_access_key: Some("sk".to_string()),
        session_token: None,
    });
    let router = App::routes(&ctx)
        .to_router::<App>(ctx.clone(), axum::Router::new())
        .expect("router");
    let router = App::after_routes(router, &ctx).await.expect("after_routes");
    let server = TestServer::builder()
        .mock_transport()
        .build(router)
        .expect("server");
    let (_admin, session) = admin_with(
        &server,
        &ctx,
        "lb-ev-f@example.test",
        &["contributions.manage"],
    )
    .await;

    let (ct, body) = multipart_file("m.pdf", "application/pdf", b"%PDF-1.4 evidence");
    let response = upload(&server, &session, &ct, body).await;
    assert_eq!(response.status_code(), 503, "{}", response.text());
    assert_eq!(json_body(&response.text())["error"], "service_unavailable");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM contribution_evidence WHERE status = 'expired'",
            Vec::new()
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM contribution_evidence WHERE status <> 'expired'",
            Vec::new()
        )
        .await,
        0
    );
}

// ---------------------------------------------------------------------------------------------
// R3-5: an attach stats the object first; a row without its object is not attachable.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn r3_5_an_upload_is_attachable_and_a_row_without_its_object_is_not() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-ev-g@example.test",
            &["contributions.manage"],
        )
        .await;
        let member = create_user(&ctx, "lb-ev-g-member@example.test", TEST_PASSWORD, true).await;
        let path = format!("/members/{}/entries", member.pid);

        // A pending row whose object was never written (or is gone).
        execute(
            &ctx,
            "INSERT INTO contribution_evidence (pid, uploaded_by, evidence_type, object_key,
                 content_type, size_bytes, sha256, status, expires_at)
             VALUES ('6f0c5e9e-6d1b-4c55-9a57-000000000001', $1, 'file',
                     'contribution-evidence/6f0c5e9e-6d1b-4c55-9a57-000000000001',
                     'application/pdf', 10, repeat('b', 64), 'pending', now() + interval '30 minutes')",
            vec![admin.id.into()],
        )
        .await;
        let token = proof(&request, &session).await;
        let mut body = special(10, None, &key());
        body["evidence"] = json!([{ "evidence_id": "6f0c5e9e-6d1b-4c55-9a57-000000000001" }]);
        let response = write(&request, &session, &path, &body, Some(&token)).await;
        assert_eq!(response.status_code(), 404, "{}", response.text());
        assert_eq!(json_body(&response.text())["error"], "evidence_not_found");
        assert_eq!(
            scalar_i64(&ctx, "SELECT COUNT(*)::bigint FROM contribution_operations", Vec::new())
                .await,
            0
        );

        let own = pending_evidence(&ctx, admin.id, 30).await;
        let mut body = special(10, None, &key());
        body["evidence"] = json!([{ "evidence_id": own }]);
        let response = write(&request, &session, &path, &body, Some(&token)).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(
            scalar_i64(
                &ctx,
                "SELECT COUNT(*)::bigint FROM contribution_evidence
                  WHERE status = 'attached' AND pid = $1",
                vec![own.into()]
            )
            .await,
            1
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 35: deploy wiring of the prefix and the route limit.
// ---------------------------------------------------------------------------------------------

fn repo_file(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn ac35_nginx_has_the_evidence_location_with_the_10_mib_limit() {
    let template = repo_file("deploy/nginx/nginx.conf.template");
    let start = template
        .find("location = /api/v1/admin/contributions/evidence {")
        .expect("evidence location");
    let block = &template[start..start + template[start..].find("\n    }").unwrap()];
    for directive in [
        "client_max_body_size 10551296;",
        "proxy_request_buffering on;",
        "limit_req zone=api burst=${PROXY_API_BURST} nodelay;",
        "error_page 429 = @rate_limited;",
        "include /etc/nginx/snippets/api-headers.conf;",
        "proxy_pass http://api_upstream;",
    ] {
        assert!(block.contains(directive), "missing {directive}: {block}");
    }
}

#[test]
fn ac35_both_storage_policies_and_both_runbooks_list_the_evidence_prefix() {
    for compose in [
        "deploy/docker-compose.prod.yml",
        "deploy/docker-compose.dev.yml",
    ] {
        let text = repo_file(compose);
        assert!(
            text.contains("\"arn:aws:s3:::$${STORAGE_BUCKET}/contribution-evidence/*\""),
            "{compose} lacks contribution-evidence/* in the minio-init policy"
        );
    }
    let go_live = repo_file("docs/runbooks/go-live-checklist.md");
    assert!(go_live.contains("`arn:aws:s3:::<bucket>/contribution-evidence/*`"));
    let restore = repo_file("docs/runbooks/db-restore.md");
    assert!(restore.contains("The same quarantine rule covers `contribution-evidence/`"));
    assert!(restore.contains("`event-photos/`, or `contribution-evidence/`"));
    assert_eq!(
        event_platform::settings::CONTRIBUTION_EVIDENCE_OBJECT_PREFIX,
        "contribution-evidence/"
    );
}
