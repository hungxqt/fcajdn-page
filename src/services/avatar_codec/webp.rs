use image::{
    codecs::webp::WebPEncoder, imageops::FilterType, metadata::Orientation, DynamicImage,
    ExtendedColorType, ImageEncoder,
};
use sha2::{Digest, Sha256};

use super::{color::convert_to_srgb_8bit, ImageDecodeSpec, NormalizedAvatar};
use crate::errors::AppError;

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
