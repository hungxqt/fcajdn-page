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

mod color;
mod containers;
mod decode;
mod multipart;
mod webp;

use std::{
    io::Cursor,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

use image::{
    codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder},
    Limits,
};
use tokio::sync::Semaphore;

pub use containers::validate_declared_container;
use decode::{decode_with_limits, map_image_decode_err};
pub use multipart::{
    parse_declared_mime, read_photo_upload_parts, read_single_avatar_part, read_single_upload_part,
    PhotoMultipartPayload, UploadPart,
};
use webp::{resize_and_encode_webp, resize_and_encode_webp_variants};

use crate::{
    errors::AppError,
    settings::{AvatarsSettings, EventBannersSettings, EventPhotosSettings, SponsorLogosSettings},
};

/// Process-wide decode semaphore cache keyed by configured concurrency so tests that override
/// `decode_concurrency` get an exact-sized semaphore without restarting the process.
static DECODE_SEMAPHORE_STATE: Mutex<Option<(usize, Arc<Semaphore>)>> = Mutex::new(None);
static AVATAR_DECODE_SATURATED_TOTAL: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarDecodeMetricsSnapshot {
    pub capacity: usize,
    pub available_permits: usize,
    pub in_flight: usize,
    pub saturated_total: u64,
}

/// Non-blocking snapshot of image-decode semaphore permits and saturation count (`/_metrics`).
#[must_use]
pub fn avatar_decode_metrics_snapshot(concurrency: usize) -> AvatarDecodeMetricsSnapshot {
    let cap = concurrency.max(1);
    let sem = decode_semaphore(cap);
    let available = sem.available_permits().min(cap);
    AvatarDecodeMetricsSnapshot {
        capacity: cap,
        available_permits: available,
        in_flight: cap.saturating_sub(available),
        saturated_total: AVATAR_DECODE_SATURATED_TOTAL.load(Ordering::Relaxed),
    }
}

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

/// Target dimensions and byte budget for one WebP output variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VariantTarget {
    pub max_width: u32,
    pub max_height: u32,
    pub max_output_bytes: usize,
}

#[must_use]
pub fn normalize_event_photo_targets(settings: &EventPhotosSettings) -> [VariantTarget; 2] {
    [
        VariantTarget {
            max_width: settings.thumb_max_dimension,
            max_height: settings.thumb_max_dimension,
            max_output_bytes: 6 * 1024 * 1024,
        },
        VariantTarget {
            max_width: settings.full_max_dimension,
            max_height: settings.full_max_dimension,
            max_output_bytes: 20 * 1024 * 1024,
        },
    ]
}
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
            dimensions_error_message: "Each image dimension must be between 32 and 4,096 pixels.",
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
                "Event banners must be at least 320×180 and no larger than 4,096×4,096 pixels.",
        }
    }

    #[must_use]
    pub fn from_event_photos(settings: &EventPhotosSettings) -> Self {
        Self {
            min_width: settings.min_dimension,
            min_height: settings.min_dimension,
            max_dimension: settings.max_dimension,
            max_pixels: settings.max_pixels,
            output_max_width: settings.full_max_dimension,
            output_max_height: settings.full_max_dimension,
            decode_memory_bytes: usize::try_from(settings.decode_memory_bytes)
                .unwrap_or(usize::MAX),
            max_output_bytes: 20 * 1024 * 1024,
            dimensions_error_message:
                "Event photos must be at least 200×200 and no larger than 8,192×8,192 pixels.",
        }
    }

    #[must_use]
    pub fn from_sponsor_logos(settings: &SponsorLogosSettings) -> Self {
        Self {
            min_width: settings.min_dimension,
            min_height: settings.min_dimension,
            max_dimension: settings.max_dimension,
            max_pixels: settings.max_pixels,
            output_max_width: settings.output_max_dimension,
            output_max_height: settings.output_max_dimension,
            decode_memory_bytes: settings.decode_memory_bytes,
            max_output_bytes: usize::try_from(settings.max_size_bytes).unwrap_or(0),
            dimensions_error_message: "Sponsor logos must be between 32×32 and 4,096×4,096 pixels.",
        }
    }
}

pub(super) fn file_validation_error(code: &'static str, message: &'static str) -> AppError {
    AppError::validation("file", code, message)
}

pub(super) fn dimensions_error(spec: &ImageDecodeSpec) -> AppError {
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

fn decode_image_blocking(
    payload: &MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
) -> Result<
    (
        image::DynamicImage,
        image::metadata::Orientation,
        Option<Vec<u8>>,
    ),
    AppError,
> {
    validate_declared_container(payload.declared_mime, &payload.bytes)?;

    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(spec.max_dimension);
    limits.max_image_height = Some(spec.max_dimension);
    limits.max_alloc = Some(u64::try_from(spec.decode_memory_bytes).unwrap_or(u64::MAX));

    match payload.declared_mime {
        DeclaredImageMime::Jpeg => {
            let decoder = JpegDecoder::new(Cursor::new(&payload.bytes))
                .map_err(|e| map_image_decode_err(e, spec))?;
            decode_with_limits(decoder, limits, spec)
        }
        DeclaredImageMime::Png => {
            let decoder = PngDecoder::with_limits(Cursor::new(&payload.bytes), limits.clone())
                .map_err(|e| map_image_decode_err(e, spec))?;
            if decoder.is_apng().unwrap_or(false) {
                return Err(file_validation_error(
                    "animated_image",
                    "Animated images are not supported. Choose a static image.",
                ));
            }
            decode_with_limits(decoder, limits, spec)
        }
        DeclaredImageMime::Webp => {
            let decoder = WebPDecoder::new(Cursor::new(&payload.bytes))
                .map_err(|e| map_image_decode_err(e, spec))?;
            if decoder.has_animation() {
                return Err(file_validation_error(
                    "animated_image",
                    "Animated images are not supported. Choose a static image.",
                ));
            }
            decode_with_limits(decoder, limits, spec)
        }
    }
}

pub fn normalize_image_blocking(
    payload: &MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
) -> Result<NormalizedAvatar, AppError> {
    let (img, orientation, icc_profile) = decode_image_blocking(payload, spec)?;
    resize_and_encode_webp(img, orientation, icc_profile.as_deref(), spec)
}

/// Decode and normalize once, then resize and encode each requested WebP variant (`thumb`, `full`).
pub fn normalize_image_variants_blocking(
    payload: &MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
    targets: &[VariantTarget],
) -> Result<Vec<NormalizedAvatar>, AppError> {
    let (img, orientation, icc_profile) = decode_image_blocking(payload, spec)?;
    resize_and_encode_webp_variants(img, orientation, icc_profile.as_deref(), targets)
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

async fn acquire_decode_permit(
    decode_concurrency: usize,
    deadline: Instant,
) -> Result<tokio::sync::OwnedSemaphorePermit, AppError> {
    let now = Instant::now();
    if now >= deadline {
        AVATAR_DECODE_SATURATED_TOTAL.fetch_add(1, Ordering::Relaxed);
        return Err(AppError::ServiceUnavailable(
            "image handler budget exhausted before decode".to_string(),
        ));
    }
    let wait_budget = deadline.duration_since(now);
    let sem = decode_semaphore(decode_concurrency);
    tokio::time::timeout(wait_budget, sem.acquire_owned())
        .await
        .map_err(|_| {
            AVATAR_DECODE_SATURATED_TOTAL.fetch_add(1, Ordering::Relaxed);
            AppError::ServiceUnavailable("image decode concurrency limit".to_string())
        })?
        .map_err(|_| AppError::Internal("image decode semaphore closed".to_string()))
}

/// Bounded concurrent decode & normalization within `deadline` sharing `decode_semaphore`.
pub async fn normalize_image(
    payload: MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
    decode_concurrency: usize,
    deadline: Instant,
) -> Result<NormalizedAvatar, AppError> {
    let permit = acquire_decode_permit(decode_concurrency, deadline).await?;

    let spec_copy = *spec;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        normalize_image_blocking(&payload, &spec_copy)
    })
    .await
    .map_err(|e| AppError::Internal(format!("image decode task failed: {e}")))?
}

/// Bounded concurrent dual/multi-variant decode & normalization sharing `decode_semaphore`.
pub async fn normalize_image_variants(
    payload: MultipartAvatarPayload,
    spec: &ImageDecodeSpec,
    targets: Vec<VariantTarget>,
    decode_concurrency: usize,
    deadline: Instant,
) -> Result<Vec<NormalizedAvatar>, AppError> {
    let permit = acquire_decode_permit(decode_concurrency, deadline).await?;

    let spec_copy = *spec;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        normalize_image_variants_blocking(&payload, &spec_copy, &targets)
    })
    .await
    .map_err(|e| AppError::Internal(format!("image decode task failed: {e}")))?
}

/// Bounded concurrent event photo decode returning `[thumb, full]` WebP variants.
pub async fn normalize_event_photo_variants(
    payload: MultipartAvatarPayload,
    settings: &EventPhotosSettings,
    deadline: Instant,
) -> Result<[NormalizedAvatar; 2], AppError> {
    let spec = ImageDecodeSpec::from_event_photos(settings);
    let targets = normalize_event_photo_targets(settings).to_vec();
    let mut variants = normalize_image_variants(
        payload,
        &spec,
        targets,
        settings.decode_concurrency,
        deadline,
    )
    .await?;
    if variants.len() != 2 {
        return Err(AppError::Internal(format!(
            "expected 2 photo variants, got {}",
            variants.len()
        )));
    }
    let full = variants
        .pop()
        .ok_or_else(|| AppError::Internal("missing full variant from photo codec".to_string()))?;
    let thumb = variants
        .pop()
        .ok_or_else(|| AppError::Internal("missing thumb variant from photo codec".to_string()))?;
    Ok([thumb, full])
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
    use image::{
        codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder},
        DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, RgbImage, RgbaImage,
    };
    use moxcms::ColorProfile;
    use sha2::{Digest, Sha256};

    use super::{containers::PNG_MAGIC, *};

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

    #[test]
    fn event_photo_variants_decode_once_orient_strip_exif_and_enforce_bounds() {
        let settings = EventPhotosSettings::default();
        let spec = ImageDecodeSpec::from_event_photos(&settings);
        let targets = normalize_event_photo_targets(&settings);

        // Landscape 2400x1600 with EXIF Orientation 6 -> 1600x2400 portrait after rotation.
        let rotated_jpeg = inject_jpeg_app1_exif_orientation(&make_jpeg(2400, 1600), 6);
        let variants = normalize_image_variants_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: rotated_jpeg,
            },
            &spec,
            &targets,
        )
        .expect("rotated 2400x1600 JPEG must normalize into thumb and full variants");
        assert_eq!(variants.len(), 2);
        let thumb = &variants[0];
        let full = &variants[1];
        assert!(thumb.width <= 640 && thumb.height <= 640);
        assert!(
            thumb.height > thumb.width,
            "thumb must keep rotated portrait orientation"
        );
        assert_eq!((thumb.width, thumb.height), (427, 640));
        assert_eq!((full.width, full.height), (1280, 1920));
        assert_eq!(thumb.content_type, "image/webp");
        assert_eq!(full.content_type, "image/webp");
        assert_webp_metadata_clean(&thumb.bytes);
        assert_webp_metadata_clean(&full.bytes);
        assert!(!thumb.bytes.windows(4).any(|w| w == b"Exif"));
        assert!(!full.bytes.windows(4).any(|w| w == b"Exif"));

        // Smaller valid 400x300 PNG must never be upscaled.
        let small_valid = normalize_image_variants_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: make_png(400, 300, true),
            },
            &spec,
            &targets,
        )
        .expect("400x300 RGBA PNG must decode cleanly");
        assert_eq!((small_valid[0].width, small_valid[0].height), (400, 300));
        assert_eq!((small_valid[1].width, small_valid[1].height), (400, 300));

        // Dimension below 200px rejected.
        let too_small = normalize_image_variants_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Png,
                bytes: make_png(199, 250, false),
            },
            &spec,
            &targets,
        )
        .unwrap_err();
        assert!(
            matches!(too_small, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "dimensions_out_of_range")
        );

        // Animated WebP and trailing polyglot rejected.
        let mut animated_webp = make_webp(300, 300);
        animated_webp.extend_from_slice(b"ANIM\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        let err_anim = normalize_image_variants_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Webp,
                bytes: animated_webp,
            },
            &spec,
            &targets,
        )
        .unwrap_err();
        assert!(
            matches!(err_anim, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "invalid_image" || v["file"][0]["code"] == "animated_image")
        );

        let mut polyglot = make_jpeg(300, 300);
        polyglot.extend_from_slice(b"PK\x03\x04evil");
        let err_poly = normalize_image_variants_blocking(
            &MultipartAvatarPayload {
                declared_mime: DeclaredImageMime::Jpeg,
                bytes: polyglot,
            },
            &spec,
            &targets,
        )
        .unwrap_err();
        assert!(
            matches!(err_poly, AppError::ValidationFailed(ref v) if v["file"][0]["code"] == "invalid_image")
        );
    }
}
