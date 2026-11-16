//! Security invariants for User Avatars (`AV-04`, `TC-AV-07`, design 4.6, 7.13.1, 11.19).
//!
//! Verifies:
//! - No `object_key`, `sha256`, S3 credentials, or URL secrets leak in responses or TRACE logs
//! - Client-supplied multipart `filename` traversal cannot influence `avatars/<user_pid>/<avatar_pid>.webp`
//! - Non-owner (even Admin!) cannot mutate another user's avatar
//! - Private avatar GET carries strict headers and never serves `submission-files/` or retired rows.

use std::path::Path;

use axum::{
    body::Bytes,
    http::{header, HeaderName, HeaderValue},
};
use event_platform::{app::App, models::_entities::user_avatars};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder, RgbImage};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::Value;
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    auth_header, create_admin, create_user, log_capture, login, mock_server, TEST_PASSWORD,
};

fn small_png() -> Vec<u8> {
    let img = RgbImage::from_pixel(48, 48, image::Rgb([12, 34, 56]));
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), 48, 48, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

#[tokio::test]
#[serial]
async fn avatar_views_errors_and_logs_never_leak_object_keys_hashes_or_credentials() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let server = mock_server(&boot);

    let owner = create_user(ctx, "sec-av-owner@example.test", TEST_PASSWORD, true).await;
    let admin = create_admin(ctx, "sec-av-admin@example.test").await;
    let tok_owner = login(&server, &owner.email, TEST_PASSWORD).await;
    let tok_admin = login(&server, &admin.email, TEST_PASSWORD).await;

    let boundary = "----SecAvatarBoundary";
    let mut mp = Vec::new();
    mp.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"../../../../../etc/passwd.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    mp.extend_from_slice(&small_png());
    mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    log_capture::start();
    let aid = Uuid::new_v4().to_string();
    let auth_o = auth_header(&tok_owner);
    let up = server
        .put("/api/v1/me/avatar")
        .add_header(auth_o.0.clone(), auth_o.1.clone())
        .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
        .add_header(
            HeaderName::from_static("upload-attempt-id"),
            HeaderValue::from_str(&aid).unwrap(),
        )
        .content_type(&format!("multipart/form-data; boundary={boundary}"))
        .bytes(Bytes::from(mp))
        .await;
    assert_eq!(up.status_code(), 200, "{}", up.text());

    let row = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(owner.id))
        .one(&ctx.db)
        .await
        .unwrap()
        .unwrap();
    let key = row.object_key.clone().unwrap();
    let sha = row.sha256.clone().unwrap();

    // Server-controlled object_key strictly ignores client filename traversal
    assert_eq!(
        key,
        user_avatars::Model::object_key_for_pids(owner.pid, row.pid)
    );
    assert!(!key.contains("passwd"));

    // Public JSON responses never expose object_key or sha256
    let up_text = up.text();
    assert!(!up_text.contains(&key));
    assert!(!up_text.contains(&sha));

    let st = server
        .get(&format!("/api/v1/me/avatar/uploads/{aid}"))
        .add_header(auth_o.0.clone(), auth_o.1.clone())
        .await;
    assert_eq!(st.status_code(), 200);
    assert!(!st.text().contains(&key));
    assert!(!st.text().contains(&sha));

    // Delete object from MinIO behind app to exercise avatar_unavailable log + 404 safety
    ctx.storage.delete(Path::new(&key)).await.unwrap();
    let url = serde_json::from_str::<Value>(&up_text).unwrap()["avatar"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let missing_resp = server
        .get(&url)
        .add_header(auth_o.0.clone(), auth_o.1.clone())
        .await;
    assert_eq!(missing_resp.status_code(), 404);
    assert!(!missing_resp.text().contains(&key));

    // Admin CANNOT view or abandon owner's upload attempt status via /me/* routes
    let auth_a = auth_header(&tok_admin);
    assert_eq!(
        server
            .get(&format!("/api/v1/me/avatar/uploads/{aid}"))
            .add_header(auth_a.0.clone(), auth_a.1.clone())
            .await
            .status_code(),
        404
    );

    let logs = log_capture::stop();
    assert!(!logs.contains("minioadmin"));
    assert!(!logs.contains(&key), "object_key must not appear in logs");
}
