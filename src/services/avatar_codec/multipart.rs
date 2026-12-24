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

const PHOTO_TEXT_FIELD_MAX_BYTES: usize = 4096;

/// Parsed multipart payload for event photo uploads (`file` + optional metadata parts).
#[derive(Debug)]
pub struct PhotoMultipartPayload {
    pub image: MultipartAvatarPayload,
    pub caption: Option<String>,
    pub alt_text: Option<String>,
    pub is_featured: Option<bool>,
}

async fn read_bounded_field_bytes(
    field: &mut axum::extract::multipart::Field<'_>,
    max_len: usize,
    over_limit_err: impl FnOnce() -> AppError,
) -> Result<Vec<u8>, AppError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = field.chunk().await.map_err(|e| map_multipart_err(&e))? {
        let new_len = bytes.len().saturating_add(chunk.len());
        if new_len > max_len {
            return Err(over_limit_err());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn decode_text_field(
    raw_bytes: Vec<u8>,
    field_name: &'static str,
) -> Result<Option<String>, AppError> {
    let raw = String::from_utf8(raw_bytes).map_err(|_| {
        AppError::validation(field_name, "invalid_utf8", "Must be valid UTF-8 text.")
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::validation(
            field_name,
            "control_characters",
            "Must be a single line without control characters.",
        ));
    }
    if trimmed.chars().count() > 300 {
        return Err(AppError::validation(
            field_name,
            "length",
            "Must not exceed 300 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Stream a `multipart/form-data` body expecting `file` and optional `caption`, `alt_text`, and `is_featured` parts.
pub async fn read_photo_upload_parts(
    req: Request,
    ctx: &AppContext,
    max_size_bytes: usize,
) -> Result<PhotoMultipartPayload, AppError> {
    let mut multipart = Multipart::from_request(req, ctx)
        .await
        .map_err(|e| map_multipart_rejection(&e))?;

    let mut image: Option<MultipartAvatarPayload> = None;
    let mut seen_caption = false;
    let mut seen_alt_text = false;
    let mut seen_is_featured = false;
    let mut caption: Option<String> = None;
    let mut alt_text: Option<String> = None;
    let mut is_featured: Option<bool> = None;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| map_multipart_err(&e))?
    {
        match field.name() {
            Some("file") => {
                if image.is_some() {
                    return Err(AppError::InvalidRequest(
                        "multiple file parts are not allowed".to_string(),
                    ));
                }
                let declared_mime = parse_declared_mime(field.content_type())?;
                let bytes = read_bounded_field_bytes(&mut field, max_size_bytes, || {
                    AppError::PayloadTooLarge
                })
                .await?;
                image = Some(MultipartAvatarPayload {
                    declared_mime,
                    bytes,
                });
            }
            Some("caption") => {
                if seen_caption {
                    return Err(AppError::InvalidRequest(
                        "duplicate caption part".to_string(),
                    ));
                }
                seen_caption = true;
                let bytes =
                    read_bounded_field_bytes(&mut field, PHOTO_TEXT_FIELD_MAX_BYTES, || {
                        AppError::validation("caption", "length", "Must not exceed 300 characters.")
                    })
                    .await?;
                caption = decode_text_field(bytes, "caption")?;
            }
            Some("alt_text") => {
                if seen_alt_text {
                    return Err(AppError::InvalidRequest(
                        "duplicate alt_text part".to_string(),
                    ));
                }
                seen_alt_text = true;
                let bytes =
                    read_bounded_field_bytes(&mut field, PHOTO_TEXT_FIELD_MAX_BYTES, || {
                        AppError::validation(
                            "alt_text",
                            "length",
                            "Must not exceed 300 characters.",
                        )
                    })
                    .await?;
                alt_text = decode_text_field(bytes, "alt_text")?;
            }
            Some("is_featured") => {
                if seen_is_featured {
                    return Err(AppError::InvalidRequest(
                        "duplicate is_featured part".to_string(),
                    ));
                }
                seen_is_featured = true;
                let bytes =
                    read_bounded_field_bytes(&mut field, PHOTO_TEXT_FIELD_MAX_BYTES, || {
                        AppError::validation(
                            "is_featured",
                            "invalid",
                            "is_featured must be true or false.",
                        )
                    })
                    .await?;
                let raw = String::from_utf8(bytes).map_err(|_| {
                    AppError::validation(
                        "is_featured",
                        "invalid",
                        "is_featured must be true or false.",
                    )
                })?;
                let trimmed = raw.trim().to_ascii_lowercase();
                is_featured = match trimmed.as_str() {
                    "" => None,
                    "true" | "1" => Some(true),
                    "false" | "0" => Some(false),
                    _ => {
                        return Err(AppError::validation(
                            "is_featured",
                            "invalid",
                            "is_featured must be true or false.",
                        ));
                    }
                };
            }
            _ => {
                return Err(AppError::InvalidRequest(
                    "unexpected multipart field".to_string(),
                ));
            }
        }
    }

    let image = image.ok_or_else(|| AppError::InvalidRequest("missing file part".to_string()))?;
    Ok(PhotoMultipartPayload {
        image,
        caption,
        alt_text,
        is_featured,
    })
}

/// One uploaded part of [`read_single_upload_part`]: its declared base MIME type (lowercase, one
/// of the accepted values), the part's file name as sent, and its bytes.
#[derive(Debug)]
pub struct UploadPart {
    pub content_type: &'static str,
    pub filename: Option<String>,
    pub bytes: Vec<u8>,
}

/// Stream a `multipart/form-data` body expecting exactly one part named `file` whose declared
/// MIME type is one of `accept` (generic counterpart of [`read_single_avatar_part`]).
///
/// Rejects missing/extra/unknown parts with `400 invalid_request`, a missing or unlisted part
/// MIME with `415 unsupported_media_type`, and a part over `max_size_bytes` (or a body over the
/// route limit) with `413 payload_too_large`.
pub async fn read_single_upload_part(
    req: Request,
    ctx: &AppContext,
    max_size_bytes: usize,
    accept: &[&'static str],
) -> Result<UploadPart, AppError> {
    let mut multipart = Multipart::from_request(req, ctx)
        .await
        .map_err(|e| map_multipart_rejection(&e))?;

    let mut part: Option<UploadPart> = None;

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
        if part.is_some() {
            return Err(AppError::InvalidRequest(
                "multiple file parts are not allowed".to_string(),
            ));
        }
        let declared = field
            .content_type()
            .and_then(|raw| raw.split(';').next())
            .map(|base| base.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let content_type = accept
            .iter()
            .copied()
            .find(|candidate| *candidate == declared)
            .ok_or(AppError::UnsupportedMediaType)?;
        let filename = field.file_name().map(ToOwned::to_owned);
        let bytes =
            read_bounded_field_bytes(&mut field, max_size_bytes, || AppError::PayloadTooLarge)
                .await?;
        part = Some(UploadPart {
            content_type,
            filename,
            bytes,
        });
    }

    part.ok_or_else(|| AppError::InvalidRequest("missing file part".to_string()))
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
        let bytes =
            read_bounded_field_bytes(&mut field, max_size_bytes, || AppError::PayloadTooLarge)
                .await?;

        payload = Some(MultipartAvatarPayload {
            declared_mime,
            bytes,
        });
    }

    payload.ok_or_else(|| AppError::InvalidRequest("missing file part".to_string()))
}
