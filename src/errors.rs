//! Application error type and its mapping to Loco's `ErrorDetail` body (design 5.7, 8.1, 12.2).
//!
//! Services return `Result<_, AppError>`; controllers return `loco_rs::Result<_>` and use `?`,
//! which converts through `From<AppError> for loco_rs::Error`.

use axum::http::StatusCode;
use loco_rs::{controller::ErrorDetail, model::ModelError};
use sea_orm::DbErr;
use serde_json::{json, Value};

#[derive(Debug)]
pub enum AppError {
    /// 400 `invalid_request`. The string is an internal detail and never reaches the body.
    InvalidRequest(String),
    /// 400 `validation_failed`. The value becomes `errors`.
    ValidationFailed(Value),
    /// 400 `invalid_token`.
    InvalidToken,
    /// 401 `unauthorized`.
    Unauthorized,
    /// 401 `invalid_credentials`.
    InvalidCredentials,
    /// 403 `email_not_verified`.
    EmailNotVerified,
    /// 403 `account_suspended`.
    AccountSuspended,
    /// 403 `forbidden`.
    Forbidden,
    /// 404 `not_found`.
    NotFound,
    /// 503 `service_unavailable`. The string is an internal detail.
    ServiceUnavailable(String),
    /// 500 `internal_server_error`. The string is logged and never reaches the body.
    Internal(String),
}

impl AppError {
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        match self {
            Self::InvalidRequest(_) | Self::ValidationFailed(_) | Self::InvalidToken => {
                StatusCode::BAD_REQUEST
            }
            Self::Unauthorized | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::EmailNotVerified | Self::AccountSuspended | Self::Forbidden => {
                StatusCode::FORBIDDEN
            }
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::ValidationFailed(_) => "validation_failed",
            Self::InvalidToken => "invalid_token",
            Self::Unauthorized => "unauthorized",
            Self::InvalidCredentials => "invalid_credentials",
            Self::EmailNotVerified => "email_not_verified",
            Self::AccountSuspended => "account_suspended",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::ServiceUnavailable(_) => "service_unavailable",
            Self::Internal(_) => "internal_server_error",
        }
    }

    /// Human-readable text of the `description` field. The frontend branches on `error` only.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "Yêu cầu không hợp lệ.",
            Self::ValidationFailed(_) => "Dữ liệu không hợp lệ.",
            Self::InvalidToken => "Mã xác thực không hợp lệ hoặc đã hết hạn.",
            Self::Unauthorized => "You do not have permission to access this resource",
            Self::InvalidCredentials => "Email hoặc mật khẩu không đúng.",
            Self::EmailNotVerified => "Email chưa được xác minh.",
            Self::AccountSuspended => "Tài khoản đã bị khóa.",
            Self::Forbidden => "Bạn không có quyền thực hiện thao tác này.",
            Self::NotFound => "Resource was not found",
            Self::ServiceUnavailable(_) => "Dịch vụ tạm thời không khả dụng, vui lòng thử lại.",
            Self::Internal(_) => "Internal Server Error",
        }
    }

    /// One field, one error: `{"<field>": [{"code": code, "message": message}]}`.
    #[must_use]
    pub fn validation(field: &str, code: &str, message: &str) -> Self {
        Self::ValidationFailed(json!({ field: [{ "code": code, "message": message }] }))
    }

    /// Convert `validator` errors. The `value` param that validator attaches is dropped on
    /// purpose: it would echo submitted passwords into the response and into Loco's error log.
    #[must_use]
    pub fn from_validation_errors(errors: &validator::ValidationErrors) -> Self {
        let mut fields = serde_json::Map::new();
        for (field, errs) in errors.field_errors() {
            let items: Vec<Value> = errs
                .iter()
                .map(|e| {
                    let message = e
                        .message
                        .as_ref()
                        .map_or_else(|| e.code.to_string(), ToString::to_string);
                    json!({ "code": e.code, "message": message })
                })
                .collect();
            fields.insert(field.to_string(), Value::Array(items));
        }
        Self::ValidationFailed(Value::Object(fields))
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.code())?;
        match self {
            Self::InvalidRequest(detail)
            | Self::ServiceUnavailable(detail)
            | Self::Internal(detail) => write!(f, ": {detail}"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for AppError {}

impl From<AppError> for loco_rs::Error {
    fn from(err: AppError) -> Self {
        match err {
            AppError::Unauthorized => Self::Unauthorized("unauthorized".to_string()),
            AppError::NotFound => Self::NotFound,
            AppError::Internal(detail) => {
                tracing::error!(detail = %detail, "internal error");
                Self::InternalServerError
            }
            other => {
                if let AppError::ServiceUnavailable(detail) = &other {
                    tracing::warn!(detail = %detail, "service unavailable");
                }
                let errors = match &other {
                    AppError::ValidationFailed(value) => Some(value.clone()),
                    _ => None,
                };
                Self::CustomError(
                    other.status(),
                    ErrorDetail {
                        error: Some(other.code().to_string()),
                        description: Some(other.description().to_string()),
                        errors,
                    },
                )
            }
        }
    }
}

/// SQLSTATE of a database error, if the driver reported one.
#[must_use]
pub fn db_sqlstate(err: &DbErr) -> Option<String> {
    use sea_orm::{RuntimeErr, SqlxError};
    let sqlx_err = match err {
        DbErr::Conn(RuntimeErr::SqlxError(e)) | DbErr::Exec(RuntimeErr::SqlxError(e)) => e,
        DbErr::Query(RuntimeErr::SqlxError(e)) => e,
        _ => return None,
    };
    match sqlx_err.as_ref() {
        SqlxError::Database(db) => db.code().map(|c| c.to_string()),
        _ => None,
    }
}

/// Known constraint names mapped to domain errors. Empty in Phase 1; Phase 2+ adds rows such as
/// `uq_event_registrations_event_user`.
pub type ConstraintError = (&'static str, fn() -> AppError);
pub const CONSTRAINT_ERRORS: &[ConstraintError] = &[];

impl From<DbErr> for AppError {
    fn from(err: DbErr) -> Self {
        // WS-D: classify SQLSTATE 55P03 / 40001 / 40P01 and connection errors as
        // ServiceUnavailable, and consult CONSTRAINT_ERRORS.
        Self::Internal(format!("database error: {err}"))
    }
}

impl From<ModelError> for AppError {
    fn from(err: ModelError) -> Self {
        match err {
            ModelError::EntityNotFound => Self::NotFound,
            ModelError::Validation(errors) => Self::ValidationFailed(
                serde_json::to_value(&errors.errors).unwrap_or_else(|_| json!({})),
            ),
            ModelError::DbErr(db) => db.into(),
            other => Self::Internal(format!("model error: {other}")),
        }
    }
}

impl From<loco_rs::Error> for AppError {
    fn from(err: loco_rs::Error) -> Self {
        Self::Internal(format!("framework error: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_code_per_variant() {
        let cases: Vec<(AppError, StatusCode, &str)> = vec![
            (
                AppError::InvalidRequest("x".into()),
                StatusCode::BAD_REQUEST,
                "invalid_request",
            ),
            (
                AppError::ValidationFailed(json!({})),
                StatusCode::BAD_REQUEST,
                "validation_failed",
            ),
            (
                AppError::InvalidToken,
                StatusCode::BAD_REQUEST,
                "invalid_token",
            ),
            (
                AppError::Unauthorized,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
            ),
            (
                AppError::InvalidCredentials,
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
            ),
            (
                AppError::EmailNotVerified,
                StatusCode::FORBIDDEN,
                "email_not_verified",
            ),
            (
                AppError::AccountSuspended,
                StatusCode::FORBIDDEN,
                "account_suspended",
            ),
            (AppError::Forbidden, StatusCode::FORBIDDEN, "forbidden"),
            (AppError::NotFound, StatusCode::NOT_FOUND, "not_found"),
            (
                AppError::ServiceUnavailable("x".into()),
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
            ),
            (
                AppError::Internal("x".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_server_error",
            ),
        ];
        for (err, status, code) in cases {
            assert_eq!(err.status(), status, "{err}");
            assert_eq!(err.code(), code, "{err}");
            assert!(!err.description().is_empty());
        }
    }

    #[test]
    fn validation_helper_builds_single_field_error() {
        let AppError::ValidationFailed(v) = AppError::validation("email", "taken", "Email taken")
        else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(
            v,
            json!({"email": [{"code": "taken", "message": "Email taken"}]})
        );
    }

    #[derive(validator::Validate)]
    struct Probe {
        #[validate(length(min = 12, message = "too short"))]
        password: String,
    }

    #[test]
    fn validator_errors_drop_the_submitted_value() {
        use validator::Validate;
        let errs = Probe {
            password: "hunter2".into(),
        }
        .validate()
        .unwrap_err();
        let AppError::ValidationFailed(v) = AppError::from_validation_errors(&errs) else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(
            v,
            json!({"password": [{"code": "length", "message": "too short"}]})
        );
        assert!(!v.to_string().contains("hunter2"));
    }

    #[test]
    fn maps_into_loco_error_bodies() {
        match loco_rs::Error::from(AppError::InvalidCredentials) {
            loco_rs::Error::CustomError(status, detail) => {
                assert_eq!(status, StatusCode::UNAUTHORIZED);
                assert_eq!(detail.error.as_deref(), Some("invalid_credentials"));
                assert!(detail.errors.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
        match loco_rs::Error::from(AppError::validation("name", "length", "bad")) {
            loco_rs::Error::CustomError(status, detail) => {
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert!(detail.errors.is_some());
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            loco_rs::Error::from(AppError::Unauthorized),
            loco_rs::Error::Unauthorized(_)
        ));
        assert!(matches!(
            loco_rs::Error::from(AppError::NotFound),
            loco_rs::Error::NotFound
        ));
        assert!(matches!(
            loco_rs::Error::from(AppError::Internal("secret detail".into())),
            loco_rs::Error::InternalServerError
        ));
    }

    #[test]
    fn model_not_found_maps_to_not_found() {
        assert!(matches!(
            AppError::from(ModelError::EntityNotFound),
            AppError::NotFound
        ));
        assert!(matches!(
            AppError::from(DbErr::Custom("boom".into())),
            AppError::Internal(_)
        ));
    }
}
