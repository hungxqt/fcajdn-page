use super::{file_validation_error, DeclaredImageMime};
use crate::errors::AppError;

pub(super) const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_IEND_CRC: [u8; 4] = [0xAE, 0x42, 0x60, 0x82];
const JPEG_MAGIC: [u8; 3] = [0xFF, 0xD8, 0xFF];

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
            "The image file is empty or invalid.",
        ));
    }

    match sniff_magic_mime(bytes) {
        Some(actual) if actual == declared => {}
        Some(_) => {
            return Err(file_validation_error(
                "mime_mismatch",
                "The file content does not match a JPEG, PNG, or WebP image.",
            ));
        }
        None => {
            if is_truncated_magic_prefix(declared, bytes) {
                return Err(file_validation_error(
                    "invalid_image",
                    "The image file is truncated or incomplete.",
                ));
            }
            return Err(file_validation_error(
                "mime_mismatch",
                "The file content does not match the declared image format.",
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
        return Err(file_validation_error("invalid_image", "Invalid PNG file."));
    }

    let mut pos = PNG_MAGIC.len();
    let mut chunk_index = 0_usize;
    let mut idat_seen = false;

    while pos < bytes.len() {
        let Some(header_end) = pos.checked_add(8) else {
            return Err(file_validation_error("invalid_image", "Invalid PNG file."));
        };
        if header_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "The PNG file is truncated.",
            ));
        }

        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let Some(data_end) = header_end.checked_add(len) else {
            return Err(file_validation_error("invalid_image", "Invalid PNG file."));
        };
        let Some(crc_end) = data_end.checked_add(4) else {
            return Err(file_validation_error("invalid_image", "Invalid PNG file."));
        };
        if crc_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "The PNG file is truncated.",
            ));
        }

        if chunk_index == 0 && (chunk_type != b"IHDR" || len != 13) {
            return Err(file_validation_error(
                "invalid_image",
                "Invalid PNG header.",
            ));
        }

        if matches!(chunk_type, b"acTL" | b"fcTL" | b"fdAT") {
            return Err(file_validation_error(
                "animated_image",
                "Animated images are not supported. Choose a static image.",
            ));
        }

        if chunk_type == b"IDAT" {
            idat_seen = true;
        }

        if chunk_type == b"IEND" {
            if len != 0 || !idat_seen || bytes[data_end..crc_end] != PNG_IEND_CRC {
                return Err(file_validation_error("invalid_image", "Invalid PNG file."));
            }
            if crc_end != bytes.len() {
                return Err(file_validation_error(
                    "invalid_image",
                    "The PNG file contains trailing data outside its container.",
                ));
            }
            return Ok(());
        }

        chunk_index += 1;
        pos = crc_end;
    }

    Err(file_validation_error(
        "invalid_image",
        "The PNG file is missing a valid end marker.",
    ))
}

fn validate_webp_container(bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(file_validation_error("invalid_image", "Invalid WebP file."));
    }

    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if riff_size < 4 {
        return Err(file_validation_error("invalid_image", "Invalid WebP file."));
    }
    let Some(riff_end) = 8_usize.checked_add(riff_size) else {
        return Err(file_validation_error("invalid_image", "Invalid WebP file."));
    };
    if bytes.len() < riff_end {
        return Err(file_validation_error(
            "invalid_image",
            "The WebP file is truncated.",
        ));
    }
    if bytes.len() > riff_end {
        return Err(file_validation_error(
            "invalid_image",
            "The WebP file contains trailing data outside its container.",
        ));
    }

    let mut pos = 12_usize;
    let mut image_chunk_seen = false;
    while pos < bytes.len() {
        let Some(header_end) = pos.checked_add(8) else {
            return Err(file_validation_error("invalid_image", "Invalid WebP file."));
        };
        if header_end > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "The WebP file is truncated.",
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
            return Err(file_validation_error("invalid_image", "Invalid WebP file."));
        };
        let Some(next_pos) = header_end.checked_add(padded_size) else {
            return Err(file_validation_error("invalid_image", "Invalid WebP file."));
        };
        if next_pos > bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "The WebP file is truncated.",
            ));
        }

        if matches!(fourcc, b"ANIM" | b"ANMF") {
            return Err(file_validation_error(
                "animated_image",
                "Animated images are not supported. Choose a static image.",
            ));
        }
        if matches!(fourcc, b"VP8 " | b"VP8L") {
            if image_chunk_seen {
                return Err(file_validation_error(
                    "animated_image",
                    "Animated WebP images are not supported.",
                ));
            }
            image_chunk_seen = true;
        }
        pos = next_pos;
    }

    if !image_chunk_seen {
        return Err(file_validation_error(
            "invalid_image",
            "The WebP file contains no image data.",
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
        return Err(file_validation_error("invalid_image", "Invalid JPEG file."));
    }

    let mut pos = 2_usize;
    let mut sof_count = 0_usize;
    let mut sos_count = 0_usize;
    let mut eoi_seen = false;

    while pos < bytes.len() {
        if bytes[pos] != 0xFF {
            return Err(file_validation_error(
                "invalid_image",
                "Invalid JPEG marker structure.",
            ));
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            return Err(file_validation_error(
                "invalid_image",
                "The JPEG file is truncated.",
            ));
        }
        let marker = bytes[pos];
        pos += 1;

        match marker {
            0x00 | 0xD8 => {
                return Err(file_validation_error(
                    "invalid_image",
                    "The JPEG structure contains an invalid nested marker or image.",
                ));
            }
            0xD9 => {
                if sof_count != 1 || sos_count == 0 {
                    return Err(file_validation_error("invalid_image", "Invalid JPEG file."));
                }
                if pos != bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "The JPEG file contains trailing data outside its container.",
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
                    "Multi-frame JPEG images are not supported.",
                ));
            }
            _ => {
                let Some(len_end) = pos.checked_add(2) else {
                    return Err(file_validation_error("invalid_image", "Invalid JPEG file."));
                };
                if len_end > bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "The JPEG file is truncated.",
                    ));
                }
                let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                if seg_len < 2 {
                    return Err(file_validation_error("invalid_image", "Invalid JPEG file."));
                }
                let Some(seg_end) = pos.checked_add(seg_len) else {
                    return Err(file_validation_error("invalid_image", "Invalid JPEG file."));
                };
                if seg_end > bytes.len() {
                    return Err(file_validation_error(
                        "invalid_image",
                        "The JPEG file is truncated.",
                    ));
                }

                let payload = &bytes[len_end..seg_end];
                if marker == 0xE0 && payload.starts_with(b"AVI1\0") {
                    return Err(file_validation_error(
                        "animated_image",
                        "Motion JPEG images are not supported.",
                    ));
                }

                if is_jpeg_sof_marker(marker) {
                    sof_count += 1;
                    if sof_count > 1 {
                        return Err(file_validation_error(
                            "animated_image",
                            "Multi-frame JPEG images are not supported.",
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
                                "The JPEG file is truncated before its end marker.",
                            ));
                        };
                        pos += rel + 1;
                        if pos >= bytes.len() {
                            return Err(file_validation_error(
                                "invalid_image",
                                "The JPEG file is truncated.",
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
                                "The JPEG file is truncated.",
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
            "The JPEG file is missing a valid end marker.",
        ));
    }

    Ok(())
}
