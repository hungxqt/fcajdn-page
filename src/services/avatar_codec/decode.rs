use image::{metadata::Orientation, DynamicImage, ImageDecoder, ImageError, Limits};

use super::{dimensions_error, file_validation_error, ImageDecodeSpec};
use crate::errors::AppError;

fn read_orientation<D: ImageDecoder>(decoder: &mut D) -> Orientation {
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

fn effective_dimensions_for_orientation(w: u32, h: u32, orientation: Orientation) -> (u32, u32) {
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
            "The image exceeds the allowed decoding memory limit.",
        ));
    }
    Ok(())
}

pub(super) fn map_image_decode_err(err: ImageError, spec: &ImageDecodeSpec) -> AppError {
    match err {
        ImageError::Limits(limit_err) => match limit_err.kind() {
            image::error::LimitErrorKind::DimensionError => dimensions_error(spec),
            _ => file_validation_error(
                "invalid_image",
                "The image exceeds the allowed decoding memory limit.",
            ),
        },
        _ => file_validation_error(
            "invalid_image",
            "The image file is corrupted or cannot be decoded.",
        ),
    }
}

pub(super) fn decode_with_limits<D: ImageDecoder>(
    mut decoder: D,
    limits: Limits,
    spec: &ImageDecodeSpec,
) -> Result<(DynamicImage, Orientation, Option<Vec<u8>>), AppError> {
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
