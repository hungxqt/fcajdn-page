//! Application error type and its mapping to Loco's `ErrorDetail` body (design 5.7, 8.1, 12.2).
//!
//! Services return `Result<_, AppError>`; controllers return `loco_rs::Result<_>` and use `?`,
//! which converts through `From<AppError> for loco_rs::Error`.

use axum::http::StatusCode;
use loco_rs::{controller::ErrorDetail, model::ModelError};
use sea_orm::DbErr;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
pub struct BatchStateConflict {
    pub registration_id: Uuid,
    pub status: String,
}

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
    /// 401 `invalid_mfa_code` (`API-112`, `API-114`, `API-115`).
    InvalidMfaCode,
    /// 401 `invalid_webhook_signature` (`API-122`).
    InvalidWebhookSignature,
    /// 403 `email_not_verified`.
    EmailNotVerified,
    /// 403 `account_suspended`.
    AccountSuspended,
    /// 403 `account_deactivated`.
    AccountDeactivated,
    /// 403 `test_recipient_restricted` (`API-104`).
    TestRecipientRestricted,
    /// 403 `admin_mfa_enrollment_required` (`RequireAdmin` when `require_mfa_for_admins == true`).
    AdminMfaEnrollmentRequired,
    /// 403 `forbidden`.
    Forbidden,
    /// 403 `cannot_review_own_submission`.
    CannotReviewOwnSubmission,
    /// 403 `cannot_check_in_own_ticket` (`Finding 23`, `API-71`, `API-135`).
    CannotCheckInOwnTicket,
    /// 403 `attendance_not_verified` (`Finding 27`, `API-130`).
    AttendanceNotVerified,
    /// 403 `speaker_resources_locked` (`Finding 27`, `API-129`).
    SpeakerResourcesLocked,
    /// 403 `feedback_ineligible`. Caller does not hold `attendee/registered` on the event.
    FeedbackIneligible,
    /// 403 `cannot_rate_own_session`. Caller is the speaker owner of the session being rated.
    CannotRateOwnSession,
    /// 403 `attendance_required_for_feedback`. Check-in required when `require_check_in_when_tracked` is enabled.
    AttendanceRequiredForFeedback,
    /// 403 `announcement_ineligible`. Caller is not a confirmed attendee or approved speaker of the event.
    AnnouncementIneligible,
    /// 404 `not_found`.
    NotFound,
    /// 404 `avatar_unavailable`. Active avatar row exists, but object is missing in storage.
    AvatarUnavailable,
    /// 404 `ticket_not_found`. Ticket absent or belongs to another selected event.
    TicketNotFound,
    /// 404 `user_not_found` (`Finding 23`, `API-119`).
    UserNotFound,
    /// 412 `avatar_version_conflict`.
    AvatarVersionConflict,
    /// 413 `payload_too_large`.
    PayloadTooLarge,
    /// 415 `unsupported_media_type`.
    UnsupportedMediaType,
    /// 428 `precondition_required`.
    PreconditionRequired,
    /// 422 `invalid_intake_questions` (`Finding 29`, `API-17`, `API-21`, `API-24`, `API-65`, `API-133`).
    InvalidIntakeQuestions { question_ids: Vec<Uuid> },
    /// 409 `already_speaker`.
    AlreadySpeaker,
    /// 409 `application_already_pending`.
    ApplicationAlreadyPending,
    /// 409 `application_not_pending`.
    ApplicationNotPending,
    /// 409 `applicant_not_active`.
    ApplicantNotActive,
    /// 409 `applicant_not_active` on `API-116` batch review.
    BatchApplicantNotActive { registration_ids: Vec<Uuid> },
    /// 409 `capacity_below_registrations`.
    CapacityBelowRegistrations,
    /// 409 `capacity_below_registrations` with v1.10 two-ledger breakdown (`API-32`, `API-84`).
    CapacityBelowRegistrationsDetail {
        requested_capacity: i32,
        general_registered_count: i32,
        total_registered_count: i32,
    },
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
    /// 409 `event_full` on `API-50` ordinary approval (`v1.10` `8.24.3`), carrying both legacy
    /// `capacity` and two-ledger `base_capacity` / `general_registered_count` / `can_grant_extra_slot`.
    GeneralCapacityFull {
        base_capacity: i32,
        general_registered_count: i32,
        can_grant_extra_slot: bool,
    },
    /// 409 `event_full` on `API-116` batch review.
    BatchEventFull {
        capacity: i32,
        registered_count: i32,
        seats_remaining: i32,
        requested_count: i32,
    },
    /// 409 `already_waitlisted` (v1.7). `registration_id` becomes `errors.registration_id` when known.
    AlreadyWaitlisted { registration_id: Option<Uuid> },
    /// 409 `event_not_full` (v1.7): the event still has seats and no eligible waitlist entry.
    EventNotFull,
    /// 409 `registration_not_waitlisted` (v1.7). `status` becomes `errors.status` when known.
    RegistrationNotWaitlisted { status: Option<String> },
    /// 409 `waitlist_fifo_violation` (v1.7). `head_registration_id` becomes `errors.head_registration_id`.
    WaitlistFifoViolation { head_registration_id: Option<Uuid> },
    /// 409 `waitlist_fifo_violation` on `API-86` batch targeted extra-slot grant (`FR-XSLOT-03`).
    WaitlistBatchFifoViolation {
        registration_id: Uuid,
        fifo_position: i64,
        skipped_ahead_count: i64,
        first_unselected_head_registration_id: Uuid,
    },
    /// 409 `registration_window_closed_for_fallback` (v1.7). `errors.reason = "registration_closed"`.
    RegistrationWindowClosedForFallback,
    /// 409 `event_not_open_for_registration`. `reason` becomes `errors.reason`
    /// (`cancelled`, `completed`, `registration_closed`, or `started`).
    EventNotOpenForRegistration { reason: &'static str },
    /// 409 `cancellation_window_closed`.
    CancellationWindowClosed,
    /// 409 `invalid_state_transition`. `from`/`to` become `errors`.
    InvalidStateTransition { from: String, to: String },
    /// 409 `invalid_state_transition` on `API-116` batch review.
    BatchInvalidStateTransition {
        to: &'static str,
        conflicts: Vec<BatchStateConflict>,
    },
    /// 409 `participation_conflict`. Present fields populate `errors.{participation_type,registration_id,submission_id}`.
    ParticipationConflict {
        participation_type: Option<&'static str>,
        registration_id: Option<Uuid>,
        submission_id: Option<Uuid>,
    },
    /// 409 `event_not_open_for_speaker_applications`. `reason` becomes `errors.reason`
    /// (`cancelled`, `completed`, `disabled`, `closed`, or `started`).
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
    /// 409 `cannot_deactivate_last_admin` (`API-95`, `V52`).
    CannotDeactivateLastAdmin,
    /// 409 `email_already_exists` (`API-92`, `API-93`).
    EmailAlreadyExists,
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
    /// 409 `submission_not_approved`.
    SubmissionNotApproved,
    /// 409 `submission_not_eligible_for_sharing`.
    SubmissionNotEligibleForSharing,
    /// 409 `session_schedule_out_of_bounds`. `out_of_bounds_count` becomes `errors.out_of_bounds_count`.
    SessionScheduleOutOfBounds { out_of_bounds_count: i64 },
    /// 409 `slide_file_required`.
    SlideFileRequired,
    /// 409 `slides_not_available`. `reason` becomes `errors.reason` (`event_cancelled`, `event_not_started`, `not_shared`).
    SlidesNotAvailable { reason: &'static str },
    /// 409 `feedback_unavailable`. `reason` becomes `errors.reason` (`event_cancelled`, `event_not_ended`).
    FeedbackUnavailable { reason: &'static str },
    /// 409 `feedback_window_closed`. Feedback window `[ends_at, ends_at + window_days)` has closed.
    FeedbackWindowClosed,
    /// 409 `announcement_unavailable`. `reason` becomes `errors.reason` (`feature_disabled`, `event_cancelled`, `event_not_published`).
    AnnouncementUnavailable { reason: &'static str },
    /// 409 `approval_priority_violation` (`API-50`, v1.10 `FR-FAIR-02`, `8.24.3`).
    ApprovalPriorityViolation {
        head_registration_id: Uuid,
        priority_rank: i64,
        ahead_count: i64,
        general_seats_remaining: i32,
    },
    /// 409 `over_capacity_confirmation_required` (`API-68`, v1.10 `FR-FAIR-04`, `8.24.3`).
    OverCapacityConfirmationRequired {
        candidate_promote_count: i64,
        open_general_review_slots: i64,
        over_capacity_count: i64,
        base_capacity: i32,
        general_registered_count: i32,
        eligible_general_pending_count: i64,
    },
    /// 409 `pending_backlog_limit_reached` (`API-67`, `API-68`, v1.10 `FR-FAIR-04`, `8.24.3`).
    PendingBacklogLimitReached {
        current_general_pending: i64,
        requested_promote_count: i64,
        max_allowed_additional: i64,
    },
    /// 409 `capacity_exceeds_venue_limit` (`API-31`, `API-32`, `API-84`, `API-86`, v1.10 `FR-CAP-02`, `8.24.2`).
    CapacityExceedsVenueLimit {
        requested_capacity: Option<i32>,
        active_extra_capacity: Option<i32>,
        effective_capacity: Option<i32>,
        venue_capacity_limit: Option<i32>,
        global_max_venue_capacity: Option<i32>,
    },
    /// 409 `extra_slot_already_allocated` (`API-86`, v1.10 `FR-XSLOT-02`, `12.2`).
    ExtraSlotAlreadyAllocated {
        registration_id: Option<Uuid>,
        existing_allocation_id: Option<Uuid>,
    },
    /// 409 `extra_slot_ineligible_status` (`API-86`, v1.10 `FR-XSLOT-02`, `12.2`).
    ExtraSlotIneligibleStatus {
        registration_id: Uuid,
        current_status: String,
    },
    /// 409 `extra_slot_not_revocable` (`API-88`, v1.10 `FR-XSLOT-06`, `8.24.4`, `12.2`).
    ExtraSlotNotRevocable { current_status: String },
    /// 409 `file_integrity_mismatch` (`V26`, `API-27`, `API-29`, `API-42`, `API-75`).
    FileIntegrityMismatch,
    /// 409 `user_not_active` (`API-105`, `API-106`).
    UserNotActive,
    /// 409 `already_verified` (`API-105`, `API-106`).
    AlreadyVerified,
    /// 409 `user_email_not_verified` (`API-105`, `API-106`).
    UserEmailNotVerified,
    /// 409 `email_ownership_already_proven` (`API-105`, `API-106`).
    EmailOwnershipAlreadyProven,
    /// 409 `email_ownership_unproven` (`API-105`, `API-106`).
    EmailOwnershipUnproven,
    /// 409 `recipient_opted_out` (`API-105`, `API-106`).
    RecipientOptedOut,
    /// 409 `event_status_mismatch` (`API-105`, `API-106`).
    EventStatusMismatch,
    /// 409 `event_already_started` (`API-105`, `API-106`).
    EventAlreadyStarted,
    /// 409 `participation_not_found` (`API-105`, `API-106`).
    ParticipationNotFound,
    /// 409 `participation_status_mismatch` (`API-105`, `API-106`).
    ParticipationStatusMismatch,
    /// 409 `fallback_not_unavailable` (`API-105`, `API-106`).
    FallbackNotUnavailable,
    /// 409 `email_already_in_flight` (`API-105`, `API-106`).
    EmailAlreadyInFlight,
    /// 409 `outbox_already_in_flight` (`API-105`).
    OutboxAlreadyInFlight,
    /// 409 `mfa_already_enabled` (`API-113`, `API-114`).
    MfaAlreadyEnabled,
    /// 409 `mfa_not_enabled` (`API-115`).
    MfaNotEnabled,
    /// 409 `mfa_setup_required` (`API-114`).
    MfaSetupRequired,
    /// 409 `mfa_setup_expired` (`API-114`).
    MfaSetupExpired,
    /// 409 `caller_mfa_required_first` (`API-63`).
    CallerMfaRequiredFirst,
    /// 409 `last_mfa_admin_protected` (`API-115`, `API-49`).
    LastMfaAdminProtected,
    /// 409 `suppression_already_lifted` (`API-124`).
    SuppressionAlreadyLifted,
    /// 409 `recipient_email_suppressed` (`API-48`, `API-105`, `API-106`).
    RecipientEmailSuppressed,
    /// 409 `staff_user_ineligible` (`Finding 23`, `API-119`). Carries `errors.reason`.
    StaffUserIneligible { reason: &'static str },
    /// 409 `staff_limit_reached` (`Finding 23`, `API-119`). Carries `errors.limit`.
    StaffLimitReached { limit: usize },
    /// 409 `event_not_completed` (`Finding 27`, `API-130`). Carries `errors.event_status`.
    EventNotCompleted { status: String },
    /// 409 `certificate_ineligible` (`Finding 27`, `API-130`). Carries `errors.reason`.
    CertificateIneligible { reason: &'static str },
    /// 429 `rate_limited` (`API-92`). Carries `errors.retry_after_seconds`.
    RateLimited { retry_after_seconds: u64 },
    /// 429 `too_many_requests` (`API-104`, `API-105`). Carries `errors.retry_after_seconds`.
    TooManyRequests { retry_after_seconds: u64 },
    /// 429 `announcement_rate_limited` (`API-107`). Carries `reason`, `limit`, `window_seconds`, `retry_after_seconds`.
    AnnouncementRateLimited {
        reason: &'static str,
        limit: u32,
        window_seconds: u64,
        retry_after_seconds: u64,
    },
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
            Self::Unauthorized
            | Self::InvalidCredentials
            | Self::InvalidMfaCode
            | Self::InvalidWebhookSignature => StatusCode::UNAUTHORIZED,
            Self::EmailNotVerified
            | Self::AccountSuspended
            | Self::AccountDeactivated
            | Self::TestRecipientRestricted
            | Self::AdminMfaEnrollmentRequired
            | Self::Forbidden
            | Self::CannotReviewOwnSubmission
            | Self::CannotCheckInOwnTicket
            | Self::AttendanceNotVerified
            | Self::SpeakerResourcesLocked
            | Self::FeedbackIneligible
            | Self::CannotRateOwnSession
            | Self::AttendanceRequiredForFeedback
            | Self::AnnouncementIneligible => StatusCode::FORBIDDEN,
            Self::NotFound | Self::AvatarUnavailable | Self::TicketNotFound | Self::UserNotFound => {
                StatusCode::NOT_FOUND
            }
            Self::AvatarVersionConflict => StatusCode::PRECONDITION_FAILED,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::InvalidIntakeQuestions { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            Self::AlreadySpeaker
            | Self::ApplicationAlreadyPending
            | Self::ApplicationNotPending
            | Self::ApplicantNotActive
            | Self::BatchApplicantNotActive { .. }
            | Self::CapacityBelowRegistrations
            | Self::CapacityBelowRegistrationsDetail { .. }
            | Self::AlreadyRegistered { .. }
            | Self::AlreadyApplied { .. }
            | Self::RegistrationNotPending { .. }
            | Self::RegistrationNotActive { .. }
            | Self::ApplicationLimitReached { .. }
            | Self::EventFull { .. }
            | Self::GeneralCapacityFull { .. }
            | Self::BatchEventFull { .. }
            | Self::AlreadyWaitlisted { .. }
            | Self::EventNotFull
            | Self::RegistrationNotWaitlisted { .. }
            | Self::WaitlistFifoViolation { .. }
            | Self::WaitlistBatchFifoViolation { .. }
            | Self::RegistrationWindowClosedForFallback
            | Self::EventNotOpenForRegistration { .. }
            | Self::CancellationWindowClosed
            | Self::InvalidStateTransition { .. }
            | Self::BatchInvalidStateTransition { .. }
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
            | Self::CannotDeactivateLastAdmin
            | Self::EmailAlreadyExists
            | Self::AvatarUploadInProgress { .. }
            | Self::AvatarUploadExpired { .. }
            | Self::AvatarUploadRetired
            | Self::AvatarAlreadyCommitted
            | Self::TicketNotIssued
            | Self::ParticipationIneligible
            | Self::ParticipantSuspended
            | Self::CheckInUnavailable { .. }
            | Self::SubmissionNotApproved
            | Self::SubmissionNotEligibleForSharing
            | Self::SessionScheduleOutOfBounds { .. }
            | Self::SlideFileRequired
            | Self::SlidesNotAvailable { .. }
            | Self::FeedbackUnavailable { .. }
            | Self::FeedbackWindowClosed
            | Self::AnnouncementUnavailable { .. }
            | Self::ApprovalPriorityViolation { .. }
            | Self::OverCapacityConfirmationRequired { .. }
            | Self::PendingBacklogLimitReached { .. }
            | Self::CapacityExceedsVenueLimit { .. }
            | Self::ExtraSlotAlreadyAllocated { .. }
            | Self::ExtraSlotIneligibleStatus { .. }
            | Self::ExtraSlotNotRevocable { .. }
            | Self::FileIntegrityMismatch
            | Self::UserNotActive
            | Self::AlreadyVerified
            | Self::UserEmailNotVerified
            | Self::EmailOwnershipAlreadyProven
            | Self::EmailOwnershipUnproven
            | Self::RecipientOptedOut
            | Self::EventStatusMismatch
            | Self::EventAlreadyStarted
            | Self::ParticipationNotFound
            | Self::ParticipationStatusMismatch
            | Self::FallbackNotUnavailable
            | Self::EmailAlreadyInFlight
            | Self::OutboxAlreadyInFlight
            | Self::MfaAlreadyEnabled
            | Self::MfaNotEnabled
            | Self::MfaSetupRequired
            | Self::MfaSetupExpired
            | Self::CallerMfaRequiredFirst
            | Self::LastMfaAdminProtected
            | Self::SuppressionAlreadyLifted
            | Self::RecipientEmailSuppressed
            | Self::StaffUserIneligible { .. }
            | Self::StaffLimitReached { .. }
            | Self::EventNotCompleted { .. }
            | Self::CertificateIneligible { .. } => StatusCode::CONFLICT,
            Self::RateLimited { .. }
            | Self::TooManyRequests { .. }
            | Self::AnnouncementRateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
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
            Self::InvalidMfaCode => "invalid_mfa_code",
            Self::InvalidWebhookSignature => "invalid_webhook_signature",
            Self::EmailNotVerified => "email_not_verified",
            Self::AccountSuspended => "account_suspended",
            Self::AccountDeactivated => "account_deactivated",
            Self::TestRecipientRestricted => "test_recipient_restricted",
            Self::AdminMfaEnrollmentRequired => "admin_mfa_enrollment_required",
            Self::Forbidden => "forbidden",
            Self::CannotReviewOwnSubmission => "cannot_review_own_submission",
            Self::CannotCheckInOwnTicket => "cannot_check_in_own_ticket",
            Self::AttendanceNotVerified => "attendance_not_verified",
            Self::SpeakerResourcesLocked => "speaker_resources_locked",
            Self::FeedbackIneligible => "feedback_ineligible",
            Self::CannotRateOwnSession => "cannot_rate_own_session",
            Self::AttendanceRequiredForFeedback => "attendance_required_for_feedback",
            Self::AnnouncementIneligible => "announcement_ineligible",
            Self::NotFound => "not_found",
            Self::AvatarUnavailable => "avatar_unavailable",
            Self::TicketNotFound => "ticket_not_found",
            Self::UserNotFound => "user_not_found",
            Self::AvatarVersionConflict => "avatar_version_conflict",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::PreconditionRequired => "precondition_required",
            Self::InvalidIntakeQuestions { .. } => "invalid_intake_questions",
            Self::AlreadySpeaker => "already_speaker",
            Self::ApplicationAlreadyPending => "application_already_pending",
            Self::ApplicationNotPending => "application_not_pending",
            Self::ApplicantNotActive | Self::BatchApplicantNotActive { .. } => {
                "applicant_not_active"
            }
            Self::CapacityBelowRegistrations | Self::CapacityBelowRegistrationsDetail { .. } => {
                "capacity_below_registrations"
            }
            Self::AlreadyRegistered { .. } => "already_registered",
            Self::AlreadyApplied { .. } => "already_applied",
            Self::RegistrationNotPending { .. } => "registration_not_pending",
            Self::RegistrationNotActive { .. } => "registration_not_active",
            Self::ApplicationLimitReached { .. } => "application_limit_reached",
            Self::EventFull { .. }
            | Self::GeneralCapacityFull { .. }
            | Self::BatchEventFull { .. } => "event_full",
            Self::AlreadyWaitlisted { .. } => "already_waitlisted",
            Self::EventNotFull => "event_not_full",
            Self::RegistrationNotWaitlisted { .. } => "registration_not_waitlisted",
            Self::WaitlistFifoViolation { .. } | Self::WaitlistBatchFifoViolation { .. } => {
                "waitlist_fifo_violation"
            }
            Self::RegistrationWindowClosedForFallback => "registration_window_closed_for_fallback",
            Self::EventNotOpenForRegistration { .. } => "event_not_open_for_registration",
            Self::CancellationWindowClosed => "cancellation_window_closed",
            Self::InvalidStateTransition { .. } | Self::BatchInvalidStateTransition { .. } => {
                "invalid_state_transition"
            }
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
            Self::CannotDeactivateLastAdmin => "cannot_deactivate_last_admin",
            Self::EmailAlreadyExists => "email_already_exists",
            Self::AvatarUploadInProgress { .. } => "avatar_upload_in_progress",
            Self::AvatarUploadExpired { .. } => "avatar_upload_expired",
            Self::AvatarUploadRetired => "avatar_upload_retired",
            Self::AvatarAlreadyCommitted => "avatar_already_committed",
            Self::TicketNotIssued => "ticket_not_issued",
            Self::ParticipationIneligible => "participation_ineligible",
            Self::ParticipantSuspended => "participant_suspended",
            Self::CheckInUnavailable { .. } => "check_in_unavailable",
            Self::SubmissionNotApproved => "submission_not_approved",
            Self::SubmissionNotEligibleForSharing => "submission_not_eligible_for_sharing",
            Self::SessionScheduleOutOfBounds { .. } => "session_schedule_out_of_bounds",
            Self::SlideFileRequired => "slide_file_required",
            Self::SlidesNotAvailable { .. } => "slides_not_available",
            Self::FeedbackUnavailable { .. } => "feedback_unavailable",
            Self::FeedbackWindowClosed => "feedback_window_closed",
            Self::AnnouncementUnavailable { .. } => "announcement_unavailable",
            Self::ApprovalPriorityViolation { .. } => "approval_priority_violation",
            Self::OverCapacityConfirmationRequired { .. } => "over_capacity_confirmation_required",
            Self::PendingBacklogLimitReached { .. } => "pending_backlog_limit_reached",
            Self::CapacityExceedsVenueLimit { .. } => "capacity_exceeds_venue_limit",
            Self::ExtraSlotAlreadyAllocated { .. } => "extra_slot_already_allocated",
            Self::ExtraSlotIneligibleStatus { .. } => "extra_slot_ineligible_status",
            Self::ExtraSlotNotRevocable { .. } => "extra_slot_not_revocable",
            Self::FileIntegrityMismatch => "file_integrity_mismatch",
            Self::UserNotActive => "user_not_active",
            Self::AlreadyVerified => "already_verified",
            Self::UserEmailNotVerified => "user_email_not_verified",
            Self::EmailOwnershipAlreadyProven => "email_ownership_already_proven",
            Self::EmailOwnershipUnproven => "email_ownership_unproven",
            Self::RecipientOptedOut => "recipient_opted_out",
            Self::EventStatusMismatch => "event_status_mismatch",
            Self::EventAlreadyStarted => "event_already_started",
            Self::ParticipationNotFound => "participation_not_found",
            Self::ParticipationStatusMismatch => "participation_status_mismatch",
            Self::FallbackNotUnavailable => "fallback_not_unavailable",
            Self::EmailAlreadyInFlight => "email_already_in_flight",
            Self::OutboxAlreadyInFlight => "outbox_already_in_flight",
            Self::MfaAlreadyEnabled => "mfa_already_enabled",
            Self::MfaNotEnabled => "mfa_not_enabled",
            Self::MfaSetupRequired => "mfa_setup_required",
            Self::MfaSetupExpired => "mfa_setup_expired",
            Self::CallerMfaRequiredFirst => "caller_mfa_required_first",
            Self::LastMfaAdminProtected => "last_mfa_admin_protected",
            Self::SuppressionAlreadyLifted => "suppression_already_lifted",
            Self::RecipientEmailSuppressed => "recipient_email_suppressed",
            Self::StaffUserIneligible { .. } => "staff_user_ineligible",
            Self::StaffLimitReached { .. } => "staff_limit_reached",
            Self::EventNotCompleted { .. } => "event_not_completed",
            Self::CertificateIneligible { .. } => "certificate_ineligible",
            Self::RateLimited { .. } => "rate_limited",
            Self::TooManyRequests { .. } => "too_many_requests",
            Self::AnnouncementRateLimited { .. } => "announcement_rate_limited",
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
            Self::InvalidMfaCode => "Mã xác thực hai yếu tố hoặc mã khôi phục không đúng.",
            Self::InvalidWebhookSignature => "Chữ ký webhook không hợp lệ hoặc đã hết hạn.",
            Self::EmailNotVerified => "Email chưa được xác minh.",
            Self::AccountSuspended => "Tài khoản đã bị khóa.",
            Self::AccountDeactivated => "Tài khoản đã được đóng.",
            Self::TestRecipientRestricted => {
                "Môi trường hiện tại chỉ cho phép gửi email thử nghiệm đến địa chỉ của Quản trị viên đang hoạt động."
            }
            Self::AdminMfaEnrollmentRequired => {
                "Hệ thống yêu cầu Quản trị viên bật xác thực hai yếu tố (2FA) trước khi truy cập khu vực quản trị."
            }
            Self::Forbidden => "Bạn không có quyền thực hiện thao tác này.",
            Self::CannotReviewOwnSubmission => {
                "Bạn không thể tự duyệt đề xuất diễn giả của chính mình."
            }
            Self::CannotCheckInOwnTicket => {
                "Nhân sự sự kiện không thể tự check-in vé của chính mình. Vui lòng nhờ quản trị viên hoặc nhân sự khác quét vé."
            }
            Self::AttendanceNotVerified => {
                "Chưa ghi nhận điểm danh tại sự kiện nên không thể cấp chứng nhận tham dự."
            }
            Self::SpeakerResourcesLocked => {
                "Liên kết tài nguyên của phiên này hiện do Ban tổ chức quản lý."
            }
            Self::FeedbackIneligible => {
                "Chỉ người tham dự đã được xác nhận mới có thể gửi đánh giá."
            }
            Self::CannotRateOwnSession => {
                "Bạn không thể tự đánh giá phiên trình bày của chính mình."
            }
            Self::AttendanceRequiredForFeedback => {
                "Bạn cần được ghi nhận điểm danh tại sự kiện để gửi đánh giá."
            }
            Self::AnnouncementIneligible => {
                "Chỉ người tham dự đã xác nhận hoặc diễn giả đã duyệt mới có thể xem thông báo của sự kiện này."
            }
            Self::NotFound => "Resource was not found",
            Self::AvatarUnavailable => "Ảnh đại diện hiện không khả dụng.",
            Self::TicketNotFound => "Không tìm thấy vé trong sự kiện đã chọn.",
            Self::UserNotFound => "Không tìm thấy người dùng phù hợp với thông tin đã nhập.",
            Self::AvatarVersionConflict => {
                "Phiên bản ảnh đại diện đã thay đổi. Vui lòng tải lại trang và thử lại."
            }
            Self::PayloadTooLarge => "Tệp hoặc dữ liệu tải lên vượt quá giới hạn cho phép.",
            Self::UnsupportedMediaType => "Định dạng tệp không được hỗ trợ.",
            Self::PreconditionRequired => "Thiếu tiêu đề điều kiện tiên quyết (If-Match).",
            Self::InvalidIntakeQuestions { .. } => {
                "Bộ câu hỏi đăng ký không hợp lệ hoặc vừa được cập nhật. Vui lòng kiểm tra lại biểu mẫu."
            }
            Self::AlreadySpeaker => "Bạn đã là diễn giả.",
            Self::ApplicationAlreadyPending => "Bạn đã có một đơn đăng ký đang chờ duyệt.",
            Self::ApplicationNotPending => "Đơn đăng ký không còn ở trạng thái chờ duyệt.",
            Self::ApplicantNotActive | Self::BatchApplicantNotActive { .. } => {
                "Người đăng ký không còn đủ điều kiện để được duyệt."
            }
            Self::CapacityBelowRegistrations | Self::CapacityBelowRegistrationsDetail { .. } => {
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
            Self::EventFull { .. }
            | Self::GeneralCapacityFull { .. }
            | Self::BatchEventFull { .. } => "Sự kiện đã hết chỗ.",
            Self::AlreadyWaitlisted { .. } => "Bạn đã nằm trong danh sách chờ của sự kiện này.",
            Self::EventNotFull => {
                "Sự kiện vẫn còn chỗ, vui lòng nộp đơn đăng ký tham dự thông thường."
            }
            Self::RegistrationNotWaitlisted { .. } => "Đơn không còn ở trạng thái danh sách chờ.",
            Self::WaitlistFifoViolation { .. } | Self::WaitlistBatchFifoViolation { .. } => {
                "Còn người đứng trước trong danh sách chờ theo thứ tự FIFO."
            }
            Self::RegistrationWindowClosedForFallback => {
                "Đã hết hạn đăng ký nên không thể bật tùy chọn đăng ký tham dự dự phòng."
            }
            Self::EventNotOpenForRegistration { .. } => "Sự kiện hiện không nhận đăng ký.",
            Self::CancellationWindowClosed => "Đã quá thời hạn hủy đăng ký.",
            Self::InvalidStateTransition { .. } | Self::BatchInvalidStateTransition { .. } => {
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
            Self::CannotDeactivateLastAdmin => {
                "Không thể đóng tài khoản của Admin hoạt động cuối cùng."
            }
            Self::EmailAlreadyExists => "Email này đã được đăng ký.",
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
            Self::SubmissionNotApproved => "Đề xuất diễn giả chưa được duyệt.",
            Self::SubmissionNotEligibleForSharing => {
                "Đề xuất diễn giả không ở trạng thái có thể cập nhật chia sẻ tài liệu."
            }
            Self::SessionScheduleOutOfBounds { .. } => {
                "Khung giờ sự kiện mới nằm ngoài lịch trình của phiên đã duyệt."
            }
            Self::SlideFileRequired => {
                "Cần có tệp tài liệu trình bày đang hoạt động trước khi duyệt chia sẻ."
            }
            Self::SlidesNotAvailable { .. } => {
                "Tài liệu trình bày hiện chưa khả dụng để tải xuống."
            }
            Self::FeedbackUnavailable { .. } => "Cổng đánh giá hiện chưa khả dụng cho sự kiện này.",
            Self::FeedbackWindowClosed => {
                "Đã hết thời hạn gửi hoặc chỉnh sửa đánh giá cho sự kiện này."
            }
            Self::AnnouncementUnavailable { .. } => {
                "Không thể gửi thông báo cho sự kiện ở trạng thái hiện tại."
            }
            Self::ApprovalPriorityViolation { .. } => {
                "Không thể duyệt vượt thứ tự ưu tiên khi còn ứng viên hợp lệ nộp sớm hơn đang chờ xét duyệt."
            }
            Self::OverCapacityConfirmationRequired { .. } => {
                "Số lượng đưa lên xét duyệt vượt quá số chỗ xem xét thường đang trống; cần xác nhận tường minh."
            }
            Self::PendingBacklogLimitReached { .. } => {
                "Số lượng đơn chờ xét duyệt đã chạm trần cho phép của sự kiện."
            }
            Self::CapacityExceedsVenueLimit { .. } => {
                "Tổng sức chứa vượt quá giới hạn sức chứa vật lý của địa điểm."
            }
            Self::ExtraSlotAlreadyAllocated { .. } => {
                "Ứng viên này đã được cấp suất bổ sung đang hoạt động cho sự kiện."
            }
            Self::ExtraSlotIneligibleStatus { .. } => {
                "Chỉ có thể cấp suất bổ sung cho ứng viên đang ở danh sách chờ hoặc đang chờ xét duyệt."
            }
            Self::ExtraSlotNotRevocable { .. } => {
                "Suất bổ sung không còn ở trạng thái cho phép thu hồi."
            }
            Self::FileIntegrityMismatch => {
                "Tệp tài liệu trên kho lưu trữ không còn khớp chữ ký toàn vẹn ban đầu. Vui lòng liên hệ Ban tổ chức hoặc tải lại tệp mới."
            }
            Self::UserNotActive => "Tài khoản người nhận hiện không ở trạng thái hoạt động.",
            Self::AlreadyVerified => "Tài khoản này đã xác nhận email trước đó.",
            Self::UserEmailNotVerified => {
                "Người nhận chưa xác nhận địa chỉ email nên chưa đủ điều kiện nhận loại email này."
            }
            Self::EmailOwnershipAlreadyProven => {
                "Người dùng này đã xác minh quyền sở hữu hộp thư trước đó."
            }
            Self::EmailOwnershipUnproven => {
                "Chính sách hiện hành yêu cầu người nhận phải xác minh quyền sở hữu hộp thư trước khi gửi loại email này."
            }
            Self::RecipientOptedOut => {
                "Người nhận đã từ chối nhận thông báo sự kiện mới qua email."
            }
            Self::EventStatusMismatch => {
                "Trạng thái hiện tại của sự kiện không phù hợp với loại email đã chọn."
            }
            Self::EventAlreadyStarted => {
                "Sự kiện đã bắt đầu nên không thể gửi loại thông báo này."
            }
            Self::ParticipationNotFound => {
                "Người dùng chưa có bản ghi tham gia phù hợp cho sự kiện này."
            }
            Self::ParticipationStatusMismatch => {
                "Trạng thái đăng ký hoặc đề xuất của người nhận không khớp với loại email đã chọn."
            }
            Self::FallbackNotUnavailable => {
                "Bản ghi dự phòng của diễn giả không ở trạng thái không khả dụng."
            }
            Self::EmailAlreadyInFlight => {
                "Email này đang nằm trong hàng đợi hoặc đang được gửi."
            }
            Self::OutboxAlreadyInFlight => {
                "Đợt gửi thông báo sự kiện này đang nằm trong hàng đợi xử lý."
            }
            Self::MfaAlreadyEnabled => {
                "Xác thực hai yếu tố (2FA) đã được bật trên tài khoản này."
            }
            Self::MfaNotEnabled => "Tài khoản hiện chưa bật xác thực hai yếu tố (2FA).",
            Self::MfaSetupRequired => {
                "Chưa có phiên thiết lập 2FA đang chờ xác nhận. Vui lòng tạo mã QR mới."
            }
            Self::MfaSetupExpired => "Phiên thiết lập 2FA đã hết hạn. Vui lòng tạo mã QR mới.",
            Self::CallerMfaRequiredFirst => {
                "Bạn cần bật xác thực hai yếu tố (2FA) cho tài khoản của chính mình trước khi bắt buộc chính sách này cho Quản trị viên."
            }
            Self::LastMfaAdminProtected => {
                "Không thể tắt 2FA hoặc hạ quyền của Quản trị viên cuối cùng đang bật 2FA khi chính sách bắt buộc 2FA cho Admin đang bật."
            }
            Self::SuppressionAlreadyLifted => {
                "Địa chỉ email này đã được gỡ khỏi danh sách chặn trước đó."
            }
            Self::RecipientEmailSuppressed => {
                "Địa chỉ email người nhận hiện đang bị chặn gửi do hard bounce hoặc báo cáo spam."
            }
            Self::StaffUserIneligible { .. } => {
                "Người dùng này chưa đủ điều kiện để phân quyền nhân sự sự kiện."
            }
            Self::StaffLimitReached { .. } => {
                "Sự kiện đã đạt giới hạn số lượng nhân sự đang hoạt động."
            }
            Self::EventNotCompleted { .. } => {
                "Chứng nhận chỉ được cấp sau khi sự kiện đã hoàn tất."
            }
            Self::CertificateIneligible { .. } => {
                "Lượt tham gia này không đủ điều kiện cấp chứng nhận."
            }
            Self::RateLimited { .. } => "Bạn thao tác quá nhanh. Vui lòng thử lại sau.",
            Self::TooManyRequests { .. } => {
                "Bạn thao tác quá nhanh. Vui lòng chờ một lát rồi thử lại."
            }
            Self::AnnouncementRateLimited { .. } => {
                "Bạn đã đạt giới hạn gửi thông báo cho sự kiện này. Vui lòng thử lại sau."
            }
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
                    AppError::BatchInvalidStateTransition { to, conflicts } => Some(json!({
                        "to": to,
                        "conflicting_registrations": conflicts,
                    })),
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
                    AppError::CapacityBelowRegistrationsDetail {
                        requested_capacity,
                        general_registered_count,
                        total_registered_count,
                    } => Some(json!({
                        "requested_capacity": requested_capacity,
                        "general_registered_count": general_registered_count,
                        "total_registered_count": total_registered_count,
                    })),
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
                    AppError::GeneralCapacityFull {
                        base_capacity,
                        general_registered_count,
                        can_grant_extra_slot,
                    } => Some(json!({
                        "capacity": base_capacity,
                        "base_capacity": base_capacity,
                        "general_registered_count": general_registered_count,
                        "can_grant_extra_slot": can_grant_extra_slot,
                    })),
                    AppError::BatchApplicantNotActive { registration_ids } => {
                        Some(json!({ "registration_ids": registration_ids }))
                    }
                    AppError::BatchEventFull {
                        capacity,
                        registered_count,
                        seats_remaining,
                        requested_count,
                    } => Some(json!({
                        "capacity": capacity,
                        "registered_count": registered_count,
                        "seats_remaining": seats_remaining,
                        "requested_count": requested_count,
                    })),
                    AppError::AlreadyWaitlisted {
                        registration_id: Some(id),
                    } => Some(json!({ "registration_id": id })),
                    AppError::RegistrationNotWaitlisted {
                        status: Some(status),
                    } => Some(json!({ "status": status })),
                    AppError::WaitlistFifoViolation {
                        head_registration_id: Some(id),
                    } => Some(json!({ "head_registration_id": id })),
                    AppError::WaitlistBatchFifoViolation {
                        registration_id,
                        fifo_position,
                        skipped_ahead_count,
                        first_unselected_head_registration_id,
                    } => Some(json!({
                        "registration_id": registration_id,
                        "fifo_position": fifo_position,
                        "skipped_ahead_count": skipped_ahead_count,
                        "first_unselected_head_registration_id": first_unselected_head_registration_id,
                        "head_registration_id": first_unselected_head_registration_id,
                    })),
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
                    AppError::SessionScheduleOutOfBounds {
                        out_of_bounds_count,
                    } => Some(json!({ "out_of_bounds_count": out_of_bounds_count })),
                    AppError::SlidesNotAvailable { reason } => Some(json!({ "reason": reason })),
                    AppError::FeedbackUnavailable { reason } => Some(json!({ "reason": reason })),
                    AppError::AnnouncementUnavailable { reason } => {
                        Some(json!({ "reason": reason }))
                    }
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
                    AppError::ApprovalPriorityViolation {
                        head_registration_id,
                        priority_rank,
                        ahead_count,
                        general_seats_remaining,
                    } => Some(json!({
                        "head_registration_id": head_registration_id,
                        "priority_rank": priority_rank,
                        "ahead_count": ahead_count,
                        "general_seats_remaining": general_seats_remaining,
                    })),
                    AppError::OverCapacityConfirmationRequired {
                        candidate_promote_count,
                        open_general_review_slots,
                        over_capacity_count,
                        base_capacity,
                        general_registered_count,
                        eligible_general_pending_count,
                    } => Some(json!({
                        "candidate_promote_count": candidate_promote_count,
                        "open_general_review_slots": open_general_review_slots,
                        "over_capacity_count": over_capacity_count,
                        "base_capacity": base_capacity,
                        "general_registered_count": general_registered_count,
                        "eligible_general_pending_count": eligible_general_pending_count,
                    })),
                    AppError::PendingBacklogLimitReached {
                        current_general_pending,
                        requested_promote_count,
                        max_allowed_additional,
                    } => Some(json!({
                        "current_general_pending": current_general_pending,
                        "requested_promote_count": requested_promote_count,
                        "max_allowed_additional": max_allowed_additional,
                    })),
                    AppError::CapacityExceedsVenueLimit {
                        requested_capacity,
                        active_extra_capacity,
                        effective_capacity,
                        venue_capacity_limit,
                        global_max_venue_capacity,
                    } => {
                        let mut map = serde_json::Map::new();
                        if let Some(v) = requested_capacity {
                            map.insert("requested_capacity".to_string(), json!(v));
                        }
                        if let Some(v) = active_extra_capacity {
                            map.insert("active_extra_capacity".to_string(), json!(v));
                        }
                        if let Some(v) = effective_capacity {
                            map.insert("effective_capacity".to_string(), json!(v));
                        }
                        if let Some(v) = venue_capacity_limit {
                            map.insert("venue_capacity_limit".to_string(), json!(v));
                        }
                        if let Some(v) = global_max_venue_capacity {
                            map.insert("global_max_venue_capacity".to_string(), json!(v));
                        }
                        if map.is_empty() {
                            None
                        } else {
                            Some(Value::Object(map))
                        }
                    }
                    AppError::ExtraSlotAlreadyAllocated {
                        registration_id,
                        existing_allocation_id,
                    } => {
                        let mut map = serde_json::Map::new();
                        if let Some(id) = registration_id {
                            map.insert("registration_id".to_string(), json!(id));
                        }
                        if let Some(id) = existing_allocation_id {
                            map.insert("existing_allocation_id".to_string(), json!(id));
                        }
                        if map.is_empty() {
                            None
                        } else {
                            Some(Value::Object(map))
                        }
                    }
                    AppError::ExtraSlotIneligibleStatus {
                        registration_id,
                        current_status,
                    } => Some(json!({
                        "registration_id": registration_id,
                        "current_status": current_status,
                    })),
                    AppError::ExtraSlotNotRevocable { current_status } => Some(json!({
                        "current_status": current_status,
                    })),
                    AppError::RateLimited {
                        retry_after_seconds,
                    }
                    | AppError::TooManyRequests {
                        retry_after_seconds,
                    } => Some(json!({
                        "retry_after_seconds": retry_after_seconds,
                    })),
                    AppError::AnnouncementRateLimited {
                        reason,
                        limit,
                        window_seconds,
                        retry_after_seconds,
                    } => Some(json!({
                        "reason": reason,
                        "limit": limit,
                        "window_seconds": window_seconds,
                        "retry_after_seconds": retry_after_seconds,
                    })),
                    AppError::StaffUserIneligible { reason } => Some(json!({
                        "reason": reason,
                    })),
                    AppError::StaffLimitReached { limit } => Some(json!({
                        "limit": limit,
                    })),
                    AppError::EventNotCompleted { status } => Some(json!({
                        "event_status": status,
                    })),
                    AppError::CertificateIneligible { reason } => Some(json!({
                        "reason": reason,
                    })),
                    AppError::InvalidIntakeQuestions { question_ids } => Some(json!({
                        "question_ids": question_ids,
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
    ("23505", "users_email_key", || AppError::EmailAlreadyExists),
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
    ("23514", "ck_speaker_submissions_session_bounds", || {
        AppError::validation(
            "session_starts_at",
            "invalid_session_bounds",
            "Khung giờ phiên trình bày không hợp lệ.",
        )
    }),
    ("23514", "ck_speaker_submissions_session_room_len", || {
        AppError::validation(
            "session_room",
            "length",
            "Tên phòng/khung chương trình phải từ 1 đến 120 ký tự.",
        )
    }),
    (
        "23514",
        "ck_speaker_submissions_display_order_range",
        || {
            AppError::validation(
                "display_order",
                "out_of_range",
                "Thứ tự hiển thị phải từ 0 đến 10000.",
            )
        },
    ),
    ("23514", "ck_event_feedbacks_rating", || {
        AppError::validation(
            "overall_rating",
            "out_of_range",
            "Mức đánh giá phải từ 1 đến 5 sao.",
        )
    }),
    ("23514", "ck_event_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "Nhận xét sự kiện phải từ 1 đến 2000 ký tự.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_rating", || {
        AppError::validation(
            "rating",
            "out_of_range",
            "Mức đánh giá phải từ 1 đến 5 sao.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "Nhận xét phiên trình bày phải từ 1 đến 1000 ký tự.",
        )
    }),
    ("23514", "ck_events_general_registered_range", || {
        AppError::EventFull {
            capacity: None,
            waitlist_available: None,
        }
    }),
    ("23514", "ck_events_venue_capacity_limit", || {
        AppError::CapacityExceedsVenueLimit {
            requested_capacity: None,
            active_extra_capacity: None,
            effective_capacity: None,
            venue_capacity_limit: None,
            global_max_venue_capacity: None,
        }
    }),
    ("23505", "uq_extra_slot_active_participation", || {
        AppError::ExtraSlotAlreadyAllocated {
            registration_id: None,
            existing_allocation_id: None,
        }
    }),
    ("23505", "uq_extra_slot_active_event_beneficiary", || {
        AppError::ExtraSlotAlreadyAllocated {
            registration_id: None,
            existing_allocation_id: None,
        }
    }),
    ("23505", "uq_approval_priority_audits_participation", || {
        AppError::Internal("duplicate attendee_approval_priority_audits for participation".into())
    }),
    ("23514", "ck_attendee_applications_override_reason", || {
        AppError::validation(
            "override_reason",
            "length",
            "Lý do vượt thứ tự phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_speaker_submission_fallbacks_reason", || {
        AppError::validation(
            "attendee_fallback_reason",
            "length",
            "Lý do tham dự dự phòng phải từ 10 đến 1000 ký tự.",
        )
    }),
    ("23514", "ck_extra_slot_grant_reason", || {
        AppError::validation(
            "grant_reason",
            "length",
            "Lý do cấp suất bổ sung phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_extra_slot_fifo_override", || {
        AppError::validation(
            "fifo_override_reason",
            "length",
            "Lý do vượt thứ tự danh sách chờ phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_extra_slot_revoke_metadata", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do thu hồi suất bổ sung phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_event_capacity_audits_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do điều chỉnh sức chứa phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_approval_priority_audits_reason", || {
        AppError::validation(
            "override_reason",
            "length",
            "Lý do vượt thứ tự ưu tiên duyệt phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_aa_approval_override_consistency", || {
        AppError::validation(
            "override_reason",
            "length",
            "Lý do vượt thứ tự ưu tiên duyệt phải từ 1 đến 500 ký tự.",
        )
    }),
    ("23514", "ck_events_registered_count_total", || {
        AppError::Internal("events.registered_count ledger total mismatch".into())
    }),
    ("23514", "ck_events_extra_registered_nonneg", || {
        AppError::Internal("events.extra_registered_count became negative".into())
    }),
    ("23514", "ck_events_allocated_extra_nonneg", || {
        AppError::Internal("events.allocated_extra_count became negative".into())
    }),
    ("23514", "ck_event_participations_capacity_source", || {
        AppError::Internal("event_participations.capacity_source invariant violated".into())
    }),
    ("23514", "ck_extra_slot_status", || {
        AppError::Internal("event_extra_slot_allocations.status invariant violated".into())
    }),
    ("23514", "ck_extra_slot_lifecycle_timestamps", || {
        AppError::Internal("event_extra_slot_allocations lifecycle timestamps violated".into())
    }),
    ("23514", "ck_extra_slot_self_grant_forbidden", || {
        AppError::Internal("event_extra_slot_allocations self-grant invariant violated".into())
    }),
    ("23514", "ck_users_headline_len", || {
        AppError::validation(
            "headline",
            "length",
            "Tiêu đề giới thiệu phải từ 1 đến 160 ký tự.",
        )
    }),
    ("23514", "ck_users_default_speaker_bio_len", || {
        AppError::validation(
            "default_speaker_bio",
            "length",
            "Tiểu sử diễn giả mặc định phải từ 1 đến 2000 ký tự.",
        )
    }),
    ("23514", "ck_users_github_url", || {
        AppError::validation(
            "github_url",
            "https_required",
            "Liên kết GitHub phải dùng https:// và tối đa 512 ký tự.",
        )
    }),
    ("23514", "ck_users_linkedin_url", || {
        AppError::validation(
            "linkedin_url",
            "https_required",
            "Liên kết LinkedIn phải dùng https:// và tối đa 512 ký tự.",
        )
    }),
    ("23514", "ck_users_website_url", || {
        AppError::validation(
            "website_url",
            "https_required",
            "Liên kết trang web phải dùng https:// và tối đa 512 ký tự.",
        )
    }),
    ("23514", "ck_events_recap_markdown_len", || {
        AppError::validation(
            "recap_markdown",
            "length",
            "Nội dung tổng kết sự kiện phải từ 1 đến 10000 ký tự.",
        )
    }),
    ("23514", "ck_events_recording_url", || {
        AppError::validation(
            "recording_url",
            "https_required",
            "Liên kết video phải dùng https:// và tối đa 500 ký tự.",
        )
    }),
    ("23514", "ck_speaker_submissions_recording_url", || {
        AppError::validation(
            "recording_url",
            "https_required",
            "Liên kết video phải dùng https:// và tối đa 500 ký tự.",
        )
    }),
    ("23514", "ck_speaker_submissions_repo_url", || {
        AppError::validation(
            "repo_url",
            "https_required",
            "Liên kết mã nguồn phải dùng https:// và tối đa 500 ký tự.",
        )
    }),
    ("23505", "uq_event_certificates_pid", || {
        AppError::Internal("duplicate event_certificates pid".into())
    }),
    ("23505", "uq_event_certificates_code", || {
        AppError::Internal("duplicate event_certificates code".into())
    }),
    ("23505", "uq_event_certificates_participation", || {
        AppError::Internal("duplicate event_certificates participation".into())
    }),
    ("23505", "uq_event_certificates_event_user", || {
        AppError::Internal("duplicate event_certificates event_user".into())
    }),
    ("23514", "ck_event_certificates_code_format", || {
        AppError::Internal("event_certificates certificate_code invariant violated".into())
    }),
    ("23514", "ck_event_certificates_role_kind", || {
        AppError::Internal("event_certificates role_kind invariant violated".into())
    }),
    ("23514", "ck_event_certificates_snapshots", || {
        AppError::Internal("event_certificates snapshots invariant violated".into())
    }),
    ("23505", "uq_event_intake_questions_pid", || {
        AppError::Internal("duplicate event_intake_questions pid".into())
    }),
    ("23514", "ck_event_intake_questions_label", || {
        AppError::validation("label", "label", "Nhãn câu hỏi phải từ 1 đến 200 ký tự.")
    }),
    ("23514", "ck_event_intake_questions_help_text", || {
        AppError::validation("help_text", "help_text", "Gợi ý câu hỏi tối đa 300 ký tự.")
    }),
    ("23514", "ck_event_intake_questions_field_type", || {
        AppError::validation(
            "field_type",
            "invalid_field_type",
            "Loại câu hỏi không hợp lệ.",
        )
    }),
    ("23514", "ck_event_intake_questions_status", || {
        AppError::Internal("event_intake_questions status invariant violated".into())
    }),
    ("23514", "ck_event_intake_questions_event_status_pair", || {
        AppError::Internal("event_intake_questions event_status pair invariant violated".into())
    }),
    ("23514", "ck_event_intake_questions_options", || {
        AppError::validation(
            "options",
            "options",
            "Danh sách phương án lựa chọn không hợp lệ.",
        )
    }),
    ("23514", "ck_event_intake_questions_display_order", || {
        AppError::validation(
            "questions",
            "too_many_questions",
            "Thứ tự hiển thị câu hỏi vượt quá giới hạn.",
        )
    }),
    ("23505", "uq_attendee_application_answers_app_question", || {
        AppError::Internal("duplicate attendee_application_answers row".into())
    }),
    ("23514", "ck_attendee_application_answers_value_shape", || {
        AppError::validation("answers", "invalid_type", "Giá trị câu trả lời không hợp lệ.")
    }),
    ("23514", "ck_speaker_submission_fallbacks_intake_answers_array", || {
        AppError::Internal("speaker_submission_fallbacks intake_answers must be JSON array".into())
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
                AppError::FeedbackIneligible,
                StatusCode::FORBIDDEN,
                "feedback_ineligible",
            ),
            (
                AppError::CannotRateOwnSession,
                StatusCode::FORBIDDEN,
                "cannot_rate_own_session",
            ),
            (
                AppError::AttendanceRequiredForFeedback,
                StatusCode::FORBIDDEN,
                "attendance_required_for_feedback",
            ),
            (
                AppError::FeedbackUnavailable {
                    reason: "event_not_ended",
                },
                StatusCode::CONFLICT,
                "feedback_unavailable",
            ),
            (
                AppError::FeedbackWindowClosed,
                StatusCode::CONFLICT,
                "feedback_window_closed",
            ),
            (
                AppError::AnnouncementIneligible,
                StatusCode::FORBIDDEN,
                "announcement_ineligible",
            ),
            (
                AppError::AnnouncementUnavailable {
                    reason: "event_cancelled",
                },
                StatusCode::CONFLICT,
                "announcement_unavailable",
            ),
            (
                AppError::AnnouncementRateLimited {
                    reason: "cooldown",
                    limit: 3,
                    window_seconds: 300,
                    retry_after_seconds: 120,
                },
                StatusCode::TOO_MANY_REQUESTS,
                "announcement_rate_limited",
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
                | "fk_attendee_applications_participation"
                | "uq_approval_priority_audits_participation"
                | "ck_events_registered_count_total"
                | "ck_events_extra_registered_nonneg"
                | "ck_events_allocated_extra_nonneg"
                | "ck_event_participations_capacity_source"
                | "ck_extra_slot_status"
                | "ck_extra_slot_lifecycle_timestamps"
                | "ck_extra_slot_self_grant_forbidden"
                | "uq_event_certificates_pid"
                | "uq_event_certificates_code"
                | "uq_event_certificates_participation"
                | "uq_event_certificates_event_user"
                | "ck_event_certificates_code_format"
                | "ck_event_certificates_role_kind"
                | "ck_event_certificates_snapshots"
                | "uq_event_intake_questions_pid"
                | "ck_event_intake_questions_status"
                | "ck_event_intake_questions_event_status_pair"
                | "uq_attendee_application_answers_app_question"
                | "ck_speaker_submission_fallbacks_intake_answers_array" => {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
                "ck_attendee_applications_reason"
                | "ck_attendee_applications_note"
                | "ck_attendee_applications_override_reason"
                | "ck_speaker_submission_fallbacks_reason"
                | "ck_account_verification_audits_reason"
                | "ck_speaker_submissions_session_bounds"
                | "ck_speaker_submissions_session_room_len"
                | "ck_speaker_submissions_display_order_range"
                | "ck_event_feedbacks_rating"
                | "ck_event_feedbacks_comment"
                | "ck_speaker_session_feedbacks_rating"
                | "ck_speaker_session_feedbacks_comment"
                | "ck_extra_slot_grant_reason"
                | "ck_extra_slot_fifo_override"
                | "ck_extra_slot_revoke_metadata"
                | "ck_event_capacity_audits_reason"
                | "ck_approval_priority_audits_reason"
                | "ck_aa_approval_override_consistency"
                | "ck_users_headline_len"
                | "ck_users_default_speaker_bio_len"
                | "ck_users_github_url"
                | "ck_users_linkedin_url"
                | "ck_users_website_url"
                | "ck_events_recap_markdown_len"
                | "ck_events_recording_url"
                | "ck_speaker_submissions_recording_url"
                | "ck_speaker_submissions_repo_url"
                | "ck_event_intake_questions_label"
                | "ck_event_intake_questions_help_text"
                | "ck_event_intake_questions_field_type"
                | "ck_event_intake_questions_options"
                | "ck_event_intake_questions_display_order"
                | "ck_attendee_application_answers_value_shape" => StatusCode::BAD_REQUEST,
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

    #[test]
    fn v110_fairness_capacity_and_extra_slot_errors_fill_payloads() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            let loco_rs::Error::CustomError(status, detail) = loco_rs::Error::from(err) else {
                panic!("expected CustomError");
            };
            assert_eq!(status, StatusCode::CONFLICT);
            assert!(!detail.description.as_deref().unwrap_or("").is_empty());
            detail
        }

        let head = Uuid::new_v4();
        let reg = Uuid::new_v4();
        let alloc = Uuid::new_v4();

        let d = detail(AppError::ApprovalPriorityViolation {
            head_registration_id: head,
            priority_rank: 3,
            ahead_count: 2,
            general_seats_remaining: 1,
        });
        assert_eq!(d.error.as_deref(), Some("approval_priority_violation"));
        assert_eq!(
            d.errors,
            Some(json!({
                "head_registration_id": head,
                "priority_rank": 3,
                "ahead_count": 2,
                "general_seats_remaining": 1
            }))
        );

        let d = detail(AppError::OverCapacityConfirmationRequired {
            candidate_promote_count: 10,
            open_general_review_slots: 2,
            over_capacity_count: 8,
            base_capacity: 100,
            general_registered_count: 95,
            eligible_general_pending_count: 3,
        });
        assert_eq!(
            d.error.as_deref(),
            Some("over_capacity_confirmation_required")
        );
        assert_eq!(
            d.errors,
            Some(json!({
                "candidate_promote_count": 10,
                "open_general_review_slots": 2,
                "over_capacity_count": 8,
                "base_capacity": 100,
                "general_registered_count": 95,
                "eligible_general_pending_count": 3
            }))
        );

        let d = detail(AppError::PendingBacklogLimitReached {
            current_general_pending: 48,
            requested_promote_count: 5,
            max_allowed_additional: 2,
        });
        assert_eq!(d.error.as_deref(), Some("pending_backlog_limit_reached"));
        assert_eq!(
            d.errors,
            Some(json!({
                "current_general_pending": 48,
                "requested_promote_count": 5,
                "max_allowed_additional": 2
            }))
        );

        let d = detail(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(148),
            active_extra_capacity: Some(5),
            effective_capacity: Some(153),
            venue_capacity_limit: Some(150),
            global_max_venue_capacity: Some(100_000),
        });
        assert_eq!(d.error.as_deref(), Some("capacity_exceeds_venue_limit"));
        assert_eq!(
            d.errors,
            Some(json!({
                "requested_capacity": 148,
                "active_extra_capacity": 5,
                "effective_capacity": 153,
                "venue_capacity_limit": 150,
                "global_max_venue_capacity": 100_000
            }))
        );

        let d = detail(AppError::CapacityBelowRegistrationsDetail {
            requested_capacity: 45,
            general_registered_count: 50,
            total_registered_count: 53,
        });
        assert_eq!(d.error.as_deref(), Some("capacity_below_registrations"));
        assert_eq!(
            d.errors,
            Some(json!({
                "requested_capacity": 45,
                "general_registered_count": 50,
                "total_registered_count": 53
            }))
        );

        let d = detail(AppError::GeneralCapacityFull {
            base_capacity: 100,
            general_registered_count: 100,
            can_grant_extra_slot: true,
        });
        assert_eq!(d.error.as_deref(), Some("event_full"));
        assert_eq!(
            d.errors,
            Some(json!({
                "capacity": 100,
                "base_capacity": 100,
                "general_registered_count": 100,
                "can_grant_extra_slot": true
            }))
        );

        let d = detail(AppError::WaitlistBatchFifoViolation {
            registration_id: reg,
            fifo_position: 3,
            skipped_ahead_count: 1,
            first_unselected_head_registration_id: head,
        });
        assert_eq!(d.error.as_deref(), Some("waitlist_fifo_violation"));
        assert_eq!(
            d.errors,
            Some(json!({
                "registration_id": reg,
                "fifo_position": 3,
                "skipped_ahead_count": 1,
                "first_unselected_head_registration_id": head,
                "head_registration_id": head
            }))
        );

        let d = detail(AppError::ExtraSlotAlreadyAllocated {
            registration_id: Some(reg),
            existing_allocation_id: Some(alloc),
        });
        assert_eq!(d.error.as_deref(), Some("extra_slot_already_allocated"));
        assert_eq!(
            d.errors,
            Some(json!({
                "registration_id": reg,
                "existing_allocation_id": alloc
            }))
        );

        let d = detail(AppError::ExtraSlotIneligibleStatus {
            registration_id: reg,
            current_status: "registered".into(),
        });
        assert_eq!(d.error.as_deref(), Some("extra_slot_ineligible_status"));
        assert_eq!(
            d.errors,
            Some(json!({
                "registration_id": reg,
                "current_status": "registered"
            }))
        );

        let d = detail(AppError::ExtraSlotNotRevocable {
            current_status: "consumed".into(),
        });
        assert_eq!(d.error.as_deref(), Some("extra_slot_not_revocable"));
        assert_eq!(d.errors, Some(json!({ "current_status": "consumed" })));
    }

    #[test]
    fn wave2_error_mappings_and_constraints() {
        fn detail(err: AppError) -> ErrorDetail {
            match loco_rs::Error::from(err) {
                loco_rs::Error::CustomError(_, detail) => detail,
                other => panic!("expected CustomError, got {other:?}"),
            }
        }

        let simple_cases: Vec<(AppError, StatusCode, &str)> = vec![
            (
                AppError::AccountDeactivated,
                StatusCode::FORBIDDEN,
                "account_deactivated",
            ),
            (
                AppError::TestRecipientRestricted,
                StatusCode::FORBIDDEN,
                "test_recipient_restricted",
            ),
            (
                AppError::EmailAlreadyExists,
                StatusCode::CONFLICT,
                "email_already_exists",
            ),
            (
                AppError::CannotDeactivateLastAdmin,
                StatusCode::CONFLICT,
                "cannot_deactivate_last_admin",
            ),
            (
                AppError::FileIntegrityMismatch,
                StatusCode::CONFLICT,
                "file_integrity_mismatch",
            ),
            (
                AppError::UserNotActive,
                StatusCode::CONFLICT,
                "user_not_active",
            ),
            (
                AppError::AlreadyVerified,
                StatusCode::CONFLICT,
                "already_verified",
            ),
            (
                AppError::UserEmailNotVerified,
                StatusCode::CONFLICT,
                "user_email_not_verified",
            ),
            (
                AppError::EmailOwnershipAlreadyProven,
                StatusCode::CONFLICT,
                "email_ownership_already_proven",
            ),
            (
                AppError::EmailOwnershipUnproven,
                StatusCode::CONFLICT,
                "email_ownership_unproven",
            ),
            (
                AppError::RecipientOptedOut,
                StatusCode::CONFLICT,
                "recipient_opted_out",
            ),
            (
                AppError::EventStatusMismatch,
                StatusCode::CONFLICT,
                "event_status_mismatch",
            ),
            (
                AppError::EventAlreadyStarted,
                StatusCode::CONFLICT,
                "event_already_started",
            ),
            (
                AppError::ParticipationNotFound,
                StatusCode::CONFLICT,
                "participation_not_found",
            ),
            (
                AppError::ParticipationStatusMismatch,
                StatusCode::CONFLICT,
                "participation_status_mismatch",
            ),
            (
                AppError::FallbackNotUnavailable,
                StatusCode::CONFLICT,
                "fallback_not_unavailable",
            ),
            (
                AppError::EmailAlreadyInFlight,
                StatusCode::CONFLICT,
                "email_already_in_flight",
            ),
            (
                AppError::OutboxAlreadyInFlight,
                StatusCode::CONFLICT,
                "outbox_already_in_flight",
            ),
            (
                AppError::InvalidMfaCode,
                StatusCode::UNAUTHORIZED,
                "invalid_mfa_code",
            ),
            (
                AppError::AdminMfaEnrollmentRequired,
                StatusCode::FORBIDDEN,
                "admin_mfa_enrollment_required",
            ),
            (
                AppError::MfaAlreadyEnabled,
                StatusCode::CONFLICT,
                "mfa_already_enabled",
            ),
            (
                AppError::MfaNotEnabled,
                StatusCode::CONFLICT,
                "mfa_not_enabled",
            ),
            (
                AppError::MfaSetupRequired,
                StatusCode::CONFLICT,
                "mfa_setup_required",
            ),
            (
                AppError::MfaSetupExpired,
                StatusCode::CONFLICT,
                "mfa_setup_expired",
            ),
            (
                AppError::CallerMfaRequiredFirst,
                StatusCode::CONFLICT,
                "caller_mfa_required_first",
            ),
            (
                AppError::LastMfaAdminProtected,
                StatusCode::CONFLICT,
                "last_mfa_admin_protected",
            ),
        ];

        for (err, expected_status, expected_code) in simple_cases {
            assert_eq!(err.status(), expected_status);
            assert_eq!(err.code(), expected_code);
            let d = detail(err);
            assert_eq!(d.error.as_deref(), Some(expected_code));
            assert!(d.description.is_some());
            assert!(d.errors.is_none());
        }

        let rl = AppError::RateLimited {
            retry_after_seconds: 42,
        };
        assert_eq!(rl.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(rl.code(), "rate_limited");
        let d = detail(rl);
        assert_eq!(d.error.as_deref(), Some("rate_limited"));
        assert_eq!(d.errors, Some(json!({ "retry_after_seconds": 42 })));

        let tmr = AppError::TooManyRequests {
            retry_after_seconds: 120,
        };
        assert_eq!(tmr.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(tmr.code(), "too_many_requests");
        let d = detail(tmr);
        assert_eq!(d.error.as_deref(), Some("too_many_requests"));
        assert_eq!(d.errors, Some(json!({ "retry_after_seconds": 120 })));

        assert!(CONSTRAINT_ERRORS
            .iter()
            .any(|(state, name, build)| *state == "23505"
                && *name == "users_email_key"
                && build().code() == "email_already_exists"));

        let id1 = Uuid::nil();
        let batch_inactive = detail(AppError::BatchApplicantNotActive {
            registration_ids: vec![id1],
        });
        assert_eq!(
            batch_inactive.error.as_deref(),
            Some("applicant_not_active")
        );
        assert_eq!(
            batch_inactive.errors,
            Some(json!({ "registration_ids": [id1] }))
        );

        let batch_full = detail(AppError::BatchEventFull {
            capacity: 10,
            registered_count: 8,
            seats_remaining: 2,
            requested_count: 3,
        });
        assert_eq!(batch_full.error.as_deref(), Some("event_full"));
        assert_eq!(
            batch_full.errors,
            Some(json!({
                "capacity": 10,
                "registered_count": 8,
                "seats_remaining": 2,
                "requested_count": 3,
            }))
        );

        let batch_conflict = detail(AppError::BatchInvalidStateTransition {
            to: "registered",
            conflicts: vec![BatchStateConflict {
                registration_id: id1,
                status: "rejected".to_string(),
            }],
        });
        assert_eq!(
            batch_conflict.error.as_deref(),
            Some("invalid_state_transition")
        );
        assert_eq!(
            batch_conflict.errors,
            Some(json!({
                "to": "registered",
                "conflicting_registrations": [{
                    "registration_id": id1,
                    "status": "rejected",
                }],
            }))
        );

        assert_eq!(
            AppError::CannotCheckInOwnTicket.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            AppError::CannotCheckInOwnTicket.code(),
            "cannot_check_in_own_ticket"
        );
        assert_eq!(AppError::UserNotFound.status(), StatusCode::NOT_FOUND);
        assert_eq!(AppError::UserNotFound.code(), "user_not_found");
        let ineligible = detail(AppError::StaffUserIneligible {
            reason: "email_not_verified",
        });
        assert_eq!(ineligible.error.as_deref(), Some("staff_user_ineligible"));
        assert_eq!(
            ineligible.errors,
            Some(json!({ "reason": "email_not_verified" }))
        );
        let staff_limit = detail(AppError::StaffLimitReached { limit: 50 });
        assert_eq!(staff_limit.error.as_deref(), Some("staff_limit_reached"));
        assert_eq!(staff_limit.errors, Some(json!({ "limit": 50 })));

        assert_eq!(
            AppError::AttendanceNotVerified.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            AppError::AttendanceNotVerified.code(),
            "attendance_not_verified"
        );
        assert_eq!(
            AppError::SpeakerResourcesLocked.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            AppError::SpeakerResourcesLocked.code(),
            "speaker_resources_locked"
        );
        let not_completed = detail(AppError::EventNotCompleted {
            status: "published".to_string(),
        });
        assert_eq!(not_completed.error.as_deref(), Some("event_not_completed"));
        assert_eq!(
            not_completed.errors,
            Some(json!({ "event_status": "published" }))
        );
        let cert_ineligible = detail(AppError::CertificateIneligible {
            reason: "registration_not_confirmed",
        });
        assert_eq!(
            cert_ineligible.error.as_deref(),
            Some("certificate_ineligible")
        );
        assert_eq!(
            cert_ineligible.errors,
            Some(json!({ "reason": "registration_not_confirmed" }))
        );
        let qid = Uuid::new_v4();
        assert_eq!(
            AppError::InvalidIntakeQuestions {
                question_ids: vec![qid]
            }
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let invalid_q = detail(AppError::InvalidIntakeQuestions {
            question_ids: vec![qid],
        });
        assert_eq!(
            invalid_q.error.as_deref(),
            Some("invalid_intake_questions")
        );
        assert_eq!(invalid_q.errors, Some(json!({ "question_ids": [qid] })));
    }
}
