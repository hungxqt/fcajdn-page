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
    /// 400 `invalid_webauthn_response` (`Finding 35`).
    InvalidWebAuthnResponse,
    /// 401 `unauthorized`.
    Unauthorized,
    /// 401 `invalid_credentials`.
    InvalidCredentials,
    /// 401 `invalid_mfa_code` (`API-112`, `API-114`, `API-115`).
    InvalidMfaCode,
    /// 401 `invalid_webhook_signature` (`API-122`).
    InvalidWebhookSignature,
    /// 401 `webauthn_challenge_invalid` (`Finding 35`).
    WebAuthnChallengeInvalid,
    /// 401 `invalid_kiosk_pin` (`P3-F02`).
    InvalidKioskPin,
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
    /// 403 `csrf_invalid`. Missing, expired, malformed, or scope-mismatched CSRF token.
    CsrfInvalid,
    /// 403 `csrf_origin_rejected`. Missing, opaque, or untrusted `Origin`/`Referer` header.
    CsrfOriginRejected,
    /// 403 `cannot_review_own_submission`.
    CannotReviewOwnSubmission,
    /// 403 `kiosk_session_locked` (`P3-F02`). Session is locked to a single event's check-in kiosk.
    KioskSessionLocked,
    /// 403 `kiosk_manual_lookup_disabled` (`P3-F02`). Manual attendee lookup is disabled for kiosk mode.
    KioskManualLookupDisabled,
    /// 403 `kiosk_badge_print_disabled` (`P3-F02`). Kiosk badge printing is disabled for this event.
    KioskBadgePrintDisabled,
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
    /// 403 `qa_disabled` (`Finding 32`).
    QaDisabled,
    /// 403 `qa_check_in_required` (`Finding 32`).
    QaCheckInRequired,
    /// 403 `directory_ineligible` (`P2-F02`).
    DirectoryIneligible,
    /// 403 `directory_disabled` (`P2-F02`).
    DirectoryDisabled,
    /// 403 `live_engagement_disabled`. The organizer turned live reactions and presence off.
    LiveEngagementDisabled,
    /// 404 `not_found`.
    NotFound,
    /// 404 `avatar_unavailable`. Active avatar row exists, but object is missing in storage.
    AvatarUnavailable,
    /// 404 `ticket_not_found`. Ticket absent or belongs to another selected event.
    TicketNotFound,
    /// 404 `user_not_found` (`Finding 23`, `API-119`).
    UserNotFound,
    /// 404 `event_series_not_found` (`Finding 34`).
    EventSeriesNotFound,
    /// 404 `topic_request_not_found` (`Finding 37`).
    TopicRequestNotFound,
    /// 404 `question_not_found` (`Finding 32`).
    QuestionNotFound,
    /// 404 `passkey_not_found` (`Finding 35`).
    PasskeyNotFound,
    /// 404 `session_not_found` (`Finding 35`).
    SessionNotFound,
    /// 404 `venue_map_not_found` (`Finding 43`).
    VenueMapNotFound,
    /// 404 `recap_not_found` (`Finding 46`).
    RecapNotFound,
    /// 404 `referral_code_not_found` (`P2-F05`).
    ReferralCodeNotFound,
    /// 409 `referral_code_already_exists` (`P2-F05`).
    ReferralCodeAlreadyExists,
    /// 400 `chatops_egress_blocked` (`P3-F03`). Carries a safe, static egress validation reason.
    ChatopsEgressBlocked(&'static str),
    /// 404 `chatops_endpoint_not_found` (`P3-F03`).
    ChatopsEndpointNotFound,
    /// 409 `chatops_endpoint_limit_reached` (`P3-F03`). Carries `errors.limit`.
    ChatopsEndpointLimitReached { limit: usize },
    /// 409 `chatops_endpoint_disabled` (`P3-F03`).
    ChatopsEndpointDisabled,
    /// 503 `chatops_encryption_not_configured` (`P3-F03`).
    ChatopsEncryptionNotConfigured,
    /// 404 `volunteer_role_not_found` (`P4-F04`).
    VolunteerRoleNotFound,
    /// 404 `volunteer_assignment_not_found` (`P4-F04`).
    VolunteerAssignmentNotFound,
    /// 409 `volunteer_role_closed` (`P4-F04`).
    VolunteerRoleClosed,
    /// 409 `volunteer_role_full` (`P4-F04`).
    VolunteerRoleFull,
    /// 409 `volunteer_already_applied` (`P4-F04`).
    VolunteerAlreadyApplied,
    /// 409 `capacity_below_approved_volunteers` (`P4-F04`).
    CapacityBelowApprovedVolunteers,
    /// 409 `volunteer_role_limit_reached` (`P4-F04`). Carries `errors.limit`.
    VolunteerRoleLimitReached { limit: usize },
    /// 403 `self_review_forbidden` (`P4-F04`).
    SelfReviewForbidden,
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
    /// 409 `export_count_changed` for the filtered attendee CSV.
    ExportCountChanged,
    /// 409 `capacity_below_registrations` (`API-32`).
    CapacityBelowRegistrationsDetail {
        requested_capacity: i32,
        registered_count: i32,
    },
    /// 409 `already_registered`. `registration_id` becomes `errors.registration_id` when known.
    AlreadyRegistered { registration_id: Option<Uuid> },
    /// 409 `already_applied`. `registration_id` becomes `errors.registration_id` when known.
    AlreadyApplied { registration_id: Option<Uuid> },
    /// 409 `registration_revoked`. `registration_id` becomes `errors.registration_id` when known.
    RegistrationRevoked { registration_id: Option<Uuid> },
    /// 409 `registration_not_pending`. `status` becomes `errors.status` when known.
    RegistrationNotPending { status: Option<String> },
    /// 409 `registration_not_active`. `status` becomes `errors.status` when known.
    RegistrationNotActive { status: Option<String> },
    /// 409 `application_limit_reached`. `limit` becomes `errors.limit`.
    ApplicationLimitReached { limit: u64 },
    /// 409 `event_not_open_for_registration`. `reason` becomes `errors.reason`
    /// (`cancelled`, `completed`, `registration_closed`, or `started`).
    EventNotOpenForRegistration { reason: &'static str },
    /// 409 `live_interaction_closed`. Live Q&A, polls, reactions and presence accept input from
    /// check-in opening until the event ends; `reason` becomes `errors.reason` (`not_started`,
    /// `ended`).
    LiveInteractionClosed { reason: &'static str },
    /// 409 `cancellation_window_closed`.
    CancellationWindowClosed,
    /// 409 `invalid_state_transition`. `from`/`to` become `errors`.
    InvalidStateTransition { from: String, to: String },
    /// 409 `invalid_state_transition` on `API-116` batch review.
    BatchInvalidStateTransition {
        to: &'static str,
        conflicts: Vec<BatchStateConflict>,
    },
    /// 409 `profile_incomplete`. `errors.missing_fields` lists all fields to add or fix.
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
    /// 409 `attendee_already_checked_in`.
    AttendeeAlreadyCheckedIn,
    /// 409 `materials_window_closed`.
    MaterialsWindowClosed,
    /// 409 `seat_already_released`.
    SeatAlreadyReleased,
    /// 409 `reconfirmation_window_closed`.
    ReconfirmationWindowClosed,
    /// 409 `reconfirmation_not_open`.
    ReconfirmationNotOpen,
    /// 409 `reconfirmation_policy_locked`.
    ReconfirmationPolicyLocked,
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
    /// 409 `check_in_window_closed` (`Finding 30`, `API-134`, `API-135`).
    CheckInWindowClosed,
    /// 409 `event_not_open_for_kiosk` (`P3-F02`). Draft or cancelled events cannot enter kiosk mode.
    EventNotOpenForKiosk,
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
    /// 409 `feedback_digest_unavailable`. `reason` becomes `errors.reason` (`event_cancelled`, `event_not_ended`, `submission_not_approved`).
    FeedbackDigestUnavailable { reason: &'static str },
    /// 409 `announcement_unavailable`. `reason` becomes `errors.reason` (`feature_disabled`, `event_cancelled`, `event_not_published`).
    AnnouncementUnavailable { reason: &'static str },
    /// 409 `capacity_exceeds_venue_limit` (`API-31`, `API-32`, `API-84`, `API-86`, v1.10 `FR-CAP-02`, `8.24.2`).
    CapacityExceedsVenueLimit {
        requested_capacity: Option<i32>,
        venue_capacity_limit: Option<i32>,
        global_max_venue_capacity: Option<i32>,
    },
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
    /// 409 `series_slug_already_exists` (`Finding 34`).
    SeriesSlugAlreadyExists,
    /// 409 `co_speaker_already_invited` (`Finding 31`).
    CoSpeakerAlreadyInvited,
    /// 409 `co_speaker_limit_reached` (`Finding 31`). Carries `errors.limit`.
    CoSpeakerLimitReached { limit: usize },
    /// 409 `co_speaker_conflict` (`Finding 31`).
    CoSpeakerConflict,
    /// 409 `passkey_limit_reached` (`Finding 35`). Carries `errors.limit`.
    PasskeyLimitReached { limit: usize },
    /// 409 `session_cannot_renew` (`Finding 35`).
    SessionCannotRenew,
    /// 409 `cannot_revoke_current_session` (`Finding 35`).
    CannotRevokeCurrentSession,
    /// 409 `question_limit_reached` (`Finding 32`). Carries `errors.limit`.
    QuestionLimitReached { limit: usize },
    /// 409 `topic_request_not_editable` (`Finding 37`).
    TopicRequestNotEditable,
    /// 409 `topic_has_linked_submissions` (`P4-F03`).
    TopicHasLinkedSubmissions,
    /// 409 `topic_merge_conflict` (`P4-F03`).
    TopicMergeConflict,
    /// 404 `oauth_provider_disabled`: Google OAuth is disabled via configuration feature flag.
    OAuthProviderDisabled,
    /// 400 `oauth_state_invalid`: Missing, expired, malformed, or already-used OAuth transaction.
    OAuthStateInvalid,
    /// 403 `oauth_binding_mismatch`: Browser-binding cookie missing/mismatched on OAuth callback.
    OAuthBrowserBindingMismatch,
    /// 401 `oauth_token_invalid`: OAuth token exchange or OIDC ID token verification failed.
    OAuthTokenInvalid,
    /// 403 `oauth_email_not_verified`: Provider did not assert a verified email address.
    OAuthEmailNotVerified,
    /// 409 `oauth_identity_already_linked`: Provider account or local provider slot already linked.
    OAuthIdentityAlreadyLinked,
    /// 409 `oauth_account_link_required`: Account with email already exists; explicit linking required.
    OAuthAccountLinkRequired,
    /// 404 `oauth_identity_not_linked`: No active linked identity for that provider.
    OAuthIdentityNotLinked,
    /// 409 `last_credential_protected`: Cannot remove the last usable login credential.
    LastCredentialProtected,
    /// 409 `password_already_set`: Account already has a local password; use change-password instead.
    PasswordAlreadySet,
    /// 409 `password_not_set`: Account has no local password configured.
    PasswordNotSet,
    /// 409 `event_not_eligible_for_draw`: Event is draft/cancelled or has zero check-ins.
    EventNotEligibleForDraw,
    /// 409 `prize_quantity_filled`: All active winner slots for this prize are filled.
    PrizeQuantityFilled,
    /// 409 `insufficient_eligible_participants`: Fewer eligible attendees remain than requested.
    InsufficientEligibleParticipants { requested: u32, available: usize },
    /// 409 `no_eligible_participants`: Zero eligible checked-in attendees remain.
    NoEligibleParticipants,
    /// 409 `quantity_below_won_count`: Requested quantity is below active winner count.
    QuantityBelowWonCount { active_winner_count: usize },
    /// 409 `prize_has_winners`: Cannot archive a prize that already has winner records.
    PrizeHasWinners,
    /// 409 `winner_already_forfeited`: Winner row has already been marked forfeited.
    WinnerAlreadyForfeited,
    /// 409 `photo_quota_exceeded`: Event has reached `max_photos_per_event`.
    PhotoQuotaExceeded { limit: usize },
    /// 409 `takedown_already_pending`: User already has a pending takedown request for this photo.
    TakedownAlreadyPending,
    /// 409 `takedown_already_resolved`: Takedown request has already been resolved.
    TakedownAlreadyResolved,
    /// 404 `lab_checklist_item_not_found`: Lab checklist item does not exist for this event.
    LabChecklistItemNotFound,
    /// 404 `lab_checklist_template_not_found`: Lab checklist template does not exist or is archived.
    LabChecklistTemplateNotFound,
    /// 403 `lab_checklist_ineligible`: Caller is not a confirmed participant of this event.
    LabChecklistIneligible,
    /// 409 `lab_checklist_locked`: Checklist progress is read-only for completed or cancelled events.
    LabChecklistLocked,
    /// 404 `poll_not_found`: Poll does not exist on this event.
    PollNotFound,
    /// 403 `poll_ineligible`: Caller does not satisfy the poll's voter eligibility gate.
    PollIneligible { reason: &'static str },
    /// 403 `poll_anonymous`: Voter breakdown is strictly unavailable on anonymous polls.
    PollAnonymous,
    /// 409 `poll_not_open`: Poll is not currently open for voting.
    PollNotOpen,
    /// 409 `poll_already_voted`: User has already submitted a different vote and vote changes are disabled.
    PollAlreadyVoted,
    /// 409 `poll_already_opened_immutable`: Options, kind, or anonymity cannot be edited after open/votes.
    PollAlreadyOpenedImmutable,
    /// 409 `poll_not_quiz`: Only quiz polls support answer reveal.
    PollNotQuiz,
    /// 409 `poll_limit_reached`: Event reached `MAX_POLLS_PER_EVENT` (`50`).
    PollLimitReached { limit: u64 },
    /// 404 `prep_template_not_found`: Prep checklist template does not exist (`P3-F04`).
    PrepTemplateNotFound,
    /// 409 `prep_template_archived`: Archived prep templates cannot be applied to an event (`P3-F04`).
    PrepTemplateArchived,
    /// 409 `prep_template_already_applied`: Prep template was already applied to this event (`P3-F04`).
    PrepTemplateAlreadyApplied,
    /// 404 `prep_task_not_found`: Prep checklist task does not exist for this event (`P3-F04`).
    PrepTaskNotFound,
    /// 409 `prep_task_limit_reached`: Event reached `MAX_EVENT_PREP_TASKS` (`150`, `P3-F04`).
    PrepTaskLimitReached { limit: u64 },
    /// 422 `invalid_prep_assignee`: Prep task assignee is neither an active Admin nor active event staff (`P3-F04`).
    InvalidPrepAssignee,
    /// 404 `sponsor_not_found`: Sponsor does not exist.
    SponsorNotFound,
    /// 404 `sponsor_logo_unavailable`: Sponsor has no matching active logo.
    SponsorLogoUnavailable,
    /// 404 `event_sponsor_not_found`: Event sponsor attachment does not exist on this event.
    EventSponsorNotFound,
    /// 409 `sponsor_name_taken`: An active catalog sponsor already uses this name.
    SponsorNameTaken,
    /// 409 `sponsor_archived`: Archived sponsors cannot be attached or mutated until restored.
    SponsorArchived,
    /// 409 `sponsor_already_attached`: Sponsor is already attached to this event.
    SponsorAlreadyAttached,
    /// 404 `resource_not_found`: Community resource, target resource, or report does not exist (`P4-F02`).
    ResourceNotFound,
    /// 409 `duplicate_open_report`: Caller already has an open report on this resource (`P4-F02`).
    DuplicateOpenReport,
    /// 409 `concurrent_upload_in_progress`: Another sponsor logo upload is currently in flight.
    ConcurrentUploadInProgress,
    /// 412 `precondition_failed`: Optimistic concurrency `If-Match` version did not match.
    PreconditionFailed,
    /// 403 `step_up_required`: Caller must complete a step-up verification challenge first.
    StepUpRequired {
        action: &'static str,
        allowed_methods: Vec<&'static str>,
        reason: &'static str,
    },
    /// 401 `step_up_invalid`: Step-up proof is missing, expired, already consumed, or mismatched.
    StepUpInvalid,
    /// 400 `invalid_account_context`: malformed or repeated `X-Account-Context` (or the SSE
    /// `account_context` query parameter).
    InvalidAccountContext,
    /// 409 `account_context_mismatch`: the declared account context differs from the identity
    /// the session cookie resolves to. `reason` is `identity_changed`, `signed_in` or
    /// `signed_out`; the body never names the cookie's account.
    AccountContextMismatch { reason: &'static str },
    /// 409 `account_group_changed`: the group token changed under the lock, the member is gone,
    /// or a member uniqueness constraint fired.
    AccountGroupChanged,
    /// 401 `account_group_invalid`: no live group matches the presented group token.
    AccountGroupInvalid,
    /// 409 `account_group_in_sync`: Regroup found the presented token already valid.
    AccountGroupInSync,
    /// 403 `multi_account_disabled`: the `multi_account_enabled` flag is off.
    MultiAccountDisabled,
    /// 404 `account_not_found`: `account_id` is not a member of the presented group.
    AccountNotFound,
    /// 403 `account_unavailable`: the target account is suspended or deactivated.
    AccountUnavailable { reason: &'static str },
    /// 403 `account_reauth_required` (switch): the target member needs re-authentication.
    AccountReauthRequired {
        reason: &'static str,
        account_id: Uuid,
        allowed_methods: Vec<&'static str>,
    },
    /// 409 `account_reauth_required` (join): sign-in into an existing privileged member was
    /// below step-up strength (PLAN D4, A4). Carries `{reason: "privileged", account_id}`.
    AccountJoinReauthRequired { account_id: Uuid },
    /// 409 `account_limit_reached`: the group already holds the maximum number of accounts.
    AccountLimitReached,
    /// 409 `reauth_account_mismatch`: the authenticated user is not the expected member.
    ReauthAccountMismatch,
    /// 409 `kiosk_requires_single_account`: a kiosk lock needs a session without other members.
    KioskRequiresSingleAccount,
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
    /// 429 `kiosk_unlock_cooldown` (`P3-F02`). Too many failed exit PIN attempts on a kiosk session.
    KioskUnlockCooldown { retry_after_seconds: u64 },
    /// 503 `service_unavailable` from storage HTTP 403 (`Retry-After: 5`).
    StoragePermissionDenied(String),
    /// 503 `service_unavailable` after definite post-insert avatar upload retirement.
    /// Carries `errors.upload = { attempt_id, state: "retired", retry: "new_attempt" }`.
    ServiceUnavailableUploadRetired { attempt_id: Uuid, detail: String },
    /// 503 `service_unavailable`. The string is an internal detail.
    ServiceUnavailable(String),
    /// 500 `internal_server_error`. The string is logged and never reaches the body.
    Internal(String),
    // Community contribution ledger (ADR-057, design 5.1).
    /// 403 `contribution_capability_required`. Carries `errors.capability`.
    ContributionCapabilityRequired { capability: &'static str },
    /// 403 `contribution_self_adjustment_forbidden`: the actor is the member of an affected row.
    ContributionSelfAdjustmentForbidden,
    /// 409 `contribution_total_negative`. Carries `errors.total_after`.
    ContributionTotalNegative { total_after: i64 },
    /// 409 `contribution_entry_not_reversible`. Carries `errors.reason`.
    ContributionEntryNotReversible { reason: &'static str },
    /// 409 `contribution_already_awarded`.
    ContributionAlreadyAwarded,
    /// 409 `contribution_event_not_completed`.
    ContributionEventNotCompleted,
    /// 409 `contribution_source_not_entitled`. Carries `errors.condition`.
    ContributionSourceNotEntitled { condition: &'static str },
    /// 400 `contribution_kind_not_allowed`. Carries `errors.kind`.
    ContributionKindNotAllowed { kind: &'static str },
    /// 409 `idempotency_key_reused`: same key, different request hash.
    IdempotencyKeyReused,
    /// 409 `bulk_preview_stale`. Carries the recomputed preview in `errors.preview`.
    BulkPreviewStale { preview: Value },
    /// 409 `rescore_preview_stale`. Carries the recomputed preview in `errors.preview`.
    RescorePreviewStale { preview: Value },
    /// 409 `rescore_too_large`. Carries `errors.limit`.
    RescoreTooLarge { limit: usize },
    /// 409 `contribution_rule_version_exists`: unique `(kind, effective_from)` violation.
    ContributionRuleVersionExists,
    /// 404 `contribution_source_not_found`.
    ContributionSourceNotFound,
    /// 404 `evidence_not_found`: unknown, expired, foreign or already-attached evidence.
    EvidenceNotFound,
    /// 409 `leaderboard_rollout_incomplete`. Carries `errors.missing` and `errors.drift`.
    LeaderboardRolloutIncomplete {
        missing: Vec<&'static str>,
        drift: Value,
    },
    /// 413 `contribution_evidence_payload_too_large`: evidence upload over the 10 MiB limit.
    ContributionEvidencePayloadTooLarge,
}

impl AppError {
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        match self {
            Self::InvalidRequest(_)
            | Self::ValidationFailed(_)
            | Self::InvalidToken
            | Self::InvalidWebAuthnResponse
            | Self::OAuthStateInvalid
            | Self::InvalidAccountContext
            | Self::ChatopsEgressBlocked(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized
            | Self::InvalidCredentials
            | Self::InvalidMfaCode
            | Self::InvalidWebhookSignature
            | Self::WebAuthnChallengeInvalid
            | Self::InvalidKioskPin
            | Self::OAuthTokenInvalid
            | Self::StepUpInvalid
            | Self::AccountGroupInvalid => StatusCode::UNAUTHORIZED,
            Self::EmailNotVerified
            | Self::AccountSuspended
            | Self::AccountDeactivated
            | Self::TestRecipientRestricted
            | Self::AdminMfaEnrollmentRequired
            | Self::Forbidden
            | Self::CsrfInvalid
            | Self::CsrfOriginRejected
            | Self::OAuthBrowserBindingMismatch
            | Self::OAuthEmailNotVerified
            | Self::StepUpRequired { .. }
            | Self::CannotReviewOwnSubmission
            | Self::CannotCheckInOwnTicket
            | Self::KioskSessionLocked
            | Self::KioskManualLookupDisabled
            | Self::KioskBadgePrintDisabled
            | Self::AttendanceNotVerified
            | Self::SpeakerResourcesLocked
            | Self::FeedbackIneligible
            | Self::CannotRateOwnSession
            | Self::AttendanceRequiredForFeedback
            | Self::AnnouncementIneligible
            | Self::QaDisabled
            | Self::QaCheckInRequired
            | Self::LabChecklistIneligible
            | Self::DirectoryIneligible
            | Self::DirectoryDisabled
            | Self::LiveEngagementDisabled
            | Self::PollIneligible { .. }
            | Self::PollAnonymous
            | Self::SelfReviewForbidden
            | Self::MultiAccountDisabled
            | Self::AccountUnavailable { .. }
            | Self::AccountReauthRequired { .. } => StatusCode::FORBIDDEN,
            Self::NotFound
            | Self::AvatarUnavailable
            | Self::TicketNotFound
            | Self::UserNotFound
            | Self::EventSeriesNotFound
            | Self::TopicRequestNotFound
            | Self::QuestionNotFound
            | Self::PasskeyNotFound
            | Self::SessionNotFound
            | Self::VenueMapNotFound
            | Self::RecapNotFound
            | Self::PollNotFound
            | Self::ReferralCodeNotFound
            | Self::OAuthProviderDisabled
            | Self::OAuthIdentityNotLinked
            | Self::LabChecklistItemNotFound
            | Self::LabChecklistTemplateNotFound
            | Self::PrepTemplateNotFound
            | Self::PrepTaskNotFound
            | Self::SponsorNotFound
            | Self::SponsorLogoUnavailable
            | Self::EventSponsorNotFound
            | Self::ChatopsEndpointNotFound
            | Self::VolunteerRoleNotFound
            | Self::VolunteerAssignmentNotFound
            | Self::ResourceNotFound
            | Self::AccountNotFound => StatusCode::NOT_FOUND,
            Self::AvatarVersionConflict | Self::PreconditionFailed => {
                StatusCode::PRECONDITION_FAILED
            }
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::InvalidIntakeQuestions { .. } | Self::InvalidPrepAssignee => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::AlreadySpeaker
            | Self::ApplicationAlreadyPending
            | Self::ApplicationNotPending
            | Self::ApplicantNotActive
            | Self::BatchApplicantNotActive { .. }
            | Self::ExportCountChanged
            | Self::CapacityBelowRegistrationsDetail { .. }
            | Self::AlreadyRegistered { .. }
            | Self::AlreadyApplied { .. }
            | Self::RegistrationRevoked { .. }
            | Self::RegistrationNotPending { .. }
            | Self::RegistrationNotActive { .. }
            | Self::ApplicationLimitReached { .. }
            | Self::EventNotOpenForRegistration { .. }
            | Self::LiveInteractionClosed { .. }
            | Self::CancellationWindowClosed
            | Self::InvalidStateTransition { .. }
            | Self::BatchInvalidStateTransition { .. }
            | Self::ParticipationConflict { .. }
            | Self::ProfileIncomplete { .. }
            | Self::ConfirmationRequired { .. }
            | Self::EventNotOpenForSpeakerApplications { .. }
            | Self::SubmissionNotPending { .. }
            | Self::WithdrawalWindowClosed
            | Self::SpeakerLimitBelowApproved { .. }
            | Self::AttendeeAlreadyCheckedIn
            | Self::MaterialsWindowClosed
            | Self::SeatAlreadyReleased
            | Self::ReconfirmationWindowClosed
            | Self::ReconfirmationNotOpen
            | Self::ReconfirmationPolicyLocked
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
            | Self::CheckInWindowClosed
            | Self::EventNotOpenForKiosk
            | Self::SubmissionNotApproved
            | Self::SubmissionNotEligibleForSharing
            | Self::SessionScheduleOutOfBounds { .. }
            | Self::SlideFileRequired
            | Self::SlidesNotAvailable { .. }
            | Self::FeedbackUnavailable { .. }
            | Self::FeedbackWindowClosed
            | Self::FeedbackDigestUnavailable { .. }
            | Self::AnnouncementUnavailable { .. }
            | Self::CapacityExceedsVenueLimit { .. }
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
            | Self::CertificateIneligible { .. }
            | Self::SeriesSlugAlreadyExists
            | Self::CoSpeakerAlreadyInvited
            | Self::CoSpeakerLimitReached { .. }
            | Self::CoSpeakerConflict
            | Self::PasskeyLimitReached { .. }
            | Self::SessionCannotRenew
            | Self::CannotRevokeCurrentSession
            | Self::QuestionLimitReached { .. }
            | Self::TopicRequestNotEditable
            | Self::TopicHasLinkedSubmissions
            | Self::TopicMergeConflict
            | Self::OAuthIdentityAlreadyLinked
            | Self::OAuthAccountLinkRequired
            | Self::LastCredentialProtected
            | Self::PasswordAlreadySet
            | Self::PasswordNotSet
            | Self::EventNotEligibleForDraw
            | Self::PrizeQuantityFilled
            | Self::InsufficientEligibleParticipants { .. }
            | Self::NoEligibleParticipants
            | Self::QuantityBelowWonCount { .. }
            | Self::PrizeHasWinners
            | Self::WinnerAlreadyForfeited
            | Self::PhotoQuotaExceeded { .. }
            | Self::TakedownAlreadyPending
            | Self::TakedownAlreadyResolved
            | Self::LabChecklistLocked
            | Self::PollNotOpen
            | Self::PollAlreadyVoted
            | Self::PollAlreadyOpenedImmutable
            | Self::PollNotQuiz
            | Self::PollLimitReached { .. }
            | Self::PrepTemplateArchived
            | Self::PrepTemplateAlreadyApplied
            | Self::PrepTaskLimitReached { .. }
            | Self::ReferralCodeAlreadyExists
            | Self::SponsorNameTaken
            | Self::SponsorArchived
            | Self::SponsorAlreadyAttached
            | Self::DuplicateOpenReport
            | Self::ConcurrentUploadInProgress
            | Self::ChatopsEndpointLimitReached { .. }
            | Self::ChatopsEndpointDisabled
            | Self::VolunteerRoleClosed
            | Self::VolunteerRoleFull
            | Self::VolunteerAlreadyApplied
            | Self::CapacityBelowApprovedVolunteers
            | Self::VolunteerRoleLimitReached { .. }
            | Self::AccountContextMismatch { .. }
            | Self::AccountGroupChanged
            | Self::AccountGroupInSync
            | Self::AccountJoinReauthRequired { .. }
            | Self::AccountLimitReached
            | Self::ReauthAccountMismatch
            | Self::KioskRequiresSingleAccount => StatusCode::CONFLICT,
            Self::RateLimited { .. }
            | Self::TooManyRequests { .. }
            | Self::AnnouncementRateLimited { .. }
            | Self::KioskUnlockCooldown { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::StoragePermissionDenied(_)
            | Self::ServiceUnavailableUploadRetired { .. }
            | Self::ServiceUnavailable(_)
            | Self::ChatopsEncryptionNotConfigured => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::ContributionCapabilityRequired { .. }
            | Self::ContributionSelfAdjustmentForbidden => StatusCode::FORBIDDEN,
            Self::ContributionTotalNegative { .. }
            | Self::ContributionEntryNotReversible { .. }
            | Self::ContributionAlreadyAwarded
            | Self::ContributionEventNotCompleted
            | Self::ContributionSourceNotEntitled { .. }
            | Self::IdempotencyKeyReused
            | Self::BulkPreviewStale { .. }
            | Self::RescorePreviewStale { .. }
            | Self::RescoreTooLarge { .. }
            | Self::ContributionRuleVersionExists
            | Self::LeaderboardRolloutIncomplete { .. } => StatusCode::CONFLICT,
            Self::ContributionKindNotAllowed { .. } => StatusCode::BAD_REQUEST,
            Self::ContributionSourceNotFound | Self::EvidenceNotFound => StatusCode::NOT_FOUND,
            Self::ContributionEvidencePayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        }
    }

    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::ValidationFailed(_) => "validation_failed",
            Self::InvalidToken => "invalid_token",
            Self::InvalidWebAuthnResponse => "invalid_webauthn_response",
            Self::Unauthorized => "unauthorized",
            Self::InvalidCredentials => "invalid_credentials",
            Self::InvalidMfaCode => "invalid_mfa_code",
            Self::InvalidKioskPin => "invalid_kiosk_pin",
            Self::InvalidWebhookSignature => "invalid_webhook_signature",
            Self::WebAuthnChallengeInvalid => "webauthn_challenge_invalid",
            Self::EmailNotVerified => "email_not_verified",
            Self::AccountSuspended => "account_suspended",
            Self::AccountDeactivated => "account_deactivated",
            Self::TestRecipientRestricted => "test_recipient_restricted",
            Self::AdminMfaEnrollmentRequired => "admin_mfa_enrollment_required",
            Self::Forbidden => "forbidden",
            Self::CsrfInvalid => "csrf_invalid",
            Self::CsrfOriginRejected => "csrf_origin_rejected",
            Self::CannotReviewOwnSubmission => "cannot_review_own_submission",
            Self::CannotCheckInOwnTicket => "cannot_check_in_own_ticket",
            Self::KioskSessionLocked => "kiosk_session_locked",
            Self::KioskManualLookupDisabled => "kiosk_manual_lookup_disabled",
            Self::KioskBadgePrintDisabled => "kiosk_badge_print_disabled",
            Self::AttendanceNotVerified => "attendance_not_verified",
            Self::SpeakerResourcesLocked => "speaker_resources_locked",
            Self::FeedbackIneligible => "feedback_ineligible",
            Self::CannotRateOwnSession => "cannot_rate_own_session",
            Self::AttendanceRequiredForFeedback => "attendance_required_for_feedback",
            Self::AnnouncementIneligible => "announcement_ineligible",
            Self::QaDisabled => "qa_disabled",
            Self::QaCheckInRequired => "qa_check_in_required",
            Self::DirectoryIneligible => "directory_ineligible",
            Self::DirectoryDisabled => "directory_disabled",
            Self::LiveEngagementDisabled => "live_engagement_disabled",
            Self::NotFound => "not_found",
            Self::AvatarUnavailable => "avatar_unavailable",
            Self::TicketNotFound => "ticket_not_found",
            Self::UserNotFound => "user_not_found",
            Self::EventSeriesNotFound => "event_series_not_found",
            Self::TopicRequestNotFound => "topic_request_not_found",
            Self::QuestionNotFound => "question_not_found",
            Self::PasskeyNotFound => "passkey_not_found",
            Self::SessionNotFound => "session_not_found",
            Self::VenueMapNotFound => "venue_map_not_found",
            Self::RecapNotFound => "recap_not_found",
            Self::ReferralCodeNotFound => "referral_code_not_found",
            Self::ReferralCodeAlreadyExists => "referral_code_already_exists",
            Self::ChatopsEgressBlocked(_) => "chatops_egress_blocked",
            Self::ChatopsEndpointNotFound => "chatops_endpoint_not_found",
            Self::ChatopsEndpointLimitReached { .. } => "chatops_endpoint_limit_reached",
            Self::ChatopsEndpointDisabled => "chatops_endpoint_disabled",
            Self::ChatopsEncryptionNotConfigured => "chatops_encryption_not_configured",
            Self::VolunteerRoleNotFound => "volunteer_role_not_found",
            Self::VolunteerAssignmentNotFound => "volunteer_assignment_not_found",
            Self::VolunteerRoleClosed => "volunteer_role_closed",
            Self::VolunteerRoleFull => "volunteer_role_full",
            Self::VolunteerAlreadyApplied => "volunteer_already_applied",
            Self::CapacityBelowApprovedVolunteers => "capacity_below_approved_volunteers",
            Self::VolunteerRoleLimitReached { .. } => "volunteer_role_limit_reached",
            Self::SelfReviewForbidden => "self_review_forbidden",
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
            Self::ExportCountChanged => "export_count_changed",
            Self::CapacityBelowRegistrationsDetail { .. } => "capacity_below_registrations",
            Self::AlreadyRegistered { .. } => "already_registered",
            Self::AlreadyApplied { .. } => "already_applied",
            Self::RegistrationRevoked { .. } => "registration_revoked",
            Self::RegistrationNotPending { .. } => "registration_not_pending",
            Self::RegistrationNotActive { .. } => "registration_not_active",
            Self::ApplicationLimitReached { .. } => "application_limit_reached",
            Self::EventNotOpenForRegistration { .. } => "event_not_open_for_registration",
            Self::LiveInteractionClosed { .. } => "live_interaction_closed",
            Self::CancellationWindowClosed => "cancellation_window_closed",
            Self::InvalidStateTransition { .. } | Self::BatchInvalidStateTransition { .. } => {
                "invalid_state_transition"
            }
            Self::ParticipationConflict { .. } => "participation_conflict",
            Self::ProfileIncomplete { .. } => "profile_incomplete",
            Self::ConfirmationRequired { .. } => "confirmation_required",
            Self::EventNotOpenForSpeakerApplications { .. } => {
                "event_not_open_for_speaker_applications"
            }
            Self::SubmissionNotPending { .. } => "submission_not_pending",
            Self::WithdrawalWindowClosed => "withdrawal_window_closed",
            Self::SpeakerLimitBelowApproved { .. } => "speaker_limit_below_approved",
            Self::AttendeeAlreadyCheckedIn => "attendee_already_checked_in",
            Self::MaterialsWindowClosed => "materials_window_closed",
            Self::SeatAlreadyReleased => "seat_already_released",
            Self::ReconfirmationWindowClosed => "reconfirmation_window_closed",
            Self::ReconfirmationNotOpen => "reconfirmation_not_open",
            Self::ReconfirmationPolicyLocked => "reconfirmation_policy_locked",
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
            Self::CheckInWindowClosed => "check_in_window_closed",
            Self::EventNotOpenForKiosk => "event_not_open_for_kiosk",
            Self::SubmissionNotApproved => "submission_not_approved",
            Self::SubmissionNotEligibleForSharing => "submission_not_eligible_for_sharing",
            Self::SessionScheduleOutOfBounds { .. } => "session_schedule_out_of_bounds",
            Self::SlideFileRequired => "slide_file_required",
            Self::SlidesNotAvailable { .. } => "slides_not_available",
            Self::FeedbackUnavailable { .. } => "feedback_unavailable",
            Self::FeedbackWindowClosed => "feedback_window_closed",
            Self::FeedbackDigestUnavailable { .. } => "feedback_digest_unavailable",
            Self::AnnouncementUnavailable { .. } => "announcement_unavailable",
            Self::CapacityExceedsVenueLimit { .. } => "capacity_exceeds_venue_limit",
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
            Self::SeriesSlugAlreadyExists => "series_slug_already_exists",
            Self::CoSpeakerAlreadyInvited => "co_speaker_already_invited",
            Self::CoSpeakerLimitReached { .. } => "co_speaker_limit_reached",
            Self::CoSpeakerConflict => "co_speaker_conflict",
            Self::PasskeyLimitReached { .. } => "passkey_limit_reached",
            Self::SessionCannotRenew => "session_cannot_renew",
            Self::CannotRevokeCurrentSession => "cannot_revoke_current_session",
            Self::QuestionLimitReached { .. } => "question_limit_reached",
            Self::TopicRequestNotEditable => "topic_request_not_editable",
            Self::TopicHasLinkedSubmissions => "topic_has_linked_submissions",
            Self::TopicMergeConflict => "topic_merge_conflict",
            Self::OAuthProviderDisabled => "oauth_provider_disabled",
            Self::OAuthStateInvalid => "oauth_state_invalid",
            Self::OAuthBrowserBindingMismatch => "oauth_binding_mismatch",
            Self::OAuthTokenInvalid => "oauth_token_invalid",
            Self::OAuthEmailNotVerified => "oauth_email_not_verified",
            Self::OAuthIdentityAlreadyLinked => "oauth_identity_already_linked",
            Self::OAuthAccountLinkRequired => "oauth_account_link_required",
            Self::OAuthIdentityNotLinked => "oauth_identity_not_linked",
            Self::LastCredentialProtected => "last_credential_protected",
            Self::PasswordAlreadySet => "password_already_set",
            Self::PasswordNotSet => "password_not_set",
            Self::EventNotEligibleForDraw => "event_not_eligible_for_draw",
            Self::PrizeQuantityFilled => "prize_quantity_filled",
            Self::InsufficientEligibleParticipants { .. } => "insufficient_eligible_participants",
            Self::NoEligibleParticipants => "no_eligible_participants",
            Self::QuantityBelowWonCount { .. } => "quantity_below_won_count",
            Self::PrizeHasWinners => "prize_has_winners",
            Self::WinnerAlreadyForfeited => "winner_already_forfeited",
            Self::PhotoQuotaExceeded { .. } => "photo_quota_exceeded",
            Self::TakedownAlreadyPending => "takedown_already_pending",
            Self::TakedownAlreadyResolved => "takedown_already_resolved",
            Self::LabChecklistItemNotFound => "lab_checklist_item_not_found",
            Self::LabChecklistTemplateNotFound => "lab_checklist_template_not_found",
            Self::LabChecklistIneligible => "lab_checklist_ineligible",
            Self::LabChecklistLocked => "lab_checklist_locked",
            Self::PollNotFound => "poll_not_found",
            Self::PollIneligible { .. } => "poll_ineligible",
            Self::PollAnonymous => "poll_anonymous",
            Self::PollNotOpen => "poll_not_open",
            Self::PollAlreadyVoted => "poll_already_voted",
            Self::PollAlreadyOpenedImmutable => "poll_already_opened_immutable",
            Self::PollNotQuiz => "poll_not_quiz",
            Self::PollLimitReached { .. } => "poll_limit_reached",
            Self::PrepTemplateNotFound => "prep_template_not_found",
            Self::PrepTemplateArchived => "prep_template_archived",
            Self::PrepTemplateAlreadyApplied => "prep_template_already_applied",
            Self::PrepTaskNotFound => "prep_task_not_found",
            Self::PrepTaskLimitReached { .. } => "prep_task_limit_reached",
            Self::InvalidPrepAssignee => "invalid_prep_assignee",
            Self::SponsorNotFound => "sponsor_not_found",
            Self::SponsorLogoUnavailable => "sponsor_logo_unavailable",
            Self::EventSponsorNotFound => "event_sponsor_not_found",
            Self::SponsorNameTaken => "sponsor_name_taken",
            Self::SponsorArchived => "sponsor_archived",
            Self::SponsorAlreadyAttached => "sponsor_already_attached",
            Self::ResourceNotFound => "resource_not_found",
            Self::DuplicateOpenReport => "duplicate_open_report",
            Self::ConcurrentUploadInProgress => "concurrent_upload_in_progress",
            Self::PreconditionFailed => "precondition_failed",
            Self::StepUpRequired { .. } => "step_up_required",
            Self::StepUpInvalid => "step_up_invalid",
            Self::InvalidAccountContext => "invalid_account_context",
            Self::AccountContextMismatch { .. } => "account_context_mismatch",
            Self::AccountGroupChanged => "account_group_changed",
            Self::AccountGroupInvalid => "account_group_invalid",
            Self::AccountGroupInSync => "account_group_in_sync",
            Self::MultiAccountDisabled => "multi_account_disabled",
            Self::AccountNotFound => "account_not_found",
            Self::AccountUnavailable { .. } => "account_unavailable",
            Self::AccountReauthRequired { .. } | Self::AccountJoinReauthRequired { .. } => {
                "account_reauth_required"
            }
            Self::AccountLimitReached => "account_limit_reached",
            Self::ReauthAccountMismatch => "reauth_account_mismatch",
            Self::KioskRequiresSingleAccount => "kiosk_requires_single_account",
            Self::RateLimited { .. } => "rate_limited",
            Self::TooManyRequests { .. } => "too_many_requests",
            Self::AnnouncementRateLimited { .. } => "announcement_rate_limited",
            Self::KioskUnlockCooldown { .. } => "kiosk_unlock_cooldown",
            Self::StoragePermissionDenied(_)
            | Self::ServiceUnavailableUploadRetired { .. }
            | Self::ServiceUnavailable(_) => "service_unavailable",
            Self::Internal(_) => "internal_server_error",
            Self::ContributionCapabilityRequired { .. } => "contribution_capability_required",
            Self::ContributionSelfAdjustmentForbidden => "contribution_self_adjustment_forbidden",
            Self::ContributionTotalNegative { .. } => "contribution_total_negative",
            Self::ContributionEntryNotReversible { .. } => "contribution_entry_not_reversible",
            Self::ContributionAlreadyAwarded => "contribution_already_awarded",
            Self::ContributionEventNotCompleted => "contribution_event_not_completed",
            Self::ContributionSourceNotEntitled { .. } => "contribution_source_not_entitled",
            Self::ContributionKindNotAllowed { .. } => "contribution_kind_not_allowed",
            Self::IdempotencyKeyReused => "idempotency_key_reused",
            Self::BulkPreviewStale { .. } => "bulk_preview_stale",
            Self::RescorePreviewStale { .. } => "rescore_preview_stale",
            Self::RescoreTooLarge { .. } => "rescore_too_large",
            Self::ContributionRuleVersionExists => "contribution_rule_version_exists",
            Self::ContributionSourceNotFound => "contribution_source_not_found",
            Self::EvidenceNotFound => "evidence_not_found",
            Self::LeaderboardRolloutIncomplete { .. } => "leaderboard_rollout_incomplete",
            Self::ContributionEvidencePayloadTooLarge => "contribution_evidence_payload_too_large",
        }
    }

    /// Human-readable text of the `description` field. The frontend branches on `error` only.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        // Keep the stable machine-readable error code and `errors` payload specific. A
        // generic English description avoids leaking legacy, incorrectly encoded Vietnamese
        // strings while callers migrate to code-based messaging.
        match self {
            Self::ExportCountChanged => "The number of matching registrations has changed.",
            _ => "The request could not be completed.",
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
                    }
                    | AppError::RegistrationRevoked {
                        registration_id: Some(id),
                    } => Some(json!({ "registration_id": id })),
                    AppError::RegistrationNotPending {
                        status: Some(status),
                    }
                    | AppError::RegistrationNotActive {
                        status: Some(status),
                    } => Some(json!({ "status": status })),
                    AppError::ApplicationLimitReached { limit } => Some(json!({ "limit": limit })),
                    AppError::PhotoQuotaExceeded { limit } => Some(json!({ "limit": limit })),
                    AppError::CapacityBelowRegistrationsDetail {
                        requested_capacity,
                        registered_count,
                    } => Some(json!({
                        "requested_capacity": requested_capacity,
                        "registered_count": registered_count,
                    })),
                    AppError::BatchApplicantNotActive { registration_ids } => {
                        Some(json!({ "registration_ids": registration_ids }))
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
                    AppError::EventNotOpenForRegistration { reason }
                    | AppError::LiveInteractionClosed { reason } => {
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
                    AppError::FeedbackDigestUnavailable { reason } => {
                        Some(json!({ "reason": reason }))
                    }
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
                    AppError::CapacityExceedsVenueLimit {
                        requested_capacity,
                        venue_capacity_limit,
                        global_max_venue_capacity,
                    } => {
                        let mut map = serde_json::Map::new();
                        if let Some(v) = requested_capacity {
                            map.insert("requested_capacity".to_string(), json!(v));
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
                    AppError::RateLimited {
                        retry_after_seconds,
                    }
                    | AppError::TooManyRequests {
                        retry_after_seconds,
                    }
                    | AppError::KioskUnlockCooldown {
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
                    AppError::CoSpeakerLimitReached { limit }
                    | AppError::PasskeyLimitReached { limit }
                    | AppError::QuestionLimitReached { limit } => Some(json!({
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
                    AppError::StepUpRequired {
                        action,
                        allowed_methods,
                        reason,
                    } => Some(json!({
                        "action": action,
                        "allowed_methods": allowed_methods,
                        "reason": reason,
                    })),
                    AppError::InsufficientEligibleParticipants {
                        requested,
                        available,
                    } => Some(json!({
                        "requested": requested,
                        "available": available,
                    })),
                    AppError::QuantityBelowWonCount {
                        active_winner_count,
                    } => Some(json!({
                        "active_winner_count": active_winner_count,
                    })),
                    AppError::PollIneligible { reason } => Some(json!({ "reason": reason })),
                    AppError::PollLimitReached { limit }
                    | AppError::PrepTaskLimitReached { limit } => Some(json!({ "limit": limit })),
                    AppError::ChatopsEgressBlocked(reason) => Some(json!({ "reason": reason })),
                    AppError::ChatopsEndpointLimitReached { limit }
                    | AppError::VolunteerRoleLimitReached { limit } => {
                        Some(json!({ "limit": limit }))
                    }
                    AppError::AccountContextMismatch { reason }
                    | AppError::AccountUnavailable { reason } => Some(json!({ "reason": reason })),
                    AppError::AccountReauthRequired {
                        reason,
                        account_id,
                        allowed_methods,
                    } => Some(json!({
                        "reason": reason,
                        "account_id": account_id,
                        "allowed_methods": allowed_methods,
                    })),
                    AppError::AccountJoinReauthRequired { account_id } => Some(json!({
                        "reason": "privileged",
                        "account_id": account_id,
                    })),
                    AppError::AccountLimitReached => Some(json!({
                        "limit": crate::models::account_session_group_members::MAX_ACCOUNTS_PER_GROUP,
                    })),
                    AppError::ContributionCapabilityRequired { capability } => {
                        Some(json!({ "capability": capability }))
                    }
                    AppError::ContributionTotalNegative { total_after } => {
                        Some(json!({ "total_after": total_after }))
                    }
                    AppError::ContributionEntryNotReversible { reason } => {
                        Some(json!({ "reason": reason }))
                    }
                    AppError::ContributionSourceNotEntitled { condition } => {
                        Some(json!({ "condition": condition }))
                    }
                    AppError::ContributionKindNotAllowed { kind } => Some(json!({ "kind": kind })),
                    AppError::BulkPreviewStale { preview }
                    | AppError::RescorePreviewStale { preview } => {
                        Some(json!({ "preview": preview }))
                    }
                    AppError::RescoreTooLarge { limit } => Some(json!({ "limit": limit })),
                    AppError::LeaderboardRolloutIncomplete { missing, drift } => {
                        Some(json!({ "missing": missing, "drift": drift }))
                    }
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
    ("23505", "uq_photo_takedown_pending_user", || {
        AppError::TakedownAlreadyPending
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
            "The attendance reason must be between 10 and 1,000 characters.",
        )
    }),
    ("23514", "ck_attendee_applications_note", || {
        AppError::validation(
            "review_note",
            "length",
            "The review note must be between 1 and 1,000 characters.",
        )
    }),
    ("23514", "ck_account_verification_audits_reason", || {
        AppError::validation(
            "reason",
            "length",
            "The verification reason must be between 1 and 1,000 characters.",
        )
    }),
    ("23514", "ck_speaker_submissions_session_bounds", || {
        AppError::validation(
            "session_starts_at",
            "invalid_session_bounds",
            "The session time range is invalid.",
        )
    }),
    ("23514", "ck_speaker_submissions_session_room_len", || {
        AppError::validation(
            "session_room",
            "length",
            "The session room or track name must be between 1 and 120 characters.",
        )
    }),
    (
        "23514",
        "ck_speaker_submissions_display_order_range",
        || {
            AppError::validation(
                "display_order",
                "out_of_range",
                "The display order must be between 0 and 10,000.",
            )
        },
    ),
    ("23514", "ck_event_feedbacks_rating", || {
        AppError::validation(
            "overall_rating",
            "out_of_range",
            "The rating must be between 1 and 5 stars.",
        )
    }),
    ("23514", "ck_event_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "The event comment must be between 1 and 2,000 characters.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_rating", || {
        AppError::validation(
            "rating",
            "out_of_range",
            "The rating must be between 1 and 5 stars.",
        )
    }),
    ("23514", "ck_speaker_session_feedbacks_comment", || {
        AppError::validation(
            "comment",
            "length",
            "The session comment must be between 1 and 1,000 characters.",
        )
    }),
    ("23514", "ck_events_venue_capacity_limit", || {
        AppError::validation(
            "venue_capacity_limit",
            "below_capacity",
            "The room capacity limit must not be lower than the target capacity.",
        )
    }),
    ("23514", "ck_events_venue_capacity_limit_range", || {
        AppError::validation(
            "venue_capacity_limit",
            "range",
            "The room capacity limit must be between 1 and 100,000.",
        )
    }),
    ("23514", "ck_events_registration_window", || {
        AppError::validation(
            "registration_opens_at",
            "not_before_registration_closes_at",
            "The registration opening time must be before the closing time.",
        )
    }),
    ("23514", "ck_events_speaker_deadline_order", || {
        AppError::validation(
            "speaker_application_closes_at",
            "after_registration_closes_at",
            "The speaker proposal deadline must not be after the attendee registration deadline.",
        )
    }),
    ("23514", "ck_events_selection_criteria_note", || {
        AppError::validation(
            "selection_criteria_note",
            "length",
            "The selection criteria note must not exceed 2,000 characters.",
        )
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
            "The private note must not exceed 4,000 characters.",
        )
    }),
    ("23514", "ck_event_participations_cancel_reason", || {
        AppError::validation(
            "reason",
            "length",
            "The cancellation reason must be between 1 and 500 characters.",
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
            "The occupation status must be student or working.",
        )
    }),
    ("23514", "ck_users_cloud_experience_band", || {
        AppError::validation(
            "cloud_experience_band",
            "invalid",
            "The cloud experience band is invalid.",
        )
    }),
    ("23514", "ck_users_linkedin_url", || {
        AppError::validation(
            "linkedin_url",
            "invalid_url",
            "The LinkedIn URL must be a valid HTTPS URL.",
        )
    }),
    ("23514", "ck_users_facebook_url", || {
        AppError::validation(
            "facebook_url",
            "invalid_url",
            "The Facebook URL must be a valid HTTPS URL.",
        )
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
    (
        "23514",
        "ck_event_intake_questions_event_status_pair",
        || AppError::Internal("event_intake_questions event_status pair invariant violated".into()),
    ),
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
    (
        "23505",
        "uq_attendee_application_answers_app_question",
        || AppError::Internal("duplicate attendee_application_answers row".into()),
    ),
    (
        "23514",
        "ck_attendee_application_answers_value_shape",
        || {
            AppError::validation(
                "answers",
                "invalid_type",
                "The answer value shape is invalid.",
            )
        },
    ),
    ("23505", "uq_event_series_slug", || {
        AppError::SeriesSlugAlreadyExists
    }),
    ("23505", "uq_event_series_pid", || {
        AppError::Internal("duplicate event_series pid".into())
    }),
    ("23514", "ck_event_series_slug", || {
        AppError::validation(
            "slug",
            "invalid_slug",
            "Series slug must use lowercase letters, numbers, and hyphens (2-80 chars).",
        )
    }),
    ("23514", "ck_event_series_title", || {
        AppError::validation(
            "title",
            "length",
            "Series title must be between 3 and 160 characters.",
        )
    }),
    ("23514", "ck_event_series_description", || {
        AppError::validation(
            "description",
            "length",
            "Series description must not exceed 4,000 characters.",
        )
    }),
    ("23514", "ck_event_series_region", || {
        AppError::validation(
            "region",
            "length",
            "Series region must be between 1 and 100 characters.",
        )
    }),
    ("23514", "ck_events_topic_tags", || {
        AppError::validation(
            "topic_tags",
            "invalid_tags",
            "Up to 10 non-null topic tags are allowed.",
        )
    }),
    ("23514", "ck_notification_preferences_scope", || {
        AppError::validation(
            "scope",
            "invalid_scope",
            "Preference cannot specify both series_id and topic_tag.",
        )
    }),
    ("23514", "ck_notification_preferences_topic_tag", || {
        AppError::validation(
            "topic_tag",
            "invalid_tag",
            "Topic tag must be 2 to 50 lowercase characters without line breaks.",
        )
    }),
    ("23505", "uq_submission_co_speaker_active", || {
        AppError::CoSpeakerAlreadyInvited
    }),
    ("23505", "uq_ep_active_co_speaker_per_event_user", || {
        AppError::CoSpeakerConflict
    }),
    ("23514", "ck_co_speakers_not_self_invited", || {
        AppError::CoSpeakerConflict
    }),
    ("23514", "ck_co_speakers_bio", || {
        AppError::validation(
            "speaker_bio",
            "length",
            "Co-speaker bio must not exceed 2,000 characters.",
        )
    }),
    ("23514", "ck_event_questions_body", || {
        AppError::validation(
            "body",
            "length",
            "Question must be between 5 and 1,000 characters.",
        )
    }),
    ("23505", "uq_user_passkeys_cred_id", || {
        AppError::validation(
            "credential",
            "already_registered",
            "This passkey is already registered.",
        )
    }),
    ("23505", "uq_user_passkeys_cred_b64url", || {
        AppError::validation(
            "credential",
            "already_registered",
            "This passkey is already registered.",
        )
    }),
    ("23505", "uq_user_oauth_identities_active_subject", || {
        AppError::OAuthIdentityAlreadyLinked
    }),
    (
        "23505",
        "uq_user_oauth_identities_active_user_provider",
        || AppError::OAuthIdentityAlreadyLinked,
    ),
    ("23505", "uq_user_step_up_proofs_token_hash", || {
        AppError::StepUpInvalid
    }),
    ("23514", "ck_users_password_nonempty", || {
        AppError::validation(
            "password",
            "length",
            "The password must be between 12 and 128 characters.",
        )
    }),
    ("23514", "ck_user_passkeys_nickname", || {
        AppError::validation(
            "nickname",
            "length",
            "Passkey nickname must be between 1 and 80 characters.",
        )
    }),
    ("23514", "ck_community_topic_requests_title", || {
        AppError::validation(
            "title",
            "length",
            "Topic title must be between 5 and 160 characters.",
        )
    }),
    ("23514", "ck_community_topic_requests_description", || {
        AppError::validation(
            "description",
            "length",
            "Topic description must not exceed 2,000 characters.",
        )
    }),
    (
        "23514",
        "ck_community_topic_requests_moderation_note",
        || {
            AppError::validation(
                "moderation_note",
                "length",
                "Moderation note must be between 1 and 500 characters.",
            )
        },
    ),
    (
        "23514",
        "ck_community_topic_requests_not_self_merged",
        || AppError::TopicMergeConflict,
    ),
    (
        "23514",
        "ck_community_topic_requests_merged_archived",
        || AppError::TopicMergeConflict,
    ),
    ("23514", "ck_community_topic_speaker_interests_note", || {
        AppError::validation(
            "note",
            "length",
            "Speaker pitch note must be between 1 and 300 characters.",
        )
    }),
    ("23514", "ck_event_reactions_kind", || {
        AppError::validation(
            "reaction_kind",
            "invalid",
            "Unsupported live reaction kind.",
        )
    }),
    ("23514", "ck_event_venue_maps_title", || {
        AppError::validation(
            "title",
            "length",
            "Venue map title must be between 2 and 160 characters.",
        )
    }),
    ("23514", "ck_event_venue_maps_dims", || {
        AppError::validation(
            "dimensions",
            "out_of_range",
            "Venue map width and height must be between 200 and 2400.",
        )
    }),
    ("23514", "ck_event_presence_surface", || {
        AppError::validation("surface", "invalid", "Invalid presence surface.")
    }),
    ("23514", "ck_ui_hint_key", || {
        AppError::validation("hint_key", "invalid", "Invalid UI hint key format.")
    }),
    ("23505", "uq_event_participation_restrictions_pid", || {
        AppError::Internal("duplicate event_participation_restrictions pid".into())
    }),
    (
        "23505",
        "uq_event_participation_restrictions_active",
        || AppError::RegistrationRevoked {
            registration_id: None,
        },
    ),
    ("23514", "ck_epr_source_type", || {
        AppError::Internal(
            "event_participation_restrictions source_participation_type invariant violated".into(),
        )
    }),
    ("23514", "ck_epr_status", || {
        AppError::Internal("event_participation_restrictions status invariant violated".into())
    }),
    ("23514", "ck_epr_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do hạn chế tham gia phải từ 1 đến 1.000 ký tự.",
        )
    }),
    ("23514", "ck_epr_lift_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Lý do gỡ hạn chế tham gia phải từ 1 đến 1.000 ký tự.",
        )
    }),
    ("23514", "ck_epr_lift_pair", || {
        AppError::Internal("event_participation_restrictions lift pair invariant violated".into())
    }),
    ("23514", "ck_event_tickets_status", || {
        AppError::Internal("event_tickets status invariant violated".into())
    }),
    ("23514", "ck_event_tickets_invalidation_pair", || {
        AppError::Internal("event_tickets invalidation pair invariant violated".into())
    }),
    ("23514", "ck_event_tickets_invalidation_reason", || {
        AppError::validation(
            "review_note",
            "length",
            "Lý do vô hiệu hóa vé tối đa 1.000 ký tự.",
        )
    }),
    ("23514", "ck_event_tickets_no_reactivation", || {
        AppError::Internal("invalidated event ticket cannot be reactivated".into())
    }),
    ("23514", "ck_attendee_applications_approved_pair", || {
        AppError::Internal("attendee_applications approved pair invariant violated".into())
    }),
    ("23514", "ck_attendee_applications_approval_note", || {
        AppError::Internal("attendee_applications approval_note length invariant violated".into())
    }),
    (
        "23514",
        "ck_attendee_applications_reviewed_from_status",
        || {
            AppError::Internal(
                "attendee_applications reviewed_from_status invariant violated".into(),
            )
        },
    ),
    ("23514", "ck_speaker_submissions_approved_pair", || {
        AppError::Internal("speaker_submissions approved pair invariant violated".into())
    }),
    ("23514", "ck_speaker_submissions_approval_note", || {
        AppError::Internal("speaker_submissions approval_note length invariant violated".into())
    }),
    (
        "23514",
        "ck_speaker_submissions_reviewed_from_status",
        || AppError::Internal("speaker_submissions reviewed_from_status invariant violated".into()),
    ),
    ("23505", "uq_lucky_draw_prizes_pid", || {
        AppError::Internal("duplicate event_lucky_draw_prizes pid".into())
    }),
    ("23514", "ck_lucky_draw_prizes_title", || {
        AppError::validation(
            "title",
            "length",
            "Prize title must be between 1 and 120 characters.",
        )
    }),
    ("23514", "ck_lucky_draw_prizes_description", || {
        AppError::validation(
            "description",
            "length",
            "Prize description must not exceed 300 characters.",
        )
    }),
    ("23514", "ck_lucky_draw_prizes_quantity", || {
        AppError::validation(
            "quantity",
            "range",
            "Prize quantity must be between 1 and 100.",
        )
    }),
    ("23514", "ck_lucky_draw_prizes_display_order", || {
        AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10,000.",
        )
    }),
    ("23505", "uq_lucky_draw_winners_pid", || {
        AppError::Internal("duplicate event_lucky_draw_winners pid".into())
    }),
    ("23505", "uq_lucky_draw_winners_prize_user", || {
        AppError::Internal("duplicate prize/user winner row".into())
    }),
    ("23505", "uq_lucky_draw_winners_request_slot", || {
        AppError::Internal("duplicate lucky draw request slot".into())
    }),
    ("23514", "ck_lucky_draw_winners_round_number", || {
        AppError::Internal("event_lucky_draw_winners round_number invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_slot_index", || {
        AppError::Internal("event_lucky_draw_winners slot_index invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_pool_size", || {
        AppError::Internal("event_lucky_draw_winners eligible_pool_size invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_status", || {
        AppError::Internal("event_lucky_draw_winners status invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_claimed_pair", || {
        AppError::Internal("event_lucky_draw_winners claimed pair invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_forfeited_pair", || {
        AppError::Internal("event_lucky_draw_winners forfeited pair invariant violated".into())
    }),
    ("23514", "ck_lucky_draw_winners_forfeit_reason", || {
        AppError::validation(
            "reason",
            "length",
            "Forfeit reason must not exceed 200 characters.",
        )
    }),
    ("23505", "uq_lab_checklist_templates_pid", || {
        AppError::Internal("duplicate lab_checklist_templates pid".into())
    }),
    ("23514", "ck_lab_checklist_templates_status", || {
        AppError::Internal("lab_checklist_templates status invariant violated".into())
    }),
    ("23514", "ck_lab_checklist_templates_name", || {
        AppError::validation(
            "name",
            "length",
            "Template name must be between 2 and 120 characters.",
        )
    }),
    ("23514", "ck_lab_checklist_templates_description", || {
        AppError::validation(
            "description",
            "length",
            "Template description must not exceed 500 characters.",
        )
    }),
    ("23505", "uq_lab_checklist_template_items_pid", || {
        AppError::Internal("duplicate lab_checklist_template_items pid".into())
    }),
    ("23505", "uq_lab_checklist_template_items_order", || {
        AppError::Internal("duplicate lab_checklist_template_items display_order".into())
    }),
    ("23514", "ck_lab_checklist_template_items_title", || {
        AppError::validation(
            "title",
            "length",
            "Checklist item title must be between 3 and 160 characters.",
        )
    }),
    (
        "23514",
        "ck_lab_checklist_template_items_description",
        || {
            AppError::validation(
                "description",
                "length",
                "Checklist item description must not exceed 1,000 characters.",
            )
        },
    ),
    ("23514", "ck_lab_checklist_template_items_category", || {
        AppError::validation(
            "category",
            "invalid",
            "Invalid lab checklist item category.",
        )
    }),
    (
        "23514",
        "ck_lab_checklist_template_items_resource_url",
        || {
            AppError::validation(
                "resource_url",
                "url",
                "Resource URL must be a valid https:// URL.",
            )
        },
    ),
    (
        "23514",
        "ck_lab_checklist_template_items_resource_label",
        || {
            AppError::validation(
                "resource_label",
                "length",
                "Resource label must not exceed 80 characters.",
            )
        },
    ),
    (
        "23514",
        "ck_lab_checklist_template_items_estimated_minutes",
        || {
            AppError::validation(
                "estimated_minutes",
                "range",
                "Estimated minutes must be between 1 and 240.",
            )
        },
    ),
    (
        "23514",
        "ck_lab_checklist_template_items_display_order",
        || {
            AppError::Internal(
                "lab_checklist_template_items display_order invariant violated".into(),
            )
        },
    ),
    ("23505", "uq_event_lab_checklist_items_pid", || {
        AppError::Internal("duplicate event_lab_checklist_items pid".into())
    }),
    ("23514", "ck_event_lab_checklist_items_status", || {
        AppError::Internal("event_lab_checklist_items status invariant violated".into())
    }),
    ("23514", "ck_event_lab_checklist_items_title", || {
        AppError::validation(
            "title",
            "length",
            "Checklist item title must be between 3 and 160 characters.",
        )
    }),
    ("23514", "ck_event_lab_checklist_items_description", || {
        AppError::validation(
            "description",
            "length",
            "Checklist item description must not exceed 1,000 characters.",
        )
    }),
    ("23514", "ck_event_lab_checklist_items_category", || {
        AppError::validation(
            "category",
            "invalid",
            "Invalid lab checklist item category.",
        )
    }),
    ("23514", "ck_event_lab_checklist_items_resource_url", || {
        AppError::validation(
            "resource_url",
            "url",
            "Resource URL must be a valid https:// URL.",
        )
    }),
    (
        "23514",
        "ck_event_lab_checklist_items_resource_label",
        || {
            AppError::validation(
                "resource_label",
                "length",
                "Resource label must not exceed 80 characters.",
            )
        },
    ),
    (
        "23514",
        "ck_event_lab_checklist_items_estimated_minutes",
        || {
            AppError::validation(
                "estimated_minutes",
                "range",
                "Estimated minutes must be between 1 and 240.",
            )
        },
    ),
    (
        "23514",
        "ck_event_lab_checklist_items_display_order",
        || AppError::Internal("event_lab_checklist_items display_order invariant violated".into()),
    ),
    ("23505", "uq_event_directory_opt_ins_pid", || {
        AppError::Internal("duplicate event_directory_opt_ins pid".into())
    }),
    ("23505", "uq_event_directory_opt_ins_event_user", || {
        AppError::Internal("duplicate event_directory_opt_ins event_user".into())
    }),
    ("23514", "ck_users_technical_interests_len", || {
        AppError::validation(
            "technical_interests",
            "too_many_tags",
            "You can specify at most 8 tags.",
        )
    }),
    ("23514", "ck_event_directory_opt_ins_tags_len", || {
        AppError::validation(
            "focus_tags",
            "too_many_tags",
            "You can specify at most 8 tags.",
        )
    }),
    ("23514", "ck_event_directory_opt_ins_note", || {
        AppError::validation(
            "networking_note",
            "length",
            "Networking note must be between 1 and 140 characters.",
        )
    }),
    ("23505", "uq_event_polls_pid", || {
        AppError::Internal("duplicate event_polls pid".into())
    }),
    ("23505", "uq_event_polls_id_event", || {
        AppError::Internal("duplicate event_polls id_event".into())
    }),
    ("23514", "ck_event_polls_question", || {
        AppError::validation(
            "question",
            "length",
            "Poll question must be between 3 and 300 characters.",
        )
    }),
    ("23514", "ck_event_polls_description", || {
        AppError::validation(
            "description",
            "length",
            "Poll description must not exceed 600 characters.",
        )
    }),
    ("23514", "ck_event_polls_kind", || {
        AppError::validation("poll_kind", "invalid", "Invalid poll kind.")
    }),
    ("23514", "ck_event_polls_max_selections", || {
        AppError::validation(
            "max_selections",
            "range",
            "Maximum selections must be between 1 and 10.",
        )
    }),
    ("23514", "ck_event_polls_selection_bounds", || {
        AppError::validation(
            "max_selections",
            "range",
            "Multi-choice polls must allow 2 to 10 selections; single-choice polls allow 1.",
        )
    }),
    ("23514", "ck_event_polls_single_choice_flag", || {
        AppError::validation(
            "allow_multiple",
            "invalid",
            "Single-choice polls cannot allow multiple selections.",
        )
    }),
    ("23514", "ck_event_polls_multi_choice_flag", || {
        AppError::validation(
            "allow_multiple",
            "invalid",
            "Multi-choice polls must allow multiple selections.",
        )
    }),
    ("23514", "ck_event_polls_eligibility", || {
        AppError::validation("eligibility_mode", "invalid", "Invalid eligibility mode.")
    }),
    ("23514", "ck_event_polls_results_visibility", || {
        AppError::validation(
            "results_visibility",
            "invalid",
            "Invalid results visibility mode.",
        )
    }),
    ("23514", "ck_event_polls_explanation", || {
        AppError::validation(
            "explanation",
            "length",
            "Quiz explanation must not exceed 500 characters.",
        )
    }),
    ("23514", "ck_event_polls_quiz_explanation", || {
        AppError::validation(
            "explanation",
            "invalid",
            "Explanations are only supported on quiz polls.",
        )
    }),
    ("23514", "ck_event_polls_status", || {
        AppError::Internal("event_polls status invariant violated".into())
    }),
    ("23514", "ck_event_polls_display_order", || {
        AppError::validation(
            "display_order",
            "range",
            "Display order must be zero or greater.",
        )
    }),
    ("23514", "ck_event_polls_state_version", || {
        AppError::Internal("event_polls state_version invariant violated".into())
    }),
    ("23514", "ck_event_polls_quiz_reveal", || {
        AppError::PollNotQuiz
    }),
    ("23505", "uq_event_poll_options_pid", || {
        AppError::Internal("duplicate event_poll_options pid".into())
    }),
    ("23505", "uq_event_poll_options_poll_order", || {
        AppError::Internal("duplicate event_poll_options display_order".into())
    }),
    ("23505", "uq_event_poll_options_id_poll", || {
        AppError::Internal("duplicate event_poll_options id_poll".into())
    }),
    ("23514", "ck_event_poll_options_label", || {
        AppError::validation(
            "options",
            "length",
            "Poll option labels must be between 1 and 160 characters.",
        )
    }),
    ("23514", "ck_event_poll_options_display_order", || {
        AppError::validation(
            "options",
            "range",
            "Poll must have between 2 and 10 options.",
        )
    }),
    ("23505", "uq_event_poll_vote_submissions_poll_user", || {
        AppError::PollAlreadyVoted
    }),
    ("23505", "uq_event_poll_vote_submissions_id_poll", || {
        AppError::Internal("duplicate event_poll_vote_submissions id_poll".into())
    }),
    ("23514", "ck_poll_vote_submissions_version", || {
        AppError::Internal("event_poll_vote_submissions version invariant violated".into())
    }),
    ("23505", "pk_event_poll_vote_selections", || {
        AppError::validation("option_ids", "duplicate", "Duplicate option selected.")
    }),
    ("23505", "uq_referral_codes_pid", || {
        AppError::Internal("duplicate referral_codes pid".into())
    }),
    ("23505", "uq_referral_codes_global_code", || {
        AppError::ReferralCodeAlreadyExists
    }),
    ("23505", "uq_referral_codes_event_code", || {
        AppError::ReferralCodeAlreadyExists
    }),
    ("23514", "ck_referral_codes_code", || {
        AppError::validation(
            "code",
            "invalid_format",
            "Referral code must be 2-40 chars using lowercase letters, digits, '-' or '_', starting with a letter or digit.",
        )
    }),
    ("23514", "ck_referral_codes_label", || {
        AppError::validation(
            "label",
            "length",
            "Label must be between 2 and 120 characters.",
        )
    }),
    ("23514", "ck_referral_codes_partner_category", || {
        AppError::validation(
            "partner_category",
            "invalid_value",
            "Partner category is invalid.",
        )
    }),
    ("23505", "uq_event_attributions_pid", || {
        AppError::Internal("duplicate event_attributions pid".into())
    }),
    ("23505", "uq_event_attributions_event_user", || {
        AppError::Internal("duplicate event attribution for user".into())
    }),
    ("23514", "ck_event_attributions_source_channel", || {
        AppError::Internal("event_attributions source_channel invariant violated".into())
    }),
    ("23514", "ck_event_attributions_source_key", || {
        AppError::Internal("event_attributions source_key invariant violated".into())
    }),
    ("23514", "ck_event_attributions_self_reported", || {
        AppError::validation(
            "self_reported_source",
            "invalid_value",
            "Self-reported discovery source is invalid.",
        )
    }),
    ("23514", "ck_event_attributions_ref_consistency", || {
        AppError::Internal("event_attributions referral_code consistency invariant violated".into())
    }),
    ("23505", "uq_event_prep_templates_slug", || {
        AppError::Internal("duplicate event_prep_templates slug".into())
    }),
    ("23514", "ck_event_prep_templates_name", || {
        AppError::validation(
            "name",
            "length",
            "Template name must be between 2 and 120 characters.",
        )
    }),
    ("23514", "ck_event_prep_templates_description", || {
        AppError::validation(
            "description",
            "length",
            "Template description must be between 1 and 500 characters.",
        )
    }),
    ("23514", "ck_event_prep_template_items_category", || {
        AppError::validation(
            "category",
            "invalid_value",
            "Invalid prep checklist category.",
        )
    }),
    ("23514", "ck_event_prep_template_items_title", || {
        AppError::validation(
            "title",
            "length",
            "Checklist item title must be between 3 and 160 characters.",
        )
    }),
    ("23514", "ck_event_prep_template_items_notes", || {
        AppError::validation(
            "notes",
            "length",
            "Checklist item notes must be between 1 and 600 characters.",
        )
    }),
    ("23514", "ck_event_prep_template_items_due_offset", || {
        AppError::validation(
            "due_offset_days",
            "range",
            "Due offset days must be between -180 and 60.",
        )
    }),
    (
        "23514",
        "ck_event_prep_template_items_display_order",
        || {
            AppError::validation(
                "display_order",
                "range",
                "Display order must be between 0 and 10000.",
            )
        },
    ),
    ("23514", "ck_event_prep_tasks_category", || {
        AppError::validation(
            "category",
            "invalid_value",
            "Invalid prep checklist category.",
        )
    }),
    ("23514", "ck_event_prep_tasks_title", || {
        AppError::validation(
            "title",
            "length",
            "Prep task title must be between 3 and 160 characters.",
        )
    }),
    ("23514", "ck_event_prep_tasks_notes", || {
        AppError::validation(
            "notes",
            "length",
            "Prep task notes must be between 1 and 600 characters.",
        )
    }),
    ("23514", "ck_event_prep_tasks_status", || {
        AppError::validation("status", "invalid_value", "Invalid prep task status.")
    }),
    ("23514", "ck_event_prep_tasks_display_order", || {
        AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10000.",
        )
    }),
    ("23514", "ck_event_prep_tasks_completed", || {
        AppError::Internal("event_prep_tasks completion invariant violated".into())
    }),
    ("23505", "uq_sponsors_pid", || {
        AppError::Internal("duplicate sponsors pid".into())
    }),
    ("23505", "uq_sponsors_name_active", || {
        AppError::SponsorNameTaken
    }),
    ("23514", "ck_sponsors_name", || {
        AppError::validation(
            "name",
            "length",
            "Sponsor name must be between 2 and 120 characters.",
        )
    }),
    ("23514", "ck_sponsors_name_folded", || {
        AppError::Internal("sponsors name_folded invariant violated".into())
    }),
    ("23514", "ck_sponsors_description", || {
        AppError::validation(
            "description",
            "length",
            "Description must not exceed 600 characters.",
        )
    }),
    ("23514", "ck_sponsors_website_url", || {
        AppError::validation(
            "website_url",
            "https_required",
            "Website URL must use https:// and be at most 500 characters.",
        )
    }),
    ("23514", "ck_sponsors_promo_url", || {
        AppError::validation(
            "promo_url",
            "https_required",
            "Promo URL must use https:// and be at most 500 characters.",
        )
    }),
    ("23514", "ck_sponsors_promo_label", || {
        AppError::validation(
            "promo_label",
            "length",
            "Promo label must be between 2 and 60 characters.",
        )
    }),
    ("23514", "ck_sponsors_promo_pair", || {
        AppError::validation(
            "promo_label",
            "promo_url_required",
            "Promo label requires a promo URL.",
        )
    }),
    ("23514", "ck_sponsors_community_tier", || {
        AppError::validation(
            "community_partner_tier",
            "invalid_value",
            "Community partner tier is required when marked as a community partner.",
        )
    }),
    ("23514", "ck_sponsors_community_display_order", || {
        AppError::validation(
            "community_display_order",
            "range",
            "Display order must be between 0 and 10000.",
        )
    }),
    ("23514", "ck_sponsors_status", || {
        AppError::Internal("sponsors status invariant violated".into())
    }),
    ("23514", "ck_sponsors_logo_version", || {
        AppError::Internal("sponsors logo_version invariant violated".into())
    }),
    ("23514", "ck_sponsors_archived_consistency", || {
        AppError::Internal("sponsors archived_at invariant violated".into())
    }),
    ("23505", "uq_sponsor_logos_pid", || {
        AppError::Internal("duplicate sponsor_logos pid".into())
    }),
    ("23505", "uq_sponsor_logos_object_key", || {
        AppError::Internal("duplicate sponsor_logos object_key".into())
    }),
    ("23505", "uq_sponsor_logos_active", || {
        AppError::ConcurrentUploadInProgress
    }),
    ("23505", "uq_sponsor_logos_pending", || {
        AppError::ConcurrentUploadInProgress
    }),
    ("23505", "uq_event_sponsors_pid", || {
        AppError::Internal("duplicate event_sponsors pid".into())
    }),
    ("23505", "uq_event_sponsors_event_sponsor", || {
        AppError::SponsorAlreadyAttached
    }),
    ("23514", "ck_event_sponsors_tier", || {
        AppError::validation("tier", "invalid_value", "Invalid sponsor tier.")
    }),
    ("23514", "ck_event_sponsors_display_order", || {
        AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10000.",
        )
    }),
    ("23514", "ck_event_sponsors_custom_note", || {
        AppError::validation(
            "custom_note",
            "length",
            "Custom note must be between 1 and 240 characters.",
        )
    }),
    ("23514", "ck_event_sponsors_override_promo_url", || {
        AppError::validation(
            "override_promo_url",
            "https_required",
            "Promo URL override must use https:// and be at most 500 characters.",
        )
    }),
    ("23514", "ck_event_sponsors_override_promo_label", || {
        AppError::validation(
            "override_promo_label",
            "length",
            "Promo label override must be between 2 and 60 characters.",
        )
    }),
    ("23514", "ck_event_sponsors_override_promo_pair", || {
        AppError::validation(
            "override_promo_label",
            "promo_url_required",
            "Promo label override requires an override promo URL.",
        )
    }),
    ("23505", "uq_event_volunteer_roles_pid", || {
        AppError::Internal("duplicate event_volunteer_roles pid".into())
    }),
    ("23505", "uq_event_volunteer_roles_id_event", || {
        AppError::Internal("duplicate event_volunteer_roles (id, event_id)".into())
    }),
    ("23514", "ck_event_volunteer_roles_title", || {
        AppError::validation(
            "title",
            "length",
            "Role title must be between 1 and 120 characters.",
        )
    }),
    ("23514", "ck_event_volunteer_roles_description", || {
        AppError::validation(
            "description",
            "length",
            "Role description must not exceed 2000 characters.",
        )
    }),
    ("23514", "ck_event_volunteer_roles_capacity", || {
        AppError::validation(
            "capacity",
            "range",
            "Volunteer role capacity must be between 1 and 500.",
        )
    }),
    ("23514", "ck_event_volunteer_roles_approved_bounds", || {
        AppError::CapacityBelowApprovedVolunteers
    }),
    ("23514", "ck_event_volunteer_roles_status", || {
        AppError::validation(
            "status",
            "invalid_status",
            "Volunteer role status must be 'open', 'closed', or 'archived'.",
        )
    }),
    ("23514", "ck_event_volunteer_roles_display_order", || {
        AppError::validation(
            "display_order",
            "range",
            "Display order must be between 0 and 10000.",
        )
    }),
    ("23505", "uq_event_volunteer_assignments_pid", || {
        AppError::Internal("duplicate event_volunteer_assignments pid".into())
    }),
    ("23503", "fk_event_volunteer_assignments_role_event", || {
        AppError::VolunteerRoleNotFound
    }),
    ("23514", "ck_event_volunteer_assignments_status", || {
        AppError::Internal("event_volunteer_assignments status invariant violated".into())
    }),
    ("23514", "ck_event_volunteer_assignments_motivation", || {
        AppError::validation(
            "motivation",
            "length",
            "Motivation note must not exceed 2000 characters.",
        )
    }),
    (
        "23514",
        "ck_event_volunteer_assignments_briefing_note",
        || {
            AppError::validation(
                "briefing_note",
                "length",
                "Briefing note must not exceed 2000 characters.",
            )
        },
    ),
    (
        "23514",
        "ck_event_volunteer_assignments_reviewer_not_self",
        || AppError::SelfReviewForbidden,
    ),
    ("23505", "uq_event_volunteer_active_per_user", || {
        AppError::VolunteerAlreadyApplied
    }),
    ("23505", "uq_community_resources_pid", || {
        AppError::Internal("duplicate community_resources pid".into())
    }),
    ("23505", "uq_resource_reports_pid", || {
        AppError::Internal("duplicate community_resource_reports pid".into())
    }),
    ("23505", "uq_resource_reports_open_per_user", || {
        AppError::DuplicateOpenReport
    }),
    ("23514", "ck_community_resources_title", || {
        AppError::validation(
            "title",
            "length",
            "Title must be between 3 and 180 characters.",
        )
    }),
    ("23514", "ck_community_resources_description", || {
        AppError::validation(
            "description",
            "length",
            "Description must not exceed 2000 characters.",
        )
    }),
    ("23514", "ck_community_resources_kind", || {
        AppError::validation(
            "resource_kind",
            "invalid_value",
            "Resource kind must be guide or external_link.",
        )
    }),
    ("23514", "ck_community_resources_url", || {
        AppError::validation(
            "url",
            "https_required",
            "Resource URL must use https:// and be at most 1024 characters.",
        )
    }),
    ("23514", "ck_community_resources_tags", || {
        AppError::validation("tags", "too_many_items", "A maximum of 8 tags is allowed.")
    }),
    ("23514", "ck_community_resources_status", || {
        AppError::validation(
            "status",
            "invalid_value",
            "Status must be published or archived.",
        )
    }),
    ("23514", "ck_community_resources_health_status", || {
        AppError::validation(
            "health_status",
            "invalid_value",
            "Health status must be healthy, needs_review, outdated, or broken.",
        )
    }),
    ("23514", "ck_resource_reports_source_kind", || {
        AppError::validation(
            "source_kind",
            "invalid_value",
            "Unsupported resource source kind.",
        )
    }),
    ("23514", "ck_resource_reports_reason", || {
        AppError::validation("reason", "invalid_value", "Invalid report reason.")
    }),
    ("23514", "ck_resource_reports_details", || {
        AppError::validation(
            "details",
            "length",
            "Report details must not exceed 500 characters.",
        )
    }),
    ("23514", "ck_resource_reports_status", || {
        AppError::validation("status", "invalid_value", "Invalid report status.")
    }),
    ("23514", "ck_resource_reports_resolution_note", || {
        AppError::validation(
            "resolution_note",
            "length",
            "Resolution note must not exceed 500 characters.",
        )
    }),
    // Multi-account: a concurrent membership change raced this one (ADR-multi-account 3.12).
    ("23505", "uq_account_session_group_members_session", || {
        AppError::AccountGroupChanged
    }),
    (
        "23505",
        "uq_account_session_group_members_group_user",
        || AppError::AccountGroupChanged,
    ),
    (
        "23505",
        "uq_account_session_group_members_group_slot",
        || AppError::AccountGroupChanged,
    ),
    ("23505", "uq_contribution_rules_kind_effective_from", || {
        AppError::ContributionRuleVersionExists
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

/// Response layer for `Hooks::after_routes`: guarantees `Retry-After` on 503 and any `429`
/// response without an explicit `Retry-After`, plus `Cache-Control: no-store` on `429`.
pub async fn retry_after_headers(response: axum::response::Response) -> axum::response::Response {
    let mut response = retry_after_on_503(response).await;
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        if !response
            .headers()
            .contains_key(axum::http::header::RETRY_AFTER)
        {
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("1"),
            );
        }
        response.headers_mut().insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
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
                AppError::RegistrationRevoked {
                    registration_id: None,
                },
                StatusCode::CONFLICT,
                "registration_revoked",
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
                AppError::MaterialsWindowClosed,
                StatusCode::CONFLICT,
                "materials_window_closed",
            ),
            (
                AppError::SeatAlreadyReleased,
                StatusCode::CONFLICT,
                "seat_already_released",
            ),
            (
                AppError::ReconfirmationWindowClosed,
                StatusCode::CONFLICT,
                "reconfirmation_window_closed",
            ),
            (
                AppError::ReconfirmationNotOpen,
                StatusCode::CONFLICT,
                "reconfirmation_not_open",
            ),
            (
                AppError::ReconfirmationPolicyLocked,
                StatusCode::CONFLICT,
                "reconfirmation_policy_locked",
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
                AppError::FeedbackDigestUnavailable {
                    reason: "event_not_ended",
                },
                StatusCode::CONFLICT,
                "feedback_digest_unavailable",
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
                AppError::KioskSessionLocked,
                StatusCode::FORBIDDEN,
                "kiosk_session_locked",
            ),
            (
                AppError::InvalidAccountContext,
                StatusCode::BAD_REQUEST,
                "invalid_account_context",
            ),
            (
                AppError::AccountContextMismatch {
                    reason: "identity_changed",
                },
                StatusCode::CONFLICT,
                "account_context_mismatch",
            ),
            (
                AppError::AccountGroupChanged,
                StatusCode::CONFLICT,
                "account_group_changed",
            ),
            (
                AppError::AccountGroupInvalid,
                StatusCode::UNAUTHORIZED,
                "account_group_invalid",
            ),
            (
                AppError::AccountGroupInSync,
                StatusCode::CONFLICT,
                "account_group_in_sync",
            ),
            (
                AppError::MultiAccountDisabled,
                StatusCode::FORBIDDEN,
                "multi_account_disabled",
            ),
            (
                AppError::AccountNotFound,
                StatusCode::NOT_FOUND,
                "account_not_found",
            ),
            (
                AppError::AccountUnavailable {
                    reason: "suspended",
                },
                StatusCode::FORBIDDEN,
                "account_unavailable",
            ),
            (
                AppError::AccountReauthRequired {
                    reason: "privileged",
                    account_id: Uuid::nil(),
                    allowed_methods: vec!["password"],
                },
                StatusCode::FORBIDDEN,
                "account_reauth_required",
            ),
            (
                AppError::AccountJoinReauthRequired {
                    account_id: Uuid::nil(),
                },
                StatusCode::CONFLICT,
                "account_reauth_required",
            ),
            (
                AppError::AccountLimitReached,
                StatusCode::CONFLICT,
                "account_limit_reached",
            ),
            (
                AppError::ReauthAccountMismatch,
                StatusCode::CONFLICT,
                "reauth_account_mismatch",
            ),
            (
                AppError::KioskRequiresSingleAccount,
                StatusCode::CONFLICT,
                "kiosk_requires_single_account",
            ),
            (
                AppError::KioskManualLookupDisabled,
                StatusCode::FORBIDDEN,
                "kiosk_manual_lookup_disabled",
            ),
            (
                AppError::KioskBadgePrintDisabled,
                StatusCode::FORBIDDEN,
                "kiosk_badge_print_disabled",
            ),
            (
                AppError::InvalidKioskPin,
                StatusCode::UNAUTHORIZED,
                "invalid_kiosk_pin",
            ),
            (
                AppError::KioskUnlockCooldown {
                    retry_after_seconds: 180,
                },
                StatusCode::TOO_MANY_REQUESTS,
                "kiosk_unlock_cooldown",
            ),
            (
                AppError::EventNotOpenForKiosk,
                StatusCode::CONFLICT,
                "event_not_open_for_kiosk",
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
        let d = detail(AppError::RegistrationRevoked {
            registration_id: Some(id),
        });
        assert_eq!(d.error.as_deref(), Some("registration_revoked"));
        assert_eq!(d.errors, Some(json!({ "registration_id": id })));
        assert!(detail(AppError::RegistrationRevoked {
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
            Some("The request could not be completed.")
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
                | "ck_events_approved_speaker_count_nonneg"
                | "ck_events_registered_count_nonneg"
                | "ck_events_finalized_pair"
                | "ck_event_participations_cancelled_from_status"
                | "ck_event_participations_cancelled_by"
                | "ck_event_participations_cancel_log_status"
                | "ck_outbox_events_type"
                | "ck_outbox_events_fanout_bound"
                | "ck_email_notifications_type"
                | "ck_admin_audit_logs_action"
                | "ck_admin_audit_logs_action_target_pair"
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
                | "uq_event_series_pid"
                | "uq_event_participation_restrictions_pid"
                | "ck_epr_source_type"
                | "ck_epr_status"
                | "ck_epr_lift_pair"
                | "ck_event_tickets_status"
                | "ck_event_tickets_invalidation_pair"
                | "ck_event_tickets_no_reactivation"
                | "ck_attendee_applications_approved_pair"
                | "ck_attendee_applications_approval_note"
                | "ck_attendee_applications_reviewed_from_status"
                | "ck_speaker_submissions_approved_pair"
                | "ck_speaker_submissions_approval_note"
                | "ck_speaker_submissions_reviewed_from_status"
                | "uq_lucky_draw_prizes_pid"
                | "uq_lucky_draw_winners_pid"
                | "uq_lucky_draw_winners_prize_user"
                | "uq_lucky_draw_winners_request_slot"
                | "ck_lucky_draw_winners_round_number"
                | "ck_lucky_draw_winners_slot_index"
                | "ck_lucky_draw_winners_pool_size"
                | "ck_lucky_draw_winners_status"
                | "ck_lucky_draw_winners_claimed_pair"
                | "ck_lucky_draw_winners_forfeited_pair"
                | "uq_lab_checklist_templates_pid"
                | "ck_lab_checklist_templates_status"
                | "uq_lab_checklist_template_items_pid"
                | "uq_lab_checklist_template_items_order"
                | "ck_lab_checklist_template_items_display_order"
                | "uq_event_lab_checklist_items_pid"
                | "ck_event_lab_checklist_items_status"
                | "ck_event_lab_checklist_items_display_order"
                | "uq_event_directory_opt_ins_pid"
                | "uq_event_directory_opt_ins_event_user"
                | "uq_event_polls_pid"
                | "uq_event_polls_id_event"
                | "ck_event_polls_status"
                | "ck_event_polls_state_version"
                | "uq_event_poll_options_pid"
                | "uq_event_poll_options_poll_order"
                | "uq_event_poll_options_id_poll"
                | "uq_event_poll_vote_submissions_id_poll"
                | "ck_poll_vote_submissions_version"
                | "uq_referral_codes_pid"
                | "uq_event_attributions_pid"
                | "uq_event_attributions_event_user"
                | "ck_event_attributions_source_channel"
                | "ck_event_attributions_source_key"
                | "ck_event_attributions_ref_consistency"
                | "uq_event_prep_templates_slug"
                | "ck_event_prep_tasks_completed"
                | "uq_sponsors_pid"
                | "ck_sponsors_name_folded"
                | "ck_sponsors_status"
                | "ck_sponsors_logo_version"
                | "ck_sponsors_archived_consistency"
                | "uq_sponsor_logos_pid"
                | "uq_sponsor_logos_object_key"
                | "uq_event_sponsors_pid"
                | "uq_event_volunteer_roles_pid"
                | "uq_event_volunteer_roles_id_event"
                | "uq_event_volunteer_assignments_pid"
                | "ck_event_volunteer_assignments_status"
                | "uq_community_resources_pid"
                | "uq_resource_reports_pid" => StatusCode::INTERNAL_SERVER_ERROR,
                "fk_event_volunteer_assignments_role_event" => StatusCode::NOT_FOUND,
                "ck_event_volunteer_assignments_reviewer_not_self" => StatusCode::FORBIDDEN,
                "ck_attendee_applications_reason"
                | "ck_attendee_applications_note"
                | "ck_account_verification_audits_reason"
                | "ck_speaker_submissions_session_bounds"
                | "ck_speaker_submissions_session_room_len"
                | "ck_speaker_submissions_display_order_range"
                | "ck_event_feedbacks_rating"
                | "ck_event_feedbacks_comment"
                | "ck_speaker_session_feedbacks_rating"
                | "ck_speaker_session_feedbacks_comment"
                | "ck_events_venue_capacity_limit"
                | "ck_events_venue_capacity_limit_range"
                | "ck_events_registration_window"
                | "ck_events_speaker_deadline_order"
                | "ck_events_selection_criteria_note"
                | "ck_speaker_submissions_private_notes"
                | "ck_event_participations_cancel_reason"
                | "ck_users_occupation_status"
                | "ck_users_cloud_experience_band"
                | "ck_users_headline_len"
                | "ck_users_default_speaker_bio_len"
                | "ck_users_github_url"
                | "ck_users_linkedin_url"
                | "ck_users_website_url"
                | "ck_users_facebook_url"
                | "ck_events_recap_markdown_len"
                | "ck_events_recording_url"
                | "ck_speaker_submissions_recording_url"
                | "ck_speaker_submissions_repo_url"
                | "ck_event_intake_questions_label"
                | "ck_event_intake_questions_help_text"
                | "ck_event_intake_questions_field_type"
                | "ck_event_intake_questions_options"
                | "ck_event_intake_questions_display_order"
                | "ck_attendee_application_answers_value_shape"
                | "ck_event_series_slug"
                | "ck_event_series_title"
                | "ck_event_series_description"
                | "ck_event_series_region"
                | "ck_events_topic_tags"
                | "ck_notification_preferences_scope"
                | "ck_notification_preferences_topic_tag"
                | "ck_co_speakers_bio"
                | "ck_event_questions_body"
                | "uq_user_passkeys_cred_id"
                | "uq_user_passkeys_cred_b64url"
                | "ck_users_password_nonempty"
                | "ck_user_passkeys_nickname"
                | "ck_community_topic_requests_title"
                | "ck_community_topic_requests_description"
                | "ck_community_topic_requests_moderation_note"
                | "ck_community_topic_speaker_interests_note"
                | "ck_event_reactions_kind"
                | "ck_event_venue_maps_title"
                | "ck_event_venue_maps_dims"
                | "ck_event_presence_surface"
                | "ck_ui_hint_key"
                | "ck_epr_reason"
                | "ck_epr_lift_reason"
                | "ck_event_tickets_invalidation_reason"
                | "ck_lucky_draw_prizes_title"
                | "ck_lucky_draw_prizes_description"
                | "ck_lucky_draw_prizes_quantity"
                | "ck_lucky_draw_prizes_display_order"
                | "ck_lucky_draw_winners_forfeit_reason"
                | "ck_lab_checklist_templates_name"
                | "ck_lab_checklist_templates_description"
                | "ck_lab_checklist_template_items_title"
                | "ck_lab_checklist_template_items_description"
                | "ck_lab_checklist_template_items_category"
                | "ck_lab_checklist_template_items_resource_url"
                | "ck_lab_checklist_template_items_resource_label"
                | "ck_lab_checklist_template_items_estimated_minutes"
                | "ck_event_lab_checklist_items_title"
                | "ck_event_lab_checklist_items_description"
                | "ck_event_lab_checklist_items_category"
                | "ck_event_lab_checklist_items_resource_url"
                | "ck_event_lab_checklist_items_resource_label"
                | "ck_event_lab_checklist_items_estimated_minutes"
                | "ck_users_technical_interests_len"
                | "ck_event_directory_opt_ins_tags_len"
                | "ck_event_directory_opt_ins_note"
                | "ck_event_polls_question"
                | "ck_event_polls_description"
                | "ck_event_polls_kind"
                | "ck_event_polls_max_selections"
                | "ck_event_polls_selection_bounds"
                | "ck_event_polls_single_choice_flag"
                | "ck_event_polls_multi_choice_flag"
                | "ck_event_polls_eligibility"
                | "ck_event_polls_results_visibility"
                | "ck_event_polls_explanation"
                | "ck_event_polls_quiz_explanation"
                | "ck_event_polls_display_order"
                | "ck_event_poll_options_label"
                | "ck_event_poll_options_display_order"
                | "pk_event_poll_vote_selections"
                | "ck_referral_codes_code"
                | "ck_referral_codes_label"
                | "ck_referral_codes_partner_category"
                | "ck_event_attributions_self_reported"
                | "ck_event_prep_templates_name"
                | "ck_event_prep_templates_description"
                | "ck_event_prep_template_items_category"
                | "ck_event_prep_template_items_title"
                | "ck_event_prep_template_items_notes"
                | "ck_event_prep_template_items_due_offset"
                | "ck_event_prep_template_items_display_order"
                | "ck_event_prep_tasks_category"
                | "ck_event_prep_tasks_title"
                | "ck_event_prep_tasks_notes"
                | "ck_event_prep_tasks_status"
                | "ck_event_prep_tasks_display_order"
                | "ck_sponsors_name"
                | "ck_sponsors_description"
                | "ck_sponsors_website_url"
                | "ck_sponsors_promo_url"
                | "ck_sponsors_promo_label"
                | "ck_sponsors_promo_pair"
                | "ck_sponsors_community_tier"
                | "ck_sponsors_community_display_order"
                | "ck_event_sponsors_tier"
                | "ck_event_sponsors_display_order"
                | "ck_event_sponsors_custom_note"
                | "ck_event_sponsors_override_promo_url"
                | "ck_event_sponsors_override_promo_label"
                | "ck_event_sponsors_override_promo_pair"
                | "ck_event_volunteer_roles_title"
                | "ck_event_volunteer_roles_description"
                | "ck_event_volunteer_roles_capacity"
                | "ck_event_volunteer_roles_status"
                | "ck_event_volunteer_roles_display_order"
                | "ck_event_volunteer_assignments_motivation"
                | "ck_event_volunteer_assignments_briefing_note"
                | "ck_community_resources_title"
                | "ck_community_resources_description"
                | "ck_community_resources_kind"
                | "ck_community_resources_url"
                | "ck_community_resources_tags"
                | "ck_community_resources_status"
                | "ck_community_resources_health_status"
                | "ck_resource_reports_source_kind"
                | "ck_resource_reports_reason"
                | "ck_resource_reports_details"
                | "ck_resource_reports_status"
                | "ck_resource_reports_resolution_note" => StatusCode::BAD_REQUEST,
                "uq_user_step_up_proofs_token_hash" => StatusCode::UNAUTHORIZED,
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
            ("23505", "uq_speaker_submission_fallbacks_submission"),
            ("23505", "uq_speaker_submission_fallbacks_participation"),
            ("23514", "ck_speaker_submission_fallbacks_reason"),
            ("23505", "uq_approval_priority_audits_participation"),
            ("23514", "ck_approval_priority_audits_reason"),
            ("23514", "ck_extra_slot_grant_reason"),
            ("23514", "ck_extra_slot_fifo_override"),
            ("23514", "ck_extra_slot_revoke_metadata"),
            ("23505", "uq_attendee_applications_source_submission"),
            ("23514", "ck_attendee_applications_source_type"),
            ("23514", "ck_attendee_applications_source_pair"),
            ("23514", "ck_attendee_applications_override_reason"),
            ("23514", "ck_aa_approval_override_consistency"),
            ("23514", "ck_event_capacity_audits_reason"),
            ("23514", "ck_events_extra_registered_nonneg"),
            ("23514", "ck_events_allocated_extra_nonneg"),
            ("23514", "ck_event_participations_capacity_source"),
            ("23514", "ck_events_general_registered_nonneg"),
            ("23514", "ck_events_registered_count_total"),
            ("23514", "ck_extra_slot_status"),
            ("23514", "ck_extra_slot_lifecycle_timestamps"),
            ("23514", "ck_extra_slot_self_grant_forbidden"),
            (
                "23514",
                "ck_speaker_submission_fallbacks_intake_answers_array",
            ),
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
            "ck_events_registered_count_nonneg",
            "ck_events_finalized_pair",
            "ck_event_participations_cancelled_from_status",
            "ck_event_participations_cancelled_by",
            "ck_event_participations_cancel_log_status",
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

        let d = detail(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(148),
            venue_capacity_limit: Some(150),
            global_max_venue_capacity: Some(100_000),
        });
        assert_eq!(d.error.as_deref(), Some("capacity_exceeds_venue_limit"));
        assert_eq!(
            d.errors,
            Some(json!({
                "requested_capacity": 148,
                "venue_capacity_limit": 150,
                "global_max_venue_capacity": 100_000
            }))
        );

        let d = detail(AppError::CapacityBelowRegistrationsDetail {
            requested_capacity: 45,
            registered_count: 53,
        });
        assert_eq!(d.error.as_deref(), Some("capacity_below_registrations"));
        assert_eq!(
            d.errors,
            Some(json!({
                "requested_capacity": 45,
                "registered_count": 53
            }))
        );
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
            (
                AppError::CheckInWindowClosed,
                StatusCode::CONFLICT,
                "check_in_window_closed",
            ),
            (
                AppError::TakedownAlreadyPending,
                StatusCode::CONFLICT,
                "takedown_already_pending",
            ),
            (
                AppError::TakedownAlreadyResolved,
                StatusCode::CONFLICT,
                "takedown_already_resolved",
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

        let pq = AppError::PhotoQuotaExceeded { limit: 100 };
        assert_eq!(pq.status(), StatusCode::CONFLICT);
        assert_eq!(pq.code(), "photo_quota_exceeded");
        let d = detail(pq);
        assert_eq!(d.error.as_deref(), Some("photo_quota_exceeded"));
        assert_eq!(d.errors, Some(json!({ "limit": 100 })));

        for (err, expected_status, expected_code) in [
            (
                AppError::PollNotFound,
                StatusCode::NOT_FOUND,
                "poll_not_found",
            ),
            (
                AppError::PollAnonymous,
                StatusCode::FORBIDDEN,
                "poll_anonymous",
            ),
            (AppError::PollNotOpen, StatusCode::CONFLICT, "poll_not_open"),
            (
                AppError::PollAlreadyVoted,
                StatusCode::CONFLICT,
                "poll_already_voted",
            ),
            (
                AppError::PollAlreadyOpenedImmutable,
                StatusCode::CONFLICT,
                "poll_already_opened_immutable",
            ),
            (AppError::PollNotQuiz, StatusCode::CONFLICT, "poll_not_quiz"),
        ] {
            assert_eq!(err.status(), expected_status);
            assert_eq!(err.code(), expected_code);
            let d = detail(err);
            assert_eq!(d.error.as_deref(), Some(expected_code));
            assert!(d.errors.is_none());
        }

        let ineligible = detail(AppError::PollIneligible {
            reason: "check_in_required",
        });
        assert_eq!(ineligible.error.as_deref(), Some("poll_ineligible"));
        assert_eq!(
            ineligible.errors,
            Some(json!({ "reason": "check_in_required" }))
        );

        let limit = detail(AppError::PollLimitReached { limit: 50 });
        assert_eq!(limit.error.as_deref(), Some("poll_limit_reached"));
        assert_eq!(limit.errors, Some(json!({ "limit": 50 })));

        let engagement = AppError::LiveEngagementDisabled;
        assert_eq!(engagement.status(), StatusCode::FORBIDDEN);
        let d = detail(engagement);
        assert_eq!(d.error.as_deref(), Some("live_engagement_disabled"));
        assert!(d.errors.is_none());

        let closed = AppError::LiveInteractionClosed { reason: "ended" };
        assert_eq!(closed.status(), StatusCode::CONFLICT);
        let d = detail(closed);
        assert_eq!(d.error.as_deref(), Some("live_interaction_closed"));
        assert_eq!(d.errors, Some(json!({ "reason": "ended" })));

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
        assert_eq!(invalid_q.error.as_deref(), Some("invalid_intake_questions"));
        assert_eq!(invalid_q.errors, Some(json!({ "question_ids": [qid] })));
    }

    #[test]
    fn lucky_draw_errors_map_to_conflict_and_structured_fields() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            match loco_rs::Error::from(err) {
                loco_rs::Error::CustomError(_, detail) => detail,
                other => panic!("expected CustomError, got {other:?}"),
            }
        }
        for (err, code) in [
            (
                AppError::EventNotEligibleForDraw,
                "event_not_eligible_for_draw",
            ),
            (AppError::PrizeQuantityFilled, "prize_quantity_filled"),
            (AppError::NoEligibleParticipants, "no_eligible_participants"),
            (AppError::PrizeHasWinners, "prize_has_winners"),
            (AppError::WinnerAlreadyForfeited, "winner_already_forfeited"),
        ] {
            assert_eq!(err.status(), StatusCode::CONFLICT);
            assert_eq!(err.code(), code);
        }
        let insufficient = detail(AppError::InsufficientEligibleParticipants {
            requested: 5,
            available: 2,
        });
        assert_eq!(
            insufficient.error.as_deref(),
            Some("insufficient_eligible_participants")
        );
        assert_eq!(
            insufficient.errors,
            Some(json!({ "requested": 5, "available": 2 }))
        );
        let below_won = detail(AppError::QuantityBelowWonCount {
            active_winner_count: 3,
        });
        assert_eq!(below_won.error.as_deref(), Some("quantity_below_won_count"));
        assert_eq!(below_won.errors, Some(json!({ "active_winner_count": 3 })));
    }

    #[test]
    fn attribution_errors_map_to_expected_statuses_and_codes() {
        assert_eq!(
            AppError::ReferralCodeNotFound.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            AppError::ReferralCodeNotFound.code(),
            "referral_code_not_found"
        );
        assert_eq!(
            AppError::ReferralCodeAlreadyExists.status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            AppError::ReferralCodeAlreadyExists.code(),
            "referral_code_already_exists"
        );
    }

    #[test]
    fn event_prep_errors_map_to_expected_statuses_and_codes() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            match loco_rs::Error::from(err) {
                loco_rs::Error::CustomError(_, detail) => detail,
                other => panic!("expected CustomError, got {other:?}"),
            }
        }
        for (err, expected_status, expected_code) in [
            (
                AppError::PrepTemplateNotFound,
                StatusCode::NOT_FOUND,
                "prep_template_not_found",
            ),
            (
                AppError::PrepTemplateArchived,
                StatusCode::CONFLICT,
                "prep_template_archived",
            ),
            (
                AppError::PrepTemplateAlreadyApplied,
                StatusCode::CONFLICT,
                "prep_template_already_applied",
            ),
            (
                AppError::PrepTaskNotFound,
                StatusCode::NOT_FOUND,
                "prep_task_not_found",
            ),
            (
                AppError::InvalidPrepAssignee,
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_prep_assignee",
            ),
        ] {
            assert_eq!(err.status(), expected_status);
            assert_eq!(err.code(), expected_code);
        }

        let limit = detail(AppError::PrepTaskLimitReached { limit: 150 });
        assert_eq!(limit.error.as_deref(), Some("prep_task_limit_reached"));
        assert_eq!(limit.errors, Some(json!({ "limit": 150 })));

        for (err, expected_status, expected_code) in [
            (
                AppError::VolunteerRoleNotFound,
                StatusCode::NOT_FOUND,
                "volunteer_role_not_found",
            ),
            (
                AppError::VolunteerAssignmentNotFound,
                StatusCode::NOT_FOUND,
                "volunteer_assignment_not_found",
            ),
            (
                AppError::VolunteerRoleClosed,
                StatusCode::CONFLICT,
                "volunteer_role_closed",
            ),
            (
                AppError::VolunteerRoleFull,
                StatusCode::CONFLICT,
                "volunteer_role_full",
            ),
            (
                AppError::VolunteerAlreadyApplied,
                StatusCode::CONFLICT,
                "volunteer_already_applied",
            ),
            (
                AppError::CapacityBelowApprovedVolunteers,
                StatusCode::CONFLICT,
                "capacity_below_approved_volunteers",
            ),
            (
                AppError::SelfReviewForbidden,
                StatusCode::FORBIDDEN,
                "self_review_forbidden",
            ),
        ] {
            assert_eq!(err.status(), expected_status);
            assert_eq!(err.code(), expected_code);
        }

        let role_limit = detail(AppError::VolunteerRoleLimitReached { limit: 30 });
        assert_eq!(
            role_limit.error.as_deref(),
            Some("volunteer_role_limit_reached")
        );
        assert_eq!(role_limit.errors, Some(json!({ "limit": 30 })));
    }

    #[test]
    fn contribution_errors_map_to_expected_statuses_codes_and_details() {
        fn detail(err: AppError) -> loco_rs::controller::ErrorDetail {
            match loco_rs::Error::from(err) {
                loco_rs::Error::CustomError(_, detail) => detail,
                other => panic!("expected CustomError, got {other:?}"),
            }
        }
        let cases = [
            (
                AppError::ContributionCapabilityRequired {
                    capability: "contributions.manage",
                },
                StatusCode::FORBIDDEN,
                "contribution_capability_required",
                Some(json!({ "capability": "contributions.manage" })),
            ),
            (
                AppError::ContributionSelfAdjustmentForbidden,
                StatusCode::FORBIDDEN,
                "contribution_self_adjustment_forbidden",
                None,
            ),
            (
                AppError::ContributionTotalNegative { total_after: -5 },
                StatusCode::CONFLICT,
                "contribution_total_negative",
                Some(json!({ "total_after": -5 })),
            ),
            (
                AppError::ContributionEntryNotReversible {
                    reason: "already_reversed",
                },
                StatusCode::CONFLICT,
                "contribution_entry_not_reversible",
                Some(json!({ "reason": "already_reversed" })),
            ),
            (
                AppError::ContributionAlreadyAwarded,
                StatusCode::CONFLICT,
                "contribution_already_awarded",
                None,
            ),
            (
                AppError::ContributionEventNotCompleted,
                StatusCode::CONFLICT,
                "contribution_event_not_completed",
                None,
            ),
            (
                AppError::ContributionSourceNotEntitled {
                    condition: "anonymous_question",
                },
                StatusCode::CONFLICT,
                "contribution_source_not_entitled",
                Some(json!({ "condition": "anonymous_question" })),
            ),
            (
                AppError::ContributionKindNotAllowed {
                    kind: "event_attendance",
                },
                StatusCode::BAD_REQUEST,
                "contribution_kind_not_allowed",
                Some(json!({ "kind": "event_attendance" })),
            ),
            (
                AppError::IdempotencyKeyReused,
                StatusCode::CONFLICT,
                "idempotency_key_reused",
                None,
            ),
            (
                AppError::BulkPreviewStale {
                    preview: json!({ "preview_hash": "a" }),
                },
                StatusCode::CONFLICT,
                "bulk_preview_stale",
                Some(json!({ "preview": { "preview_hash": "a" } })),
            ),
            (
                AppError::RescorePreviewStale {
                    preview: json!({ "preview_hash": "b" }),
                },
                StatusCode::CONFLICT,
                "rescore_preview_stale",
                Some(json!({ "preview": { "preview_hash": "b" } })),
            ),
            (
                AppError::RescoreTooLarge { limit: 10_000 },
                StatusCode::CONFLICT,
                "rescore_too_large",
                Some(json!({ "limit": 10_000 })),
            ),
            (
                AppError::ContributionRuleVersionExists,
                StatusCode::CONFLICT,
                "contribution_rule_version_exists",
                None,
            ),
            (
                AppError::ContributionSourceNotFound,
                StatusCode::NOT_FOUND,
                "contribution_source_not_found",
                None,
            ),
            (
                AppError::EvidenceNotFound,
                StatusCode::NOT_FOUND,
                "evidence_not_found",
                None,
            ),
            (
                AppError::LeaderboardRolloutIncomplete {
                    missing: vec!["backfill_apply"],
                    drift: json!({}),
                },
                StatusCode::CONFLICT,
                "leaderboard_rollout_incomplete",
                Some(json!({ "missing": ["backfill_apply"], "drift": {} })),
            ),
            (
                AppError::ContributionEvidencePayloadTooLarge,
                StatusCode::PAYLOAD_TOO_LARGE,
                "contribution_evidence_payload_too_large",
                None,
            ),
        ];
        for (err, status, code, errors) in cases {
            assert_eq!(err.status(), status, "{code}");
            assert_eq!(err.code(), code);
            let d = detail(err);
            assert_eq!(d.error.as_deref(), Some(code));
            assert_eq!(d.errors, errors, "{code}");
        }
        assert!(CONSTRAINT_ERRORS
            .iter()
            .any(|(state, name, build)| *state == "23505"
                && *name == "uq_contribution_rules_kind_effective_from"
                && build().code() == "contribution_rule_version_exists"));
    }
}
