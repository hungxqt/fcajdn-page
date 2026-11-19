use axum::{
    extract::{
        multipart::{MultipartError, MultipartRejection},
        FromRequest, Multipart, Request,
    },
    http::StatusCode,
};
use loco_rs::app::AppContext;

use super::{DeclaredImageMime, MultipartAvatarPayload};
use crate::errors::AppError;

pub fn parse_declared_mime(raw: Option<&str>) -> Result<DeclaredImageMime, AppError> {
    let Some(raw_ct) = raw else {
        return Err(AppError::UnsupportedMediaType);
    };
    let base = raw_ct
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "image/jpeg" => Ok(DeclaredImageMime::Jpeg),
        "image/png" => Ok(DeclaredImageMime::Png),
        "image/webp" => Ok(DeclaredImageMime::Webp),
        _ => Err(AppError::UnsupportedMediaType),
    }
}

fn is_length_limit_in_chain(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        let msg = e.to_string();
        if msg.contains("length limit exceeded") || msg.contains("Request payload is too large") {
            return true;
        }
        cur = e.source();
    }
    false
}

fn map_multipart_rejection(err: &MultipartRejection) -> AppError {
    if err.status() == StatusCode::PAYLOAD_TOO_LARGE || is_length_limit_in_chain(err) {
        AppError::PayloadTooLarge
    } else {
        AppError::InvalidRequest(format!("invalid multipart request: {}", err.body_text()))
    }
}

fn map_multipart_err(err: &MultipartError) -> AppError {
    if err.status() == StatusCode::PAYLOAD_TOO_LARGE || is_length_limit_in_chain(err) {
        AppError::PayloadTooLarge
    } else {
        AppError::InvalidRequest(format!("malformed multipart stream: {}", err.body_text()))
    }
}

/// Stream a `multipart/form-data` body expecting exactly one part named `file`.
///
/// Rejects missing/extra/unknown parts with `400 invalid_request`, unsupported/missing part MIME
/// with `415 unsupported_media_type`, and payloads exceeding `max_size_bytes` with `413
/// payload_too_large` without trusting `filename` or `Content-Length`.
pub async fn read_single_avatar_part(
    req: Request,
    ctx: &AppContext,
    max_size_bytes: usize,
) -> Result<MultipartAvatarPayload, AppError> {
    let mut multipart = Multipart::from_request(req, ctx)
        .await
        .map_err(|e| map_multipart_rejection(&e))?;

    let mut payload: Option<MultipartAvatarPayload> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| map_multipart_err(&e))?
    {
        if field.name() != Some("file") {
            return Err(AppError::InvalidRequest(
                "unexpected multipart field".to_string(),
            ));
        }
        if payload.is_some() {
            return Err(AppError::InvalidRequest(
                "multiple file parts are not allowed".to_string(),
            ));
        }

        let declared_mime = parse_declared_mime(field.content_type())?;
        let mut bytes = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(|e| map_multipart_err(&e))? {
            let new_len = bytes.len().saturating_add(chunk.len());
            if new_len > max_size_bytes {
                return Err(AppError::PayloadTooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }

        payload = Some(MultipartAvatarPayload {
            declared_mime,
            bytes,
        });
    }

    payload.ok_or_else(|| AppError::InvalidRequest("missing file part".to_string()))
}
