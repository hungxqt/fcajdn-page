//! Bounded pure-Rust avatar validation, decoding, normalization, and WebP encoding
//! (design 3.10, 4.6, 8.13, 11.19).
//!
//! Enforces:
//! - Single multipart part `file` with streaming byte limit (`max_size_bytes` = 2 MiB)
//! - Strict match across declared MIME (`image/jpeg` / `image/png` / `image/webp`), magic
//!   signature, container framing (no trailing bytes / polyglots / truncation), and format decoder
//! - Single-frame only (rejects APNG, animated WebP, MJPEG, multi-frame JPEG)
//! - Pre-allocation dimension (`32..=4096`), pixel (`<= 16,777,216`), and memory (`<= 128 MiB`) caps
//! - Process-wide decode concurrency semaphore (`decode_concurrency = 2`) with bounded wait
//! - EXIF orientation application, ICC -> sRGB conversion, alpha preservation, aspect-ratio
//!   downscale to `<= 512x512` (never upscaling), complete metadata stripping, lossless WebP
//!   encoding, and SHA-256 lowercase hex digest.

use std::{
    io::Cursor,
    sync::{Arc, Mutex},
    time::Instant,
};

use axum::{
    extract::{
        multipart::{MultipartError, MultipartRejection},
        FromRequest, Multipart, Request,
    },
    http::StatusCode,
};
use image::{
    codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder, webp::WebPEncoder},
    imageops::FilterType,
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError, Limits, RgbImage,
    RgbaImage,
};
use loco_rs::app::AppContext;
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::{
    errors::AppError,
    settings::{AvatarsSettings, EventBannersSettings},
};

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_IEND_CRC: [u8; 4] = [0xAE, 0x42, 0x60, 0x82];
const JPEG_MAGIC: [u8; 3] = [0xFF, 0xD8, 0xFF];

/// Process-wide decode semaphore cache keyed by configured concurrency so tests that override
/// `decode_concurrency` get an exact-sized semaphore without restarting the process.
static DECODE_SEMAPHORE_STATE: Mutex<Option<(usize, Arc<Semaphore>)>> = Mutex::new(None);

#[must_use]
pub fn decode_semaphore(concurrency: usize) -> Arc<Semaphore> {
    let cap = concurrency.max(1);
    let mut guard = DECODE_SEMAPHORE_STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((cached_cap, sem)) = guard.as_ref() {
        if *cached_cap == cap {
            return Arc::clone(sem);
        }
    }
    let sem = Arc::new(Semaphore::new(cap));
    *guard = Some((cap, Arc::clone(&sem)));
    sem
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredImageMime {
    Jpeg,
    Png,
    Webp,
}

impl DeclaredImageMime {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
        }
    }
}

#[derive(Debug)]
pub struct MultipartAvatarPayload {
    pub declared_mime: DeclaredImageMime,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct NormalizedAvatar {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub size_bytes: usize,
    pub content_type: &'static str,
    pub sha256: String,
}

pub type MultipartImagePayload = MultipartAvatarPayload;
pub type NormalizedImage = NormalizedAvatar;

const DEFAULT_DECODE_CONCURRENCY: usize = 2;
const DEFAULT_MAX_PIXELS: u64 = 16_777_216;
const DEFAULT_DECODE_MEMORY_BYTES: usize = 134_217_728;

/// Target normalization & safety bounds shared by avatars (`512x512`) and event cover banners
/// (`1280x720`, Finding 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageDecodeSpec {
    pub min_width: u32,
    pub min_height: u32,
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub output_max_width: u32,
    pub output_max_height: u32,
    pub decode_memory_bytes: usize,
    pub max_output_bytes: usize,
    pub dimensions_error_message: &'static str,
}

impl ImageDecodeSpec {
    #[must_use]
    pub fn from_avatars(settings: &AvatarsSettings) -> Self {
        Self {
            min_width: settings.min_dimension,
            min_height: settings.min_dimension,
            max_dimension: settings.max_dimension,
            max_pixels: settings.max_pixels,
            output_max_width: settings.output_max_dimension,
            output_max_height: settings.output_max_dimension,
            decode_memory_bytes: settings.decode_memory_bytes,
            max_output_bytes: usize::try_from(settings.max_size_bytes).unwrap_or(0),
            dimensions_error_message:
                "Kích thước mỗi chiều của ảnh phải nằm trong khoảng từ 32 đến 4096 pixel.",
        }
    }

    #[must_use]
    pub fn from_event_banners(settings: &EventBannersSettings) -> Self {
        Self {
            min_width: settings.min_width,
            min_height: settings.min_height,
            max_dimension: settings.max_dimension,
            max_pixels: DEFAULT_MAX_PIXELS,
            output_max_width: settings.output_max_width,
            output_max_height: settings.output_max_height,
            decode_memory_bytes: DEFAULT_DECODE_MEMORY_BYTES,
            max_output_bytes: usize::try_from(settings.max_size_bytes).unwrap_or(0),
            dimensions_error_message:
                "Kích thước banner sự kiện phải tối thiểu 320x180 và tối đa 4096x4096 pixel.",
        }
    }
}

fn file_validation_error(code: &'static str, message: &'static str) -> AppError {
    AppError::validation("file", code, message)
}

fn dimensions_error(spec: &ImageDecodeSpec) -> AppError {
    AppError::validation_with_params(
        "file",
        "dimensions_out_of_range",
        spec.dimensions_error_message,
        serde_json::json!({
            "min_width": spec.min_width,
            "min_height": spec.min_height,
            "min_dimension": spec.min_width.min(spec.min_height),
            "max_dimension": spec.max_dimension,
            "max_pixels": spec.max_pixels,
        }),
    )
}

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

fn is_truncated_magic_prefix(declared: DeclaredImageMime, bytes: &[u8]) -> bool {
    match declared {
        DeclaredImageMime::Jpeg => {
            !bytes.is_empty() && bytes.len() < JPEG_MAGIC.len() && JPEG_MAGIC.starts_with(bytes)
        }
        DeclaredImageMime::Png => {
            !bytes.is_empty() && bytes.len() < PNG_MAGIC.len() && PNG_MAGIC.starts_with(bytes)
        }
        DeclaredImageMime::Webp => {
            !bytes.is_empty()
                && bytes.len() < 12
                && (bytes.len() <= 4 && b"RIFF".starts_with(bytes)
                    || (bytes.len() > 4
                        && bytes.starts_with(b"RIFF")
                        && (bytes.len() <= 8 || b"WEBP".starts_with(&bytes[8..]))))
        }
    }
}

fn sniff_magic_mime(bytes: &[u8]) -> Option<DeclaredImageMime> {
    if bytes.starts_with(&JPEG_MAGIC) {
        Some(DeclaredImageMime::Jpeg)
    } else if bytes.starts_with(&PNG_MAGIC) {
        Some(DeclaredImageMime::Png)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(DeclaredImageMime::Webp)
    } else {
        None
    }
}

/// Validate magic signature against declared MIME and enforce strict container framing (rejects
/// trailing bytes outside container, truncated files, polyglots, and multi-frame/animated chunks).
pub fn validate_declared_container(
    declared: DeclaredImageMime,
    bytes: &[u8],
) -> Result<(), AppError> {
    if bytes.is_empty() {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp ảnh rỗng hoặc không hợp lệ.",
        ));
    }

    match sniff_magic_mime(bytes) {
        Some(actual) if actual == declared => {}
        Some(_) => {
            return Err(file_validation_error(
                "mime_mismatch",
                "Nội dung tệp không khớp với định dạng ảnh JPEG, PNG hoặc WebP.",
            ));
        }
        None => {
            if is_truncated_magic_prefix(declared, bytes) {
                return Err(file_validation_error(
                    "invalid_image",
                    "Tệp ảnh bị cắt cụt hoặc không đầy đủ.",
                ));
            }
            return Err(file_validation_error(
                "mime_mismatch",
                "Nội dung tệp không khớp với định dạng ảnh đã khai báo.",
            ));
        }
    }

    match declared {
        DeclaredImageMime::Png => validate_png_container(bytes),
        DeclaredImageMime::Webp => validate_webp_container(bytes),
        DeclaredImageMime::Jpeg => validate_jpeg_container(bytes),
    }
}

fn validate_png_container(bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() < PNG_MAGIC.len() + 12 {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp PNG không hợp lệ.",
        ));
    }

    let mut pos = PNG_MAGIC.len();
    let mut chunk_index = 0_usize;
    let mut idat_seen = false;

    while pos < bytes.len() {
        let Some(header_end) = pos.checked_add(8) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp PNG không hợp lệ.",
            ));
        };
        if header_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp PNG bị cắt cụt.",
            ));
        }

        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let Some(data_end) = header_end.checked_add(len) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp PNG không hợp lệ.",
            ));
        };
        let Some(crc_end) = data_end.checked_add(4) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp PNG không hợp lệ.",
            ));
        };
        if crc_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp PNG bị cắt cụt.",
            ));
        }

        if chunk_index == 0 && (chunk_type != b"IHDR" || len != 13) {
            return Err(file_validation_error(
                "invalid_image",
                "Header PNG không hợp lệ.",
            ));
        }

        if matches!(chunk_type, b"acTL" | b"fcTL" | b"fdAT") {
            return Err(file_validation_error(
                "animated_image",
                "Không hỗ trợ ảnh động. Vui lòng chọn ảnh tĩnh.",
            ));
        }

        if chunk_type == b"IDAT" {
            idat_seen = true;
        }

        if chunk_type == b"IEND" {
            if len != 0 || !idat_seen || bytes[data_end..crc_end] != PNG_IEND_CRC {
                return Err(file_validation_error(
                    "invalid_image",
                    "Tệp PNG không hợp lệ.",
                ));
            }
            if crc_end != bytes.len() {
                return Err(file_validation_error(
                    "invalid_image",
                    "Tệp PNG chứa dữ liệu dư thừa ngoài container.",
                ));
            }
            return Ok(());
        }

        chunk_index += 1;
        pos = crc_end;
    }

    Err(file_validation_error(
        "invalid_image",
        "Tệp PNG bị thiếu phần kết thúc hợp lệ.",
    ))
}

fn validate_webp_container(bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP không hợp lệ.",
        ));
    }

    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if riff_size < 4 {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP không hợp lệ.",
        ));
    }
    let Some(riff_end) = 8_usize.checked_add(riff_size) else {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP không hợp lệ.",
        ));
    };
    if bytes.len() < riff_end {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP bị cắt cụt.",
        ));
    }
    if bytes.len() > riff_end {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP chứa dữ liệu dư thừa ngoài container.",
        ));
    }

    let mut pos = 12_usize;
    let mut image_chunk_seen = false;
    while pos < bytes.len() {
        let Some(header_end) = pos.checked_add(8) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp WebP không hợp lệ.",
            ));
        };
        if header_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp WebP bị cắt cụt.",
            ));
        }
        let fourcc = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let Some(padded_size) = chunk_size.checked_add(chunk_size & 1) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp WebP không hợp lệ.",
            ));
        };
        let Some(next_pos) = header_end.checked_add(padded_size) else {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp WebP không hợp lệ.",
            ));
        };
        if next_pos > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp WebP bị cắt cụt.",
            ));
        }

        if matches!(fourcc, b"ANIM" | b"ANMF") {
            return Err(file_validation_error(
                "animated_image",
                "Không hỗ trợ ảnh động. Vui lòng chọn ảnh tĩnh.",
            ));
        }
        if matches!(fourcc, b"VP8 " | b"VP8L") {
            if image_chunk_seen {
                return Err(file_validation_error(
                    "animated_image",
                    "Không hỗ trợ ảnh WebP nhiều khung hình.",
                ));
            }
            image_chunk_seen = true;
        }
        pos = next_pos;
    }

    if !image_chunk_seen {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp WebP không có dữ liệu ảnh.",
        ));
    }

    Ok(())
}

fn is_jpeg_sof_marker(marker: u8) -> bool {
    matches!(
        marker,
        0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
    )
}

fn validate_jpeg_container(bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp JPEG không hợp lệ.",
        ));
    }

    let mut pos = 2_usize;
    let mut sof_count = 0_usize;
    let mut sos_count = 0_usize;
    let mut eoi_seen = false;

    while pos < bytes.len() {
        if bytes[pos] != 0xFF {
            return Err(file_validation_error(
                "invalid_image",
                "Cấu trúc marker JPEG không hợp lệ.",
            ));
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "Tệp JPEG bị cắt cụt.",
            ));
        }
        let marker = bytes[pos];
        pos += 1;

        match marker {
            0x00 | 0xD8 => {
                return Err(file_validation_error(
                    "invalid_image",
                    "Cấu trúc JPEG chứa marker hoặc ảnh lồng nhau không hợp lệ.",
                ));
            }
            0xD9 => {
                if sof_count != 1 || sos_count == 0 {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG không hợp lệ.",
                    ));
                }
                if pos != bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG chứa dữ liệu dư thừa ngoài container.",
                    ));
                }
                eoi_seen = true;
                break;
            }
            0x01 | 0xD0..=0xD7 => {
                // TEM and standalone restart markers carry no length field.
            }
            0xDE => {
                // Hierarchical progression (DHP) implies multi-frame structure.
                return Err(file_validation_error(
                    "animated_image",
                    "Không hỗ trợ ảnh JPEG nhiều khung hình.",
                ));
            }
            _ => {
                let Some(len_end) = pos.checked_add(2) else {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG không hợp lệ.",
                    ));
                };
                if len_end > bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG bị cắt cụt.",
                    ));
                }
                let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                if seg_len < 2 {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG không hợp lệ.",
                    ));
                }
                let Some(seg_end) = pos.checked_add(seg_len) else {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG không hợp lệ.",
                    ));
                };
                if seg_end > bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "Tệp JPEG bị cắt cụt.",
                    ));
                }

                let payload = &bytes[len_end..seg_end];
                if marker == 0xE0 && payload.starts_with(b"AVI1\0") {
                    return Err(file_validation_error(
                        "animated_image",
                        "Không hỗ trợ ảnh động Motion-JPEG.",
                    ));
                }

                if is_jpeg_sof_marker(marker) {
                    sof_count += 1;
                    if sof_count > 1 {
                        return Err(file_validation_error(
                            "animated_image",
                            "Không hỗ trợ ảnh JPEG nhiều khung hình.",
                        ));
                    }
                }

                pos = seg_end;

                if marker == 0xDA {
                    sos_count += 1;
                    // Scan entropy-coded segment until the next marker (`FF <non-00, non-RST>`).
                    loop {
                        let Some(rel) = bytes[pos..].iter().position(|&b| b == 0xFF) else {
                            return Err(file_validation_error(
                                "invalid_image",
                                "Tệp JPEG bị cắt cụt trước khi kết thúc.",
                            ));
                        };
                        pos += rel + 1;
                        if pos >= bytes.len() {
                            return Err(file_validation_error(
                                "invalid_image",
                                "Tệp JPEG bị cắt cụt.",
                            ));
                        }
                        if bytes[pos] == 0x00 {
                            pos += 1;
                            continue;
                        }
                        while pos < bytes.len() && bytes[pos] == 0xFF {
                            pos += 1;
                        }
                        if pos >= bytes.len() {
                            return Err(file_validation_error(
                                "invalid_image",
                                "Tệp JPEG bị cắt cụt.",
                            ));
                        }
                        let next_byte = bytes[pos];
                        if (0xD0..=0xD7).contains(&next_byte) {
                            pos += 1;
                            continue;
                        }
                        // Step back onto the `0xFF` prefix so the outer loop parses this marker.
                        pos -= 1;
                        break;
                    }
                }
            }
        }
    }

    if !eoi_seen {
        return Err(file_validation_error(
            "invalid_image",
            "Tệp JPEG bị thiếu phần kết thúc hợp lệ.",
        ));
    }

    Ok(())
}

fn read_orientation<D: ImageDecoder>(decoder: &mut D) -> image::metadata::Orientation {
    use image::metadata::Orientation;

    if let Ok(orient) = decoder.orientation() {
        if orient != Orientation::NoTransforms {
            return orient;
        }
    }
    if let Ok(Some(raw)) = decoder.exif_metadata() {
        if let Some(orient) = Orientation::from_exif_chunk(&raw) {
            return orient;
        }
        if let Some(stripped) = raw.strip_prefix(b"Exif\0\0") {
            if let Some(orient) = Orientation::from_exif_chunk(stripped) {
                return orient;
            }
        }
    }
    Orientation::NoTransforms
}

fn effective_dimensions_for_orientation(
    w: u32,
    h: u32,
    orientation: image::metadata::Orientation,
) -> (u32, u32) {
    use image::metadata::Orientation;
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    }
}

fn check_predecode_limits<D: ImageDecoder>(
    decoder: &D,
    spec: &ImageDecodeSpec,
) -> Result<(), AppError> {
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > spec.max_dimension || h > spec.max_dimension {
        return Err(dimensions_error(spec));
    }
    let total_pixels = u64::from(w) * u64::from(h);
    if total_pixels > spec.max_pixels {
        return Err(dimensions_error(spec));
    }
    let max_decode_bytes = u64::try_from(spec.decode_memory_bytes).unwrap_or(u64::MAX);
    if decoder.total_bytes() > max_decode_bytes {
        return Err(file_validation_error(
            "invalid_image",
            "Ảnh vượt quá giới hạn bộ nhớ giải mã cho phép.",
        ));
    }
    Ok(())
}

fn map_image_decode_err(err: ImageError, spec: &ImageDecodeSpec) -> AppError {
    match err {
        ImageError::Limits(limit_err) => match limit_err.kind() {
            image::error::LimitErrorKind::DimensionError => dimensions_error(spec),
            _ => file_validation_error(
                "invalid_image",
                "Ảnh vượt quá giới hạn bộ nhớ giải mã cho phép.",
            ),
        },
        _ => file_validation_error("invalid_image", "Tệp ảnh bị hỏng hoặc không thể giải mã."),
    }
}

fn decode_with_limits<D: ImageDecoder>(
    mut decoder: D,
    limits: Limits,
    spec: &ImageDecodeSpec,
) -> Result<(DynamicImage, image::metadata::Orientation, Option<Vec<u8>>), AppError> {
    decoder
        .set_limits(limits)
        .map_err(|e| map_image_decode_err(e, spec))?;
    check_predecode_limits(&decoder, spec)?;

    let (raw_w, raw_h) = decoder.dimensions();
    let orientation = read_orientation(&mut decoder);
    let (eff_w, eff_h) = effective_dimensions_for_orientation(raw_w, raw_h, orientation);
    if eff_w < spec.min_width
        || eff_h < spec.min_height
        || eff_w > spec.max_dimension
        || eff_h > spec.max_dimension
    {
        return Err(dimensions_error(spec));
    }

    let icc_profile = decoder.icc_profile().ok().flatten();
    let img = DynamicImage::from_decoder(decoder).map_err(|e| map_image_decode_err(e, spec))?;
    Ok((img, orientation, icc_profile))
}

fn convert_to_srgb_8bit(img: DynamicImage, icc_profile: Option<&[u8]>) -> DynamicImage {
    let has_alpha = img.color().has_alpha();
    if let Some(icc_bytes) = icc_profile {
        if let Ok(src_profile) = ColorProfile::new_from_slice(icc_bytes) {
            let dst_profile = ColorProfile::new_srgb();
            let opts = TransformOptions::default();

            match (&img, src_profile.color_space) {
                (DynamicImage::ImageRgb8(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Rgb,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgb8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgba8(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Rgba,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbaImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgba8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageLuma8(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Gray,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len() * 3];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgb8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageLumaA8(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::GrayAlpha,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u8; (buf.width() * buf.height() * 4) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbaImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgba8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgb16(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Rgb,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u16; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgb8(
                                    DynamicImage::ImageRgb16(out_img).to_rgb8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgba16(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Rgba,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u16; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgba8(
                                    DynamicImage::ImageRgba16(out_img).to_rgba8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageLuma16(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Gray,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u16; (buf.width() * buf.height() * 3) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgb8(
                                    DynamicImage::ImageRgb16(out_img).to_rgb8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageLumaA16(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::GrayAlpha,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u16; (buf.width() * buf.height() * 4) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgba8(
                                    DynamicImage::ImageRgba16(out_img).to_rgba8(),
                                );
                            }
                        }
                    }
                }
                (_, DataColorSpace::Rgb) => {
                    if has_alpha {
                        let buf = img.to_rgba8();
                        if let Ok(tr) = src_profile.create_transform_8bit(
                            Layout::Rgba,
                            &dst_profile,
                            Layout::Rgba,
                            opts,
                        ) {
                            let mut out = vec![0_u8; buf.as_raw().len()];
                            if tr.transform(buf.as_raw(), &mut out).is_ok() {
                                if let Some(out_img) =
                                    RgbaImage::from_raw(buf.width(), buf.height(), out)
                                {
                                    return DynamicImage::ImageRgba8(out_img);
                                }
                            }
                        }
                    } else {
                        let buf = img.to_rgb8();
                        if let Ok(tr) = src_profile.create_transform_8bit(
                            Layout::Rgb,
                            &dst_profile,
                            Layout::Rgb,
                            opts,
                        ) {
                            let mut out = vec![0_u8; buf.as_raw().len()];
                            if tr.transform(buf.as_raw(), &mut out).is_ok() {
                                if let Some(out_img) =
                                    RgbImage::from_raw(buf.width(), buf.height(), out)
                                {
                                    return DynamicImage::ImageRgb8(out_img);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if has_alpha {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    }
}

pub fn normalize_image_blocking(
    payload: &MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
) -> Result<NormalizedAvatar, AppError> {
    validate_declared_container(payload.declared_mime, &payload.bytes)?;

    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(spec.max_dimension);
    limits.max_image_height = Some(spec.max_dimension);
    limits.max_alloc = Some(u64::try_from(spec.decode_memory_bytes).unwrap_or(u64::MAX));

    let (mut img, orientation, icc_profile) = match payload.declared_mime {
        DeclaredImageMime::Jpeg => {
            let decoder = JpegDecoder::new(Cursor::new(&payload.bytes))
                .map_err(|e| map_image_decode_err(e, spec))?;
            decode_with_limits(decoder, limits, spec)?
        }
        DeclaredImageMime::Png => {
            let decoder = PngDecoder::with_limits(Cursor::new(&payload.bytes), limits.clone())
                .map_err(|e| map_image_decode_err(e, spec))?;
            if decoder.is_apng().unwrap_or(false) {
                return Err(file_validation_error(
                    "animated_image",
                    "Không hỗ trợ ảnh động. Vui lòng chọn ảnh tĩnh.",
                ));
            }
            decode_with_limits(decoder, limits, spec)?
        }
        DeclaredImageMime::Webp => {
            let decoder = WebPDecoder::new(Cursor::new(&payload.bytes))
                .map_err(|e| map_image_decode_err(e, spec))?;
            if decoder.has_animation() {
                return Err(file_validation_error(
                    "animated_image",
                    "Không hỗ trợ ảnh động. Vui lòng chọn ảnh tĩnh.",
                ));
            }
            decode_with_limits(decoder, limits, spec)?
        }
    };

    // Bound memory before orientation via max(out_w, out_h), apply EXIF orientation, then
    // enforce rectangular bounds without ever upscaling.
    let bound = spec.output_max_width.max(spec.output_max_height);
    if img.width() > bound || img.height() > bound {
        img = img.resize(bound, bound, FilterType::CatmullRom);
    }

    img.apply_orientation(orientation);
    if img.width() > spec.output_max_width || img.height() > spec.output_max_height {
        img = img.resize(
            spec.output_max_width,
            spec.output_max_height,
            FilterType::CatmullRom,
        );
    }

    let srgb = convert_to_srgb_8bit(img, icc_profile.as_deref());

    let (width, height, color_type, raw_pixels) = match &srgb {
        DynamicImage::ImageRgb8(buf) => (
            buf.width(),
            buf.height(),
            ExtendedColorType::Rgb8,
            buf.as_raw().as_slice(),
        ),
        DynamicImage::ImageRgba8(buf) => (
            buf.width(),
            buf.height(),
            ExtendedColorType::Rgba8,
            buf.as_raw().as_slice(),
        ),
        _ => {
            return Err(AppError::Internal(
                "sRGB normalization produced unexpected color type".to_string(),
            ));
        }
    };

    if width == 0 || height == 0 || width > spec.output_max_width || height > spec.output_max_height
    {
        return Err(AppError::Internal(format!(
            "normalized image dimensions out of bounds: {width}x{height}"
        )));
    }

    let mut encoded = Vec::new();
    WebPEncoder::new_lossless(&mut encoded)
        .write_image(raw_pixels, width, height, color_type)
        .map_err(|e| AppError::Internal(format!("WebP encoding failed: {e}")))?;

    if encoded.is_empty() || encoded.len() > spec.max_output_bytes {
        return Err(AppError::PayloadTooLarge);
    }

    let sha256 = hex::encode(Sha256::digest(&encoded));
    let size_bytes = encoded.len();

    Ok(NormalizedAvatar {
        bytes: encoded,
        width,
        height,
        size_bytes,
        content_type: "image/webp",
        sha256,
    })
}

pub fn normalize_avatar_blocking(
    payload: &MultipartAvatarPayload,
    settings: &AvatarsSettings,
) -> Result<NormalizedAvatar, AppError> {
    normalize_image_blocking(payload, &ImageDecodeSpec::from_avatars(settings))
}

pub fn normalize_banner_blocking(
    payload: &MultipartAvatarPayload,
    settings: &EventBannersSettings,
) -> Result<NormalizedAvatar, AppError> {
    normalize_image_blocking(payload, &ImageDecodeSpec::from_event_banners(settings))
}

/// Bounded concurrent decode & normalization within `deadline` sharing `decode_semaphore`.
pub async fn normalize_image(
    payload: MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
    decode_concurrency: usize,
    deadline: Instant,
) -> Result<NormalizedAvatar, AppError> {
    let now = Instant::now();
    if now >= deadline {
        return Err(AppError::ServiceUnavailable(
            "image handler budget exhausted before decode".to_string(),
        ));
    }
    let wait_budget = deadline.duration_since(now);
    let sem = decode_semaphore(decode_concurrency);
    let permit = tokio::time::timeout(wait_budget, sem.acquire_owned())
        .await
        .map_err(|_| AppError::ServiceUnavailable("image decode concurrency limit".to_string()))?
        .map_err(|_| AppError::Internal("image decode semaphore closed".to_string()))?;

    let spec_copy = *spec;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        normalize_image_blocking(&payload, &spec_copy)
    })
    .await
    .map_err(|e| AppError::Internal(format!("image decode task failed: {e}")))?
}

/// Bounded concurrent avatar decode & normalization within `deadline`.
pub async fn normalize_avatar(
    payload: MultipartAvatarPayload,
    settings: &AvatarsSettings,
    deadline: Instant,
) -> Result<NormalizedAvatar, AppError> {
    let spec = ImageDecodeSpec::from_avatars(settings);
    normalize_image(payload, &spec, settings.decode_concurrency, deadline).await
}

/// Bounded concurrent event banner decode & normalization within `deadline`.
pub async fn normalize_banner(
    payload: MultipartAvatarPayload,
    settings: &EventBannersSettings,
    deadline: Instant,
) -> Result<NormalizedAvatar, AppError> {
    let spec = ImageDecodeSpec::from_event_banners(settings);
    normalize_image(payload, &spec, DEFAULT_DECODE_CONCURRENCY, deadline).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{codecs::jpeg::JpegEncoder, codecs::png::PngEncoder, ImageFormat};

    fn test_settings() -> AvatarsSettings {
        AvatarsSettings {
            enabled: true,
            ..AvatarsSettings::default()
        }
    }

    fn make_png(w: u32, h: u32, rgba: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if rgba {
            let mut img = RgbaImage::new(w, h);
            for (x, y, px) in img.enumerate_pixels_mut() {
                let alpha = if x < w / 2 { 0 } else { 255 };
                *px = image::Rgba([((x * 3) % 255) as u8, ((y * 5) % 255) as u8, 180, alpha]);
            }
            PngEncoder::new(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .unwrap();
        } else {
            let mut img = RgbImage::new(w, h);
            for (x, y, px) in img.enumerate_pixels_mut() {
                *px = image::Rgb([((x * 3) % 255) as u8, ((y * 5) % 255) as u8, 90]);
            }
            PngEncoder::new(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
                .unwrap();
        }
        out
    }

    fn make_jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut img = RgbImage::new(w, h);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let r = if y < h / 2 { 240 } else { 15 };
            let b = if y < h / 2 { 15 } else { 240 };
            *px = image::Rgb([r, ((x * 2) % 255) as u8, b]);
        }
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 90)
            .encode_image(&DynamicImage::ImageRgb8(img))
            .unwrap();
        out
    }

    fn make_webp(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 200])
        });
        let mut out = Vec::new();
        WebPEncoder::new_lossless(&mut out)
            .write_image(img.as_raw(), w, h, ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    fn inject_jpeg_app1_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        assert_eq!(&jpeg[0..2], &[0xFF, 0xD8]);
        // Little-endian TIFF with 1 IFD entry: tag 0x0112 (Orientation), SHORT (3), count 1, value
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"Exif\0\0");
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42_u16.to_le_bytes());
        tiff.extend_from_slice(&8_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes()); // 1 IFD entry
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes()); // SHORT
        tiff.extend_from_slice(&1_u32.to_le_bytes()); // count = 1
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&0_u16.to_le_bytes());
        tiff.extend_from_slice(&0_u32.to_le_bytes()); // next IFD = 0

        let seg_len = u16::try_from(tiff.len() + 2).unwrap();
        let mut out = Vec::with_capacity(jpeg.len() + tiff.len() + 4);
        out.extend_from_slice(&jpeg[0..2]);
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.extend_from_slice(&tiff);
        out.extend_from_slice(&jpeg[2..]);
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
        let mut crc_input = Vec::with_capacity(4 + data.len());
        crc_input.extend_from_slice(kind);
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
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

    fn assert_webp_metadata_clean(webp: &[u8]) {
        assert!(webp.len() >= 12);
        assert_eq!(&webp[0..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        let mut pos = 12_usize;
        while pos + 8 <= webp.len() {
            let id = &webp[pos..pos + 4];
            let len = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
            assert!(
                !matches!(id, b"EXIF" | b"ICCP" | b"XMP " | b"ANIM" | b"ANMF"),
                "unexpected metadata/animation chunk {:?} in normalized WebP",
                std::str::from_utf8(id)
            );
            pos = pos + 8 + len + (len % 2);
        }
        assert_eq!(pos, webp.len());
    }

    #[test]
    fn normalizes_jpeg_png_rgba_and_webp_preserving_alpha_and_aspect_without_upscale() {
        let s = test_settings();

        // Small image (48x36) stays 48x36 (no upscaling) and preserves RGBA alpha.
        let small_rgba = make_png(48, 36, true);
        let out_small = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: small_rgba,
            },
            &s,
        )
        .expect("small rgba png succeeds");
        assert_eq!((out_small.width, out_small.height), (48, 36));
        assert_eq!(out_small.content_type, "image/webp");
        assert_eq!(out_small.size_bytes, out_small.bytes.len());
        assert_eq!(
            out_small.sha256,
            hex::encode(Sha256::digest(&out_small.bytes))
        );
        assert_webp_metadata_clean(&out_small.bytes);
        let decoded = image::load_from_memory_with_format(&out_small.bytes, ImageFormat::WebP)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.get_pixel(0, 0)[3], 0);
        assert_eq!(decoded.get_pixel(47, 0)[3], 255);

        // Large image (1024x512) downscales preserving aspect ratio to 512x256.
        let big_webp = make_webp(1024, 512);
        let out_big = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Webp,
                bytes: big_webp,
            },
            &s,
        )
        .expect("large webp downscale succeeds");
        assert_eq!((out_big.width, out_big.height), (512, 256));
        assert_webp_metadata_clean(&out_big.bytes);

        // JPEG normalization succeeds and strips metadata.
        let jpg = make_jpeg(100, 80);
        let out_jpg = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: jpg,
            },
            &s,
        )
        .expect("jpeg succeeds");
        assert_eq!((out_jpg.width, out_jpg.height), (100, 80));
        assert_webp_metadata_clean(&out_jpg.bytes);
    }

    #[test]
    fn applies_exif_orientation_and_strips_exif_and_icc_chunks() {
        let s = test_settings();
        let base_jpg = make_jpeg(80, 40);
        let rotated_jpg = inject_jpeg_app1_exif_orientation(&base_jpg, 6); // 90 deg CW: 80x40 -> 40x80
        let out = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: rotated_jpg,
            },
            &s,
        )
        .expect("oriented jpeg succeeds");
        assert_eq!((out.width, out.height), (40, 80));
        assert_webp_metadata_clean(&out.bytes);

        let decoded = image::load_from_memory_with_format(&out.bytes, ImageFormat::WebP)
            .unwrap()
            .to_rgb8();
        // Original top half was red (y < 20); rotated 90 CW places original top at right (x >= 20).
        let right_px = decoded.get_pixel(32, 40);
        let left_px = decoded.get_pixel(8, 40);
        assert!(
            right_px[0] > 180 && right_px[2] < 60,
            "right must be red: {right_px:?}"
        );
        assert!(
            left_px[2] > 180 && left_px[0] < 60,
            "left must be blue: {left_px:?}"
        );

        // Inject synthetic ICC chunk into PNG using stored-DEFLATE zlib; verify ICCP stripped from WebP.
        let png = make_png(64, 64, false);
        let srgb_icc = ColorProfile::new_srgb().encode().unwrap_or_default();
        if !srgb_icc.is_empty() && srgb_icc.len() <= u16::MAX as usize {
            let mut iccp_payload = Vec::new();
            iccp_payload.extend_from_slice(b"test-profile\0\0");
            // Stored zlib stream: CMF/FLG (0x78, 0x01), single final stored block, Adler-32.
            iccp_payload.extend_from_slice(&[0x78, 0x01, 0x01]);
            let len = u16::try_from(srgb_icc.len()).unwrap();
            iccp_payload.extend_from_slice(&len.to_le_bytes());
            iccp_payload.extend_from_slice(&(!len).to_le_bytes());
            iccp_payload.extend_from_slice(&srgb_icc);
            let (mut s1, mut s2) = (1_u32, 0_u32);
            for &b in &srgb_icc {
                s1 = (s1 + u32::from(b)) % 65521;
                s2 = (s2 + s1) % 65521;
            }
            let adler32 = (s2 << 16) | s1;
            iccp_payload.extend_from_slice(&adler32.to_be_bytes());
            let png_with_icc = insert_png_chunk_before_idat(&png, b"iCCP", &iccp_payload);
            let out_icc = normalize_avatar_blocking(
                &MultipartAvatarPayload {
                    declared_mime: DeclaredImageMime::Png,
                    bytes: png_with_icc,
                },
                &s,
            )
            .expect("icc png normalized");
            assert_webp_metadata_clean(&out_icc.bytes);
        }
    }

    #[test]
    fn rejects_mime_mismatch_polyglots_truncation_animation_and_dimension_bombs() {
        let s = test_settings();
        let png = make_png(64, 64, false);
        let jpg = make_jpeg(64, 64);
        let webp = make_webp(64, 64);

        // MIME mismatch & SVG/executable disguised as image
        let err_mismatch = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: png.clone(),
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_mismatch, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "mime_mismatch")
        );

        let err_svg = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: b"<svg xmlns='http://www.w3.org/2000/svg'></svg>".to_vec(),
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_svg, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "mime_mismatch")
        );

        // Trailing bytes / polyglot outside container
        for (mime, mut payload) in [
            (DeclaredImageMime::Jpeg, jpg.clone()),
            (DeclaredImageMime::Png, png.clone()),
            (DeclaredImageMime::Webp, webp.clone()),
        ] {
            payload.extend_from_slice(b"PK\x03\x04trailing");
            let err = normalize_avatar_blocking(
                &MultipartAvatarPayload {
                    declared_mime: mime,
                    bytes: payload,
                },
                &s,
            )
            .unwrap_err();
            assert!(
                matches!(err, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "invalid_image")
            );
        }

        // Truncation
        let trunc = jpg[..jpg.len() - 4].to_vec();
        let err_trunc = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: trunc,
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_trunc, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "invalid_image")
        );

        // APNG (acTL chunk) -> animated_image
        let mut actl = Vec::new();
        actl.extend_from_slice(&2_u32.to_be_bytes());
        actl.extend_from_slice(&0_u32.to_be_bytes());
        let apng = insert_png_chunk_before_idat(&png, b"acTL", &actl);
        let err_anim = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: apng,
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_anim, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "animated_image")
        );

        // Dimensions out of range (<32)
        let tiny_png = make_png(31, 64, false);
        let err_dim = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: tiny_png,
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_dim, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "dimensions_out_of_range")
        );

        // Pixel / dimension bomb declared in IHDR (5000x5000) caught pre-allocation
        let mut bomb_ihdr = Vec::new();
        bomb_ihdr.extend_from_slice(&5000_u32.to_be_bytes());
        bomb_ihdr.extend_from_slice(&5000_u32.to_be_bytes());
        bomb_ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut bomb_png = Vec::new();
        bomb_png.extend_from_slice(&PNG_MAGIC);
        bomb_png.extend_from_slice(&png_chunk(b"IHDR", &bomb_ihdr));
        bomb_png.extend_from_slice(&png_chunk(
            b"IDAT",
            &[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        ));
        bomb_png.extend_from_slice(&png_chunk(b"IEND", &[]));
        let err_bomb = normalize_avatar_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: bomb_png,
            },
            &s,
        )
        .unwrap_err();
        assert!(
            matches!(err_bomb, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "dimensions_out_of_range")
        );
    }

    #[test]
    fn banner_codec_handles_rectangular_bounds_orientation_and_rejects_small_or_animated() {
        let b = EventBannersSettings::default();

        // 1920x1080 JPEG -> normalized 1280x720 lossless sRGB WebP with metadata stripped.
        let large = make_jpeg(1920, 1080);
        let out_large = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: large,
            },
            &b,
        )
        .expect("1920x1080 banner succeeds");
        assert_eq!((out_large.width, out_large.height), (1280, 720));
        assert_eq!(out_large.content_type, "image/webp");
        assert_webp_metadata_clean(&out_large.bytes);

        // 1080x1920 JPEG with EXIF Rotate90 -> post-orientation 1920x1080 -> normalized 1280x720.
        let portrait_raw = make_jpeg(1080, 1920);
        let rotated = inject_jpeg_app1_exif_orientation(&portrait_raw, 6);
        let out_rot = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: rotated,
            },
            &b,
        )
        .expect("EXIF Rotate90 1080x1920 banner normalizes to 1280x720");
        assert_eq!((out_rot.width, out_rot.height), (1280, 720));
        assert_webp_metadata_clean(&out_rot.bytes);

        // 640x360 PNG stays 640x360 (never upscaled).
        let medium = make_png(640, 360, false);
        let out_med = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: medium,
            },
            &b,
        )
        .expect("640x360 png stays 640x360");
        assert_eq!((out_med.width, out_med.height), (640, 360));
        assert_webp_metadata_clean(&out_med.bytes);

        // 200x200 image rejected with dimensions_out_of_range (< 320x180).
        let small = make_png(200, 200, false);
        let err_small = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: small,
            },
            &b,
        )
        .unwrap_err();
        assert!(
            matches!(err_small, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "dimensions_out_of_range")
        );

        // APNG and trailing polyglot rejected for banners.
        let valid_png = make_png(320, 180, false);
        let mut actl = Vec::new();
        actl.extend_from_slice(&2_u32.to_be_bytes());
        actl.extend_from_slice(&0_u32.to_be_bytes());
        let apng = insert_png_chunk_before_idat(&valid_png, b"acTL", &actl);
        let err_apng = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: apng,
            },
            &b,
        )
        .unwrap_err();
        assert!(
            matches!(err_apng, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "animated_image")
        );

        let mut polyglot = valid_png;
        polyglot.extend_from_slice(b"PK\x03\x04trailing");
        let err_poly = normalize_banner_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: polyglot,
            },
            &b,
        )
        .unwrap_err();
        assert!(
            matches!(err_poly, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "invalid_image")
        );
    }
}
