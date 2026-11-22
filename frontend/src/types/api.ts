// Canonical backend response DTOs generated from Rust (`src/views/*.rs`) via `ts-rs`.
// Regenerate with `cargo test --test ts_bindings -- --test-threads=1` (`tests/ts_bindings.rs`).
export * from './generated';

import type {
  AdminApplicantBrief,
  AdminEmailView,
  AdminEventCapacityView,
  AdminFeedbackAttendeeBriefView,
  AdminFeedbackItemView,
  AdminFeedbackSubmissionBriefView,
  AdminOpsEmailHealthView,
  AdminOpsInvariantsHealthView,
  AdminOpsOutboxHealthView,
  AdminOpsQueueHealthView,
  AdminOpsStorageCleanupHealthView,
  AdminRegistrationEventBrief,
  AdminReviewHintsView,
  AdminUserView,
  AdminVerifyAccountView,
  AnnouncementAudience,
  AttendeeBrief,
  AttendeeSummaryView,
  AttendeeView,
  CheckInActorView,
  CheckInParticipantView,
  CheckInResponseView,
  DownloadUrlView,
  EmailEventView,
  FeedbackDistributionView,
  GrantExtraSlotsResponseView,
  InitUploadView,
  ListResponse,
  LoginResponse,
  MyRegistrationApplicationView,
  PreferenceView,
  PreferencesResponse,
  PromoteNextView,
  PublicProgramSpeakerView,
  RegistrationEventBrief,
  ReviewerView,
  SharedSlideProgramView,
  SubmissionEventView,
  SubmissionFileView,
  TicketEventView,
  TicketParticipantView,
  UnsubscribeView,
  UploadTargetView,
  UserAttendanceEventBriefView,
  UserAttendanceHistoryItemView,
  UserView,
  ViewerParticipationView,
  ViewerView,
  WaitlistItemView,
} from './generated';

// ============================================================================
// Domain Union & Compatibility Aliases (backed by generated contracts)
// ============================================================================

export type UserRole = UserView['role'];
export type UserStatus = UserView['status'];

export type EmailOwnershipStatus = 'proven' | 'unproven';

export type EmailOwnershipPolicyKey =
  | 'require_email_ownership_for_password_reset'
  | 'require_email_ownership_for_event_emails'
  | 'require_mfa_for_admins';

export type AccountVerificationStatus = 'verified' | 'unverified';
export type AccountVerificationMethod = 'email_link' | 'admin_manual' | null;

export type AvatarUploadStatus = 'pending' | 'active' | 'retired';
export type AvatarRetiredReason =
  | 'failed'
  | 'abandoned'
  | 'expired'
  | 'replaced'
  | 'removed'
  | null;

export interface AvatarUploadErrorPayload {
  attempt_id: string;
  upload_expires_at?: string;
  state?: string;
  retry?: string;
}

export interface LoginAuthenticatedResponse extends LoginResponse {
  status?: 'authenticated';
}

export interface LoginMfaRequiredResponse {
  status: 'mfa_required';
  mfa_challenge_token: string;
  expires_in: number;
}

export type LoginFlowOutcome =
  | { status: 'authenticated'; user: UserView }
  | { status: 'mfa_required'; mfaChallengeToken: string; expiresIn: number };

export interface FieldValidationError {
  code: string;
  message: string;
  params?: Record<string, unknown>;
}

export interface ErrorDetailBody {
  error?: string;
  description?: string;
  errors?: Record<string, FieldValidationError[] | unknown>;
}

export type EventStatus = 'draft' | 'published' | 'cancelled' | 'completed';
export type LocationType = 'in_person' | 'online' | 'hybrid';

export type ViewerParticipationType = 'attendee' | 'speaker';
export type EventViewerView = ViewerView;

/**
 * Mirrors backend `participation::is_active_attendee_status` (`waitlisted` | `pending` | `registered`).
 * Used to determine whether an attendee participation blocks submitting a speaker proposal.
 */
export function isActiveAttendeeParticipationStatus(
  status: string | null | undefined,
): boolean {
  return status === 'registered' || status === 'pending' || status === 'waitlisted';
}

export interface AdminEventCapacitySummaryFields {
  venue_capacity_limit?: number | null;
  general_registered_count?: number;
  extra_registered_count?: number;
  total_registered_count?: number;
  allocated_extra_count?: number;
  active_allocated_extra_count?: number;
  effective_capacity?: number;
  eligible_general_pending_count?: number;
  stalled_pending_count?: number;
  stale_pending_count?: number;
  pending_application_count?: number;
  waitlisted_count?: number;
}

export type PublicSpeakerView = PublicProgramSpeakerView;
export type PublicSharedSlideView = SharedSlideProgramView;

export type RegistrationStatus = 'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled';
export type ApplicationSourceType = 'direct' | 'speaker_fallback';
export type CapacitySource = 'general' | 'targeted_extra';
export type LifecycleFilter = 'all' | 'active' | 'expired';
export type QueueCategory = 'direct_pending' | 'promoted_waitlist' | 'targeted_extra';
export type QueueCategoryFilter = 'all' | QueueCategory;
export type PromotionMode =
  | 'auto_fifo'
  | 'admin_fifo'
  | 'admin_override'
  | 'admin_batch'
  | 'targeted_extra';

export type ExtraSlotStatus =
  | 'allocated'
  | 'consumed'
  | 'revoked'
  | 'released_withdrawn'
  | 'released_rejected'
  | 'released_cancelled'
  | 'voided_event_cancelled'
  | 'expired';

export type ExtraSlotStatusFilter = 'all' | 'active' | ExtraSlotStatus;

export type RegistrationEventSummary = RegistrationEventBrief;
export type RegistrationApplicationView = MyRegistrationApplicationView;
export type AttendeeProfile = AttendeeBrief;
export type AttendeeSummary = AttendeeSummaryView;

export interface AttendeeListResponse extends ListResponse<AttendeeView> {
  summary?: AttendeeSummaryView;
}

export interface AdminRegistrationListResponse extends ListResponse<
  import('./generated').AdminRegistrationView
> {
  stale_pending_count?: number;
}

export interface AdminRegistrationApplicationDetail {
  reason: string;
  source_type?: ApplicationSourceType;
  source_speaker_submission_id?: string | null;
  waitlisted_at?: string | null;
  promoted_at?: string | null;
  promoted_by?: ReviewerView | null;
  promotion_mode?: PromotionMode | null;
  original_waitlist_position?: number | null;
  promotion_override_reason?: string | null;
  approval_priority_overridden?: boolean;
  approval_override_reason?: string | null;
  approval_priority_rank_at_decision?: number | null;
  reviewed_by: ReviewerView | null;
  reviewed_at: string | null;
  review_note: string | null;
}

export type BatchReviewDecision = 'approve' | 'reject';
export type BatchReviewItemOutcomeKind =
  | 'approved'
  | 'rejected'
  | 'already_registered'
  | 'already_rejected';

export type ApproveBlockedReason = AdminReviewHintsView['approve_blocked_reason'] | 'event_started';

export type AdminRegistrationApplicantView = AdminApplicantBrief;
export type AdminRegistrationEventSummary = AdminRegistrationEventBrief;
export type AdminRegistrationReviewHints = AdminReviewHintsView;

export type SubmissionStatus =
  | 'pending'
  | 'revision_requested'
  | 'approved'
  | 'rejected'
  | 'withdrawn'
  | 'revoked';

export type SubmissionEventSummary = SubmissionEventView;

export type SubmissionFileStatus =
  | 'pending'
  | 'active'
  | 'superseded'
  | 'rejected'
  | 'expired'
  | 'deleted';

export type FallbackIntentStatus =
  | 'requested'
  | 'cancelled'
  | 'superseded_approved'
  | 'activated'
  | 'unavailable';

export type UploadPresignInstruction = UploadTargetView;
export type SubmissionUploadInitResponse = InitUploadView;
export type SubmissionDownloadUrlResponse = DownloadUrlView;

export type AdminApplicantView = import('./generated').ApplicantView;
export type AdminReviewerSummary = ReviewerView;

export type NotificationPreferenceView = PreferenceView;
export type NotificationPreferenceListResponse = PreferencesResponse;
export type UnsubscribeResponse = UnsubscribeView;

export type AdminVerificationFilter = 'all' | 'verified' | 'unverified';
export type AdminVerifyAccountResult = AdminVerifyAccountView;

export type EmailNotificationType = AdminEmailView['notification_type'];
export type AdminEmailEventBrief = EmailEventView;

export type AdminWaitlistItemView = WaitlistItemView;
export type PromoteNextResult = PromoteNextView;
export type CapacityAuditSource = 'capacity_patch' | 'event_update';
export type EventCapacityBreakdownView = AdminEventCapacityView;
export type GrantExtraSlotsResult = GrantExtraSlotsResponseView;

export type TicketAdmissionStatus = 'eligible' | 'ineligible';
export type TicketBlockedReason =
  | 'participation_ineligible'
  | 'participant_suspended'
  | 'event_cancelled'
  | 'event_completed'
  | 'event_not_published'
  | 'event_ended';
export type TicketEventSummary = TicketEventView;
export type TicketParticipantSummary = TicketParticipantView;

export type CheckInMethod = 'qr' | 'manual';
export type CheckInCredential =
  | { method: 'qr'; qr_payload: string }
  | { method: 'manual'; ticket_id: string };
export type CheckInResultKind = 'checked_in' | 'already_checked_in';
export type CheckInActorSummary = CheckInActorView;
export type CheckInParticipantSummary = CheckInParticipantView;
export type CheckInResponse = CheckInResponseView;

export type UserAttendanceOutcome = 'checked_in' | 'no_show';
export type UserAttendanceOutcomeFilter = 'all' | UserAttendanceOutcome;
export type UserAttendanceEventSummary = UserAttendanceEventBriefView;
export type UserAttendanceListResponse = ListResponse<UserAttendanceHistoryItemView>;

export type FeedbackStarRating = 1 | 2 | 3 | 4 | 5;
export type FeedbackDistribution = FeedbackDistributionView;
export type FeedbackUnavailableReason =
  | 'event_cancelled'
  | 'event_not_ended'
  | 'window_closed'
  | 'feedback_window_closed'
  | 'feedback_ineligible'
  | 'attendance_required_for_feedback'
  | string;

export type AdminFeedbackScope = 'event' | 'sessions';
export type AdminFeedbackSubmissionBrief = AdminFeedbackSubmissionBriefView;
export type AdminFeedbackAttendeeBrief = AdminFeedbackAttendeeBriefView;
export type AdminFeedbackListResponse = ListResponse<AdminFeedbackItemView>;

export type AdminOpsOutboxHealth = AdminOpsOutboxHealthView;
export type AdminOpsEmailHealth = AdminOpsEmailHealthView;
export type AdminOpsQueueHealth = AdminOpsQueueHealthView;
export type AdminOpsInvariantsHealth = AdminOpsInvariantsHealthView;
export type AdminOpsStorageCleanupHealth = AdminOpsStorageCleanupHealthView;

export type AdminAuditAction =
  | 'user.role_changed'
  | 'user.suspended'
  | 'user.reactivated'
  | 'user.verified_by_admin'
  | 'event.published'
  | 'event.cancelled'
  | 'event.draft_deleted'
  | 'event.deleted'
  | 'waitlist.promoted'
  | 'policy.email_ownership_updated'
  | string;

export type AdminAuditTargetType = 'user' | 'event' | 'registration' | 'policy' | string;

export type AdminAnnouncementAuthorView = ReviewerView;

// Re-export unused-locally type symbols explicitly so `ViewerParticipationView` and
// `AdminUserView`/`SubmissionFileView` stay visibly cross-referenced cleanly.
export type { AdminUserView, SubmissionFileView, ViewerParticipationView };

// ============================================================================
// Request Payloads, Query Params, & Unmodeled Value Endpoints
// ============================================================================

export interface AdminEmailOwnershipSettingsPatchPayload {
  require_email_ownership_for_password_reset?: boolean;
  require_email_ownership_for_event_emails?: boolean;
  require_mfa_for_admins?: boolean;
}

export interface UpdateMeProfilePayload {
  name?: string;
  headline?: string | null;
  default_speaker_bio?: string | null;
  github_url?: string | null;
  linkedin_url?: string | null;
  website_url?: string | null;
}

export interface CloneEventPayload {
  title?: string | null;
  starts_at: string;
  ends_at?: string | null;
}

export interface RegistrationApplyPayload {
  reason: string;
}

export interface BatchReviewRegistrationsPayload {
  decision: BatchReviewDecision;
  registration_ids: string[];
  review_note?: string | null;
}

export interface ApproveRegistrationParams {
  review_note?: string;
  override_priority?: boolean;
  override_reason?: string;
}

export type AdminRegistrationSort =
  | 'priority'
  | 'applied_at'
  | '-applied_at'
  | 'pending_since'
  | '-pending_since';

export interface AdminRegistrationsQueryParams {
  event_id?: string;
  status?: RegistrationStatus;
  lifecycle?: LifecycleFilter;
  queue_category?: QueueCategoryFilter;
  stalled?: boolean;
  stalled_only?: boolean;
  stale_hours?: number;
  q?: string;
  sort?: AdminRegistrationSort;
  page?: number;
  page_size?: number;
}

export interface AdminSubmissionSchedulePatchPayload {
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  admin_share_slides_approved?: boolean;
}

export interface AdminVerifyAccountPayload {
  confirm: boolean;
  reason?: string | null;
}

export interface EventMutationPayload {
  title: string;
  description: string;
  starts_at: string;
  ends_at: string;
  timezone?: string;
  location: {
    type: LocationType;
    venue_name?: string | null;
    venue_address?: string | null;
    online_url?: string | null;
  };
  capacity: number;
  venue_capacity_limit?: number | null;
  capacity_change_reason?: string;
  registration_closes_at?: string | null;
  cancellation_deadline?: string | null;
  speaker_applications_enabled?: boolean;
  speaker_application_closes_at?: string | null;
  speaker_materials_closes_at?: string | null;
  max_speakers?: number | null;
}

export interface SubmissionPayload {
  topic_title: string;
  topic_description?: string | null;
  speaker_bio?: string | null;
  tags?: string[];
  estimated_duration_minutes?: number | null;
  notes_to_admin?: string | null;
  speaker_share_slides?: boolean;
  attendee_fallback_requested?: boolean;
  attendee_fallback_reason?: string | null;
  save_as_default_bio?: boolean;
}

export interface AdminWaitlistQueryParams {
  event_id?: string;
  lifecycle?: LifecycleFilter;
  source_type?: ApplicationSourceType | '';
  applicant_status?: UserStatus | '';
  q?: string;
  sort?: 'waitlisted_at' | '-waitlisted_at';
  page?: number;
  page_size?: number;
}

export interface PromoteNextParams {
  count?: number;
  confirm_over_capacity?: boolean;
}

export interface AdjustCapacityParams {
  capacity: number;
  venue_capacity_limit?: number | null;
  reason: string;
}

export interface GrantExtraSlotsParams {
  registration_ids: string[];
  grant_reason: string;
  override_fifo?: boolean;
  fifo_override_reason?: string;
}

export interface RevokeExtraSlotParams {
  reason: string;
}

export interface UpsertEventFeedbackPayload {
  overall_rating: number;
  comment?: string | null;
}

export interface UpsertSessionFeedbackPayload {
  rating: number;
  comment?: string | null;
}

export interface AdminAuditLogQueryParams {
  action?: string;
  target_type?: string;
  actor_id?: string;
  target_id?: string;
  from?: string;
  to?: string;
  page?: number;
  page_size?: number;
}

/** Finding 14: API-103..106 Admin Manual Email Dispatch & Template Test Console. */
export type AuthManualEmailType =
  | 'verification'
  | 'password_reset'
  | 'email_ownership'
  | 'email_change_confirm'
  | 'email_change_notice';

export type ManualEmailType = AuthManualEmailType | EmailNotificationType;

export interface EmailPreviewVariant {
  decision?: 'approved' | 'rejected';
  fallback_source?: boolean;
  outcome_reason?: string;
  location_type?: LocationType;
  topic_title?: string;
}

export interface EmailPreviewPayload {
  email_type: ManualEmailType | string;
  event_id?: string | null;
  recipient_name?: string | null;
  variant?: EmailPreviewVariant;
}

export interface EmailPreviewView {
  email_type: string;
  family: 'auth' | 'event_notification' | string;
  subject: string;
  text: string;
  html: string;
}

export interface SendTestEmailPayload extends EmailPreviewPayload {
  to_email?: string | null;
}

export interface SendTestEmailView {
  sent: boolean;
  email_type: string;
  to_email_masked: string;
  subject: string;
}

export type ManualDispatchScope = 'single_user' | 'event_audience';

export interface ManualDispatchPayload {
  email_type: ManualEmailType | string;
  scope?: ManualDispatchScope;
  user_id?: string | null;
  event_id?: string | null;
  submission_id?: string | null;
}

export type ManualDispatchResponse =
  | {
      kind: 'auth_queued';
      email_type: string;
      user_id: string;
      recipient_email_masked: string;
    }
  | {
      kind: 'notification_queued';
      email: AdminEmailView;
    }
  | {
      kind: 'fanout_queued';
      email_type: string;
      event_id: string;
      outbox_status: string;
    };

export interface CreateAnnouncementPayload {
  audience: AnnouncementAudience;
  subject: string;
  body_markdown: string;
  send_email: boolean;
}
