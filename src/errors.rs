//! Application error type and its mapping to Loco's `ErrorDetail` body (design 5.7, 8.1, 12.2).
//!
//! Services return `Result<_, AppError>`; controllers return `loco_rs::Result<_>` and use `?`,
//! which converts through `From<AppError> for loco_rs::Error`.

use axum::http::StatusCode;
use loco_rs::{controller::ErrorDetail, model::ModelError};
use sea_orm::DbErr;
use serde_json::{json, Value};
use uuid::Uuid;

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
    /// 403 `cannot_review_own_submission`.
    CannotReviewOwnSubmission,
    /// 404 `not_found`.
    NotFound,
    /// 404 `avatar_unavailable`. Active avatar row exists, but object is missing in storage.
    AvatarUnavailable,
    /// 404 `ticket_not_found`. Ticket absent or belongs to another selected event.
    TicketNotFound,
    /// 412 `avatar_version_conflict`.
    AvatarVersionConflict,
    /// 413 `payload_too_large`.
    PayloadTooLarge,
    /// 415 `unsupported_media_type`.
    UnsupportedMediaType,
    /// 428 `precondition_required`.
    PreconditionRequired,
    /// 409 `already_speaker`.
    AlreadySpeaker,
    /// 409 `application_already_pending`.
    ApplicationAlreadyPending,
    /// 409 `application_not_pending`.
    ApplicationNotPending,
    /// 409 `applicant_not_active`.
    ApplicantNotActive,
    /// 409 `capacity_below_registrations`.
    CapacityBelowRegistrations,
    /// 409 `already_registered`. `registration_id` becomes `errors.registration_id` when known.
    AlreadyRegistered { registration_id: Option<Uuid> },
    /// 409 `already_applied`. `registration_id` becomes `errors.registration_id` when known.
    AlreadyApplied { registration_id: Option<Uuid> },
    /// 409 `registration_not_pending`. `status` becomes `errors.status` when known.
    RegistrationNotPending { status: Option<String> },
    /// 409 `registration_not_active`. `status` becomes `errors.status` when known.
    RegistrationNotActive { status: Option<String> },
    /// 409 `application_limit_reached`. `limit` becomes `errors.limit`.
    ApplicationLimitReached { limit: u64 },
    /// 409 `event_full`. `capacity` becomes `errors.capacity` and `waitlist_available` becomes
    /// `errors.waitlist_available` when known (v1.7).
    EventFull {
        capacity: Option<i32>,
        waitlist_available: Option<bool>,
    },
    /// 409 `already_waitlisted` (v1.7). `registration_id` becomes `errors.registration_id` when known.
    AlreadyWaitlisted { registration_id: Option<Uuid> },
    /// 409 `event_not_full` (v1.7): the event still has seats and no eligible waitlist entry.
    EventNotFull,
    /// 409 `registration_not_waitlisted` (v1.7). `status` becomes `errors.status` when known.
    RegistrationNotWaitlisted { status: Option<String> },
    /// 409 `waitlist_fifo_violation` (v1.7). `head_registration_id` becomes `errors.head_registration_id`.
    WaitlistFifoViolation { head_registration_id: Option<Uuid> },
    /// 409 `registration_window_closed_for_fallback` (v1.7). `errors.reason = "registration_closed"`.
    RegistrationWindowClosedForFallback,
    /// 409 `event_not_open_for_registration`. `reason` becomes `errors.reason`
    /// (`cancelled`, `completed`, `registration_closed`, or `started`).
    EventNotOpenForRegistration { reason: &'static str },
    /// 409 `cancellation_window_closed`.
    CancellationWindowClosed,
    /// 409 `invalid_state_transition`. `from`/`to` become `errors`.
    InvalidStateTransition { from: String, to: String },
    /// 409 `participation_conflict`. Present fields populate `errors.{participation_type,registration_id,submission_id}`.
    ParticipationConflict {
        participation_type: Option<&'static str>,
        registration_id: Option<Uuid>,
        submission_id: Option<Uuid>,
    },
    /// 409 `event_not_open_for_speaker_applications`. `reason` becomes `errors.reason`
    /// (`cancelled`, `completed`, `disabled`, or `closed`).
    EventNotOpenForSpeakerApplications { reason: &'static str },
    /// 409 `submission_not_pending`. `status` becomes `errors.status`.
    SubmissionNotPending { status: Option<String> },
    /// 409 `withdrawal_window_closed`.
    WithdrawalWindowClosed,
    /// 409 `speaker_limit_below_approved`.
    SpeakerLimitBelowApproved {
        approved_speaker_count: i32,
        max_speakers: i32,
    },
    /// 409 `speaker_limit_reached`.
    SpeakerQuotaExceeded,
    /// 409 `materials_window_closed`.
    MaterialsWindowClosed,
    /// 409 `upload_limit_reached`.
    UploadLimitReached { limit: i64, window_seconds: i64 },
    /// 409 `upload_expired`.
    UploadExpired,
    /// 409 `upload_not_pending`.
    UploadNotPending,
    /// 409 `last_admin_protected`.
    LastAdminProtected,
    /// 409 `avatar_upload_in_progress`. `errors.upload = { attempt_id, upload_expires_at }`.
    AvatarUploadInProgress {
        attempt_id: Uuid,
        upload_expires_at: String,
    },
    /// 409 `avatar_upload_expired`. When `attempt_id` is present, carries
    /// `errors.upload = { attempt_id, state: "retired", retry: "new_attempt" }`.
    AvatarUploadExpired { attempt_id: Option<Uuid> },
    /// 409 `avatar_upload_retired`.
    AvatarUploadRetired,
    /// 409 `avatar_already_committed`.
    AvatarAlreadyCommitted,
    /// 409 `ticket_not_issued`. Own participation exists, without an issued ticket.
    TicketNotIssued,
    /// 409 `participation_ineligible`. Participation is not approved/confirmed for admission.
    ParticipationIneligible,
    /// 409 `participant_suspended`. Participant account is suspended.
    ParticipantSuspended,
    /// 409 `check_in_unavailable`. `reason` becomes `errors.reason`
    /// (`not_published`, `cancelled`, `completed`, `not_open`, or `ended`).
    CheckInUnavailable { reason: &'static str },
    /// 503 `service_unavailable` from storage HTTP 403 (`Retry-After: 5`).
    StoragePermissionDenied(String),
    /// 503 `service_unavailable` after definite post-insert avatar upload retirement.
    /// Carries `errors.upload = { attempt_id, state: "retired", retry: "new_attempt" }`.
    ServiceUnavailableUploadRetired { attempt_id: Uuid, detail: String },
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
            Self::EmailNotVerified
            | Self::AccountSuspended
            | Self::Forbidden
            | Self::CannotReviewOwnSubmission => StatusCode::FORBIDDEN,
            Self::NotFound | Self::AvatarUnavailable | Self::TicketNotFound => {
                StatusCode::NOT_FOUND
            }
            Self::AvatarVersionConflict => StatusCode::PRECONDITION_FAILED,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::AlreadySpeaker
            | Self::ApplicationAlreadyPending
            | Self::ApplicationNotPending
            | Self::ApplicantNotActive
            | Self::CapacityBelowRegistrations
            | Self::AlreadyRegistered { .. }
            | Self::AlreadyApplied { .. }
            | Self::RegistrationNotPending { .. }
            | Self::RegistrationNotActive { .. }
            | Self::ApplicationLimitReached { .. }
            | Self::EventFull { .. }
            | Self::AlreadyWaitlisted { .. }
            | Self::EventNotFull
            | Self::RegistrationNotWaitlisted { .. }
            | Self::WaitlistFifoViolation { .. }
            | Self::RegistrationWindowClosedForFallback
            | Self::EventNotOpenForRegistration { .. }
            | Self::CancellationWindowClosed
            | Self::InvalidStateTransition { .. }
            | Self::ParticipationConflict { .. }
            | Self::EventNotOpenForSpeakerApplications { .. }
            | Self::SubmissionNotPending { .. }
            | Self::WithdrawalWindowClosed
            | Self::SpeakerLimitBelowApproved { .. }
            | Self::SpeakerQuotaExceeded
            | Self::MaterialsWindowClosed
            | Self::UploadLimitReached { .. }
            | Self::UploadExpired
            | Self::UploadNotPending
            | Self::LastAdminProtected
            | Self::AvatarUploadInProgress { .. }
            | Self::AvatarUploadExpired { .. }
            | Self::AvatarUploadRetired
            | Self::AvatarAlreadyCommitted
            | Self::TicketNotIssued
            | Self::ParticipationIneligible
            | Self::ParticipantSuspended
            | Self::CheckInUnavailable { .. } => StatusCode::CONFLICT,
            Self::StoragePermissionDenied(_)
            | Self::ServiceUnavailableUploadRetired { .. }
            | Self::ServiceUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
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
            Self::CannotReviewOwnSubmission => "cannot_review_own_submission",
            Self::NotFound => "not_found",
            Self::AvatarUnavailable => "avatar_unavailable",
            Self::TicketNotFound => "ticket_not_found",
            Self::AvatarVersionConflict => "avatar_version_conflict",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::PreconditionRequired => "precondition_required",
            Self::AlreadySpeaker => "already_speaker",
            Self::ApplicationAlreadyPending => "application_already_pending",
            Self::ApplicationNotPending => "application_not_pending",
            Self::ApplicantNotActive => "applicant_not_active",
            Self::CapacityBelowRegistrations => "capacity_below_registrations",
            Self::AlreadyRegistered { .. } => "already_registered",
            Self::AlreadyApplied { .. } => "already_applied",
            Self::RegistrationNotPending { .. } => "registration_not_pending",
            Self::RegistrationNotActive { .. } => "registration_not_active",
            Self::ApplicationLimitReached { .. } => "application_limit_reached",
            Self::EventFull { .. } => "event_full",
            Self::AlreadyWaitlisted { .. } => "already_waitlisted",
            Self::EventNotFull => "event_not_full",
            Self::RegistrationNotWaitlisted { .. } => "registration_not_waitlisted",
            Self::WaitlistFifoViolation { .. } => "waitlist_fifo_violation",
            Self::RegistrationWindowClosedForFallback => "registration_window_closed_for_fallback",
            Self::EventNotOpenForRegistration { .. } => "event_not_open_for_registration",
            Self::CancellationWindowClosed => "cancellation_window_closed",
            Self::InvalidStateTransition { .. } => "invalid_state_transition",
            Self::ParticipationConflict { .. } => "participation_conflict",
            Self::EventNotOpenForSpeakerApplications { .. } => {
                "event_not_open_for_speaker_applications"
            }
            Self::SubmissionNotPending { .. } => "submission_not_pending",
            Self::WithdrawalWindowClosed => "withdrawal_window_closed",
            Self::SpeakerLimitBelowApproved { .. } => "speaker_limit_below_approved",
            Self::SpeakerQuotaExceeded => "speaker_limit_reached",
            Self::MaterialsWindowClosed => "materials_window_closed",
            Self::UploadLimitReached { .. } => "upload_limit_reached",
            Self::UploadExpired => "upload_expired",
            Self::UploadNotPending => "upload_not_pending",
            Self::LastAdminProtected => "last_admin_protected",
            Self::AvatarUploadInProgress { .. } => "avatar_upload_in_progress",
            Self::AvatarUploadExpired { .. } => "avatar_upload_expired",
            Self::AvatarUploadRetired => "avatar_upload_retired",
            Self::AvatarAlreadyCommitted => "avatar_already_committed",
            Self::TicketNotIssued => "ticket_not_issued",
            Self::ParticipationIneligible => "participation_ineligible",
            Self::ParticipantSuspended => "participant_suspended",
            Self::CheckInUnavailable { .. } => "check_in_unavailable",
            Self::StoragePermissionDenied(_)
            | Self::ServiceUnavailableUploadRetired { .. }
            | Self::ServiceUnavailable(_) => "service_unavailable",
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
            Self::CannotReviewOwnSubmission => {
                "Bạn không thể tự duyệt đề xuất diễn giả của chính mình."
            }
            Self::NotFound => "Resource was not found",
            Self::AvatarUnavailable => "Ảnh đại diện hiện không khả dụng.",
            Self::TicketNotFound => "Không tìm thấy vé trong sự kiện đã chọn.",
            Self::AvatarVersionConflict => {
                "Phiên bản ảnh đại diện đã thay đổi. Vui lòng tải lại trang và thử lại."
            }
            Self::PayloadTooLarge => "Tệp hoặc dữ liệu tải lên vượt quá giới hạn cho phép.",
            Self::UnsupportedMediaType => "Định dạng tệp không được hỗ trợ.",
            Self::PreconditionRequired => "Thiếu tiêu đề điều kiện tiên quyết (If-Match).",
            Self::AlreadySpeaker => "Bạn đã là diễn giả.",
            Self::ApplicationAlreadyPending => "Bạn đã có một đơn đăng ký đang chờ duyệt.",
            Self::ApplicationNotPending => "Đơn đăng ký không còn ở trạng thái chờ duyệt.",
            Self::ApplicantNotActive => "Người đăng ký không còn đủ điều kiện để được duyệt.",
            Self::CapacityBelowRegistrations => {
                "Sức chứa không được nhỏ hơn số lượt đăng ký hiện có."
            }
            Self::AlreadyRegistered { .. } => "Bạn đã đăng ký sự kiện này.",
            Self::AlreadyApplied { .. } => {
                "Bạn đã có đơn đăng ký tham dự đang chờ duyệt cho sự kiện này."
            }
            Self::RegistrationNotPending { .. } => "Đơn đăng ký không còn ở trạng thái chờ duyệt.",
            Self::RegistrationNotActive { .. } => {
                "Đơn đăng ký không ở trạng thái có thể hủy hoặc rút."
            }
            Self::ApplicationLimitReached { .. } => {
                "Bạn đã đạt giới hạn số đơn đăng ký cho sự kiện này."
            }
            Self::EventFull { .. } => "Sự kiện đã hết chỗ.",
            Self::AlreadyWaitlisted { .. } => "Bạn đã nằm trong danh sách chờ của sự kiện này.",
            Self::EventNotFull => {
                "Sự kiện vẫn còn chỗ, vui lòng nộp đơn đăng ký tham dự thông thường."
            }
            Self::RegistrationNotWaitlisted { .. } => "Đơn không còn ở trạng thái danh sách chờ.",
            Self::WaitlistFifoViolation { .. } => {
                "Còn người đứng trước trong danh sách chờ theo thứ tự FIFO."
            }
            Self::RegistrationWindowClosedForFallback => {
                "Đã hết hạn đăng ký nên không thể bật tùy chọn đăng ký tham dự dự phòng."
            }
            Self::EventNotOpenForRegistration { .. } => "Sự kiện hiện không nhận đăng ký.",
            Self::CancellationWindowClosed => "Đã quá thời hạn hủy đăng ký.",
            Self::InvalidStateTransition { .. } => {
                "Trạng thái hiện tại không cho phép thao tác này."
            }
            Self::ParticipationConflict { .. } => {
                "Bạn đã có một lượt tham gia đang hoạt động ở sự kiện này."
            }
            Self::EventNotOpenForSpeakerApplications { .. } => {
                "Sự kiện hiện không nhận đăng ký diễn giả."
            }
            Self::SubmissionNotPending { .. } => {
                "Đề xuất diễn giả không còn ở trạng thái chờ duyệt."
            }
            Self::WithdrawalWindowClosed => "Đã quá thời hạn rút đề xuất diễn giả.",
            Self::SpeakerLimitBelowApproved { .. } => {
                "Giới hạn số diễn giả không được nhỏ hơn số diễn giả đã duyệt."
            }
            Self::SpeakerQuotaExceeded => "Sự kiện đã đủ số diễn giả được duyệt.",
            Self::MaterialsWindowClosed => "Đã quá thời hạn cập nhật tài liệu trình bày.",
            Self::UploadLimitReached { .. } => {
                "Bạn đã tạo quá nhiều yêu cầu tải tệp lên. Vui lòng thử lại sau."
            }
            Self::UploadExpired => "Phiên tải tệp lên đã hết hạn.",
            Self::UploadNotPending => "Tệp không còn ở trạng thái chờ.",
            Self::LastAdminProtected => "Không thể hạ vai trò của Admin hoạt động cuối cùng.",
            Self::AvatarUploadInProgress { .. } => {
                "Đang có một lần tải ảnh đại diện khác chưa hoàn tất."
            }
            Self::AvatarUploadExpired { .. } => "Phiên tải ảnh đại diện đã hết hạn.",
            Self::AvatarUploadRetired => {
                "Phiên tải ảnh đại diện này đã kết thúc và không thể tiếp tục."
            }
            Self::AvatarAlreadyCommitted => "Ảnh đại diện của lần tải này đã được lưu thành công.",
            Self::TicketNotIssued => "Chưa có vé cho lượt tham gia này.",
            Self::ParticipationIneligible => "Lượt tham gia không đủ điều kiện check-in.",
            Self::ParticipantSuspended => "Tài khoản của người tham dự đã bị khóa.",
            Self::CheckInUnavailable { .. } => "Sự kiện hiện không trong thời gian check-in.",
            Self::ServiceUnavailableUploadRetired { .. } => {
                "Không lưu được ảnh. Ảnh cũ vẫn giữ nguyên, bạn có thể thử lại ngay."
            }
            Self::StoragePermissionDenied(_) | Self::ServiceUnavailable(_) => {
                "Dịch vụ tạm thời không khả dụng, vui lòng thử lại."
            }
            Self::Internal(_) => "Internal Server Error",
        }
    }

    /// One field, one error: `{"<field>": [{"code": code, "message": message}]}`.
    #[must_use]
    pub fn validation(field: &str, code: &str, message: &str) -> Self {
        Self::ValidationFailed(json!({ field: [{ "code": code, "message": message }] }))
    }

    /// One field, one error with structured `params`:
    /// `{"<field>": [{"code": code, "message": message, "params": params}]}`.
    #[must_use]
    pub fn validation_with_params(
        field: &str,
        code: &str,
        message: &str,
        params: serde_json::Value,
    ) -> Self {
        Self::ValidationFailed(json!({
            field: [{ "code": code, "message": message, "params": params }]
        }))
    }

    /// Convert `validator` errors. The `value` param that validator attaches is dropped on
    /// purpose: it would echo submitted passwords into the response and into Loco's error log.
    ///
    /// Nested errors are flattened: a `Struct` child (`#[validate(nested)]`, usually behind
    /// `#[serde(flatten)]`) reports under its own leaf field names; a `List` child (per-item
    /// errors) reports under the parent field name. Codes of the same field are merged.
    #[must_use]
    pub fn from_validation_errors(errors: &validator::ValidationErrors) -> Self {
        let mut fields = serde_json::Map::new();
        collect_validation_errors(errors, None, &mut fields);
        Self::ValidationFailed(Value::Object(fields))
    }
}

fn collect_validation_errors(
    errors: &validator::ValidationErrors,
    parent: Option<&str>,
    out: &mut serde_json::Map<String, Value>,
) {
    use validator::ValidationErrorsKind;
    for (field, kind) in errors.errors() {
        match kind {
            ValidationErrorsKind::Field(errs) => {
                let key = parent.unwrap_or(field).to_string();
                let entry = out.entry(key).or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(items) = entry {
                    items.extend(errs.iter().map(|e| {
                        let message = e
                            .message
                            .as_ref()
                            .map_or_else(|| e.code.to_string(), ToString::to_string);
                        json!({ "code": e.code, "message": message })
                    }));
                }
            }
            ValidationErrorsKind::Struct(inner) => {
                collect_validation_errors(inner, parent, out);
            }
            ValidationErrorsKind::List(items) => {
                for inner in items.values() {
                    collect_validation_errors(inner, Some(parent.unwrap_or(field)), out);
                }
            }
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.code())?;
        match self {
            Self::InvalidRequest(detail)
            | Self::ServiceUnavailable(detail)
            | Self::ServiceUnavailableUploadRetired { detail, .. }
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
                match &other {
                    AppError::ServiceUnavailable(detail) => {
                        tracing::warn!(detail = %detail, "service unavailable");
                    }
                    AppError::ServiceUnavailableUploadRetired { attempt_id, detail } => {
                        tracing::warn!(
                            attempt_id = %attempt_id,
                            detail = %detail,
                            "service unavailable (avatar upload retired)"
                        );
                    }
                    AppError::StoragePermissionDenied(detail) => {
                        tracing::error!(detail = %detail, "storage_permission_denied");
                    }
                    _ => {}
                }
                let errors = match &other {
                    AppError::ValidationFailed(value) => Some(value.clone()),
                    AppError::InvalidStateTransition { from, to } => {
                        Some(json!({ "from": from, "to": to }))
                    }
                    AppError::AlreadyRegistered {
                        registration_id: Some(id),
                    }
                    | AppError::AlreadyApplied {
                        registration_id: Some(id),
                    } => Some(json!({ "registration_id": id })),
                    AppError::RegistrationNotPending {
                        status: Some(status),
                    }
                    | AppError::RegistrationNotActive {
                        status: Some(status),
                    } => Some(json!({ "status": status })),
                    AppError::ApplicationLimitReached { limit } => Some(json!({ "limit": limit })),
                    AppError::EventFull {
                        capacity,
                        waitlist_available,
                    } => {
                        let mut map = serde_json::Map::new();
                        if let Some(capacity) = capacity {
                            map.insert("capacity".to_string(), json!(capacity));
                        }
                        if let Some(available) = waitlist_available {
                            map.insert("waitlist_available".to_string(), json!(available));
                        }
                        if map.is_empty() {
                            None
                        } else {
                            Some(Value::Object(map))
                        }
                    }
                    AppError::AlreadyWaitlisted {
                        registration_id: Some(id),
                    } => Some(json!({ "registration_id": id })),
                    AppError::RegistrationNotWaitlisted {
                        status: Some(status),
                    } => Some(json!({ "status": status })),
                    AppError::WaitlistFifoViolation {
                        head_registration_id: Some(id),
                    } => Some(json!({ "head_registration_id": id })),
                    AppError::RegistrationWindowClosedForFallback => {
                        Some(json!({ "reason": "registration_closed" }))
                    }
                    AppError::ParticipationConflict {
                        participation_type,
                        registration_id,
                        submission_id,
                    } => {
                        let mut map = serde_json::Map::new();
                        if let Some(kind) = participation_type {
                            map.insert("participation_type".to_string(), json!(kind));
                        }
                        if let Some(id) = registration_id {
                            map.insert("registration_id".to_string(), json!(id));
                        }
                        if let Some(id) = submission_id {
                            map.insert("submission_id".to_string(), json!(id));
                        }
                        if map.is_empty() {
                            None
                        } else {
                            Some(Value::Object(map))
                        }
                    }
                    AppError::EventNotOpenForRegistration { reason } => {
                        Some(json!({ "reason": reason }))
                    }
                    AppError::EventNotOpenForSpeakerApplications { reason } => {
                        Some(json!({ "reason": reason }))
                    }
                    AppError::CheckInUnavailable { reason } => Some(json!({ "reason": reason })),
                    AppError::SubmissionNotPending {
                        status: Some(status),
                    } => Some(json!({ "status": status })),
                    AppError::SpeakerLimitBelowApproved {
                        approved_speaker_count,
                        max_speakers,
                    } => Some(json!({
                        "approved_speaker_count": approved_speaker_count,
                        "max_speakers": max_speakers,
                    })),
                    AppError::MaterialsWindowClosed => Some(json!({ "reason": "closed" })),
                    AppError::UploadLimitReached {
                        limit,
                        window_seconds,
                    } => Some(json!({
                        "limit": limit,
                        "window_seconds": window_seconds,
                    })),
                    AppError::UploadExpired => Some(json!({ "reason": "expired" })),
                    AppError::AvatarUploadInProgress {
                        attempt_id,
                        upload_expires_at,
                    } => Some(json!({
                        "upload": {
                            "attempt_id": attempt_id,
                            "upload_expires_at": upload_expires_at,
                        }
                    })),
                    AppError::AvatarUploadExpired {
                        attempt_id: Some(attempt_id),
                    }
                    | AppError::ServiceUnavailableUploadRetired { attempt_id, .. } => Some(json!({
                        "upload": {
                            "attempt_id": attempt_id,
                            "state": "retired",
                            "retry": "new_attempt",
                        }
                    })),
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

/// The sqlx error behind a `DbErr`, if any.
fn sqlx_error(err: &DbErr) -> Option<&sea_orm::SqlxError> {
    use sea_orm::RuntimeErr;
    match err {
        DbErr::Conn(RuntimeErr::SqlxError(e))
        | DbErr::Exec(RuntimeErr::SqlxError(e))
        | DbErr::Query(RuntimeErr::SqlxError(e)) => Some(e.as_ref()),
        _ => None,
    }
}

/// SQLSTATE of a database error, if the driver reported one.
#[must_use]
pub fn db_sqlstate(err: &DbErr) -> Option<String> {
    match sqlx_error(err)? {
        sea_orm::SqlxError::Database(db) => db.code().map(|c| c.to_string()),
        _ => None,
    }
}

/// Name of the violated constraint (`23xxx` errors), if the driver reported one.
#[must_use]
pub fn db_constraint(err: &DbErr) -> Option<String> {
    match sqlx_error(err)? {
        sea_orm::SqlxError::Database(db) => db.constraint().map(ToString::to_string),
        _ => None,
    }
}

/// SQLSTATEs that mean "try again": `55P03` lock not available (our `lock_timeout`), `40001`
/// serialization failure, `40P01` deadlock detected.
const RETRYABLE_SQLSTATES: &[&str] = &["55P03", "40001", "40P01"];

/// A known constraint violation: `(sqlstate, constraint name, domain error)`. The SQLSTATE is
/// part of the key so a check violation and a unique violation can never be confused.
pub type ConstraintError = (&'static str, &'static str, fn() -> AppError);
pub const CONSTRAINT_ERRORS: &[ConstraintError] = &[
    ("23505", "uq_speaker_applications_one_pending", || {
        AppError::ApplicationAlreadyPending
    }),
    ("23505", "uq_event_registrations_event_user", || {
        AppError::AlreadyRegistered {
            registration_id: None,
        }
    }),
    ("23505", "uq_event_participations_active", || {
        AppError::ParticipationConflict {
            participation_type: None,
            registration_id: None,
            submission_id: None,
        }
    }),
    (
        "23505",
        "uq_attendee_applications_source_submission",
        || AppError::ParticipationConflict {
            participation_type: None,
            registration_id: None,
            submission_id: None,
        },
    ),
    (
        "23505",
        "uq_speaker_submission_fallbacks_submission",
        || AppError::ParticipationConflict {
            participation_type: None,
            registration_id: None,
            submission_id: None,
        },
    ),
    (
        "23505",
        "uq_speaker_submission_fallbacks_participation",
        || AppError::ParticipationConflict {
            participation_type: None,
            registration_id: None,
            submission_id: None,
        },
    ),
    ("23514", "ck_events_registered_count_range", || {
        AppError::EventFull {
            capacity: None,
            waitlist_available: None,
        }
    }),
    ("23514", "ck_events_approved_speaker_count_range", || {
        AppError::SpeakerQuotaExceeded
    }),
    ("23505", "uq_speaker_submission_files_one_active", || {
        AppError::UploadNotPending
    }),
    ("23505", "uq_speaker_submission_files_one_pending", || {
        AppError::UploadNotPending
    }),
    ("23505", "uq_attendee_applications_participation", || {
        AppError::Internal("duplicate attendee_applications for participation".into())
    }),
    ("23503", "fk_attendee_applications_participation", || {
        AppError::Internal("attendee_applications targets non-attendee participation".into())
    }),
    ("23514", "ck_attendee_applications_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do tham dự phải từ 10 đến 1000 ký tự.",
        )
    }),
    ("23514", "ck_attendee_applications_note", || {
        AppError::validation(
            "review_note",
            "length",
            "Ghi chú đánh giá phải từ 1 đến 1000 ký tự.",
        )
    }),
    ("23514", "ck_account_verification_audits_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do xác minh phải từ 1 đến 1000 ký tự.",
        )
    }),
];

/// Pool exhaustion, closed or unreachable database: temporary from the client's point of view.
fn is_connection_problem(err: &DbErr) -> bool {
    use sea_orm::SqlxError;
    match err {
        DbErr::ConnectionAcquire(_) | DbErr::Conn(_) => true,
        _ => matches!(
            sqlx_error(err),
            Some(
                SqlxError::Io(_)
                    | SqlxError::Tls(_)
                    | SqlxError::PoolTimedOut
                    | SqlxError::PoolClosed
                    | SqlxError::WorkerCrashed
            )
        ),
    }
}

/// Model hooks (`before_save`) report validation failures as `DbErr::Custom(<json>)`; Loco's own
/// error handler unpacks them, and so does this function. The `{field: [{code, message}]}` shape
/// matches [`AppError::from_validation_errors`].
fn model_validation_from_custom(text: &str) -> Option<AppError> {
    #[derive(serde::Deserialize)]
    struct Message {
        code: String,
        message: Option<String>,
    }
    let parsed: std::collections::BTreeMap<String, Vec<Message>> =
        serde_json::from_str(text).ok()?;
    if parsed.is_empty() {
        return None;
    }
    let fields = parsed
        .into_iter()
        .map(|(field, list)| {
            let items: Vec<Value> = list
                .into_iter()
                .map(|m| {
                    let message = m.message.unwrap_or_else(|| m.code.clone());
                    json!({ "code": m.code, "message": message })
                })
                .collect();
            (field, Value::Array(items))
        })
        .collect();
    Some(AppError::ValidationFailed(Value::Object(fields)))
}

impl From<DbErr> for AppError {
    fn from(err: DbErr) -> Self {
        if let DbErr::Custom(text) = &err {
            if let Some(validation) = model_validation_from_custom(text) {
                return validation;
            }
        }
        let sqlstate = db_sqlstate(&err);
        if let Some(code) = sqlstate.as_deref() {
            if RETRYABLE_SQLSTATES.contains(&code) {
                return Self::ServiceUnavailable(format!("database sqlstate {code}"));
            }
            if let Some(name) = db_constraint(&err) {
                if let Some((_, _, build)) = CONSTRAINT_ERRORS
                    .iter()
                    .find(|(state, n, _)| *state == code && *n == name)
                {
                    return build();
                }
            }
        }
        if is_connection_problem(&err) {
            return Self::ServiceUnavailable(format!("database connection problem: {err}"));
        }
        // A database-reported error carries row values in its text (for example the email in a
        // unique violation), so only the SQLSTATE and the constraint name are kept.
        match sqlstate {
            Some(code) => Self::Internal(format!(
                "database error sqlstate {code} constraint {}",
                db_constraint(&err).unwrap_or_default()
            )),
            None => Self::Internal(format!("database error: {err}")),
        }
    }
}

impl From<ModelError> for AppError {
    fn from(err: ModelError) -> Self {
        match err {
            ModelError::EntityNotFound => Self::NotFound,
            ModelError::Validation(errors) => {
                let fields = errors
                    .errors
                    .into_iter()
                    .map(|(field, list)| {
                        let items: Vec<Value> = list
                            .into_iter()
                            .map(|e| {
                                let message = e.message.unwrap_or_else(|| e.code.clone());
                                json!({ "code": e.code, "message": message })
                            })
                            .collect();
                        (field, Value::Array(items))
                    })
                    .collect();
                Self::ValidationFailed(Value::Object(fields))
            }
            ModelError::DbErr(db) => db.into(),
            other => Self::Internal(format!("model error: {other}")),
        }
    }
}

/// Response layer for `Hooks::after_routes`: every `503` carries `Retry-After: 1` (design 5.6,
/// 12.3). Loco's `CustomError` cannot carry headers, so the header is added here.
pub async fn retry_after_on_503(
    mut response: axum::response::Response,
) -> axum::response::Response {
    if response.status() == StatusCode::SERVICE_UNAVAILABLE
        && !response
            .headers()
            .contains_key(axum::http::header::RETRY_AFTER)
    {
        response.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("1"),
        );
    }
    response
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
            (
                AppError::CannotReviewOwnSubmission,
                StatusCode::FORBIDDEN,
                "cannot_review_own_submission",
            ),
            (AppError::NotFound, StatusCode::NOT_FOUND, "not_found"),
            (
                AppError::AlreadySpeaker,
                StatusCode::CONFLICT,
                "already_speaker",
            ),
            (
                AppError::ApplicationAlreadyPending,
                StatusCode::CONFLICT,
                "application_already_pending",
            ),
            (
                AppError::ApplicationNotPending,
                StatusCode::CONFLICT,
                "application_not_pending",
            ),
            (
                AppError::ApplicantNotActive,
                StatusCode::CONFLICT,
                "applicant_not_active",
            ),
            (
                AppError::CapacityBelowRegistrations,
                StatusCode::CONFLICT,
                "capacity_below_registrations",
            ),
            (
                AppError::InvalidStateTransition {
                    from: "user".into(),
                    to: "user".into(),
                },
                StatusCode::CONFLICT,
                "invalid_state_transition",
            ),
            (
                AppError::AlreadyRegistered {
                    registration_id: None,
                },
                StatusCode::CONFLICT,
                "already_registered",
            ),
            (
                AppError::AlreadyApplied {
                    registration_id: None,
                },
                StatusCode::CONFLICT,
                "already_applied",
            ),
            (
                AppError::RegistrationNotPending {
                    status: Some("rejected".into()),
                },
                StatusCode::CONFLICT,
                "registration_not_pending",
            ),
            (
                AppError::RegistrationNotActive {
                    status: Some("rejected".into()),
                },
                StatusCode::CONFLICT,
                "registration_not_active",
            ),
            (
                AppError::ApplicationLimitReached { limit: 5 },
                StatusCode::CONFLICT,
                "application_limit_reached",
            ),
            (
                AppError::EventFull {
                    capacity: None,
                    waitlist_available: None,
                },
                StatusCode::CONFLICT,
                "event_full",
            ),
            (
                AppError::AlreadyWaitlisted {
                    registration_id: None,
                },
                StatusCode::CONFLICT,
                "already_waitlisted",
            ),
            (
                AppError::EventNotFull,
                StatusCode::CONFLICT,
                "event_not_full",
            ),
            (
                AppError::RegistrationNotWaitlisted { status: None },
                StatusCode::CONFLICT,
                "registration_not_waitlisted",
            ),
            (
                AppError::WaitlistFifoViolation {
                    head_registration_id: None,
                },
                StatusCode::CONFLICT,
                "waitlist_fifo_violation",
            ),
            (
                AppError::RegistrationWindowClosedForFallback,
                StatusCode::CONFLICT,
                "registration_window_closed_for_fallback",
            ),
            (
                AppError::EventNotOpenForRegistration {
                    reason: "cancelled",
                },
                StatusCode::CONFLICT,
                "event_not_open_for_registration",
            ),
            (
                AppError::CancellationWindowClosed,
                StatusCode::CONFLICT,
                "cancellation_window_closed",
            ),
            (
                AppError::ParticipationConflict {
                    participation_type: None,
                    registration_id: None,
                    submission_id: None,
                },
                StatusCode::CONFLICT,
                "participation_conflict",
            ),
            (
                AppError::EventNotOpenForSpeakerApplications { reason: "closed" },
                StatusCode::CONFLICT,
                "event_not_open_for_speaker_applications",
            ),
            (
                AppError::SubmissionNotPending {
                    status: Some("approved".into()),
                },
                StatusCode::CONFLICT,
                "submission_not_pending",
            ),
            (
                AppError::WithdrawalWindowClosed,
                StatusCode::CONFLICT,
                "withdrawal_window_closed",
            ),
            (
                AppError::SpeakerLimitBelowApproved {
                    approved_speaker_count: 3,
                    max_speakers: 2,
                },
                StatusCode::CONFLICT,
                "speaker_limit_below_approved",
            ),
            (
                AppError::SpeakerQuotaExceeded,
                StatusCode::CONFLICT,
                "speaker_limit_reached",
            ),
            (
                AppError::MaterialsWindowClosed,
                StatusCode::CONFLICT,
                "materials_window_closed",
            ),
            (
                AppError::UploadLimitReached {
                    limit: 5,
                    window_seconds: 3600,
                },
                StatusCode::CONFLICT,
                "upload_limit_reached",
            ),
            (
                AppError::UploadExpired,
                StatusCode::CONFLICT,
                "upload_expired",
            ),
            (
                AppError::UploadNotPending,
                StatusCode::CONFLICT,
                "upload_not_pending",
            ),
            (
                AppError::LastAdminProtected,
                StatusCode::CONFLICT,
                "last_admin_protected",
            ),
            (
                AppError::AvatarUnavailable,
                StatusCode::NOT_FOUND,
                "avatar_unavailable",
            ),
            (
                AppError::AvatarVersionConflict,
                StatusCode::PRECONDITION_FAILED,
                "avatar_version_conflict",
            ),
            (
                AppError::PayloadTooLarge,
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
            ),
            (
                AppError::UnsupportedMediaType,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
            ),
            (
                AppError::PreconditionRequired,
                StatusCode::PRECONDITION_REQUIRED,
                "precondition_required",
            ),
            (
                AppError::AvatarUploadInProgress {
                    attempt_id: Uuid::nil(),
                    upload_expires_at: "2026-11-16T05:00:00Z".into(),
                },
                StatusCode::CONFLICT,
                "avatar_upload_in_progress",
            ),
            (
                AppError::AvatarUploadExpired { attempt_id: None },
                StatusCode::CONFLICT,
                "avatar_upload_expired",
            ),
            (
                AppError::AvatarUploadRetired,
                StatusCode::CONFLICT,
                "avatar_upload_retired",
            ),
            (
                AppError::AvatarAlreadyCommitted,
                StatusCode::CONFLICT,
                "avatar_already_committed",
            ),
            (
                AppError::TicketNotFound,
                StatusCode::NOT_FOUND,
                "ticket_not_found",
            ),
            (
                AppError::TicketNotIssued,
                StatusCode::CONFLICT,
                "ticket_not_issued",
            ),
            (
                AppError::ParticipationIneligible,
                StatusCode::CONFLICT,
                "participation_ineligible",
            ),
            (
                AppError::ParticipantSuspended,
                StatusCode::CONFLICT,
                "participant_suspended",
            ),
            (
                AppError::CheckInUnavailable { reason: "not_open" },
                StatusCode::CONFLICT,
                "check_in_unavailable",
            ),
            (
                AppError::ServiceUnavailableUploadRetired {
                    attempt_id: Uuid::nil(),
                    detail: "put timeout".into(),
                },
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
            ),
            (
                AppError::StoragePermissionDenied("403".into()),
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
            ),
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
    fn invalid_state_transition_fills_errors() {
        let err: loco_rs::Error = AppError::InvalidStateTransition {
            from: "user".into(),
            to: "user".into(),
        }
        .into();
        let loco_rs::Error::CustomError(status, detail) = err else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(detail.error.as_deref(), Some("invalid_state_transition"));
        assert_eq!(detail.errors, Some(json!({"from": "user", "to": "user"})));
    }

    #[test]
    fn registration_errors_fill_errors() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            let loco_rs::Error::CustomError(status, detail) = loco_rs::Error::from(err) else {
                panic!("expected CustomError");
            };
            assert_eq!(status, StatusCode::CONFLICT);
            detail
        }
        let id = Uuid::new_v4();
        let d = detail(AppError::AlreadyRegistered {
            registration_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("already_registered"));
        assert_eq!(d.errors, Some(json!({ "registration_id": id })));
        let d = detail(AppError::AlreadyRegistered {
            registration_id: None,
        });
        assert!(d.errors.is_none());
        let d = detail(AppError::EventNotOpenForRegistration {
            reason: "registration_closed",
        });
        assert_eq!(d.error.as_deref(), Some("event_not_open_for_registration"));
        assert_eq!(d.errors, Some(json!({ "reason": "registration_closed" })));
        assert!(detail(AppError::EventFull {
            capacity: None,
            waitlist_available: None,
        })
        .errors
        .is_none());
        let d = detail(AppError::EventFull {
            capacity: Some(100),
            waitlist_available: None,
        });
        assert_eq!(d.errors, Some(json!({ "capacity": 100 })));
        let d = detail(AppError::EventFull {
            capacity: Some(100),
            waitlist_available: Some(true),
        });
        assert_eq!(
            d.errors,
            Some(json!({ "capacity": 100, "waitlist_available": true }))
        );

        let d = detail(AppError::AlreadyApplied {
            registration_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("already_applied"));
        assert_eq!(d.errors, Some(json!({ "registration_id": id })));
        assert!(detail(AppError::AlreadyApplied {
            registration_id: None,
        })
        .errors
        .is_none());

        let d = detail(AppError::RegistrationNotPending {
            status: Some("cancelled".into()),
        });
        assert_eq!(d.error.as_deref(), Some("registration_not_pending"));
        assert_eq!(d.errors, Some(json!({ "status": "cancelled" })));
        assert!(detail(AppError::RegistrationNotPending { status: None })
            .errors
            .is_none());

        let d = detail(AppError::RegistrationNotActive {
            status: Some("rejected".into()),
        });
        assert_eq!(d.error.as_deref(), Some("registration_not_active"));
        assert_eq!(d.errors, Some(json!({ "status": "rejected" })));

        let d = detail(AppError::ApplicationLimitReached { limit: 5 });
        assert_eq!(d.error.as_deref(), Some("application_limit_reached"));
        assert_eq!(d.errors, Some(json!({ "limit": 5 })));

        let d = detail(AppError::ParticipationConflict {
            participation_type: Some("speaker"),
            registration_id: None,
            submission_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("participation_conflict"));
        assert_eq!(
            d.errors,
            Some(json!({ "participation_type": "speaker", "submission_id": id }))
        );
        assert!(detail(AppError::ParticipationConflict {
            participation_type: None,
            registration_id: None,
            submission_id: None,
        })
        .errors
        .is_none());
        assert!(detail(AppError::CancellationWindowClosed).errors.is_none());
    }

    #[test]
    fn waitlist_errors_fill_errors() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            let loco_rs::Error::CustomError(status, detail) = loco_rs::Error::from(err) else {
                panic!("expected CustomError");
            };
            assert_eq!(status, StatusCode::CONFLICT);
            detail
        }
        let id = Uuid::new_v4();
        let d = detail(AppError::AlreadyWaitlisted {
            registration_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("already_waitlisted"));
        assert_eq!(d.errors, Some(json!({ "registration_id": id })));
        assert!(detail(AppError::AlreadyWaitlisted {
            registration_id: None
        })
        .errors
        .is_none());

        let d = detail(AppError::EventNotFull);
        assert_eq!(d.error.as_deref(), Some("event_not_full"));
        assert!(d.errors.is_none());

        let d = detail(AppError::RegistrationNotWaitlisted {
            status: Some("pending".into()),
        });
        assert_eq!(d.error.as_deref(), Some("registration_not_waitlisted"));
        assert_eq!(d.errors, Some(json!({ "status": "pending" })));

        let d = detail(AppError::WaitlistFifoViolation {
            head_registration_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("waitlist_fifo_violation"));
        assert_eq!(d.errors, Some(json!({ "head_registration_id": id })));

        let d = detail(AppError::RegistrationWindowClosedForFallback);
        assert_eq!(
            d.error.as_deref(),
            Some("registration_window_closed_for_fallback")
        );
        assert_eq!(d.errors, Some(json!({ "reason": "registration_closed" })));
    }

    #[test]
    fn speaker_submission_errors_fill_errors() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            let loco_rs::Error::CustomError(status, detail) = loco_rs::Error::from(err) else {
                panic!("expected CustomError");
            };
            assert_eq!(status, StatusCode::CONFLICT);
            detail
        }
        let d = detail(AppError::EventNotOpenForSpeakerApplications { reason: "closed" });
        assert_eq!(
            d.error.as_deref(),
            Some("event_not_open_for_speaker_applications")
        );
        assert_eq!(d.errors, Some(json!({ "reason": "closed" })));

        let d = detail(AppError::SubmissionNotPending {
            status: Some("rejected".into()),
        });
        assert_eq!(d.error.as_deref(), Some("submission_not_pending"));
        assert_eq!(d.errors, Some(json!({ "status": "rejected" })));

        let d = detail(AppError::SubmissionNotPending { status: None });
        assert_eq!(d.error.as_deref(), Some("submission_not_pending"));
        assert!(d.errors.is_none());

        let d = detail(AppError::SpeakerLimitBelowApproved {
            approved_speaker_count: 5,
            max_speakers: 3,
        });
        assert_eq!(d.error.as_deref(), Some("speaker_limit_below_approved"));
        assert_eq!(
            d.errors,
            Some(json!({ "approved_speaker_count": 5, "max_speakers": 3 }))
        );
    }

    #[test]
    fn last_admin_protected_maps_to_conflict_without_errors() {
        let loco_rs::Error::CustomError(status, detail) =
            loco_rs::Error::from(AppError::LastAdminProtected)
        else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(detail.error.as_deref(), Some("last_admin_protected"));
        assert_eq!(
            detail.description.as_deref(),
            Some("Không thể hạ vai trò của Admin hoạt động cuối cùng.")
        );
        assert!(detail.errors.is_none());
    }

    #[test]
    fn constraint_rows_are_keyed_by_sqlstate_and_name() {
        for (state, name, build) in CONSTRAINT_ERRORS {
            assert!(["23503", "23505", "23514"].contains(state), "{name}");
            let expected_status = match *name {
                "uq_attendee_applications_participation"
                | "fk_attendee_applications_participation" => StatusCode::INTERNAL_SERVER_ERROR,
                "ck_attendee_applications_reason"
                | "ck_attendee_applications_note"
                | "ck_account_verification_audits_reason" => StatusCode::BAD_REQUEST,
                _ => StatusCode::CONFLICT,
            };
            assert_eq!(build().status(), expected_status, "{name}");
        }
        let mut keys: Vec<_> = CONSTRAINT_ERRORS.iter().map(|(s, n, _)| (*s, *n)).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), CONSTRAINT_ERRORS.len());
        let find = |state: &str, name: &str| {
            CONSTRAINT_ERRORS
                .iter()
                .find(|(s, n, _)| *s == state && *n == name)
                .map(|(_, _, b)| b())
        };
        assert!(matches!(
            find("23505", "uq_speaker_applications_one_pending"),
            Some(AppError::ApplicationAlreadyPending)
        ));
        assert!(matches!(
            find("23505", "uq_event_registrations_event_user"),
            Some(AppError::AlreadyRegistered {
                registration_id: None
            })
        ));
        assert!(matches!(
            find("23514", "ck_events_registered_count_range"),
            Some(AppError::EventFull {
                capacity: None,
                waitlist_available: None
            })
        ));
        for name in [
            "uq_attendee_applications_source_submission",
            "uq_speaker_submission_fallbacks_submission",
            "uq_speaker_submission_fallbacks_participation",
        ] {
            assert!(
                matches!(
                    find("23505", name),
                    Some(AppError::ParticipationConflict { .. })
                ),
                "{name}"
            );
        }
        assert!(matches!(
            find("23505", "uq_attendee_applications_participation"),
            Some(AppError::Internal(_))
        ));
        assert!(matches!(
            find("23503", "fk_attendee_applications_participation"),
            Some(AppError::Internal(_))
        ));
        assert!(matches!(
            find("23514", "ck_attendee_applications_reason"),
            Some(AppError::ValidationFailed(_))
        ));
        assert!(matches!(
            find("23514", "ck_attendee_applications_note"),
            Some(AppError::ValidationFailed(_))
        ));
        // A known name under the wrong SQLSTATE does not match.
        assert!(find("23514", "uq_event_registrations_event_user").is_none());
        assert!(find("23505", "ck_events_registered_count_range").is_none());
        assert!(find("23505", "fk_attendee_applications_participation").is_none());
    }

    #[test]
    fn list_item_errors_land_under_the_parent_field() {
        use validator::Validate;

        #[derive(Validate)]
        struct Item {
            #[validate(length(min = 2, code = "item_length"))]
            label: String,
        }
        #[derive(Validate)]
        struct Dto {
            #[validate(nested)]
            links: Vec<Item>,
            #[validate(length(min = 5))]
            title: String,
        }
        let dto = Dto {
            links: vec![
                Item { label: "ok".into() },
                Item { label: "x".into() },
                Item { label: "y".into() },
            ],
            title: "abc".into(),
        };
        let AppError::ValidationFailed(v) =
            AppError::from_validation_errors(&dto.validate().unwrap_err())
        else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(v["links"].as_array().unwrap().len(), 2);
        assert_eq!(v["links"][0]["code"], "item_length");
        assert_eq!(v["title"][0]["code"], "length");
        assert!(v.get("label").is_none());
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

    fn sqlx_db_err(error: sea_orm::SqlxError) -> DbErr {
        DbErr::Exec(sea_orm::RuntimeErr::SqlxError(std::sync::Arc::new(error)))
    }

    #[test]
    fn connection_problems_map_to_service_unavailable() {
        use sea_orm::{ConnAcquireErr, RuntimeErr, SqlxError};
        let cases = vec![
            DbErr::ConnectionAcquire(ConnAcquireErr::Timeout),
            DbErr::ConnectionAcquire(ConnAcquireErr::ConnectionClosed),
            DbErr::Conn(RuntimeErr::Internal("refused".into())),
            sqlx_db_err(SqlxError::PoolTimedOut),
            sqlx_db_err(SqlxError::PoolClosed),
            sqlx_db_err(SqlxError::WorkerCrashed),
            sqlx_db_err(SqlxError::Io(std::io::Error::other("connection reset"))),
        ];
        for err in cases {
            let text = err.to_string();
            let mapped = AppError::from(err);
            assert!(
                matches!(mapped, AppError::ServiceUnavailable(_)),
                "{text} -> {mapped}"
            );
            assert_eq!(mapped.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }

    #[test]
    fn other_database_errors_stay_internal() {
        use sea_orm::SqlxError;
        for err in [
            sqlx_db_err(SqlxError::RowNotFound),
            DbErr::RecordNotFound("x".into()),
            DbErr::Type("x".into()),
            DbErr::Custom("not json".into()),
            DbErr::Custom("{}".into()),
        ] {
            let text = err.to_string();
            let mapped = AppError::from(err);
            assert!(
                matches!(mapped, AppError::Internal(_)),
                "{text} -> {mapped}"
            );
        }
    }

    #[test]
    fn model_hook_validation_in_db_err_custom_becomes_validation_failed() {
        // The shape loco_rs::validation::into_db_error writes into DbErr::Custom.
        let custom =
            r#"{"name":[{"code":"length","message":"too short"},{"code":"x","message":null}]}"#;
        let AppError::ValidationFailed(v) = AppError::from(DbErr::Custom(custom.into())) else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(
            v,
            json!({"name": [
                {"code": "length", "message": "too short"},
                {"code": "x", "message": "x"}
            ]})
        );
    }

    #[test]
    fn model_validation_error_uses_the_error_detail_shape_without_params() {
        use loco_rs::validation::{ModelValidationErrors, ValidationError};
        let mut errors = std::collections::BTreeMap::new();
        errors.insert(
            "email".to_string(),
            vec![ValidationError {
                code: "email".into(),
                message: Some("bad email".into()),
                params: std::collections::HashMap::from([("value".to_string(), json!("a@b"))]),
            }],
        );
        let AppError::ValidationFailed(v) =
            AppError::from(ModelError::Validation(ModelValidationErrors { errors }))
        else {
            panic!("expected ValidationFailed");
        };
        assert_eq!(
            v,
            json!({"email": [{"code": "email", "message": "bad email"}]})
        );
    }

    #[test]
    fn model_db_err_goes_through_the_db_classification() {
        let mapped = AppError::from(ModelError::DbErr(DbErr::ConnectionAcquire(
            sea_orm::ConnAcquireErr::Timeout,
        )));
        assert!(matches!(mapped, AppError::ServiceUnavailable(_)));
    }

    #[tokio::test]
    async fn retry_after_layer_marks_only_503_responses() {
        use axum::response::IntoResponse;
        let unavailable = retry_after_on_503(StatusCode::SERVICE_UNAVAILABLE.into_response()).await;
        assert_eq!(unavailable.headers()["retry-after"], "1");

        let kept = {
            let mut r = StatusCode::SERVICE_UNAVAILABLE.into_response();
            r.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("30"),
            );
            retry_after_on_503(r).await
        };
        assert_eq!(kept.headers()["retry-after"], "30");

        let ok = retry_after_on_503(StatusCode::OK.into_response()).await;
        assert!(!ok.headers().contains_key("retry-after"));
        let bad = retry_after_on_503(StatusCode::BAD_REQUEST.into_response()).await;
        assert!(!bad.headers().contains_key("retry-after"));
    }

    #[test]
    fn avatar_upload_errors_fill_errors_upload_payload() {
        let id = Uuid::new_v4();
        let loco_rs::Error::CustomError(status, detail) =
            loco_rs::Error::from(AppError::AvatarUploadInProgress {
                attempt_id: id,
                upload_expires_at: "2026-11-16T05:05:00Z".into(),
            })
        else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(detail.error.as_deref(), Some("avatar_upload_in_progress"));
        assert_eq!(
            detail.errors,
            Some(json!({
                "upload": {
                    "attempt_id": id,
                    "upload_expires_at": "2026-11-16T05:05:00Z"
                }
            }))
        );

        let loco_rs::Error::CustomError(status, detail) =
            loco_rs::Error::from(AppError::ServiceUnavailableUploadRetired {
                attempt_id: id,
                detail: "storage timeout".into(),
            })
        else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(detail.error.as_deref(), Some("service_unavailable"));
        assert_eq!(
            detail.errors,
            Some(json!({
                "upload": {
                    "attempt_id": id,
                    "state": "retired",
                    "retry": "new_attempt"
                }
            }))
        );

        let loco_rs::Error::CustomError(status, detail) =
            loco_rs::Error::from(AppError::AvatarUploadExpired {
                attempt_id: Some(id),
            })
        else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(detail.error.as_deref(), Some("avatar_upload_expired"));
        assert_eq!(
            detail.errors,
            Some(json!({
                "upload": {
                    "attempt_id": id,
                    "state": "retired",
                    "retry": "new_attempt"
                }
            }))
        );

        let loco_rs::Error::CustomError(status, detail) =
            loco_rs::Error::from(AppError::AvatarUploadExpired { attempt_id: None })
        else {
            panic!("expected CustomError");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(detail.errors.is_none());
    }
}
