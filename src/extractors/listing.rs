//! Pagination parameters, search-pattern escaping and sort parsing shared by list endpoints
//! (design 8.1).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use loco_rs::model::query::PaginationQuery;
use serde::{de, Deserialize, Deserializer};
use validator::Validate;

use crate::errors::AppError;

pub const DEFAULT_PAGE_SIZE: u64 = 25;
pub const MAX_PAGE_SIZE: u64 = 100;
pub const DEFAULT_ME_COLLECTION_PAGE_SIZE: u64 = 20;
pub const MAX_ME_COLLECTION_PAGE_SIZE: u64 = 50;
pub const MAX_ME_COLLECTION_PAGE: u64 = 10_000;
/// Upper bound of `page`, so `(page - 1) * page_size` always fits an `i64` (SEC-05).
pub const MAX_PAGE: u64 = 1_000_000;
/// Unauthenticated public discovery `OFFSET` ceiling (`Finding 26`, `API-14` & `API-16`).
pub const MAX_PUBLIC_PAGE: u64 = 1_000;

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    DEFAULT_PAGE_SIZE
}

const fn default_me_collection_page_size() -> u64 {
    DEFAULT_ME_COLLECTION_PAGE_SIZE
}

/// `#[serde(flatten)]` buffers values as strings, so a plain `u64` field fails on
/// `serde_urlencoded` input ("invalid type: string"). Accept both a number and a numeric string.
pub(crate) fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    struct V;
    impl de::Visitor<'_> for V {
        type Value = u64;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a non-negative integer")
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<u64, E> {
            Ok(v)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<u64, E> {
            // Negative saturates to 0, so the `range(min = 1)` rule reports `range` (same as 0).
            Ok(u64::try_from(v).unwrap_or(0))
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<u64, E> {
            match v.parse::<u64>() {
                Ok(n) => Ok(n),
                Err(_) if v.parse::<i64>().is_ok() => Ok(0),
                Err(e) => Err(E::custom(e)),
            }
        }
    }
    d.deserialize_any(V)
}

/// `?page=&page_size=`. Out-of-range values are rejected, not clamped.
///
/// Embed with `#[serde(flatten)]` plus `#[validate(nested)]` in endpoint query structs.
#[derive(Debug, Clone, Copy, Deserialize, Validate)]
pub struct PageParams {
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(default = "default_page_size", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

impl Default for PageParams {
    fn default() -> Self {
        Self {
            page: default_page(),
            page_size: default_page_size(),
        }
    }
}

impl PageParams {
    #[must_use]
    pub const fn to_loco(&self) -> PaginationQuery {
        PaginationQuery {
            page_size: self.page_size,
            page: self.page,
        }
    }
}

/// Bounded `?page=&page_size=` (`page <= 1_000`) for public unauthenticated endpoints (`API-14`, `API-16`).
#[derive(Debug, Clone, Copy, Deserialize, Validate)]
pub struct PublicPageParams {
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 1_000, message = "page must be between 1 and 1000."))]
    pub page: u64,
    #[serde(default = "default_page_size", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

impl Default for PublicPageParams {
    fn default() -> Self {
        Self {
            page: default_page(),
            page_size: default_page_size(),
        }
    }
}

impl PublicPageParams {
    #[must_use]
    pub const fn to_page_params(self) -> PageParams {
        PageParams {
            page: self.page,
            page_size: self.page_size,
        }
    }
}

/// Bounded `?page=&page_size=` (`page <= 10_000`, `page_size <= 50`, default `20`)
/// for authenticated owner collection endpoints (`/api/v1/me/certificates`, `/api/v1/me/recaps`).
#[derive(Debug, Clone, Copy, Deserialize, Validate)]
pub struct MeCollectionPageParams {
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(min = 1, max = 10_000, message = "page must be between 1 and 10000."))]
    pub page: u64,
    #[serde(
        default = "default_me_collection_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 50, message = "page_size must be between 1 and 50."))]
    pub page_size: u64,
}

impl Default for MeCollectionPageParams {
    fn default() -> Self {
        Self {
            page: default_page(),
            page_size: default_me_collection_page_size(),
        }
    }
}

impl MeCollectionPageParams {
    #[must_use]
    pub const fn to_page_params(self) -> PageParams {
        PageParams {
            page: self.page,
            page_size: self.page_size,
        }
    }
}

const CURSOR_VERSION: u8 = 1;
const CURSOR_BYTES_LEN: usize = 18;
const CURSOR_ENCODED_LEN: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CursorScope {
    EmailCreatedAt = 1,
    EmailFailedAt = 2,
    CheckInTime = 3,
    AuditCreatedAt = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeIdCursor {
    pub scope: CursorScope,
    pub timestamp: DateTime<Utc>,
    pub id: i64,
}

impl TimeIdCursor {
    /// Encode `(scope, timestamp_micros, id)` into an opaque 24-char base64url keyset token.
    #[must_use]
    pub fn encode(self) -> String {
        let mut buf = [0_u8; CURSOR_BYTES_LEN];
        buf[0] = CURSOR_VERSION;
        buf[1] = self.scope as u8;
        buf[2..10].copy_from_slice(&self.timestamp.timestamp_micros().to_be_bytes());
        buf[10..18].copy_from_slice(&self.id.to_be_bytes());
        URL_SAFE_NO_PAD.encode(buf)
    }

    /// Decode and verify an opaque keyset token for `expected_scope`.
    ///
    /// # Errors
    /// Returns `400 validation_failed` on field `"cursor"` (`code = "invalid_cursor"`) if malformed,
    /// wrong version, out-of-range timestamp/id, or bound to a different endpoint/sort scope.
    pub fn decode(raw: &str, expected_scope: CursorScope) -> Result<Self, AppError> {
        let trimmed = raw.trim();
        let invalid =
            || AppError::validation("cursor", "invalid_cursor", "Giá trị cursor không hợp lệ.");
        if trimmed.len() != CURSOR_ENCODED_LEN {
            return Err(invalid());
        }
        let decoded = URL_SAFE_NO_PAD
            .decode(trimmed.as_bytes())
            .map_err(|_| invalid())?;
        if decoded.len() != CURSOR_BYTES_LEN {
            return Err(invalid());
        }
        if decoded[0] != CURSOR_VERSION || decoded[1] != expected_scope as u8 {
            return Err(invalid());
        }
        let ts_bytes: [u8; 8] = decoded[2..10].try_into().map_err(|_| invalid())?;
        let id_bytes: [u8; 8] = decoded[10..18].try_into().map_err(|_| invalid())?;
        let micros = i64::from_be_bytes(ts_bytes);
        let id = i64::from_be_bytes(id_bytes);
        if id <= 0 {
            return Err(invalid());
        }
        let timestamp = DateTime::from_timestamp_micros(micros).ok_or_else(invalid)?;
        Ok(Self {
            scope: expected_scope,
            timestamp,
            id,
        })
    }
}

/// Reject `?cursor=...` when combined with an explicit `?page=N` (`N > 1`).
///
/// # Errors
/// Returns `400 validation_failed` on `"cursor"` (`code = "cursor_conflicts_with_page"`).
pub fn reject_cursor_with_explicit_page(cursor: Option<&str>, page: u64) -> Result<(), AppError> {
    if cursor.is_some() && page > 1 {
        return Err(AppError::validation(
            "cursor",
            "cursor_conflicts_with_page",
            "Không được truyền đồng thời cursor và page > 1.",
        ));
    }
    Ok(())
}

/// `%…%` pattern for an `ILIKE ... ESCAPE '\'` match: `\`, `%` and `_` in `q` are literal.
/// Always pass the result as a bind parameter.
#[must_use]
pub fn ilike_pattern(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 2);
    out.push('%');
    for c in q.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// Fold Vietnamese and Latin diacritics to lowercase base characters, matching `public.f_vn_fold`
/// in PostgreSQL 17 across NFC and NFD inputs.
#[must_use]
pub fn fold_vn_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        // Strip NFD combining diacritical marks (U+0300..=U+036F), matching PG `[\u0300-\u036f]+`.
        if ('\u{0300}'..='\u{036F}').contains(&c) {
            continue;
        }
        let mapped = match c {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' | 'ă' | 'ằ' | 'ắ'
            | 'ẳ' | 'ẵ' | 'ặ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Â' | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ'
            | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'ä' | 'Ä' | 'å' | 'Å' | 'ā' | 'Ā' | 'ą' | 'Ą'
            | 'ǎ' | 'Ǎ' => 'a',
            'ç' | 'Ç' | 'ć' | 'Ć' | 'ĉ' | 'Ĉ' | 'ċ' | 'Ċ' | 'č' | 'Č' => 'c',
            'đ' | 'Đ' | 'ď' | 'Ď' => 'd',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ'
            | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' | 'ë' | 'Ë' | 'ē' | 'Ē' | 'ĕ' | 'Ĕ'
            | 'ė' | 'Ė' | 'ę' | 'Ę' | 'ě' | 'Ě' => 'e',
            'ĝ' | 'Ĝ' | 'ğ' | 'Ğ' | 'ġ' | 'Ġ' | 'ģ' | 'Ģ' => 'g',
            'ĥ' | 'Ĥ' => 'h',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' | 'î' | 'Î' | 'ï' | 'Ï'
            | 'ī' | 'Ī' | 'ĭ' | 'Ĭ' | 'į' | 'Į' => 'i',
            'ĵ' | 'Ĵ' => 'j',
            'ķ' | 'Ķ' => 'k',
            'ł' | 'Ł' | 'ĺ' | 'Ĺ' | 'ļ' | 'Ļ' | 'ľ' | 'Ľ' => 'l',
            'ñ' | 'Ñ' | 'ń' | 'Ń' | 'ņ' | 'Ņ' | 'ň' | 'Ň' => 'n',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ'
            | 'ở' | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ'
            | 'Ơ' | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' | 'ö' | 'Ö' | 'ø' | 'Ø' | 'ō' | 'Ō' | 'ŏ' | 'Ŏ'
            | 'ő' | 'Ő' | 'ǒ' | 'Ǒ' => 'o',
            'ŕ' | 'Ŕ' | 'ŗ' | 'Ŗ' | 'ř' | 'Ř' => 'r',
            'ś' | 'Ś' | 'ŝ' | 'Ŝ' | 'ş' | 'Ş' | 'š' | 'Š' => 's',
            'ţ' | 'Ţ' | 'ť' | 'Ť' => 't',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ'
            | 'Ũ' | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' | 'û' | 'Û' | 'ü' | 'Ü' | 'ū' | 'Ū'
            | 'ŭ' | 'Ŭ' | 'ů' | 'Ů' | 'ű' | 'Ű' | 'ų' | 'Ų' | 'ǔ' | 'Ǔ' => 'u',
            'ŵ' | 'Ŵ' => 'w',
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' | 'ÿ' | 'Ÿ' | 'ŷ' | 'Ŷ' => {
                'y'
            }
            'ź' | 'Ź' | 'ż' | 'Ż' | 'ž' | 'Ž' => 'z',
            other => {
                for lc in other.to_lowercase() {
                    if !('\u{0300}'..='\u{036F}').contains(&lc) {
                        out.push(lc);
                    }
                }
                continue;
            }
        };
        out.push(mapped);
    }
    out
}

/// Validate a trimmed single-line search query (`2..=100` folded base characters) and return
/// `(folded_like_pattern, raw_lower_like_pattern)` with `\`, `%`, and `_` escaped for `ESCAPE chr(92)`.
///
/// # Errors
/// Returns `400 validation_failed` on field `"q"` (`code = "length"`) if the folded string has
/// fewer than 2 or more than 100 characters.
pub fn parse_vn_search_patterns(raw_q: &str) -> Result<(String, String), AppError> {
    let raw_trimmed = raw_q.trim();
    let folded = fold_vn_search(raw_trimmed);
    let folded_trimmed = folded.trim();
    let len = folded_trimmed.chars().count();
    if !(2..=100).contains(&len) {
        return Err(AppError::validation(
            "q",
            "length",
            "The search query must be between 2 and 100 characters.",
        ));
    }
    Ok((
        ilike_pattern(folded_trimmed),
        ilike_pattern(&raw_trimmed.to_lowercase()),
    ))
}

/// Error for an unknown `sort` value (`validation_failed`, field `sort`).
#[must_use]
pub fn invalid_sort() -> AppError {
    AppError::validation("sort", "invalid_sort", "The sort value is invalid.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_vn_search_diacritics_nfc_nfd_and_latin() {
        assert_eq!(fold_vn_search("Đà Nẵng"), "da nang");
        assert_eq!(fold_vn_search("Chia Sẻ Kỹ Thuật"), "chia se ky thuat");
        assert_eq!(fold_vn_search("ĐẠI HỌC"), "dai hoc");
        assert_eq!(fold_vn_search("123abcXYZ"), "123abcxyz");
        // NFD decomposed Vietnamese (macOS keyboard style)
        assert_eq!(fold_vn_search("Đa\u{0300} Na\u{0306}\u{0303}ng"), "da nang");
        // Full Vietnamese 134-char coverage
        let lower_vn = "àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ";
        let upper_vn = "ÀÁẢÃẠĂẰẮẲẴẶÂẦẤẨẪẬÈÉẺẼẸÊỀẾỂỄỆÌÍỈĨỊÒÓỎÕỌÔỒỐỔỖỘƠỜỚỞỠỢÙÚỦŨỤƯỪỨỬỮỰỲÝỶỸỴĐ";
        let expected = "aaaaaaaaaaaaaaaaaeeeeeeeeeeeiiiiiooooooooooooooooouuuuuuuuuuuyyyyyd";
        assert_eq!(fold_vn_search(lower_vn), expected);
        assert_eq!(fold_vn_search(upper_vn), expected);
        // International Latin letters matching SQL f_vn_fold
        assert_eq!(fold_vn_search("José Łukasz Søren"), "jose lukasz soren");
    }

    #[test]
    fn parse_vn_search_patterns_validation_and_wildcards() {
        assert!(parse_vn_search_patterns("a").is_err());
        assert!(parse_vn_search_patterns("đ").is_err());
        // NFD single base character + combining mark must fail folded length >= 2
        assert!(parse_vn_search_patterns("a\u{0301}").is_err());
        // Combining marks only must fail folded length >= 2
        assert!(parse_vn_search_patterns("\u{0301}\u{0309}").is_err());
        let long = "a".repeat(101);
        assert!(parse_vn_search_patterns(&long).is_err());

        let (folded, raw) = parse_vn_search_patterns("100% a_b c\\d").unwrap();
        assert_eq!(folded, "%100\\% a\\_b c\\\\d%");
        assert_eq!(raw, "%100\\% a\\_b c\\\\d%");

        let (folded_nfd, _) = parse_vn_search_patterns("  Đa\u{0300} Nă\u{0303}ng  ").unwrap();
        assert_eq!(folded_nfd, "%da nang%");
        assert!(parse_vn_search_patterns("ab").is_ok());
        assert!(parse_vn_search_patterns("Đà").is_ok());
    }

    #[test]
    fn page_params_bounds() {
        let ok = |page, page_size| PageParams { page, page_size }.validate().is_ok();
        assert!(ok(1, 1));
        assert!(ok(1, 100));
        assert!(ok(1_000, 25));
        assert!(!ok(0, 25));
        assert!(ok(MAX_PAGE, 100));
        assert!(!ok(MAX_PAGE + 1, 25));
        assert!(!ok(u64::MAX, 100));
        assert!(!ok(u64::MAX / 2, 100));
        assert!(!ok(1, 0));
        assert!(!ok(1, 101));
        assert!(PageParams::default().validate().is_ok());
    }

    #[test]
    fn to_loco_copies_values() {
        let q = PageParams {
            page: 3,
            page_size: 40,
        }
        .to_loco();
        assert_eq!((q.page, q.page_size), (3, 40));
    }

    #[test]
    fn invalid_sort_is_validation_failed_on_sort() {
        let AppError::ValidationFailed(v) = invalid_sort() else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(v["sort"][0]["code"], "invalid_sort");
    }

    /// PLAN 1.3: `#[serde(flatten)]` must keep typed numbers working with `serde_urlencoded`
    /// (the deserializer behind `axum::extract::Query`).
    #[derive(Debug, Deserialize, Validate)]
    struct Query {
        #[serde(default)]
        sort: Option<String>,
        #[serde(flatten)]
        #[validate(nested)]
        page: PageParams,
    }

    /// Same code path as `ValidQuery`: `axum::extract::Query` (serde_urlencoded underneath).
    fn parse(qs: &str) -> Result<Query, axum::extract::rejection::QueryRejection> {
        let uri: axum::http::Uri = format!("/x?{qs}").parse().unwrap();
        axum::extract::Query::<Query>::try_from_uri(&uri).map(|q| q.0)
    }

    #[test]
    fn flatten_with_urlencoded_parses_numbers() {
        let q = parse("page=2&page_size=50&sort=-created_at").unwrap();
        assert_eq!((q.page.page, q.page.page_size), (2, 50));
        assert_eq!(q.sort.as_deref(), Some("-created_at"));
        assert!(q.validate().is_ok());
    }

    #[test]
    fn flatten_defaults_and_unknown_params() {
        let q = parse("unknown=1").unwrap();
        assert_eq!((q.page.page, q.page.page_size), (1, 25));
        assert!(q.sort.is_none());
    }

    #[test]
    fn flatten_out_of_range_fails_validation() {
        assert!(parse("page_size=101").unwrap().validate().is_err());
        assert!(parse("page=0").unwrap().validate().is_err());
    }

    #[test]
    fn json_numbers_and_plain_query_structs_work_too() {
        let p: PageParams = serde_json::from_str(r#"{"page":2,"page_size":10}"#).unwrap();
        assert_eq!((p.page, p.page_size), (2, 10));
        assert_eq!(
            serde_json::from_str::<PageParams>(r#"{"page":-1}"#)
                .unwrap()
                .page,
            0
        );
        let uri: axum::http::Uri = "/x?page=4&page_size=5".parse().unwrap();
        let q = axum::extract::Query::<PageParams>::try_from_uri(&uri).unwrap();
        assert_eq!((q.0.page, q.0.page_size), (4, 5));
    }

    fn error_json(err: &AppError) -> serde_json::Value {
        let AppError::ValidationFailed(v) = err else {
            panic!("expected ValidationFailed");
        };
        v.clone()
    }

    #[test]
    fn nested_errors_reach_the_body_under_leaf_names() {
        let errs = parse("page_size=101&page=0")
            .unwrap()
            .validate()
            .unwrap_err();
        let body = error_json(&AppError::from_validation_errors(&errs));
        assert_eq!(body["page_size"][0]["code"], "range");
        assert_eq!(body["page"][0]["code"], "range");
        assert!(body.get("value").is_none());
        assert!(
            !body.to_string().contains("101"),
            "submitted value must not be echoed"
        );
    }

    #[test]
    fn negative_and_zero_page_report_the_same_code() {
        for qs in ["page=-1", "page=0"] {
            let errs = parse(qs).unwrap().validate().unwrap_err();
            let body = error_json(&AppError::from_validation_errors(&errs));
            assert_eq!(body["page"][0]["code"], "range", "{qs}");
        }
    }

    #[test]
    fn lenient_u64_rejects_non_integers_under_flatten() {
        for qs in [
            "page=1.5",
            "page=",
            "page=99999999999999999999",
            "page=1e3",
            "page=-1.5",
        ] {
            assert!(parse(qs).is_err(), "{qs} must be a type error");
        }
    }

    #[test]
    fn flatten_non_numeric_is_a_parse_error() {
        assert!(parse("page=abc").is_err());
    }
}
