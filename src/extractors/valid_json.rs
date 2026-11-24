//! `ValidJson` / `ValidQuery`: parse, then run `validator` rules, and report failures in the
//! `ErrorDetail` shape (design 5.7, 8.1). Also the serde helpers for request DTOs.

use axum::{
    extract::{rejection::JsonRejection, FromRequest, FromRequestParts, Request},
    http::{request::Parts, StatusCode},
    Json,
};
use loco_rs::{controller::ErrorDetail, Error};
use serde::{de::DeserializeOwned, Deserialize, Deserializer};
use validator::Validate;

use crate::errors::AppError;

pub struct ValidJson<T>(pub T);

pub struct ValidQuery<T>(pub T);

/// Like [`ValidJson`], but an empty (or whitespace-only) body yields `T::default()`. A non-empty
/// body must carry a JSON content type (`400 invalid_request` otherwise); body-read failures such
/// as `413` keep their status and use the `ErrorDetail` shape.
pub struct OptionalValidJson<T>(pub T);

fn json_rejection(rejection: &JsonRejection) -> Error {
    let status = rejection.status();
    if let Some(field) = nul_field(&rejection.body_text()) {
        return nul_error(&field);
    }
    let err = AppError::InvalidRequest(rejection.body_text());
    match status {
        // Syntax, data and content-type problems are all `invalid_request` / 400.
        StatusCode::BAD_REQUEST
        | StatusCode::UNPROCESSABLE_ENTITY
        | StatusCode::UNSUPPORTED_MEDIA_TYPE => err.into(),
        // Body buffering failures (for example 413 when the body limit is hit) keep their status.
        other => Error::CustomError(other, ErrorDetail::new(err.code(), err.description())),
    }
}

impl<S, T> FromRequest<S> for ValidJson<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(value) = Json::<T>::from_request(req, state)
            .await
            .map_err(|r| json_rejection(&r))?;
        value
            .validate()
            .map_err(|e| AppError::from_validation_errors(&e))?;
        Ok(Self(value))
    }
}

fn is_json_content_type(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|m| {
            m == "application/json" || (m.starts_with("application/") && m.ends_with("+json"))
        })
}

impl<S, T> FromRequest<S> for OptionalValidJson<T>
where
    T: DeserializeOwned + Validate + Default,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let json_type = is_json_content_type(req.headers());
        let bytes = axum::body::Bytes::from_request(req, state)
            .await
            .map_err(|r| {
                let status = r.status();
                let err = AppError::InvalidRequest(r.body_text());
                Error::CustomError(status, ErrorDetail::new(err.code(), err.description()))
            })?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self(T::default()));
        }
        if !json_type {
            return Err(AppError::InvalidRequest("expected a JSON content type".into()).into());
        }
        let Json(value) = Json::<T>::from_bytes(&bytes).map_err(|r| json_rejection(&r))?;
        value
            .validate()
            .map_err(|e| AppError::from_validation_errors(&e))?;
        Ok(Self(value))
    }
}

impl<S, T> FromRequestParts<S> for ValidQuery<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let axum::extract::Query(value) =
            axum::extract::Query::<T>::from_request_parts(parts, state)
                .await
                .map_err(|r| {
                    let text = r.body_text();
                    // `q` is the only free-text query field.
                    if text.contains(NUL_MARKER) {
                        nul_error("q")
                    } else {
                        AppError::InvalidRequest(text).into()
                    }
                })?;
        value
            .validate()
            .map_err(|e| AppError::from_validation_errors(&e))?;
        Ok(Self(value))
    }
}

/// serde `deserialize_with`: trim surrounding whitespace.
///
/// # Errors
/// Fails when the value is not a string.
pub fn trimmed<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(String::deserialize(d)?.trim().to_string())
}

/// serde `deserialize_with`: trim an optional string.
///
/// # Errors
/// Fails when the value is neither null nor a string.
pub fn trimmed_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.map(|s| s.trim().to_string()))
}

/// serde `deserialize_with` for a trimmed optional string where an empty result is `None`.
///
/// # Errors
/// Fails when the value is neither null nor a string.
pub fn trimmed_nonempty_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(trimmed_opt(d)?.filter(|s| !s.is_empty()))
}

/// serde `deserialize_with` for PATCH fields that cannot be cleared: the key may be absent (use
/// `#[serde(default)]`), but an explicit `null` is a deserialization error (`invalid_request`).
///
/// # Errors
/// Fails on `null` or a value of the wrong type.
pub fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// Like [`present`] for strings: trims; `null` is an error.
///
/// # Errors
/// Fails on `null` or a non-string.
pub fn trimmed_present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Some(String::deserialize(d)?.trim().to_string()))
}

/// serde `deserialize_with` for PATCH fields that may be cleared: absent (with
/// `#[serde(default)]`) is `None`, `null` is `Some(None)`, a value is `Some(Some(v))`.
///
/// # Errors
/// Fails when a present value has the wrong type.
pub fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// [`double_option`] for strings: a present value is trimmed (an empty result stays `Some("")`).
///
/// # Errors
/// Fails when a present value is neither null nor a string.
pub fn trimmed_double_option<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(
        Option::<String>::deserialize(d)?.map(|s| s.trim().to_string()),
    ))
}

// ---------------------------------------------------------------------------------------------
// Control characters (design 11.5, SEC-03)
// ---------------------------------------------------------------------------------------------

/// Message of the serde error raised for a NUL character. [`ValidJson`] turns it into a
/// `400 validation_failed` on the offending field (a NUL would otherwise reach Postgres, which
/// rejects it with an untyped error and a 500).
pub const NUL_MARKER: &str = "contains_nul_character";

/// Single-line text: strip every control character (tab, CR, LF, ESC, ...), then trim.
///
/// # Errors
/// A NUL character is rejected, not stripped.
pub fn clean_single_line(s: &str) -> Result<String, &'static str> {
    if s.contains('\0') {
        return Err(NUL_MARKER);
    }
    Ok(s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string())
}

/// Multi-line text: keep `\n`, turn `\r\n` into `\n`, strip every other control character, trim.
///
/// # Errors
/// A NUL character is rejected, not stripped.
pub fn clean_multi_line(s: &str) -> Result<String, &'static str> {
    if s.contains('\0') {
        return Err(NUL_MARKER);
    }
    Ok(s.replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_string())
}

fn single<'de, D: Deserializer<'de>>(s: &str) -> Result<String, D::Error> {
    clean_single_line(s).map_err(<D::Error as serde::de::Error>::custom)
}

fn multi<'de, D: Deserializer<'de>>(s: &str) -> Result<String, D::Error> {
    clean_multi_line(s).map_err(<D::Error as serde::de::Error>::custom)
}

/// serde `deserialize_with`: single-line text (see [`clean_single_line`]).
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn single_line<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    single::<D>(&String::deserialize(d)?)
}

/// Optional [`single_line`].
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn single_line_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(|s| single::<D>(&s))
        .transpose()
}

/// Optional [`single_line`] where an empty result is `None`.
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn single_line_nonempty_opt<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    Ok(single_line_opt(d)?.filter(|s| !s.is_empty()))
}

/// [`single_line`] for PATCH fields that cannot be cleared (`null` is an error).
///
/// # Errors
/// Fails on `null`, a non-string or a NUL character.
pub fn single_line_present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    single_line(d).map(Some)
}

/// [`single_line`] for PATCH fields that may be cleared (see [`double_option`]).
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn single_line_double_option<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    single_line_opt(d).map(Some)
}

/// Optional [`single_line_nonempty_opt`] preserving absent (`None`) vs explicit clear (`Some(None)`).
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn single_line_nonempty_double_option<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    single_line_nonempty_opt(d).map(Some)
}

/// Every item of a list, [`single_line`].
///
/// # Errors
/// Fails on a non-string item or a NUL character.
pub fn single_line_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Vec::<String>::deserialize(d)?
        .iter()
        .map(|s| single::<D>(s))
        .collect()
}

/// Optional [`single_line_vec`].
///
/// # Errors
/// Fails on a non-string item or a NUL character.
pub fn single_line_vec_opt<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<String>>, D::Error> {
    Option::<Vec<String>>::deserialize(d)?
        .map(|v| v.iter().map(|s| single::<D>(s)).collect())
        .transpose()
}

/// serde `deserialize_with`: multi-line text (see [`clean_multi_line`]).
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn multi_line<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    multi::<D>(&String::deserialize(d)?)
}

/// Optional [`multi_line`].
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn multi_line_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(|s| multi::<D>(&s))
        .transpose()
}

/// Optional [`multi_line`] where an empty result is `None`.
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn multi_line_nonempty_opt<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    Ok(multi_line_opt(d)?.filter(|s| !s.is_empty()))
}

/// Optional [`multi_line_nonempty_opt`] preserving absent (`None`) vs explicit clear (`Some(None)`).
///
/// # Errors
/// Fails on a non-string or a NUL character.
pub fn multi_line_nonempty_double_option<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    multi_line_nonempty_opt(d).map(Some)
}

/// [`multi_line`] for PATCH fields that cannot be cleared (`null` is an error).
///
/// # Errors
/// Fails on `null`, a non-string or a NUL character.
pub fn multi_line_present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    multi_line(d).map(Some)
}

/// Field name for a serde error that carries [`NUL_MARKER`]: the last segment of the
/// `path: message` prefix that `axum::Json` puts in front, without a list index. `None` when
/// the error is something else.
fn nul_field(message: &str) -> Option<String> {
    if !message.contains(NUL_MARKER) {
        return None;
    }
    let head = message.split(NUL_MARKER).next().unwrap_or("");
    let path = head
        .trim_end()
        .trim_end_matches(':')
        .rsplit(": ")
        .next()
        .unwrap_or("");
    let last = path.rsplit('.').next().unwrap_or("");
    let name = last.split('[').next().unwrap_or("");
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    Some(if valid { name } else { "body" }.to_string())
}

fn nul_error(field: &str) -> Error {
    AppError::validation(
        field,
        "contains_nul",
        "The value must not contain a NUL character.",
    )
    .into()
}

/// serde `deserialize_with`: trim and lowercase an email address.
///
/// # Errors
/// Fails when the value is not a string or contains a NUL character.
pub fn normalized_email<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    if s.contains('\0') {
        return Err(<D::Error as serde::de::Error>::custom(NUL_MARKER));
    }
    Ok(s.trim().to_lowercase())
}

/// Custom `validator` helper requiring an `https://` prefix (case-insensitive).
///
/// # Errors
/// Returns `https_required` validation error if `url` does not start with `https://`.
pub fn https_required(url: &str) -> Result<(), validator::ValidationError> {
    if url
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        Ok(())
    } else {
        let mut e = validator::ValidationError::new("https_required");
        e.message = Some("The URL must use HTTPS.".into());
        Err(e)
    }
}

/// Normalize & validate an optional clearable `https://` resource URL PATCH field (`<= 500` chars).
/// Empty/whitespace strings and `null` clear the stored link (`Some(None)`); absent stays `None`.
///
/// # Errors
/// Returns `400 validation_failed` on `field` with `"length"`, `"url"`, or `"https_required"`.
pub fn normalize_https_resource_url_patch(
    field: &'static str,
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    use validator::ValidateUrl as _;

    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Ok(Some(None));
            }
            if trimmed.chars().count() > 500 {
                return Err(AppError::validation(
                    field,
                    "length",
                    "Liên kết tối đa 500 ký tự.",
                ));
            }
            if trimmed.chars().any(char::is_whitespace) || !trimmed.validate_url() {
                return Err(AppError::validation(field, "url", "URL không hợp lệ."));
            }
            if https_required(trimmed).is_err() {
                return Err(AppError::validation(
                    field,
                    "https_required",
                    "URL phải dùng https.",
                ));
            }
            Ok(Some(Some(format!("https://{}", &trimmed[8..]))))
        }
    }
}

/// Validate an optional clearable event `recap_markdown` PATCH field (`1..=10_000` Unicode scalar chars).
/// Empty/whitespace strings and `null` clear the stored recap (`Some(None)`); absent stays `None`.
///
/// # Errors
/// Returns `400 validation_failed` on `"recap_markdown"` with `"length"`.
pub fn validate_recap_markdown_patch(
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Ok(Some(None));
            }
            if trimmed.chars().count() > 10_000 {
                return Err(AppError::validation(
                    "recap_markdown",
                    "length",
                    "Nội dung tổng kết sự kiện tối đa 10000 ký tự.",
                ));
            }
            Ok(Some(Some(trimmed.to_string())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Dto {
        #[serde(deserialize_with = "normalized_email")]
        email: String,
        #[serde(deserialize_with = "trimmed")]
        name: String,
        #[serde(default, deserialize_with = "trimmed_opt")]
        nickname: Option<String>,
    }

    #[test]
    fn helpers_normalize_input() {
        let dto: Dto = serde_json::from_str(
            r#"{"email":"  Alice@Example.COM ","name":"  Alice  ","nickname":"  al "}"#,
        )
        .unwrap();
        assert_eq!(dto.email, "alice@example.com");
        assert_eq!(dto.name, "Alice");
        assert_eq!(dto.nickname.as_deref(), Some("al"));
    }

    #[test]
    fn optional_helper_keeps_none() {
        let dto: Dto = serde_json::from_str(r#"{"email":"a@b.c","name":"x"}"#).unwrap();
        assert!(dto.nickname.is_none());
        let dto: Dto =
            serde_json::from_str(r#"{"email":"a@b.c","name":"x","nickname":null}"#).unwrap();
        assert!(dto.nickname.is_none());
    }

    #[derive(Debug, Deserialize, Validate)]
    struct Patch {
        #[serde(default, deserialize_with = "trimmed_present")]
        #[validate(length(min = 3, message = "short"))]
        title: Option<String>,
        #[serde(default, deserialize_with = "double_option")]
        #[validate(length(min = 3, message = "short"))]
        note: Option<Option<String>>,
        #[serde(default, deserialize_with = "present")]
        count: Option<i64>,
    }

    #[test]
    fn double_option_tells_absent_from_null() {
        let p: Patch = serde_json::from_str("{}").unwrap();
        assert!(p.note.is_none() && p.title.is_none() && p.count.is_none());
        let p: Patch = serde_json::from_str(r#"{"note":null}"#).unwrap();
        assert_eq!(p.note, Some(None));
        let p: Patch = serde_json::from_str(r#"{"note":"abc"}"#).unwrap();
        assert_eq!(p.note, Some(Some("abc".to_string())));
    }

    #[test]
    fn present_rejects_null_and_trims() {
        assert!(serde_json::from_str::<Patch>(r#"{"title":null}"#).is_err());
        assert!(serde_json::from_str::<Patch>(r#"{"count":null}"#).is_err());
        let p: Patch = serde_json::from_str(r#"{"title":"  abc  ","count":3}"#).unwrap();
        assert_eq!(p.title.as_deref(), Some("abc"));
        assert_eq!(p.count, Some(3));
    }

    #[test]
    fn validator_runs_on_the_inner_value_only_when_present() {
        let ok: Patch = serde_json::from_str(r#"{"note":null}"#).unwrap();
        assert!(ok.validate().is_ok());
        let ok: Patch = serde_json::from_str("{}").unwrap();
        assert!(ok.validate().is_ok());
        let bad: Patch = serde_json::from_str(r#"{"note":"ab"}"#).unwrap();
        assert!(bad.validate().is_err());
        let bad: Patch = serde_json::from_str(r#"{"title":"ab"}"#).unwrap();
        assert!(bad.validate().is_err());
    }

    #[derive(Debug, Deserialize)]
    struct Text {
        #[serde(deserialize_with = "single_line")]
        one: String,
        #[serde(default, deserialize_with = "multi_line_opt")]
        many: Option<String>,
        #[serde(default, deserialize_with = "single_line_vec_opt")]
        items: Option<Vec<String>>,
    }

    #[test]
    fn single_line_list_items_are_cleaned() {
        let t: Text = serde_json::from_str(r#"{"one":"x","items":[" a\tb ","c"]}"#).unwrap();
        assert_eq!(t.items, Some(vec!["ab".to_string(), "c".to_string()]));
    }

    #[test]
    fn single_line_strips_every_control_character() {
        let t: Text =
            serde_json::from_str(r#"{"one":"  a\r\nb\tc\u001b[0m\u007fd\u0085e  "}"#).unwrap();
        assert_eq!(t.one, "abc[0mde");
    }

    #[test]
    fn multi_line_keeps_newlines_and_normalises_crlf() {
        let t: Text =
            serde_json::from_str(r#"{"one":"x","many":"\r\n a\r\nb\rc\u0007\n\nd \r\n"}"#).unwrap();
        assert_eq!(t.many.as_deref(), Some("a\nbc\n\nd"));
    }

    #[test]
    fn nul_is_rejected_by_every_variant() {
        assert!(serde_json::from_str::<Text>(r#"{"one":"a\u0000b"}"#).is_err());
        assert!(serde_json::from_str::<Text>(r#"{"one":"x","many":"a\u0000b"}"#).is_err());
        assert!(serde_json::from_str::<Text>(r#"{"one":"x","items":["ok","a\u0000b"]}"#).is_err());
        assert!(serde_json::from_str::<Text>(r#"{"one":"x","items":["a ok","b\u0001"]}"#).is_ok());
        assert_eq!(clean_single_line("a\0b"), Err(NUL_MARKER));
        assert_eq!(clean_multi_line("a\0b"), Err(NUL_MARKER));
    }

    #[test]
    fn nul_field_is_read_from_the_axum_message() {
        let msg = |path: &str| {
            format!("Failed to deserialize the JSON body into the target type: {path}: {NUL_MARKER} at line 1 column 20")
        };
        assert_eq!(nul_field(&msg("name")).as_deref(), Some("name"));
        assert_eq!(
            nul_field(&msg("location.venue_name")).as_deref(),
            Some("venue_name")
        );
        assert_eq!(nul_field(&msg("links[0].label")).as_deref(), Some("label"));
        assert_eq!(
            nul_field(&msg("expertise[1]")).as_deref(),
            Some("expertise")
        );
        assert_eq!(nul_field("expected value at line 1").as_deref(), None);
    }

    #[test]
    fn non_string_is_rejected() {
        assert!(serde_json::from_str::<Dto>(r#"{"email":1,"name":"x"}"#).is_err());
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct NonemptyPatchDto {
        #[serde(default, deserialize_with = "single_line_nonempty_double_option")]
        headline: Option<Option<String>>,
        #[serde(default, deserialize_with = "multi_line_nonempty_double_option")]
        bio: Option<Option<String>>,
    }

    #[test]
    fn nonempty_double_option_handles_absent_null_empty_control_and_values() {
        let absent: NonemptyPatchDto = serde_json::from_str(r"{}").unwrap();
        assert_eq!(absent.headline, None);
        assert_eq!(absent.bio, None);

        let nulls: NonemptyPatchDto =
            serde_json::from_str(r#"{"headline":null,"bio":null}"#).unwrap();
        assert_eq!(nulls.headline, Some(None));
        assert_eq!(nulls.bio, Some(None));

        let empties: NonemptyPatchDto =
            serde_json::from_str(r#"{"headline":"","bio":""}"#).unwrap();
        assert_eq!(empties.headline, Some(None));
        assert_eq!(empties.bio, Some(None));

        let blank_ctrl: NonemptyPatchDto =
            serde_json::from_str(r#"{"headline":" \u0007\n\t ","bio":" \r\n\t "}"#).unwrap();
        assert_eq!(blank_ctrl.headline, Some(None));
        assert_eq!(blank_ctrl.bio, Some(None));

        let valid: NonemptyPatchDto =
            serde_json::from_str(r#"{"headline":"  Staff Eng\n  ","bio":" Line 1\r\nLine 2 "}"#)
                .unwrap();
        assert_eq!(valid.headline, Some(Some("Staff Eng".to_string())));
        assert_eq!(valid.bio, Some(Some("Line 1\nLine 2".to_string())));

        assert!(serde_json::from_str::<NonemptyPatchDto>(r#"{"headline":"a\u0000b"}"#).is_err());
        assert!(serde_json::from_str::<NonemptyPatchDto>(r#"{"bio":"a\u0000b"}"#).is_err());
    }
}
