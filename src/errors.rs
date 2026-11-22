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
    /// 403 `account_deactivated`.
    AccountDeactivated,
    /// 403 `test_recipient_restricted` (`API-104`).
    TestRecipientRestricted,
    /// 403 `forbidden`.
    Forbidden,
    /// 403 `cannot_review_own_submission`.
    CannotReviewOwnSubmission,
    /// 403 `feedback_ineligible`. Caller does not hold `attendee/registered` on the event.
    FeedbackIneligible,
    /// 403 `cannot_rate_own_session`. Caller is the speaker owner of the session being rated.
    CannotRateOwnSession,
    /// 403 `attendance_required_for_feedback`. Check-in required when `require_check_in_when_tracked` is enabled.
    AttendanceRequiredForFeedback,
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
    /// 409 `profile_incomplete`. `missing_fields` becomes `errors.missing_fields`
    /// (API-17 and API-21 require a complete applicant profile).
    ProfileIncomplete { missing_fields: Vec<&'static str> },
    /// 409 `confirmation_required`: the action would exceed a soft limit (target, room or speaker
    /// limit); repeat it with `confirm_over_limit = true`. `warnings` becomes `errors.warnings`.
    ConfirmationRequired { warnings: Vec<&'static str> },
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
    /// 409 `attendee_already_checked_in`.
    AttendeeAlreadyCheckedIn,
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
    /// 429 `rate_limited` (`API-92`). Carries `errors.retry_after_seconds`.
    RateLimited { retry_after_seconds: u64 },
    /// 429 `too_many_requests` (`API-104`, `API-105`). Carries `errors.retry_after_seconds`.
    TooManyRequests { retry_after_seconds: u64 },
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
            | Self::AccountDeactivated
            | Self::TestRecipientRestricted
            | Self::Forbidden
            | Self::CannotReviewOwnSubmission
            | Self::FeedbackIneligible
            | Self::CannotRateOwnSession
            | Self::AttendanceRequiredForFeedback => StatusCode::FORBIDDEN,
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
            | Self::CapacityBelowRegistrationsDetail { .. }
            | Self::AlreadyRegistered { .. }
            | Self::AlreadyApplied { .. }
            | Self::RegistrationNotPending { .. }
            | Self::RegistrationNotActive { .. }
            | Self::ApplicationLimitReached { .. }
            | Self::EventFull { .. }
            | Self::GeneralCapacityFull { .. }
            | Self::AlreadyWaitlisted { .. }
            | Self::EventNotFull
            | Self::RegistrationNotWaitlisted { .. }
            | Self::WaitlistFifoViolation { .. }
            | Self::WaitlistBatchFifoViolation { .. }
            | Self::RegistrationWindowClosedForFallback
            | Self::EventNotOpenForRegistration { .. }
            | Self::CancellationWindowClosed
            | Self::InvalidStateTransition { .. }
            | Self::ParticipationConflict { .. }
            | Self::ProfileIncomplete { .. }
            | Self::ConfirmationRequired { .. }
            | Self::EventNotOpenForSpeakerApplications { .. }
            | Self::SubmissionNotPending { .. }
            | Self::WithdrawalWindowClosed
            | Self::SpeakerLimitBelowApproved { .. }
            | Self::SpeakerQuotaExceeded
            | Self::AttendeeAlreadyCheckedIn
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
            | Self::OutboxAlreadyInFlight => StatusCode::CONFLICT,
            Self::RateLimited { .. } | Self::TooManyRequests { .. } => {
                StatusCode::TOO_MANY_REQUESTS
            }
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
            Self::AccountDeactivated => "account_deactivated",
            Self::TestRecipientRestricted => "test_recipient_restricted",
            Self::Forbidden => "forbidden",
            Self::CannotReviewOwnSubmission => "cannot_review_own_submission",
            Self::FeedbackIneligible => "feedback_ineligible",
            Self::CannotRateOwnSession => "cannot_rate_own_session",
            Self::AttendanceRequiredForFeedback => "attendance_required_for_feedback",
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
            Self::CapacityBelowRegistrations | Self::CapacityBelowRegistrationsDetail { .. } => {
                "capacity_below_registrations"
            }
            Self::AlreadyRegistered { .. } => "already_registered",
            Self::AlreadyApplied { .. } => "already_applied",
            Self::RegistrationNotPending { .. } => "registration_not_pending",
            Self::RegistrationNotActive { .. } => "registration_not_active",
            Self::ApplicationLimitReached { .. } => "application_limit_reached",
            Self::EventFull { .. } | Self::GeneralCapacityFull { .. } => "event_full",
            Self::AlreadyWaitlisted { .. } => "already_waitlisted",
            Self::EventNotFull => "event_not_full",
            Self::RegistrationNotWaitlisted { .. } => "registration_not_waitlisted",
            Self::WaitlistFifoViolation { .. } | Self::WaitlistBatchFifoViolation { .. } => {
                "waitlist_fifo_violation"
            }
            Self::RegistrationWindowClosedForFallback => "registration_window_closed_for_fallback",
            Self::EventNotOpenForRegistration { .. } => "event_not_open_for_registration",
            Self::CancellationWindowClosed => "cancellation_window_closed",
            Self::InvalidStateTransition { .. } => "invalid_state_transition",
            Self::ParticipationConflict { .. } => "participation_conflict",
            Self::ProfileIncomplete { .. } => "profile_incomplete",
            Self::ConfirmationRequired { .. } => "confirmation_required",
            Self::EventNotOpenForSpeakerApplications { .. } => {
                "event_not_open_for_speaker_applications"
            }
            Self::SubmissionNotPending { .. } => "submission_not_pending",
            Self::WithdrawalWindowClosed => "withdrawal_window_closed",
            Self::SpeakerLimitBelowApproved { .. } => "speaker_limit_below_approved",
            Self::SpeakerQuotaExceeded => "speaker_limit_reached",
            Self::AttendeeAlreadyCheckedIn => "attendee_already_checked_in",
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
            Self::RateLimited { .. } => "rate_limited",
            Self::TooManyRequests { .. } => "too_many_requests",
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
            Self::InvalidRequest(_) => "YÃªu cáº§u khÃ´ng há»£p lá»‡.",
            Self::ValidationFailed(_) => "Dá»¯ liá»‡u khÃ´ng há»£p lá»‡.",
            Self::InvalidToken => "MÃ£ xÃ¡c thá»±c khÃ´ng há»£p lá»‡ hoáº·c Ä‘Ã£ háº¿t háº¡n.",
            Self::Unauthorized => "You do not have permission to access this resource",
            Self::InvalidCredentials => "Email hoáº·c máºt kháº©u khÃ´ng Ä‘Ãºng.",
            Self::EmailNotVerified => "Email chÆ°a Ä‘Æ°á»£c xÃ¡c minh.",
            Self::AccountSuspended => "TÃ i khoáº£n Ä‘Ã£ bá»‹ khÃ³a.",
            Self::AccountDeactivated => "TÃ i khoáº£n Ä‘Ã£ Ä‘Æ°á»£c Ä‘Ã³ng.",
            Self::TestRecipientRestricted => {
                "MÃ´i trÆ°á»ng hiá»‡n táº¡i chá»‰ cho phÃ©p gá»i email thá» nghiá»‡m Ä‘áº¿n Ä‘á»‹a chá»‰ cá»§a Quáº£n trá»‹ viÃªn Ä‘ang hoáº¡t Ä‘á»™ng."
            }
            Self::Forbidden => "Báº¡n khÃ´ng cÃ³ quyá»n thá»±c hiá»‡n thao tÃ¡c nÃ y.",
            Self::CannotReviewOwnSubmission => {
                "Báº¡n khÃ´ng thá»ƒ tá»± duyá»‡t Ä‘á» xuáº¥t diá»…n giáº£ cá»§a chÃnh mÃ¬nh."
            }
            Self::FeedbackIneligible => {
                "Chá»‰ ngÆ°á»i tham dá»± Ä‘Ã£ Ä‘Æ°á»£c xÃ¡c nháºn má»›i cÃ³ thá»ƒ gá»i Ä‘Ã¡nh giÃ¡."
            }
            Self::CannotRateOwnSession => {
                "Báº¡n khÃ´ng thá»ƒ tá»± Ä‘Ã¡nh giÃ¡ phiÃªn trÃ¬nh bÃ y cá»§a chÃnh mÃ¬nh."
            }
            Self::AttendanceRequiredForFeedback => {
                "Báº¡n cáº§n Ä‘Æ°á»£c ghi nháºn Ä‘iá»ƒm danh táº¡i sá»± kiá»‡n Ä‘á»ƒ gá»i Ä‘Ã¡nh giÃ¡."
            }
            Self::NotFound => "Resource was not found",
            Self::AvatarUnavailable => "áº¢nh Ä‘áº¡i diá»‡n hiá»‡n khÃ´ng kháº£ dá»¥ng.",
            Self::TicketNotFound => "KhÃ´ng tÃ¬m tháº¥y vÃ© trong sá»± kiá»‡n Ä‘Ã£ chá»n.",
            Self::AvatarVersionConflict => {
                "PhiÃªn báº£n áº£nh Ä‘áº¡i diá»‡n Ä‘Ã£ thay Ä‘á»•i. Vui lÃ²ng táº£i láº¡i trang vÃ  thá» láº¡i."
            }
            Self::PayloadTooLarge => "Tá»‡p hoáº·c dá»¯ liá»‡u táº£i lÃªn vÆ°á»£t quÃ¡ giá»›i háº¡n cho phÃ©p.",
            Self::UnsupportedMediaType => "Äá»‹nh dáº¡ng tá»‡p khÃ´ng Ä‘Æ°á»£c há»— trá»£.",
            Self::PreconditionRequired => "Thiáº¿u tiÃªu Ä‘á» Ä‘iá»u kiá»‡n tiÃªn quyáº¿t (If-Match).",
            Self::AlreadySpeaker => "Báº¡n Ä‘Ã£ lÃ  diá»…n giáº£.",
            Self::ApplicationAlreadyPending => "Báº¡n Ä‘Ã£ cÃ³ má»™t Ä‘Æ¡n Ä‘Äƒng kÃ½ Ä‘ang chá» duyá»‡t.",
            Self::ApplicationNotPending => "ÄÆ¡n Ä‘Äƒng kÃ½ khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i chá» duyá»‡t.",
            Self::ApplicantNotActive => "NgÆ°á»i Ä‘Äƒng kÃ½ khÃ´ng cÃ²n Ä‘á»§ Ä‘iá»u kiá»‡n Ä‘á»ƒ Ä‘Æ°á»£c duyá»‡t.",
            Self::CapacityBelowRegistrations | Self::CapacityBelowRegistrationsDetail { .. } => {
                "Sá»©c chá»©a khÃ´ng Ä‘Æ°á»£c nhá» hÆ¡n sá»‘ lÆ°á»£t Ä‘Äƒng kÃ½ hiá»‡n cÃ³."
            }
            Self::AlreadyRegistered { .. } => "Báº¡n Ä‘Ã£ Ä‘Äƒng kÃ½ sá»± kiá»‡n nÃ y.",
            Self::AlreadyApplied { .. } => {
                "Báº¡n Ä‘Ã£ cÃ³ Ä‘Æ¡n Ä‘Äƒng kÃ½ tham dá»± Ä‘ang chá» duyá»‡t cho sá»± kiá»‡n nÃ y."
            }
            Self::RegistrationNotPending { .. } => "ÄÆ¡n Ä‘Äƒng kÃ½ khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i chá» duyá»‡t.",
            Self::RegistrationNotActive { .. } => {
                "ÄÆ¡n Ä‘Äƒng kÃ½ khÃ´ng á»Ÿ tráº¡ng thÃ¡i cÃ³ thá»ƒ há»§y hoáº·c rÃºt."
            }
            Self::ApplicationLimitReached { .. } => {
                "Báº¡n Ä‘Ã£ Ä‘áº¡t giá»›i háº¡n sá»‘ Ä‘Æ¡n Ä‘Äƒng kÃ½ cho sá»± kiá»‡n nÃ y."
            }
            Self::EventFull { .. } | Self::GeneralCapacityFull { .. } => "Sá»± kiá»‡n Ä‘Ã£ háº¿t chá»—.",
            Self::AlreadyWaitlisted { .. } => "Báº¡n Ä‘Ã£ náº±m trong danh sÃ¡ch chá» cá»§a sá»± kiá»‡n nÃ y.",
            Self::EventNotFull => {
                "Sá»± kiá»‡n váº«n cÃ²n chá»—, vui lÃ²ng ná»™p Ä‘Æ¡n Ä‘Äƒng kÃ½ tham dá»± thÃ´ng thÆ°á»ng."
            }
            Self::RegistrationNotWaitlisted { .. } => "ÄÆ¡n khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i danh sÃ¡ch chá».",
            Self::WaitlistFifoViolation { .. } | Self::WaitlistBatchFifoViolation { .. } => {
                "CÃ²n ngÆ°á»i Ä‘á»©ng trÆ°á»›c trong danh sÃ¡ch chá» theo thá»© tá»± FIFO."
            }
            Self::RegistrationWindowClosedForFallback => {
                "ÄÃ£ háº¿t háº¡n Ä‘Äƒng kÃ½ nÃªn khÃ´ng thá»ƒ báºt tÃ¹y chá»n Ä‘Äƒng kÃ½ tham dá»± dá»± phÃ²ng."
            }
            Self::EventNotOpenForRegistration { .. } => "Sá»± kiá»‡n hiá»‡n khÃ´ng nháºn Ä‘Äƒng kÃ½.",
            Self::CancellationWindowClosed => "ÄÃ£ quÃ¡ thá»i háº¡n há»§y Ä‘Äƒng kÃ½.",
            Self::InvalidStateTransition { .. } => {
                "Tráº¡ng thÃ¡i hiá»‡n táº¡i khÃ´ng cho phÃ©p thao tÃ¡c nÃ y."
            }
            Self::ParticipationConflict { .. } => {
                "An active application of this type already exists for this event."
            }
            Self::ProfileIncomplete { .. } => {
                "Vui lÃ²ng hoÃ n thiá»‡n há»“ sÆ¡ cÃ¡ nhÃ¢n trÆ°á»›c khi Ä‘Äƒng kÃ½."
            }
            Self::ConfirmationRequired { .. } => {
                "Thao tÃ¡c nÃ y vÆ°á»£t giá»›i háº¡n má»¥c tiÃªu; cáº§n xÃ¡c nháºn Ä‘á»ƒ tiáº¿p tá»¥c."
            }
            Self::EventNotOpenForSpeakerApplications { .. } => {
                "Sá»± kiá»‡n hiá»‡n khÃ´ng nháºn Ä‘Äƒng kÃ½ diá»…n giáº£."
            }
            Self::SubmissionNotPending { .. } => {
                "Äá» xuáº¥t diá»…n giáº£ khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i chá» duyá»‡t."
            }
            Self::WithdrawalWindowClosed => "ÄÃ£ quÃ¡ thá»i háº¡n rÃºt Ä‘á» xuáº¥t diá»…n giáº£.",
            Self::SpeakerLimitBelowApproved { .. } => {
                "Giá»›i háº¡n sá»‘ diá»…n giáº£ khÃ´ng Ä‘Æ°á»£c nhá» hÆ¡n sá»‘ diá»…n giáº£ Ä‘Ã£ duyá»‡t."
            }
            Self::SpeakerQuotaExceeded => "Sá»± kiá»‡n Ä‘Ã£ Ä‘á»§ sá»‘ diá»…n giáº£ Ä‘Æ°á»£c duyá»‡t.",
            Self::AttendeeAlreadyCheckedIn => "NgÆ°á»i tham dá»± Ä‘Ã£ Ä‘iá»ƒm danh nÃªn khÃ´ng thá»ƒ chuyá»ƒn thÃ nh diá»…n giáº£.",
            Self::MaterialsWindowClosed => "ÄÃ£ quÃ¡ thá»i háº¡n cáºp nháºt tÃ i liá»‡u trÃ¬nh bÃ y.",
            Self::UploadLimitReached { .. } => {
                "Báº¡n Ä‘Ã£ táº¡o quÃ¡ nhiá»u yÃªu cáº§u táº£i tá»‡p lÃªn. Vui lÃ²ng thá» láº¡i sau."
            }
            Self::UploadExpired => "PhiÃªn táº£i tá»‡p lÃªn Ä‘Ã£ háº¿t háº¡n.",
            Self::UploadNotPending => "Tá»‡p khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i chá».",
            Self::LastAdminProtected => "KhÃ´ng thá»ƒ háº¡ vai trÃ² cá»§a Admin hoáº¡t Ä‘á»™ng cuá»‘i cÃ¹ng.",
            Self::CannotDeactivateLastAdmin => {
                "KhÃ´ng thá»ƒ Ä‘Ã³ng tÃ i khoáº£n cá»§a Admin hoáº¡t Ä‘á»™ng cuá»‘i cÃ¹ng."
            }
            Self::EmailAlreadyExists => "Email nÃ y Ä‘Ã£ Ä‘Æ°á»£c Ä‘Äƒng kÃ½.",
            Self::AvatarUploadInProgress { .. } => {
                "Äang cÃ³ má»™t láº§n táº£i áº£nh Ä‘áº¡i diá»‡n khÃ¡c chÆ°a hoÃ n táº¥t."
            }
            Self::AvatarUploadExpired { .. } => "PhiÃªn táº£i áº£nh Ä‘áº¡i diá»‡n Ä‘Ã£ háº¿t háº¡n.",
            Self::AvatarUploadRetired => {
                "PhiÃªn táº£i áº£nh Ä‘áº¡i diá»‡n nÃ y Ä‘Ã£ káº¿t thÃºc vÃ  khÃ´ng thá»ƒ tiáº¿p tá»¥c."
            }
            Self::AvatarAlreadyCommitted => "áº¢nh Ä‘áº¡i diá»‡n cá»§a láº§n táº£i nÃ y Ä‘Ã£ Ä‘Æ°á»£c lÆ°u thÃ nh cÃ´ng.",
            Self::TicketNotIssued => "ChÆ°a cÃ³ vÃ© cho lÆ°á»£t tham gia nÃ y.",
            Self::ParticipationIneligible => "LÆ°á»£t tham gia khÃ´ng Ä‘á»§ Ä‘iá»u kiá»‡n check-in.",
            Self::ParticipantSuspended => "TÃ i khoáº£n cá»§a ngÆ°á»i tham dá»± Ä‘Ã£ bá»‹ khÃ³a.",
            Self::CheckInUnavailable { .. } => "Sá»± kiá»‡n hiá»‡n khÃ´ng trong thá»i gian check-in.",
            Self::SubmissionNotApproved => "Äá» xuáº¥t diá»…n giáº£ chÆ°a Ä‘Æ°á»£c duyá»‡t.",
            Self::SubmissionNotEligibleForSharing => {
                "Äá» xuáº¥t diá»…n giáº£ khÃ´ng á»Ÿ tráº¡ng thÃ¡i cÃ³ thá»ƒ cáºp nháºt chia sáº» tÃ i liá»‡u."
            }
            Self::SessionScheduleOutOfBounds { .. } => {
                "Khung giá» sá»± kiá»‡n má»›i náº±m ngoÃ i lá»‹ch trÃ¬nh cá»§a phiÃªn Ä‘Ã£ duyá»‡t."
            }
            Self::SlideFileRequired => {
                "Cáº§n cÃ³ tá»‡p tÃ i liá»‡u trÃ¬nh bÃ y Ä‘ang hoáº¡t Ä‘á»™ng trÆ°á»›c khi duyá»‡t chia sáº»."
            }
            Self::SlidesNotAvailable { .. } => {
                "TÃ i liá»‡u trÃ¬nh bÃ y hiá»‡n chÆ°a kháº£ dá»¥ng Ä‘á»ƒ táº£i xuá»‘ng."
            }
            Self::FeedbackUnavailable { .. } => "Cá»•ng Ä‘Ã¡nh giÃ¡ hiá»‡n chÆ°a kháº£ dá»¥ng cho sá»± kiá»‡n nÃ y.",
            Self::FeedbackWindowClosed => {
                "ÄÃ£ háº¿t thá»i háº¡n gá»i hoáº·c chá»‰nh sá»a Ä‘Ã¡nh giÃ¡ cho sá»± kiá»‡n nÃ y."
            }
            Self::ApprovalPriorityViolation { .. } => {
                "KhÃ´ng thá»ƒ duyá»‡t vÆ°á»£t thá»© tá»± Æ°u tiÃªn khi cÃ²n á»©ng viÃªn há»£p lá»‡ ná»™p sá»›m hÆ¡n Ä‘ang chá» xÃ©t duyá»‡t."
            }
            Self::OverCapacityConfirmationRequired { .. } => {
                "Sá»‘ lÆ°á»£ng Ä‘Æ°a lÃªn xÃ©t duyá»‡t vÆ°á»£t quÃ¡ sá»‘ chá»— xem xÃ©t thÆ°á»ng Ä‘ang trá»‘ng; cáº§n xÃ¡c nháºn tÆ°á»ng minh."
            }
            Self::PendingBacklogLimitReached { .. } => {
                "Sá»‘ lÆ°á»£ng Ä‘Æ¡n chá» xÃ©t duyá»‡t Ä‘Ã£ cháº¡m tráº§n cho phÃ©p cá»§a sá»± kiá»‡n."
            }
            Self::CapacityExceedsVenueLimit { .. } => {
                "Tá»•ng sá»©c chá»©a vÆ°á»£t quÃ¡ giá»›i háº¡n sá»©c chá»©a váºt lÃ½ cá»§a Ä‘á»‹a Ä‘iá»ƒm."
            }
            Self::ExtraSlotAlreadyAllocated { .. } => {
                "á»¨ng viÃªn nÃ y Ä‘Ã£ Ä‘Æ°á»£c cáº¥p suáº¥t bá»• sung Ä‘ang hoáº¡t Ä‘á»™ng cho sá»± kiá»‡n."
            }
            Self::ExtraSlotIneligibleStatus { .. } => {
                "Chá»‰ cÃ³ thá»ƒ cáº¥p suáº¥t bá»• sung cho á»©ng viÃªn Ä‘ang á»Ÿ danh sÃ¡ch chá» hoáº·c Ä‘ang chá» xÃ©t duyá»‡t."
            }
            Self::ExtraSlotNotRevocable { .. } => {
                "Suáº¥t bá»• sung khÃ´ng cÃ²n á»Ÿ tráº¡ng thÃ¡i cho phÃ©p thu há»“i."
            }
            Self::FileIntegrityMismatch => {
                "Tá»‡p tÃ i liá»‡u trÃªn kho lÆ°u trá»¯ khÃ´ng cÃ²n khá»›p chá»¯ kÃ½ toÃ n váº¹n ban Ä‘áº§u. Vui lÃ²ng liÃªn há»‡ Ban tá»• chá»©c hoáº·c táº£i láº¡i tá»‡p má»›i."
            }
            Self::UserNotActive => "TÃ i khoáº£n ngÆ°á»i nháºn hiá»‡n khÃ´ng á»Ÿ tráº¡ng thÃ¡i hoáº¡t Ä‘á»™ng.",
            Self::AlreadyVerified => "TÃ i khoáº£n nÃ y Ä‘Ã£ xÃ¡c nháºn email trÆ°á»›c Ä‘Ã³.",
            Self::UserEmailNotVerified => {
                "NgÆ°á»i nháºn chÆ°a xÃ¡c nháºn Ä‘á»‹a chá»‰ email nÃªn chÆ°a Ä‘á»§ Ä‘iá»u kiá»‡n nháºn loáº¡i email nÃ y."
            }
            Self::EmailOwnershipAlreadyProven => {
                "NgÆ°á»i dÃ¹ng nÃ y Ä‘Ã£ xÃ¡c minh quyá»n sá»Ÿ há»¯u há»™p thÆ° trÆ°á»›c Ä‘Ã³."
            }
            Self::EmailOwnershipUnproven => {
                "ChÃnh sÃ¡ch hiá»‡n hÃ nh yÃªu cáº§u ngÆ°á»i nháºn pháº£i xÃ¡c minh quyá»n sá»Ÿ há»¯u há»™p thÆ° trÆ°á»›c khi gá»i loáº¡i email nÃ y."
            }
            Self::RecipientOptedOut => {
                "NgÆ°á»i nháºn Ä‘Ã£ tá»« chá»‘i nháºn thÃ´ng bÃ¡o sá»± kiá»‡n má»›i qua email."
            }
            Self::EventStatusMismatch => {
                "Tráº¡ng thÃ¡i hiá»‡n táº¡i cá»§a sá»± kiá»‡n khÃ´ng phÃ¹ há»£p vá»›i loáº¡i email Ä‘Ã£ chá»n."
            }
            Self::EventAlreadyStarted => {
                "Sá»± kiá»‡n Ä‘Ã£ báº¯t Ä‘áº§u nÃªn khÃ´ng thá»ƒ gá»i loáº¡i thÃ´ng bÃ¡o nÃ y."
            }
            Self::ParticipationNotFound => {
                "NgÆ°á»i dÃ¹ng chÆ°a cÃ³ báº£n ghi tham gia phÃ¹ há»£p cho sá»± kiá»‡n nÃ y."
            }
            Self::ParticipationStatusMismatch => {
                "Tráº¡ng thÃ¡i Ä‘Äƒng kÃ½ hoáº·c Ä‘á» xuáº¥t cá»§a ngÆ°á»i nháºn khÃ´ng khá»›p vá»›i loáº¡i email Ä‘Ã£ chá»n."
            }
            Self::FallbackNotUnavailable => {
                "Báº£n ghi dá»± phÃ²ng cá»§a diá»…n giáº£ khÃ´ng á»Ÿ tráº¡ng thÃ¡i khÃ´ng kháº£ dá»¥ng."
            }
            Self::EmailAlreadyInFlight => {
                "Email nÃ y Ä‘ang náº±m trong hÃ ng Ä‘á»£i hoáº·c Ä‘ang Ä‘Æ°á»£c gá»i."
            }
            Self::OutboxAlreadyInFlight => {
                "Äá»£t gá»i thÃ´ng bÃ¡o sá»± kiá»‡n nÃ y Ä‘ang náº±m trong hÃ ng Ä‘á»£i xá» lÃ½."
            }
            Self::RateLimited { .. } => "Báº¡n thao tÃ¡c quÃ¡ nhanh. Vui lÃ²ng thá» láº¡i sau.",
            Self::TooManyRequests { .. } => {
                "Báº¡n thao tÃ¡c quÃ¡ nhanh. Vui lÃ²ng chá» má»™t lÃ¡t rá»“i thá» láº¡i."
            }
            Self::ServiceUnavailableUploadRetired { .. } => {
                "KhÃ´ng lÆ°u Ä‘Æ°á»£c áº£nh. áº¢nh cÅ© váº«n giá»¯ nguyÃªn, báº¡n cÃ³ thá»ƒ thá» láº¡i ngay."
            }
            Self::StoragePermissionDenied(_) | Self::ServiceUnavailable(_) => {
                "Dá»‹ch vá»¥ táº¡m thá»i khÃ´ng kháº£ dá»¥ng, vui lÃ²ng thá» láº¡i."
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
                    AppError::ProfileIncomplete { missing_fields } => {
                        Some(json!({ "missing_fields": missing_fields }))
                    }
                    AppError::ConfirmationRequired { warnings } => {
                        Some(json!({ "warnings": warnings }))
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
    // Curated registration: one active attendee row and one active speaker row per (event, user).
    // A race-induced violation is a stable 409.
    ("23505", "uq_ep_active_attendee_per_event_user", || {
        AppError::AlreadyApplied {
            registration_id: None,
        }
    }),
    ("23505", "uq_ep_active_speaker_per_event_user", || {
        AppError::ParticipationConflict {
            participation_type: Some("speaker"),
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
            "LÃ½ do tham dá»± pháº£i tá»« 10 Ä‘áº¿n 1000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_attendee_applications_note", || {
        AppError::validation(
            "review_note",
            "length",
            "Ghi chÃº Ä‘Ã¡nh giÃ¡ pháº£i tá»« 1 Ä‘áº¿n 1000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_account_verification_audits_reason", || {
        AppError::validation(
            "reason",
            "length",
            "LÃ½ do xÃ¡c minh pháº£i tá»« 1 Ä‘áº¿n 1000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_speaker_submissions_session_bounds", || {
        AppError::validation(
            "session_starts_at",
            "invalid_session_bounds",
            "Khung giá» phiÃªn trÃ¬nh bÃ y khÃ´ng há»£p lá»‡.",
        )
    }),
    ("23514", "ck_speaker_submissions_session_room_len", || {
        AppError::validation(
            "session_room",
            "length",
            "TÃªn phÃ²ng/khung chÆ°Æ¡ng trÃ¬nh pháº£i tá»« 1 Ä‘áº¿n 120 kÃ½ tá»±.",
        )
    }),
    (
        "23514",
        "ck_speaker_submissions_display_order_range",
        || {
            AppError::validation(
                "display_order",
                "out_of_range",
                "Thá»© tá»± hiá»ƒn thá»‹ pháº£i tá»« 0 Ä‘áº¿n 10000.",
            )
        },
    ),
    ("23514", "ck_event_feedbacks_rating", || {
        AppError::validation(
            "overall_rating",
            "out_of_range",
            "Má»©c Ä‘Ã¡nh giÃ¡ pháº£i tá»« 1 Ä‘áº¿n 5 sao.",
        )
    }),
    ("23514", "ck_event_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "Nháºn xÃ©t sá»± kiá»‡n pháº£i tá»« 1 Ä‘áº¿n 2000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_rating", || {
        AppError::validation(
            "rating",
            "out_of_range",
            "Má»©c Ä‘Ã¡nh giÃ¡ pháº£i tá»« 1 Ä‘áº¿n 5 sao.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "Nháºn xÃ©t phiÃªn trÃ¬nh bÃ y pháº£i tá»« 1 Ä‘áº¿n 1000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_events_venue_capacity_limit", || {
        AppError::validation(
            "venue_capacity_limit",
            "below_capacity",
            "Giá»›i háº¡n sá»©c chá»©a phÃ²ng khÃ´ng Ä‘Æ°á»£c nhá» hÆ¡n sá»‘ lÆ°á»£ng má»¥c tiÃªu.",
        )
    }),
    ("23514", "ck_events_venue_capacity_limit_range", || {
        AppError::validation(
            "venue_capacity_limit",
            "range",
            "Giá»›i háº¡n sá»©c chá»©a phÃ²ng pháº£i tá»« 1 Ä‘áº¿n 100000.",
        )
    }),
    ("23514", "ck_events_registration_window", || {
        AppError::validation(
            "registration_opens_at",
            "not_before_registration_closes_at",
            "Thá»i Ä‘iá»ƒm má»Ÿ Ä‘Äƒng kÃ½ pháº£i trÆ°á»›c thá»i Ä‘iá»ƒm Ä‘Ã³ng Ä‘Äƒng kÃ½.",
        )
    }),
    ("23514", "ck_events_speaker_deadline_order", || {
        AppError::validation(
            "speaker_application_closes_at",
            "after_registration_closes_at",
            "Háº¡n nháºn Ä‘á» xuáº¥t diá»…n giáº£ khÃ´ng Ä‘Æ°á»£c sau háº¡n Ä‘Ã³ng Ä‘Äƒng kÃ½ tham dá»±.",
        )
    }),
    ("23514", "ck_events_selection_criteria_note", || {
        AppError::validation(
            "selection_criteria_note",
            "length",
            "Ghi chÃº tiÃªu chÃ chá»n pháº£i tá»‘i Ä‘a 2000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_events_general_registered_nonneg", || {
        AppError::Internal("events.general_registered_count became negative".into())
    }),
    ("23514", "ck_events_registered_count_nonneg", || {
        AppError::Internal("events.registered_count became negative".into())
    }),
    ("23514", "ck_events_approved_speaker_count_nonneg", || {
        AppError::Internal("events.approved_speaker_count became negative".into())
    }),
    ("23514", "ck_events_finalized_pair", || {
        AppError::Internal("events.finalized_at/finalized_by pairing violated".into())
    }),
    ("23514", "ck_speaker_submissions_private_notes", || {
        AppError::validation(
            "private_notes",
            "length",
            "Ghi chÃº riÃªng pháº£i tá»‘i Ä‘a 4000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_event_participations_cancel_reason", || {
        AppError::validation(
            "reason",
            "length",
            "LÃ½ do há»§y pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    (
        "23514",
        "ck_event_participations_cancelled_from_status",
        || {
            AppError::Internal(
                "event_participations.cancelled_from_status invariant violated".into(),
            )
        },
    ),
    ("23514", "ck_event_participations_cancelled_by", || {
        AppError::Internal("event_participations.cancelled_by invariant violated".into())
    }),
    ("23514", "ck_event_participations_cancel_log_status", || {
        AppError::Internal("event_participations cancel log set on a non-cancelled row".into())
    }),
    ("23514", "ck_attendee_applications_source_type", || {
        AppError::Internal("attendee_applications.source_type invariant violated".into())
    }),
    ("23514", "ck_attendee_applications_source_pair", || {
        AppError::Internal("attendee_applications source_type/source submission mismatch".into())
    }),
    ("23514", "ck_outbox_events_type", || {
        AppError::Internal("outbox_events.event_type is not in the allowlist".into())
    }),
    ("23514", "ck_outbox_events_fanout_bound", || {
        AppError::Internal("outbox_events fan-out type without fanout_upper_bound".into())
    }),
    ("23514", "ck_email_notifications_type", || {
        AppError::Internal("email_notifications.notification_type is not in the allowlist".into())
    }),
    ("23514", "ck_admin_audit_logs_action", || {
        AppError::Internal("admin_audit_logs.action is not in the allowlist".into())
    }),
    ("23514", "ck_admin_audit_logs_action_target_pair", || {
        AppError::Internal("admin_audit_logs action/target_type pairing violated".into())
    }),
    ("23514", "ck_users_occupation_status", || {
        AppError::validation(
            "occupation_status",
            "invalid",
            "TÃ¬nh tráº¡ng nghá» nghiá»‡p pháº£i lÃ  sinh viÃªn hoáº·c Ä‘i lÃ m.",
        )
    }),
    ("23514", "ck_users_cloud_experience_band", || {
        AppError::validation(
            "cloud_experience_band",
            "invalid",
            "Sá»‘ nÄƒm kinh nghiá»‡m cloud khÃ´ng há»£p lá»‡.",
        )
    }),
    ("23514", "ck_users_linkedin_url", || {
        AppError::validation(
            "linkedin_url",
            "invalid_url",
            "LiÃªn káº¿t LinkedIn pháº£i lÃ  Ä‘á»‹a chá»‰ https há»£p lá»‡.",
        )
    }),
    ("23514", "ck_users_facebook_url", || {
        AppError::validation(
            "facebook_url",
            "invalid_url",
            "LiÃªn káº¿t Facebook pháº£i lÃ  Ä‘á»‹a chá»‰ https há»£p lá»‡.",
        )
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
            "LÃ½ do vÆ°á»£t thá»© tá»± pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_speaker_submission_fallbacks_reason", || {
        AppError::validation(
            "attendee_fallback_reason",
            "length",
            "LÃ½ do tham dá»± dá»± phÃ²ng pháº£i tá»« 10 Ä‘áº¿n 1000 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_extra_slot_grant_reason", || {
        AppError::validation(
            "grant_reason",
            "length",
            "LÃ½ do cáº¥p suáº¥t bá»• sung pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_extra_slot_fifo_override", || {
        AppError::validation(
            "fifo_override_reason",
            "length",
            "LÃ½ do vÆ°á»£t thá»© tá»± danh sÃ¡ch chá» pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_extra_slot_revoke_metadata", || {
        AppError::validation(
            "reason",
            "length",
            "LÃ½ do thu há»“i suáº¥t bá»• sung pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_event_capacity_audits_reason", || {
        AppError::validation(
            "reason",
            "length",
            "LÃ½ do Ä‘iá»u chá»‰nh sá»©c chá»©a pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_approval_priority_audits_reason", || {
        AppError::validation(
            "override_reason",
            "length",
            "LÃ½ do vÆ°á»£t thá»© tá»± Æ°u tiÃªn duyá»‡t pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
        )
    }),
    ("23514", "ck_aa_approval_override_consistency", || {
        AppError::validation(
            "override_reason",
            "length",
            "LÃ½ do vÆ°á»£t thá»© tá»± Æ°u tiÃªn duyá»‡t pháº£i tá»« 1 Ä‘áº¿n 500 kÃ½ tá»±.",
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
                AppError::ProfileIncomplete {
                    missing_fields: vec!["linkedin_url"],
                },
                StatusCode::CONFLICT,
                "profile_incomplete",
            ),
            (
                AppError::ConfirmationRequired {
                    warnings: vec!["over_target"],
                },
                StatusCode::CONFLICT,
                "confirmation_required",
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
            Some("KhÃ´ng thá»ƒ háº¡ vai trÃ² cá»§a Admin hoáº¡t Ä‘á»™ng cuá»‘i cÃ¹ng.")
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
                | "ck_events_approved_speaker_count_nonneg"
                | "ck_events_general_registered_nonneg"
                | "ck_events_registered_count_nonneg"
                | "ck_events_finalized_pair"
                | "ck_event_participations_cancelled_from_status"
                | "ck_event_participations_cancelled_by"
                | "ck_event_participations_cancel_log_status"
                | "ck_attendee_applications_source_type"
                | "ck_attendee_applications_source_pair"
                | "ck_outbox_events_type"
                | "ck_outbox_events_fanout_bound"
                | "ck_email_notifications_type"
                | "ck_admin_audit_logs_action"
                | "ck_admin_audit_logs_action_target_pair"
                | "ck_extra_slot_status"
                | "ck_extra_slot_lifecycle_timestamps"
                | "ck_extra_slot_self_grant_forbidden" => StatusCode::INTERNAL_SERVER_ERROR,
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
                | "ck_events_venue_capacity_limit"
                | "ck_events_venue_capacity_limit_range"
                | "ck_events_registration_window"
                | "ck_events_speaker_deadline_order"
                | "ck_events_selection_criteria_note"
                | "ck_speaker_submissions_private_notes"
                | "ck_event_participations_cancel_reason"
                | "ck_users_occupation_status"
                | "ck_users_cloud_experience_band"
                | "ck_users_linkedin_url"
                | "ck_users_facebook_url"
                | "ck_aa_approval_override_consistency" => StatusCode::BAD_REQUEST,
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
        // Dead entries: their constraints no longer exist, so they must not be mapped.
        for (state, name) in [
            ("23505", "uq_event_registrations_event_user"),
            ("23514", "ck_events_registered_count_range"),
            ("23505", "uq_event_participations_active"),
            ("23514", "ck_events_general_registered_range"),
            ("23514", "ck_events_approved_speaker_count_range"),
        ] {
            assert!(find(state, name).is_none(), "{name} is dead");
        }
        // Curated registration (Phase 1): one active row per type.
        assert!(matches!(
            find("23505", "uq_ep_active_attendee_per_event_user"),
            Some(AppError::AlreadyApplied {
                registration_id: None
            })
        ));
        assert!(matches!(
            find("23505", "uq_ep_active_speaker_per_event_user"),
            Some(AppError::ParticipationConflict {
                participation_type: Some("speaker"),
                registration_id: None,
                submission_id: None
            })
        ));
        for name in [
            "ck_events_venue_capacity_limit",
            "ck_events_venue_capacity_limit_range",
            "ck_events_registration_window",
            "ck_events_speaker_deadline_order",
            "ck_events_selection_criteria_note",
            "ck_speaker_submissions_private_notes",
            "ck_event_participations_cancel_reason",
            "ck_users_occupation_status",
            "ck_users_cloud_experience_band",
            "ck_users_linkedin_url",
            "ck_users_facebook_url",
        ] {
            assert!(
                matches!(find("23514", name), Some(AppError::ValidationFailed(_))),
                "{name}"
            );
        }
        for name in [
            "ck_events_approved_speaker_count_nonneg",
            "ck_events_general_registered_nonneg",
            "ck_events_registered_count_nonneg",
            "ck_events_finalized_pair",
            "ck_event_participations_capacity_source",
            "ck_event_participations_cancelled_from_status",
            "ck_event_participations_cancelled_by",
            "ck_event_participations_cancel_log_status",
            "ck_attendee_applications_source_type",
            "ck_attendee_applications_source_pair",
            "ck_outbox_events_type",
            "ck_outbox_events_fanout_bound",
            "ck_email_notifications_type",
            "ck_admin_audit_logs_action",
            "ck_admin_audit_logs_action_target_pair",
        ] {
            assert!(
                matches!(find("23514", name), Some(AppError::Internal(_))),
                "{name}"
            );
        }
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
        assert!(find("23514", "uq_ep_active_attendee_per_event_user").is_none());
        assert!(find("23505", "ck_events_venue_capacity_limit").is_none());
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
    }
}
