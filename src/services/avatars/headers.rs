use axum::http::{header, HeaderMap};
use uuid::Uuid;

use super::AvatarError;
use crate::{errors::AppError, settings::AppSettings};

#[must_use]
pub fn avatar_etag(version: i64) -> String {
    format!("\"avatar-{version}\"")
}

/// Parse mandatory `If-Match` precondition header for `/me/avatar` mutations (design 8.18.1).
///
/// Requires a single strong ETag strictly matching `"avatar-<N>"` where `<N>` is canonical
/// non-negative decimal integer (`0` or non-zero without leading zeroes) fitting in `i64`.
/// Rejects `*`, weak `W/"..."`, multiple tags, leading zeros, negative values, or overflow.
pub fn parse_if_match_header(headers: &HeaderMap) -> Result<i64, AvatarError> {
    let mut values = headers.get_all(header::IF_MATCH).iter();
    let Some(first) = values.next() else {
        return Err(AppError::PreconditionRequired.into());
    };
    if values.next().is_some() {
        return Err(AvatarError::InvalidIfMatch);
    }
    let raw = first.to_str().map_err(|_| AvatarError::InvalidIfMatch)?;
    let trimmed = raw.trim_matches(|c| matches!(c, ' ' | '\t'));
    let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return Err(AvatarError::InvalidIfMatch);
    };
    let Some(digits) = inner.strip_prefix("avatar-") else {
        return Err(AvatarError::InvalidIfMatch);
    };
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return Err(AvatarError::InvalidIfMatch);
    }
    digits
        .parse::<i64>()
        .ok()
        .filter(|&v| v >= 0)
        .ok_or(AvatarError::InvalidIfMatch)
}

/// Parse mandatory `Upload-Attempt-ID` header requiring a canonical hyphenated UUID v4 (design 8.18.2).
pub fn parse_upload_attempt_id_header(headers: &HeaderMap) -> Result<Uuid, AppError> {
    let mut values = headers.get_all("upload-attempt-id").iter();
    let Some(first) = values.next() else {
        return Err(AppError::InvalidRequest(
            "missing Upload-Attempt-ID header".to_string(),
        ));
    };
    if values.next().is_some() {
        return Err(AppError::InvalidRequest(
            "duplicate Upload-Attempt-ID header".to_string(),
        ));
    }
    let raw = first
        .to_str()
        .map_err(|_| AppError::InvalidRequest("invalid Upload-Attempt-ID encoding".to_string()))?;
    parse_canonical_uuid_v4(raw.trim_matches(|c| matches!(c, ' ' | '\t'))).ok_or_else(|| {
        AppError::InvalidRequest("Upload-Attempt-ID must be a canonical UUID v4".to_string())
    })
}

fn parse_canonical_uuid_v4(raw: &str) -> Option<Uuid> {
    if raw.len() != 36 {
        return None;
    }
    let id = Uuid::parse_str(raw).ok()?;
    if id.get_version() == Some(uuid::Version::Random) && id.get_variant() == uuid::Variant::RFC4122
    {
        Some(id)
    } else {
        None
    }
}

/// Ensures avatar mutations are currently enabled via `settings.avatars.enabled` (design 14.9).
pub fn ensure_avatars_enabled(settings: &AppSettings) -> Result<(), AppError> {
    if !settings.avatars.enabled {
        return Err(AppError::ServiceUnavailable(
            "avatar mutations are disabled by settings.avatars.enabled".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderName, HeaderValue};

    use super::*;

    #[test]
    fn if_match_header_strict_parsing() {
        let missing = HeaderMap::new();
        assert!(matches!(
            parse_if_match_header(&missing),
            Err(AvatarError::App(AppError::PreconditionRequired))
        ));

        for valid in [
            ("\"avatar-0\"", 0),
            ("\"avatar-1\"", 1),
            ("  \"avatar-42\" \t", 42),
            ("\"avatar-9223372036854775807\"", i64::MAX),
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::IF_MATCH, HeaderValue::from_static(valid.0));
            assert_eq!(
                parse_if_match_header(&h).unwrap(),
                valid.1,
                "valid: {}",
                valid.0
            );
        }

        for invalid in [
            "*",
            "W/\"avatar-1\"",
            "w/\"avatar-1\"",
            "avatar-1",
            "\"avatar-00\"",
            "\"avatar-01\"",
            "\"avatar--1\"",
            "\"avatar-+1\"",
            "\"avatar-\"",
            "\"avatar-abc\"",
            "\"avatar-9223372036854775808\"",
            "\"avatar-1\", \"avatar-2\"",
            "\"other-1\"",
            "\" avatar-1 \"",
            "",
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::IF_MATCH, HeaderValue::from_static(invalid));
            assert!(
                matches!(parse_if_match_header(&h), Err(AvatarError::InvalidIfMatch)),
                "must reject invalid If-Match {invalid}"
            );
        }

        let mut dup = HeaderMap::new();
        dup.append(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""));
        dup.append(header::IF_MATCH, HeaderValue::from_static("\"avatar-1\""));
        assert!(matches!(
            parse_if_match_header(&dup),
            Err(AvatarError::InvalidIfMatch)
        ));
    }

    #[test]
    fn upload_attempt_id_requires_single_canonical_uuid_v4() {
        let name = HeaderName::from_static("upload-attempt-id");
        let empty = HeaderMap::new();
        assert!(matches!(
            parse_upload_attempt_id_header(&empty),
            Err(AppError::InvalidRequest(_))
        ));

        let v4 = Uuid::new_v4().to_string();
        let mut ok_headers = HeaderMap::new();
        ok_headers.insert(name.clone(), HeaderValue::from_str(&v4).unwrap());
        assert_eq!(
            parse_upload_attempt_id_header(&ok_headers)
                .unwrap()
                .to_string(),
            v4
        );

        for bad in [
            "00000000-0000-0000-0000-000000000000",
            "550e8400-e29b-11d4-a716-446655440000", // UUID v1
            "550e8400e29b41d4a716446655440000",     // missing hyphens
            "not-a-uuid",
        ] {
            let mut h = HeaderMap::new();
            h.insert(name.clone(), HeaderValue::from_static(bad));
            assert!(
                matches!(
                    parse_upload_attempt_id_header(&h),
                    Err(AppError::InvalidRequest(_))
                ),
                "must reject non-v4 Upload-Attempt-ID {bad}"
            );
        }

        let mut dup = HeaderMap::new();
        dup.append(name.clone(), HeaderValue::from_str(&v4).unwrap());
        dup.append(name, HeaderValue::from_str(&v4).unwrap());
        assert!(matches!(
            parse_upload_attempt_id_header(&dup),
            Err(AppError::InvalidRequest(_))
        ));
    }
}
