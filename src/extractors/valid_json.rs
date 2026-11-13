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
        let value: T = serde_json::from_slice(&bytes)
            .map_err(|e| AppError::InvalidRequest(format!("invalid JSON body: {e}")))?;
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
                .map_err(|r| AppError::InvalidRequest(r.body_text()))?;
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

/// serde `deserialize_with`: trim and lowercase an email address.
///
/// # Errors
/// Fails when the value is not a string.
pub fn normalized_email<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(String::deserialize(d)?.trim().to_lowercase())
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

    #[test]
    fn non_string_is_rejected() {
        assert!(serde_json::from_str::<Dto>(r#"{"email":1,"name":"x"}"#).is_err());
    }
}
