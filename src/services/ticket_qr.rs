use std::fmt;
use std::io::Cursor;

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder};
use qrcode::{Color, EcLevel, QrCode};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::event_tickets::{
        format_qr_payload, normalize_ticket_id, parse_ticket_qr, Model as EventTicketModel,
        TICKET_CODE_LEN,
    },
};

/// QR error correction level required for approval email tickets.
pub const QR_EC_LEVEL: EcLevel = EcLevel::M;

/// Quiet zone border width on each side in QR modules (ISO/IEC 18004 minimum is 4).
pub const QR_QUIET_ZONE_MODULES: usize = 4;

/// Target square pixel size for email inline QR images (`~320 x 320` via integer module scaling).
pub const QR_TARGET_PIXEL_SIZE: usize = 320;

/// MIME subtype used when embedding QR images as inline parts.
pub const QR_INLINE_CONTENT_TYPE: &str = "image/png";

/// Non-sensitive filename attached to inline MIME QR parts.
pub const QR_INLINE_FILENAME: &str = "check-in-qr.png";

/// Fixed non-ticket demonstration QR payload for admin template preview (`API-103`) and test-send (`API-104`).
///
/// Guaranteed to fail `parse_ticket_qr` and production `API-71` check-in (`len != 24`, no `EH1:` prefix).
pub const DEMO_PREVIEW_QR_PAYLOAD: &str = "PREVIEW-NOT-A-VALID-TICKET";

/// Fixed non-ticket demonstration Ticket ID for admin template preview and test-send.
///
/// Guaranteed to fail `normalize_ticket_id` and production `API-71` check-in (contains non-hex letters).
pub const DEMO_PREVIEW_TICKET_ID_DISPLAY: &str = "DEMO-NOTV-ALID-QR00-PRVW";

/// In-memory grayscale PNG bytes produced by integer-scaled QR rendering.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderedQrPng {
    png_bytes: Vec<u8>,
    pub width_px: u32,
    pub height_px: u32,
    pub module_count: usize,
    pub scale_px: usize,
}

impl RenderedQrPng {
    #[must_use]
    pub fn png_bytes(&self) -> &[u8] {
        &self.png_bytes
    }

    #[must_use]
    pub fn into_png_bytes(self) -> Vec<u8> {
        self.png_bytes
    }
}

impl fmt::Debug for RenderedQrPng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderedQrPng")
            .field("byte_len", &self.png_bytes.len())
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("module_count", &self.module_count)
            .field("scale_px", &self.scale_px)
            .finish()
    }
}

/// Structured error returned by QR rendering without exposing ticket codes or payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketQrError {
    InvalidTicketCode,
    QrEncodeFailed(String),
    ImageSizeOverflow,
    PngEncodeFailed(String),
}

impl fmt::Display for TicketQrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTicketCode => {
                f.write_str("ticket code failed canonical 20-char uppercase hex validation")
            }
            Self::QrEncodeFailed(reason) => write!(f, "QR matrix encoding failed: {reason}"),
            Self::ImageSizeOverflow => f.write_str("QR image buffer size exceeded bounds"),
            Self::PngEncodeFailed(reason) => write!(f, "QR PNG encoding failed: {reason}"),
        }
    }
}

impl std::error::Error for TicketQrError {}

impl From<TicketQrError> for AppError {
    fn from(err: TicketQrError) -> Self {
        Self::Internal(err.to_string())
    }
}

/// Format a canonical 20-char ticket code into five 4-char hyphenated groups (`XXXX-XXXX-XXXX-XXXX-XXXX`),
/// matching frontend `formatTicketId` display and manual check-in input acceptance.
///
/// # Errors
/// Returns `TicketQrError::InvalidTicketCode` if `ticket_code` is not a valid 20-char hex code.
pub fn format_ticket_id_display(ticket_code: &str) -> Result<String, TicketQrError> {
    let canonical =
        normalize_ticket_id(ticket_code).map_err(|_| TicketQrError::InvalidTicketCode)?;
    if canonical.len() != TICKET_CODE_LEN || !canonical.is_ascii() {
        return Err(TicketQrError::InvalidTicketCode);
    }
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &canonical[0..4],
        &canonical[4..8],
        &canonical[8..12],
        &canonical[12..16],
        &canonical[16..20],
    ))
}

/// Build a unique, non-sensitive MIME `Content-ID` scoped to an email row and mail domain.
#[must_use]
pub fn make_qr_content_id(email_pid: Uuid, mail_domain: &str) -> String {
    let sanitized_domain: String = mail_domain
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
        .collect();
    let domain = if sanitized_domain.is_empty() {
        "localhost"
    } else {
        sanitized_domain.as_str()
    };
    format!("ticket-qr-{}@{domain}", email_pid.simple())
}

/// Render a production ticket's canonical QR payload (`EH1:<20_HEX>`) and grouped Ticket ID in memory.
///
/// # Errors
/// Returns `TicketQrError` if the ticket code is malformed or QR/PNG encoding fails.
pub fn render_ticket_qr_png(
    ticket: &EventTicketModel,
) -> Result<(String, RenderedQrPng), TicketQrError> {
    render_ticket_qr_png_from_code(&ticket.ticket_code)
}

/// Render QR PNG bytes and grouped Ticket ID from a raw ticket code using canonical `format_qr_payload`.
///
/// # Errors
/// Returns `TicketQrError` if the ticket code is malformed or QR/PNG encoding fails.
pub fn render_ticket_qr_png_from_code(
    ticket_code: &str,
) -> Result<(String, RenderedQrPng), TicketQrError> {
    let canonical =
        normalize_ticket_id(ticket_code).map_err(|_| TicketQrError::InvalidTicketCode)?;
    let display_id = format_ticket_id_display(&canonical)?;
    let payload = format_qr_payload(&canonical);
    if parse_ticket_qr(&payload).is_err() {
        return Err(TicketQrError::InvalidTicketCode);
    }
    let rendered = render_qr_png_for_payload(&payload)?;
    Ok((display_id, rendered))
}

/// Render the non-ticket demonstration QR PNG used exclusively by admin template previews and test emails.
///
/// # Errors
/// Returns `TicketQrError` if QR or PNG encoding fails.
pub fn render_demo_preview_qr_png() -> Result<RenderedQrPng, TicketQrError> {
    if parse_ticket_qr(DEMO_PREVIEW_QR_PAYLOAD).is_ok()
        || normalize_ticket_id(DEMO_PREVIEW_TICKET_ID_DISPLAY).is_ok()
    {
        return Err(TicketQrError::InvalidTicketCode);
    }
    render_qr_png_for_payload(DEMO_PREVIEW_QR_PAYLOAD)
}

fn render_qr_png_for_payload(payload: &str) -> Result<RenderedQrPng, TicketQrError> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), QR_EC_LEVEL)
        .map_err(|e| TicketQrError::QrEncodeFailed(e.to_string()))?;
    let module_count = code.width();
    let total_modules = module_count
        .checked_add(QR_QUIET_ZONE_MODULES * 2)
        .ok_or(TicketQrError::ImageSizeOverflow)?;
    if total_modules == 0 {
        return Err(TicketQrError::ImageSizeOverflow);
    }

    let scale_px = QR_TARGET_PIXEL_SIZE
        .saturating_add(total_modules / 2)
        .checked_div(total_modules)
        .unwrap_or(1)
        .clamp(4, 16);
    let pixel_side = total_modules
        .checked_mul(scale_px)
        .ok_or(TicketQrError::ImageSizeOverflow)?;
    let buf_len = pixel_side
        .checked_mul(pixel_side)
        .ok_or(TicketQrError::ImageSizeOverflow)?;
    let pixel_side_u32 = u32::try_from(pixel_side).map_err(|_| TicketQrError::ImageSizeOverflow)?;

    let colors = code.to_colors();
    let mut pixels = vec![255u8; buf_len];

    for my in 0..module_count {
        for mx in 0..module_count {
            if colors[my * module_count + mx] == Color::Dark {
                let start_x = (mx + QR_QUIET_ZONE_MODULES) * scale_px;
                let start_y = (my + QR_QUIET_ZONE_MODULES) * scale_px;
                for dy in 0..scale_px {
                    let row_offset = (start_y + dy) * pixel_side + start_x;
                    pixels[row_offset..row_offset + scale_px].fill(0u8);
                }
            }
        }
    }

    let mut png_bytes = Vec::with_capacity(4096);
    let encoder = PngEncoder::new(Cursor::new(&mut png_bytes));
    encoder
        .write_image(
            &pixels,
            pixel_side_u32,
            pixel_side_u32,
            ColorType::L8.into(),
        )
        .map_err(|e| TicketQrError::PngEncodeFailed(e.to_string()))?;

    Ok(RenderedQrPng {
        png_bytes,
        width_px: pixel_side_u32,
        height_px: pixel_side_u32,
        module_count,
        scale_px,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::event_tickets::{generate_random_ticket_code, QR_PREFIX};
    use image::ImageFormat;

    fn decode_qr_png(png_bytes: &[u8]) -> String {
        let gray = image::load_from_memory_with_format(png_bytes, ImageFormat::Png)
            .expect("valid PNG bytes")
            .into_luma8();
        let mut prepared = rqrr::PreparedImage::prepare(gray);
        let grids = prepared.detect_grids();
        assert_eq!(grids.len(), 1, "expected exactly 1 QR code in PNG");
        let (_meta, content) = grids[0].decode().expect("QR grid should decode");
        content
    }

    #[test]
    fn renders_deterministic_crisp_png_matching_canonical_payload_and_scanner() {
        let code = "0123456789ABCDEF0123";
        let (display_id_1, first) =
            render_ticket_qr_png_from_code(code).expect("QR renders cleanly");
        let (display_id_2, second) =
            render_ticket_qr_png_from_code(code).expect("QR renders deterministically");

        assert_eq!(display_id_1, "0123-4567-89AB-CDEF-0123");
        assert_eq!(display_id_1, display_id_2);
        assert_eq!(
            first.png_bytes(),
            second.png_bytes(),
            "PNG encoding must be deterministic"
        );
        assert_eq!(
            &first.png_bytes()[..8],
            b"\x89PNG\r\n\x1a\n",
            "output must be valid PNG"
        );
        assert_eq!(first.width_px, first.height_px);
        assert!(
            (280..=360).contains(&first.width_px),
            "expected ~320x320 px, got {}x{}",
            first.width_px,
            first.height_px
        );
        assert_eq!(
            first.width_px as usize,
            (first.module_count + QR_QUIET_ZONE_MODULES * 2) * first.scale_px
        );

        let decoded_img = image::load_from_memory_with_format(first.png_bytes(), ImageFormat::Png)
            .expect("decode PNG")
            .into_luma8();
        assert_eq!(decoded_img.width(), first.width_px);
        assert_eq!(decoded_img.height(), first.height_px);

        // Strict binary black/white: zero antialiased gray pixels.
        assert!(
            decoded_img.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255),
            "image must not contain antialiased gray pixels"
        );

        // Verify >=4 module quiet zone around all four edges is pure white.
        let qz_px = (QR_QUIET_ZONE_MODULES * first.scale_px) as u32;
        for y in 0..first.height_px {
            for x in 0..first.width_px {
                let in_quiet_zone = x < qz_px
                    || y < qz_px
                    || x >= first.width_px - qz_px
                    || y >= first.height_px - qz_px;
                if in_quiet_zone {
                    assert_eq!(
                        decoded_img.get_pixel(x, y).0[0],
                        255,
                        "quiet zone pixel ({x},{y}) must be pure white"
                    );
                }
            }
        }

        // Independent QR decode round-trip matches canonical EH1 payload & backend parser.
        let payload = decode_qr_png(first.png_bytes());
        assert_eq!(payload, format_qr_payload(code));
        assert!(payload.starts_with(QR_PREFIX));
        assert_eq!(parse_ticket_qr(&payload).expect("valid QR payload"), code);
        assert_eq!(
            normalize_ticket_id(&display_id_1).expect("manual entry normalizes"),
            code
        );
    }

    #[test]
    fn random_csprng_tickets_roundtrip_cleanly_through_qr_png() {
        for _ in 0..5 {
            let code = generate_random_ticket_code().expect("CSPRNG works");
            let (display_id, png) =
                render_ticket_qr_png_from_code(&code).expect("render random ticket QR");
            let decoded = decode_qr_png(png.png_bytes());
            assert_eq!(decoded, format_qr_payload(&code));
            assert_eq!(parse_ticket_qr(&decoded).unwrap(), code);
            assert_eq!(normalize_ticket_id(&display_id).unwrap(), code);
        }
    }

    #[test]
    fn rejects_malformed_ticket_codes_without_panicking() {
        for bad in [
            "",
            "SHORT",
            "0123456789ABCDEF012G",
            "EH1:0123456789ABCDEF0123",
        ] {
            assert_eq!(
                render_ticket_qr_png_from_code(bad).unwrap_err(),
                TicketQrError::InvalidTicketCode,
                "expected InvalidTicketCode for {bad:?}"
            );
        }
    }

    #[test]
    fn demo_preview_qr_never_validates_as_real_ticket_and_redacts_debug() {
        assert!(parse_ticket_qr(DEMO_PREVIEW_QR_PAYLOAD).is_err());
        assert!(normalize_ticket_id(DEMO_PREVIEW_TICKET_ID_DISPLAY).is_err());
        let demo = render_demo_preview_qr_png().expect("demo preview renders");
        let decoded = decode_qr_png(demo.png_bytes());
        assert_eq!(decoded, DEMO_PREVIEW_QR_PAYLOAD);
        assert!(parse_ticket_qr(&decoded).is_err());

        let dbg = format!("{demo:?}");
        assert!(dbg.contains("byte_len"));
        assert!(!dbg.contains(&format!("{:?}", demo.png_bytes())));
    }

    #[test]
    fn content_id_is_deterministic_ascii_and_free_of_secrets() {
        let email_pid = Uuid::from_u128(0x018f_0000_0000_7000_8000_0000_0000_0003);
        let cid = make_qr_content_id(email_pid, "fcaj.example.test\r\n");
        assert!(cid.is_ascii());
        assert!(!cid.contains(['\r', '\n', '<', '>']));
        assert!(cid.ends_with("@fcaj.example.test"));
    }
}
