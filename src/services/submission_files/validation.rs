//! Presentation file filename, MIME type, size bound, and magic-bytes validation.

use serde_json::json;

use crate::{
    errors::AppError,
    extractors::valid_json::NUL_MARKER,
    models::speaker_submission_files::{FileKind, MAX_DECLARED_SIZE_BYTES},
    settings::SubmissionFilesSettings,
};

const MAX_FILENAME_CHARS: usize = 255;
pub(super) const MAX_MAGIC_BYTES: usize = 5;
const PDF_MAGIC: &[u8] = b"%PDF-";
const PPTX_MAGIC: &[u8] = b"PK\x03\x04";

/// Upload initiation input (API-26).
#[derive(Debug, Clone)]
pub struct InitUploadInput {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
}

/// Sanitized & validated upload metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedUploadMetadata {
    pub original_filename: String,
    pub file_kind: FileKind,
    pub content_type: String,
    pub declared_size_bytes: i64,
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Clean display filename: reject NUL, extract last path segment (`/` and `\`),
/// strip control & bidi override characters, collapse whitespace, trim (design 11.18.4).
pub fn clean_filename_segment(raw: &str) -> Result<String, AppError> {
    if raw.contains('\0') {
        return Err(AppError::validation(
            "filename",
            NUL_MARKER,
            "The filename must not contain a NUL character.",
        ));
    }

    let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stripped: String = basename
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_control(c))
        .collect();
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");

    if collapsed.is_empty() {
        return Err(AppError::validation(
            "filename",
            "length",
            "The filename must not be empty.",
        ));
    }

    Ok(collapsed)
}

fn truncate_filename_preserving_ext(cleaned: &str, ext: &str) -> String {
    if cleaned.chars().count() <= MAX_FILENAME_CHARS {
        return cleaned.to_string();
    }
    let ext_with_dot_len = 1 + ext.chars().count();
    let max_stem = MAX_FILENAME_CHARS.saturating_sub(ext_with_dot_len);
    let stem = cleaned
        .rsplit_once('.')
        .map_or("", |(s, _)| s)
        .chars()
        .take(max_stem)
        .collect::<String>();
    format!("{stem}.{ext}")
}

/// Validate filename extension, MIME type, and size bounds against `SubmissionFilesSettings`.
pub fn validate_and_sanitize_metadata(
    input: &InitUploadInput,
    settings: &SubmissionFilesSettings,
) -> Result<ValidatedUploadMetadata, AppError> {
    let cleaned = clean_filename_segment(&input.filename)?;

    let (stem, ext) = cleaned.rsplit_once('.').ok_or_else(|| {
        AppError::validation(
            "filename",
            "extension_not_allowed",
            "Only .pdf and .pptx files are accepted.",
        )
    })?;

    if stem.trim().is_empty() {
        return Err(AppError::validation(
            "filename",
            "extension_not_allowed",
            "Only .pdf and .pptx files are accepted.",
        ));
    }

    let file_kind = match ext.to_ascii_lowercase().as_str() {
        "pdf" => FileKind::Pdf,
        "pptx" => FileKind::Pptx,
        _ => {
            return Err(AppError::validation(
                "filename",
                "extension_not_allowed",
                "Only .pdf and .pptx files are accepted.",
            ));
        }
    };

    if !settings
        .allowed_kinds
        .iter()
        .any(|k| k.eq_ignore_ascii_case(file_kind.as_str()))
    {
        return Err(AppError::validation(
            "filename",
            "extension_not_allowed",
            "This file type is not currently allowed for upload.",
        ));
    }

    let original_filename = truncate_filename_preserving_ext(&cleaned, ext);

    let expected_ct = file_kind.expected_content_type();
    let trimmed_ct = input.content_type.trim();
    if trimmed_ct != expected_ct {
        return Err(AppError::validation(
            "content_type",
            "content_type_mismatch",
            "The MIME type does not match the file extension.",
        ));
    }

    let max_size = settings.max_size_bytes.min(MAX_DECLARED_SIZE_BYTES);
    if input.size_bytes < 1 || input.size_bytes > max_size {
        return Err(AppError::validation_with_params(
            "size_bytes",
            "range",
            "The file size exceeds the allowed limit.",
            json!({ "min": 1, "max": max_size }),
        ));
    }

    Ok(ValidatedUploadMetadata {
        original_filename,
        file_kind,
        content_type: expected_ct.to_string(),
        declared_size_bytes: input.size_bytes,
    })
}

/// Verify file magic prefix matches PDF (`%PDF-`) or PPTX (`PK\x03\x04`).
#[must_use]
pub fn has_valid_magic_bytes(kind: FileKind, prefix: &[u8]) -> bool {
    match kind {
        FileKind::Pdf => prefix.starts_with(PDF_MAGIC),
        FileKind::Pptx => prefix.starts_with(PPTX_MAGIC),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_sf() -> SubmissionFilesSettings {
        SubmissionFilesSettings::default()
    }

    #[test]
    fn clean_filename_strips_paths_controls_bidi_and_collapses_spaces() {
        assert_eq!(
            clean_filename_segment("C:\\fakepath\\  my\u{202E}  slides\t\n.pdf  ").unwrap(),
            "my slides.pdf"
        );
        assert_eq!(
            clean_filename_segment("/tmp/dir/talk.v2.pptx").unwrap(),
            "talk.v2.pptx"
        );
        assert!(clean_filename_segment("foo\0bar.pdf").is_err());
        assert!(clean_filename_segment("dir/").is_err());
        assert!(clean_filename_segment("\u{202E}   \t").is_err());
    }

    #[test]
    fn metadata_validation_accepts_pdf_and_pptx() {
        let sf = default_sf();
        let pdf = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "Rust  Prod.PDF".into(),
                content_type: "application/pdf".into(),
                size_bytes: 1024,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(pdf.file_kind, FileKind::Pdf);
        assert_eq!(pdf.original_filename, "Rust Prod.PDF");
        assert_eq!(pdf.content_type, "application/pdf");

        let pptx = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "slides.v1.pptx".into(),
                content_type: FileKind::Pptx.expected_content_type().into(),
                size_bytes: sf.max_size_bytes,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(pptx.file_kind, FileKind::Pptx);
    }

    #[test]
    fn metadata_validation_truncates_long_filename_preserving_ext() {
        let sf = default_sf();
        let long_stem = "a".repeat(260);
        let res = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: format!("{long_stem}.pdf"),
                content_type: "application/pdf".into(),
                size_bytes: 100,
            },
            &sf,
        )
        .unwrap();
        assert_eq!(res.original_filename.chars().count(), 255);
        assert!(res.original_filename.ends_with(".pdf"));
    }

    #[test]
    fn metadata_validation_rejects_bad_extensions_mimes_and_sizes() {
        let sf = default_sf();
        for bad_name in ["deck.ppt", "deck.pptm", "deck.pdf.exe", ".pdf", "noext"] {
            let err = validate_and_sanitize_metadata(
                &InitUploadInput {
                    filename: bad_name.into(),
                    content_type: "application/pdf".into(),
                    size_bytes: 100,
                },
                &sf,
            )
            .unwrap_err();
            assert!(matches!(err, AppError::ValidationFailed(_)), "{bad_name}");
        }

        let err_ct = validate_and_sanitize_metadata(
            &InitUploadInput {
                filename: "deck.pdf".into(),
                content_type: FileKind::Pptx.expected_content_type().into(),
                size_bytes: 100,
            },
            &sf,
        )
        .unwrap_err();
        assert!(
            matches!(err_ct, AppError::ValidationFailed(v) if v["content_type"][0]["code"] == "content_type_mismatch")
        );

        for bad_size in [0, -1, sf.max_size_bytes + 1] {
            let err_sz = validate_and_sanitize_metadata(
                &InitUploadInput {
                    filename: "deck.pdf".into(),
                    content_type: "application/pdf".into(),
                    size_bytes: bad_size,
                },
                &sf,
            )
            .unwrap_err();
            assert!(
                matches!(err_sz, AppError::ValidationFailed(v) if v["size_bytes"][0]["code"] == "range"),
                "size={bad_size}"
            );
        }
    }

    #[test]
    fn magic_bytes_check_matches_pdf_and_pptx_only() {
        assert!(has_valid_magic_bytes(FileKind::Pdf, b"%PDF-1.7\n"));
        assert!(!has_valid_magic_bytes(FileKind::Pdf, b"%PDF"));
        assert!(!has_valid_magic_bytes(FileKind::Pdf, b"PK\x03\x04"));
        assert!(has_valid_magic_bytes(FileKind::Pptx, b"PK\x03\x04\x14\x00"));
        assert!(!has_valid_magic_bytes(FileKind::Pptx, b"PK\x03"));
        assert!(!has_valid_magic_bytes(FileKind::Pptx, b"%PDF-1.7"));
    }
}
