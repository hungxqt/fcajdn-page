//! Pagination parameters, search-pattern escaping and sort parsing shared by list endpoints
//! (design 8.1).

use loco_rs::model::query::PaginationQuery;
use serde::{de, Deserialize, Deserializer};
use validator::Validate;

use crate::errors::AppError;

pub const DEFAULT_PAGE_SIZE: u64 = 25;
pub const MAX_PAGE_SIZE: u64 = 100;
/// Upper bound of `page`, so `(page - 1) * page_size` always fits an `i64` (SEC-05).
pub const MAX_PAGE: u64 = 1_000_000;

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    DEFAULT_PAGE_SIZE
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

/// Error for an unknown `sort` value (`validation_failed`, field `sort`).
#[must_use]
pub fn invalid_sort() -> AppError {
    AppError::validation("sort", "invalid_sort", "Giá trị sort không hợp lệ.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ilike_pattern_escapes_wildcards() {
        assert_eq!(ilike_pattern("abc"), "%abc%");
        assert_eq!(ilike_pattern("50%_off\\"), "%50\\%\\_off\\\\%");
        assert_eq!(ilike_pattern(""), "%%");
        assert_eq!(ilike_pattern("Đạt_"), "%Đạt\\_%");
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
