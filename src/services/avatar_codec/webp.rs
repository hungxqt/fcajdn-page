use image::{
    codecs::webp::WebPEncoder, imageops::FilterType, metadata::Orientation, DynamicImage,
    ExtendedColorType, ImageEncoder,
};
use sha2::{Digest, Sha256};

use super::{color::convert_to_srgb_8bit, ImageDecodeSpec, NormalizedAvatar, VariantTarget};
use crate::errors::AppError;

fn encode_srgb_to_webp(
    srgb: &DynamicImage,
    max_width: u32,
    max_height: u32,
    max_output_bytes: usize,
) -> Result<NormalizedAvatar, AppError> {
    let (width, height, color_type, raw_pixels) = match srgb {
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

    if width == 0 || height == 0 || width > max_width || height > max_height {
        return Err(AppError::Internal(format!(
            "normalized image dimensions out of bounds: {width}x{height}"
        )));
    }

    let mut encoded = Vec::new();
    WebPEncoder::new_lossless(&mut encoded)
        .write_image(raw_pixels, width, height, color_type)
        .map_err(|e| AppError::Internal(format!("WebP encoding failed: {e}")))?;

    if encoded.is_empty() || encoded.len() > max_output_bytes {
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

pub(super) fn resize_and_encode_webp(
    mut img: DynamicImage,
    orientation: Orientation,
    icc_profile: Option<&[u8]>,
    spec: &ImageDecodeSpec,
) -> Result<NormalizedAvatar, AppError> {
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

    let srgb = convert_to_srgb_8bit(img, icc_profile);
    encode_srgb_to_webp(
        &srgb,
        spec.output_max_width,
        spec.output_max_height,
        spec.max_output_bytes,
    )
}

pub(super) fn resize_and_encode_webp_variants(
    mut img: DynamicImage,
    orientation: Orientation,
    icc_profile: Option<&[u8]>,
    targets: &[VariantTarget],
) -> Result<Vec<NormalizedAvatar>, AppError> {
    if targets.is_empty() {
        return Err(AppError::Internal(
            "variant target list must not be empty".to_string(),
        ));
    }

    let max_bound = targets
        .iter()
        .map(|t| t.max_width.max(t.max_height))
        .max()
        .unwrap_or(0);
    if max_bound > 0 && (img.width() > max_bound || img.height() > max_bound) {
        img = img.resize(max_bound, max_bound, FilterType::CatmullRom);
    }

    img.apply_orientation(orientation);

    let max_w = targets.iter().map(|t| t.max_width).max().unwrap_or(0);
    let max_h = targets.iter().map(|t| t.max_height).max().unwrap_or(0);
    if img.width() > max_w || img.height() > max_h {
        img = img.resize(max_w, max_h, FilterType::CatmullRom);
    }

    let srgb = convert_to_srgb_8bit(img, icc_profile);

    let mut out = Vec::with_capacity(targets.len());
    for target in targets {
        if srgb.width() > target.max_width || srgb.height() > target.max_height {
            let resized = srgb.resize(target.max_width, target.max_height, FilterType::CatmullRom);
            out.push(encode_srgb_to_webp(
                &resized,
                target.max_width,
                target.max_height,
                target.max_output_bytes,
            )?);
        } else {
            out.push(encode_srgb_to_webp(
                &srgb,
                target.max_width,
                target.max_height,
                target.max_output_bytes,
            )?);
        }
    }
    Ok(out)
}
