export type UserRole = 'user' | 'admin';
export type UserStatus = 'active' | 'suspended' | 'deactivated';

export interface PendingEmailChangeView {
  pending_email: string;
  requested_at: string;
  expires_at: string;
}

export interface EmailChangeRequestResponse {
  message: string;
  user: UserView;
}

export interface AvatarView {
  id: string;
  url: string;
  content_type: string;
  width: number;
  height: number;
  size_bytes: number;
  updated_at: string;
}

export type EmailOwnershipStatus = 'proven' | 'unproven';

export interface EmailOwnershipView {
  status: EmailOwnershipStatus;
  verified_at: string | null;
}

export interface EmailOwnershipConfirmResponse {
  email_ownership: EmailOwnershipView;
}

export type EmailOwnershipPolicyKey =
  | 'require_email_ownership_for_password_reset'
  | 'require_email_ownership_for_event_emails'
  | 'require_mfa_for_admins';

export interface EmailOwnershipPolicyView {
  require_email_ownership_for_password_reset: boolean;
  require_email_ownership_for_event_emails: boolean;
  require_mfa_for_admins?: boolean;
}

export interface EmailOwnershipPolicyAuditView {
  id: string;
  setting_key: EmailOwnershipPolicyKey;
  old_value: boolean;
  new_value: boolean;
  actor_user_id: string;
  actor_name: string | null;
  actor_email: string | null;
  created_at: string;
}

export interface AdminEmailOwnershipSettingsView extends EmailOwnershipPolicyView {
  updated_at: string | null;
  updated_by_user_id: string | null;
  recent_audits: EmailOwnershipPolicyAuditView[];
}

export interface AdminEmailOwnershipSettingsPatchPayload {
  require_email_ownership_for_password_reset?: boolean;
  require_email_ownership_for_event_emails?: boolean;
  require_mfa_for_admins?: boolean;
}

export type AccountVerificationStatus = 'verified' | 'unverified';
export type AccountVerificationMethod = 'email_link' | 'admin_manual' | null;

export interface AccountVerificationView {
  status: AccountVerificationStatus;
  method: AccountVerificationMethod;
  verified_at: string | null;
}

export interface VerificationAuditView {
  id: string;
  actor_user_id: string | null;
  method: 'email_link' | 'admin_manual' | string;
  source: 'verify_email' | 'establish_email_ownership' | 'admin_manual' | 'email_change' | string;
  verified_at: string;
  reason: string | null;
}

export type AvatarUploadStatus = 'pending' | 'active' | 'retired';
export type AvatarRetiredReason =
  | 'failed'
  | 'abandoned'
  | 'expired'
  | 'replaced'
  | 'removed'
  | null;

export interface AvatarUploadStatusView {
  attempt_id: string;
  status: AvatarUploadStatus;
  retired_reason: AvatarRetiredReason;
  avatar_version: string;
  avatar: AvatarView | null;
}

export interface AvatarUploadErrorPayload {
  attempt_id: string;
  upload_expires_at?: string;
  state?: string;
  retry?: string;
}

export interface UserView {
  id: string;
  email: string;
  name: string;
  role: UserRole;
  status: UserStatus;
  email_verified: boolean;
  created_at: string;
  email_ownership?: EmailOwnershipView;
  verification?: AccountVerificationView;
  avatar_version?: string;
  avatar?: AvatarView | null;
  pending_email_change?: PendingEmailChangeView | null;
  mfa_enabled?: boolean;
  mfa_enabled_at?: string | null;
  mfa_recovery_codes_remaining?: number;
  headline?: string | null;
  default_speaker_bio?: string | null;
  github_url?: string | null;
  linkedin_url?: string | null;
  website_url?: string | null;
}

export interface UpdateMeProfilePayload {
  name?: string;
  headline?: string | null;
  default_speaker_bio?: string | null;
  github_url?: string | null;
  linkedin_url?: string | null;
  website_url?: string | null;
}

export interface LoginResponse {
  access_token: string;
  token_type: string;
  expires_in: number;
  user: UserView;
}

export interface LoginAuthenticatedResponse extends LoginResponse {
  status?: 'authenticated';
}

export interface LoginMfaRequiredResponse {
  status: 'mfa_required';
  mfa_challenge_token: string;
  expires_in: number;
}

export type LoginOutcomeResponse = LoginAuthenticatedResponse | LoginMfaRequiredResponse;

export type LoginFlowOutcome =
  | { status: 'authenticated'; user: UserView }
  | { status: 'mfa_required'; mfaChallengeToken: string; expiresIn: number };

export interface TotpSetupResponse {
  otpauth_uri: string;
  secret_base32: string;
  manual_entry_key: string;
  issuer: string;
  account_name: string;
  algorithm: string;
  digits: number;
  period: number;
}

export interface TotpEnableResponse extends LoginResponse {
  recovery_codes: string[];
}

export interface MessageResponse {
  message: string;
}

export interface PageMeta {
  page: number;
  page_size: number;
  total_pages: number;
  total_items: number;
}

export interface ListResponse<T> {
  data: T[];
  meta: PageMeta;
}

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

export interface LocationView {
  type: LocationType;
  venue_name: string | null;
  venue_address: string | null;
  online_url: string | null;
}

export interface SpeakerApplicationWindowView {
  enabled: boolean;
  closes_at: string | null;
  is_open: boolean;
}

export interface RegistrationWindowView {
  closes_at: string | null;
  is_open: boolean;
  /** v1.7: full event or someone is waiting — offer the waiting list instead of API-17. */
  waitlist_available?: boolean;
}

export type ViewerParticipationType = 'attendee' | 'speaker';

export interface ViewerParticipationView {
  type: ViewerParticipationType;
  status: string;
  registration_id: string | null;
  submission_id: string | null;
  effective_status?: string;
  /** v1.7: 1-based FIFO position while waitlisted, otherwise null. */
  waitlist_position?: number | null;
  has_targeted_extra_slot?: boolean;
}

export interface EventViewerView {
  participation: ViewerParticipationView | null;
  can_manage: boolean;
  can_register_as_attendee?: boolean;
  can_join_waitlist?: boolean;
}

export interface EventBannerView {
  id: string;
  url: string;
  content_type: string;
  width: number;
  height: number;
  size_bytes: number;
  updated_at: string;
}

export interface CloneEventPayload {
  title?: string | null;
  starts_at: string;
  ends_at?: string | null;
}

export interface EventSummaryView {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
  timezone: string;
  location: LocationView;
  capacity: number;
  registered_count: number;
  seats_remaining: number;
  registration_closes_at: string | null;
  cancellation_deadline: string | null;
  registration_window?: RegistrationWindowView;
  speaker_application_window: SpeakerApplicationWindowView;
  speaker_materials_closes_at: string | null;
  max_speakers: number | null;
  approved_speaker_count: number;
  pending_application_count?: number;
  banner_version?: string;
  banner?: EventBannerView | null;
  published_at: string | null;
  cancelled_at: string | null;
  cancellation_reason: string | null;
  created_at: string;
  updated_at: string;
}

export interface EventView extends EventSummaryView {
  description: string;
  viewer: EventViewerView | null;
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

export interface AdminEventSummaryView extends EventSummaryView, AdminEventCapacitySummaryFields {}

export interface AdminEventView extends EventView, AdminEventCapacitySummaryFields {}

export interface PublicSpeakerView {
  id: string;
  name: string;
  headline?: string | null;
  bio: string | null;
  avatar_url?: string | null;
  github_url?: string | null;
  linkedin_url?: string | null;
  website_url?: string | null;
  has_portfolio?: boolean;
}

export interface PublicSharedSlideView {
  original_filename: string;
  file_kind: 'pdf' | 'pptx' | string;
  size_bytes: number;
  can_download: boolean;
}

export interface PublicProgramItemView {
  submission_id: string;
  topic_title: string;
  topic_description: string | null;
  tags: string[];
  estimated_duration_minutes: number | null;
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  speaker: PublicSpeakerView;
  shared_slide?: PublicSharedSlideView | null;
}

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

export interface RegistrationEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
}

export interface RegistrationApplicationView {
  reason: string;
  source_type?: ApplicationSourceType;
  source_speaker_submission_id?: string | null;
  waitlisted_at?: string | null;
  promoted_at?: string | null;
  promotion_mode?: PromotionMode | null;
  reviewed_at: string | null;
  review_note: string | null;
}

export interface RegistrationView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  applied_at?: string;
  registered_at: string | null;
  cancelled_at: string | null;
  can_cancel_until: string | null;
  /** v1.7: 1-based FIFO position while waitlisted, otherwise null. */
  waitlist_position?: number | null;
  capacity_source?: CapacitySource | null;
  has_targeted_extra_slot?: boolean;
  application?: RegistrationApplicationView | null;
  event: RegistrationEventSummary;
}

export interface RegistrationApplyPayload {
  reason: string;
}

export interface AttendeeProfile {
  id: string;
  name: string;
  email: string;
  status?: UserStatus;
}

export interface AdminRegistrationApplicationDetail {
  reason: string;
  source_type?: ApplicationSourceType;
  source_speaker_submission_id?: string | null;
  waitlisted_at?: string | null;
  promoted_at?: string | null;
  promoted_by?: AdminReviewerSummary | null;
  promotion_mode?: PromotionMode | null;
  original_waitlist_position?: number | null;
  promotion_override_reason?: string | null;
  approval_priority_overridden?: boolean;
  approval_override_reason?: string | null;
  approval_priority_rank_at_decision?: number | null;
  reviewed_by: AdminReviewerSummary | null;
  reviewed_at: string | null;
  review_note: string | null;
}

export interface AttendeeView {
  id: string;
  status: RegistrationStatus;
  effective_status?: string;
  capacity_source?: CapacitySource | null;
  applied_at?: string;
  registered_at: string | null;
  checked_in_at?: string | null;
  check_in_method?: CheckInMethod | string | null;
  attendee: AttendeeProfile;
  application?: AdminRegistrationApplicationDetail | null;
  review?: AdminReviewHintsView;
}

export interface AttendeeSummaryView {
  waitlisted?: number;
  pending: number;
  registered: number;
  checked_in?: number;
  rejected: number;
  cancelled: number;
  capacity: number;
  seats_remaining: number;
  base_capacity?: number;
  general_registered?: number;
  extra_registered?: number;
  allocated_extra?: number;
  active_allocated_extra?: number;
  expired_extra?: number;
  effective_capacity?: number;
  stalled_pending?: number;
  stale_pending_count?: number;
}

export type AttendeeSummary = AttendeeSummaryView;

export interface AttendeeListResponse extends ListResponse<AttendeeView> {
  summary?: AttendeeSummaryView;
}

export interface AdminRegistrationListResponse extends ListResponse<AdminRegistrationView> {
  stale_pending_count?: number;
}

export type BatchReviewDecision = 'approve' | 'reject';

export interface BatchReviewRegistrationsPayload {
  decision: BatchReviewDecision;
  registration_ids: string[];
  review_note?: string | null;
}

export type BatchReviewItemOutcomeKind =
  | 'approved'
  | 'rejected'
  | 'already_registered'
  | 'already_rejected';

export interface BatchReviewItemResultView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  outcome: BatchReviewItemOutcomeKind;
  ticket_issued: boolean;
}

export interface BatchReviewRegistrationsView {
  event_id: string;
  decision: BatchReviewDecision;
  processed_count: number;
  approved_count: number;
  rejected_count: number;
  already_target_count: number;
  waitlist_promoted_count: number;
  items: BatchReviewItemResultView[];
}

export type ApproveBlockedReason =
  | 'own_application'
  | 'event_full'
  | 'event_not_open'
  | 'started'
  | 'event_started'
  | 'applicant_not_active'
  | 'not_pending'
  | 'priority_ahead'
  | null;

export interface AdminRegistrationApplicantView {
  id: string;
  name: string;
  email: string;
  status: UserStatus;
}

export interface AdminRegistrationEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  capacity: number;
  registered_count: number;
  seats_remaining: number;
  general_registered_count?: number;
  extra_registered_count?: number;
  total_registered_count?: number;
  allocated_extra_count?: number;
  active_allocated_extra_count?: number;
  eligible_general_pending_count?: number;
  open_general_review_slots?: number;
}

export interface AdminRegistrationReviewHints {
  can_approve: boolean;
  can_approve_with_priority_override?: boolean;
  can_reject: boolean;
  approve_blocked_reason: ApproveBlockedReason;
}

export type AdminReviewHintsView = AdminRegistrationReviewHints;

export interface AdminRegistrationExtraSlotBrief {
  allocation_id: string;
  status: ExtraSlotStatus | string;
  effective_status: ExtraSlotStatus | string;
  grant_reason: string;
  granted_at: string;
}

export interface ApplicantAttendanceBriefView {
  checked_in_count: number;
  tracked_completed_registered_count: number;
  no_show_count: number;
}

export interface AdminRegistrationView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  capacity_source?: CapacitySource | null;
  queue_category?: QueueCategory;
  priority_rank?: number | null;
  ahead_count?: number;
  requires_priority_override?: boolean;
  pending_since?: string | null;
  pending_age_seconds?: number | null;
  is_stalled?: boolean;
  extra_slot?: AdminRegistrationExtraSlotBrief | null;
  applied_at: string;
  registered_at: string | null;
  cancelled_at: string | null;
  applicant: AdminRegistrationApplicantView;
  applicant_attendance?: ApplicantAttendanceBriefView;
  event: AdminRegistrationEventSummary;
  application: AdminRegistrationApplicationDetail | null;
  review: AdminRegistrationReviewHints;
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
  q?: string;
  sort?: AdminRegistrationSort;
  page?: number;
  page_size?: number;
}

export type SubmissionStatus =
  | 'pending'
  | 'revision_requested'
  | 'approved'
  | 'rejected'
  | 'withdrawn'
  | 'revoked';

export interface SubmissionEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at?: string;
  timezone?: string;
}

export type SubmissionFileStatus =
  | 'pending'
  | 'active'
  | 'superseded'
  | 'rejected'
  | 'expired'
  | 'deleted';

export interface SubmissionFileView {
  id: string;
  status: SubmissionFileStatus | string;
  original_filename: string;
  file_kind: 'pdf' | 'pptx' | string;
  content_type: string;
  size_bytes: number | null;
  completed_at: string | null;
}

export interface SpeakerSubmissionView {
  id: string;
  participation_id: string;
  event: SubmissionEventSummary;
  topic_title: string;
  topic_description: string | null;
  speaker_bio: string | null;
  tags: string[];
  estimated_duration_minutes: number | null;
  notes_to_admin: string | null;
  status: SubmissionStatus;
  effective_status?: string;
  review_note: string | null;
  can_edit: boolean;
  can_manage_files: boolean;
  file: SubmissionFileView | null;
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  speaker_share_slides?: boolean;
  admin_share_slides_approved?: boolean;
  slides_shared_publicly?: boolean;
  submitted_at: string;
  reviewed_at: string | null;
  updated_at: string;
  attendee_fallback?: AttendeeFallbackView;
}

export type FallbackIntentStatus =
  | 'requested'
  | 'cancelled'
  | 'superseded_approved'
  | 'activated'
  | 'unavailable';

/** v1.7 attendee fallback block of a speaker submission (owner and admin detail views). */
export interface AttendeeFallbackView {
  requested: boolean;
  reason?: string | null;
  intent_status: FallbackIntentStatus | null;
  effective_status: string | null;
  outcome_reason: string | null;
  requested_at?: string | null;
  resolved_at?: string | null;
  activated_registration_id: string | null;
  activated_participation_status?: RegistrationStatus | null;
}

export interface UploadPresignInstruction {
  url: string;
  method?: string;
  headers?: Record<string, string>;
  expires_at?: string;
}

export interface SubmissionUploadInitResponse {
  file: SubmissionFileView;
  upload: UploadPresignInstruction;
}

export interface SubmissionDownloadUrlResponse {
  download_url?: string;
  url?: string;
  expires_at?: string;
}

export interface AdminApplicantView {
  id: string;
  name: string;
  email: string;
  headline?: string | null;
  bio?: string | null;
  github_url?: string | null;
  linkedin_url?: string | null;
  website_url?: string | null;
}

export interface AdminSpeakerSubmissionSummaryView {
  id: string;
  event: SubmissionEventSummary;
  applicant: AdminApplicantView;
  topic_title: string;
  tags: string[];
  status: SubmissionStatus;
  effective_status?: string;
  has_file?: boolean;
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  slides_shared_publicly?: boolean;
  submitted_at: string;
  reviewed_at: string | null;
}

export interface AdminReviewerSummary {
  id: string;
  name: string;
}

export interface AdminSpeakerSubmissionView {
  id: string;
  event: SubmissionEventSummary;
  applicant: AdminApplicantView;
  topic_title: string;
  topic_description: string | null;
  speaker_bio: string | null;
  tags: string[];
  estimated_duration_minutes: number | null;
  notes_to_admin: string | null;
  status: SubmissionStatus;
  effective_status?: string;
  reviewed_by: AdminReviewerSummary | null;
  reviewed_at: string | null;
  review_note: string | null;
  file: SubmissionFileView | null;
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  speaker_share_slides?: boolean;
  admin_share_slides_approved?: boolean;
  slides_shared_publicly?: boolean;
  submitted_at: string;
  updated_at: string;
  attendee_fallback?: AttendeeFallbackView;
}

export interface AdminSubmissionSchedulePatchPayload {
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  admin_share_slides_approved?: boolean;
}

export interface NotificationPreferenceView {
  type: string;
  email_enabled: boolean;
  consented_at: string | null;
}

export interface NotificationPreferenceListResponse {
  data: NotificationPreferenceView[];
}

export interface UnsubscribeResponse {
  type: string;
  email_enabled: boolean;
}

export type AdminVerificationFilter = 'all' | 'verified' | 'unverified';

export interface AdminVerifyAccountPayload {
  confirm: boolean;
  reason?: string | null;
}

export interface AdminUserView extends UserView {
  status_reason: string | null;
  status_changed_at: string | null;
  deactivated_at?: string | null;
  last_login_at: string | null;
  email_verified_at: string | null;
}

export interface UserAttendanceSummaryView {
  checked_in_attendee_count: number;
  checked_in_speaker_count: number;
  tracked_completed_registered_count: number;
  no_show_count: number;
  last_checked_in_at: string | null;
}

export interface AdminUserDetailView extends AdminUserView {
  registration_count: number;
  speaker_submission_count?: number;
  pending_application_count?: number;
  verification_audit?: VerificationAuditView | null;
  ownership_audit?: VerificationAuditView | null;
  attendance_summary?: UserAttendanceSummaryView;
}

export type AdminVerifyAccountResult = AdminUserView & {
  verification_audit: VerificationAuditView | null;
};

export interface NotificationSummaryView {
  event_id: string;
  outbox_status: string | null;
  outbox_attempts: number | null;
  fanout_cursor: string | null;
  fanout_upper_bound: string | null;
  recipients_created: number | null;
  total: number;
  pending: number;
  sending: number;
  sent: number;
  failed: number;
  skipped: number;
}

export type EmailNotificationType =
  | 'event_published'
  | 'attendee_application_received'
  | 'attendee_application_reviewed'
  | 'waitlist_joined'
  | 'waitlist_promoted'
  | 'extra_slot_allocated'
  | 'speaker_fallback_unavailable'
  | 'speaker_submission_received'
  | 'speaker_submission_reviewed'
  | 'speaker_submission_revoked'
  | 'speaker_submission_revision_requested'
  | 'event_cancelled'
  | 'event_schedule_changed'
  | 'event_reminder_24h'
  | 'admin_stalled_pending_alert'
  | 'event_announcement';

export interface AdminEmailEventBrief {
  id: string;
  title: string;
}

export interface AdminEmailView {
  id: string;
  event_id?: string | null;
  user_id?: string | null;
  event?: AdminEmailEventBrief | null;
  recipient_email: string;
  notification_type: EmailNotificationType | string;
  status: string;
  attempts: number;
  last_error_code?: string | null;
  last_error: string | null;
  skipped_reason?: string | null;
  next_retry_at?: string | null;
  created_at: string;
  sent_at: string | null;
  failed_at?: string | null;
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

/** v1.7 / v1.10 API-66 item (flat structure). */
export interface WaitlistItemView {
  id: string;
  event_id: string;
  event_title: string;
  event_starts_at: string;
  event_status: EventStatus;
  event_capacity: number;
  event_registered_count: number;
  event_total_registered_count?: number;
  seats_remaining: number;
  active_pending_count: number;
  open_general_review_slots?: number;
  allocated_extra_count?: number;
  stalled_pending_count?: number;
  user: { id: string; name: string; email: string; status: UserStatus };
  applicant_attendance?: ApplicantAttendanceBriefView;
  status: RegistrationStatus;
  effective_status: string;
  reason: string;
  source_type: ApplicationSourceType;
  source_speaker_submission_id: string | null;
  waitlisted_at: string;
  fifo_position: number | null;
  is_eligible_for_auto_promote: boolean;
  can_promote_fifo: boolean;
  can_promote_with_override: boolean;
}

export type AdminWaitlistItemView = WaitlistItemView;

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

/** v1.10 API-68 request body. */
export interface PromoteNextParams {
  count?: number;
  confirm_over_capacity?: boolean;
}

/** v1.7 / v1.10 API-68 response. */
export interface PromoteNextResult {
  event_id: string;
  requested_count: number;
  promoted_count: number;
  remaining_eligible_waitlist_count: number;
  promoted: { registration_id: string; user_id: string; promoted_at: string }[];
}

/** v1.10 API-84 request body (`PATCH /api/v1/admin/events/{event_id}/capacity`). */
export interface AdjustCapacityParams {
  capacity: number;
  venue_capacity_limit?: number | null;
  reason: string;
}

export type CapacityAuditSource = 'capacity_patch' | 'event_update';

export interface EventCapacityAuditView {
  id: string;
  actor: AdminReviewerSummary;
  source_endpoint: CapacityAuditSource | string;
  previous_capacity: number;
  new_capacity: number;
  previous_venue_limit: number | null;
  new_venue_limit: number | null;
  auto_promoted_count: number;
  reason: string;
  created_at: string;
}

/** v1.10 API-84 & API-85 response (`GET / PATCH /api/v1/admin/events/{event_id}/capacity`). */
export interface AdminEventCapacityView {
  event_id: string;
  event_status: EventStatus;
  is_expired: boolean;
  base_capacity: number;
  venue_capacity_limit: number | null;
  effective_venue_limit: number;
  general_registered_count: number;
  general_seats_remaining: number;
  eligible_general_pending_count: number;
  open_general_review_slots: number;
  over_staged_general_pending_count: number;
  targeted_pending_count: number;
  allocated_extra_count: number;
  active_allocated_extra_count: number;
  consumed_extra_count: number;
  expired_extra_count: number;
  released_extra_count: number;
  active_extra_capacity: number;
  effective_capacity: number;
  total_registered_count: number;
  eligible_waitlist_count: number;
  stalled_pending_count: number;
  oldest_pending_age_seconds: number | null;
  pending_review_threshold_hours: number;
  auto_promoted_count: number;
  recent_audits: EventCapacityAuditView[];
}

export type EventCapacityBreakdownView = AdminEventCapacityView;

export interface ExtraSlotBeneficiaryView {
  id: string;
  name: string;
  email: string;
  status?: UserStatus;
}

/** v1.10 API-86, API-87, API-88 allocation item. */
export interface ExtraSlotAllocationView {
  id: string;
  allocation_id?: string;
  event_id: string;
  registration_id: string;
  beneficiary: ExtraSlotBeneficiaryView;
  participation_status: RegistrationStatus;
  status: ExtraSlotStatus;
  effective_status: ExtraSlotStatus;
  granted_by: AdminReviewerSummary;
  grant_reason: string;
  fifo_override: boolean;
  fifo_override_reason: string | null;
  original_fifo_position: number | null;
  revoked_by: AdminReviewerSummary | null;
  revoked_reason: string | null;
  created_at: string;
  consumed_at: string | null;
  released_at: string | null;
}

/** v1.10 API-86 request body (`POST /api/v1/admin/events/{event_id}/extra-slots`). */
export interface GrantExtraSlotsParams {
  registration_ids: string[];
  grant_reason: string;
  override_fifo?: boolean;
  fifo_override_reason?: string;
}

/** v1.10 API-86 response (`201 Created`). */
export interface GrantExtraSlotsResult {
  event_id: string;
  granted_count: number;
  promoted_from_waitlist_count: number;
  auto_promoted_general_count: number;
  allocations: ExtraSlotAllocationView[];
  capacity: AdminEventCapacityView;
}

/** v1.10 API-88 request body (`POST /api/v1/admin/extra-slots/{allocation_id}/revoke`). */
export interface RevokeExtraSlotParams {
  reason: string;
}

export type TicketAdmissionStatus = 'eligible' | 'ineligible';

export type TicketBlockedReason =
  | 'participation_ineligible'
  | 'participant_suspended'
  | 'event_cancelled'
  | 'event_completed'
  | 'event_not_published'
  | 'event_ended';

export interface TicketEventSummary {
  id: string;
  title: string;
  starts_at: string;
  ends_at: string;
  timezone: string;
}

export interface TicketParticipantSummary {
  name: string;
  type: ViewerParticipationType;
}

/** API-70 response. */
export interface TicketView {
  ticket_id: string;
  qr_payload: string;
  participation_id: string;
  participant: TicketParticipantSummary;
  event: TicketEventSummary;
  issued_at: string;
  admission_status: TicketAdmissionStatus;
  blocked_reason: TicketBlockedReason | null;
  check_in_opens_at: string;
  check_in_closes_at: string;
  checked_in_at: string | null;
}

export type CheckInMethod = 'qr' | 'manual';

export type CheckInCredential =
  | { method: 'qr'; qr_payload: string }
  | { method: 'manual'; ticket_id: string };

export type CheckInResultKind = 'checked_in' | 'already_checked_in';

export interface CheckInActorSummary {
  id: string;
  name: string;
}

export interface CheckInReceiptView {
  id: string;
  checked_in_at: string;
  method: CheckInMethod;
  checked_in_by: CheckInActorSummary;
}

export interface CheckInParticipantSummary {
  name: string;
  type: ViewerParticipationType;
}

/** API-71 response. */
export interface CheckInResponse {
  result: CheckInResultKind;
  ticket_id: string;
  participant: CheckInParticipantSummary;
  check_in: CheckInReceiptView;
}

export interface CheckInSummaryView {
  checked_in_total: number;
  checked_in_attendees: number;
  checked_in_speakers: number;
}

export interface CheckInHistoryItemView {
  id: string;
  ticket_id: string;
  participant: CheckInParticipantSummary;
  checked_in_at: string;
  method: CheckInMethod;
  checked_in_by: CheckInActorSummary;
}

/** API-72 response. */
export interface CheckInHistoryResponse extends ListResponse<CheckInHistoryItemView> {
  summary: CheckInSummaryView;
}

/** Feature 4: API-77 Admin per-user attendance history. */
export type UserAttendanceOutcome = 'checked_in' | 'no_show';
export type UserAttendanceOutcomeFilter = 'all' | UserAttendanceOutcome;

export interface UserAttendanceEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
}

export interface UserAttendanceHistoryItemView {
  participation_id: string;
  participation_type: ViewerParticipationType;
  participation_status: RegistrationStatus | SubmissionStatus | string;
  outcome: UserAttendanceOutcome;
  checked_in_at: string | null;
  check_in_method: CheckInMethod | string | null;
  event: UserAttendanceEventSummary;
}

export type UserAttendanceListResponse = ListResponse<UserAttendanceHistoryItemView>;

/** Feature 5: API-78..83 Post-Event Feedback & Speaker Session Ratings. */
export type FeedbackStarRating = 1 | 2 | 3 | 4 | 5;

export interface FeedbackDistribution {
  '1': number;
  '2': number;
  '3': number;
  '4': number;
  '5': number;
}

export type FeedbackUnavailableReason =
  | 'event_cancelled'
  | 'event_not_ended'
  | 'window_closed'
  | 'feedback_window_closed'
  | 'feedback_ineligible'
  | 'attendance_required_for_feedback'
  | string;

export interface OwnEventFeedbackView {
  id: string;
  overall_rating: number;
  comment: string | null;
  created_at: string;
  updated_at: string;
}

export interface OwnSessionFeedbackView {
  id: string;
  submission_id: string;
  rating: number;
  comment: string | null;
  created_at: string;
  updated_at: string;
}

/** API-78 response. */
export interface MyEventFeedbackStateView {
  event_id: string;
  can_submit: boolean;
  unavailable_reason: FeedbackUnavailableReason | null;
  opens_at: string;
  closes_at: string;
  event_feedback: OwnEventFeedbackView | null;
  session_feedbacks: Record<string, OwnSessionFeedbackView>;
}

/** API-79 request body. */
export interface UpsertEventFeedbackPayload {
  overall_rating: number;
  comment?: string | null;
}

/** API-80 request body. */
export interface UpsertSessionFeedbackPayload {
  rating: number;
  comment?: string | null;
}

export interface AnonymizedSpeakerCommentView {
  rating: number;
  comment: string;
}

/** API-81 response (strictly anonymized speaker summary). */
export interface SpeakerOwnFeedbackSummaryView {
  submission_id: string;
  available: boolean;
  rating_count: number;
  average_rating: number | null;
  distribution: FeedbackDistribution;
  comments_visible: boolean;
  comments: AnonymizedSpeakerCommentView[];
}

export interface AdminOverallFeedbackStatsView {
  rating_count: number;
  average_rating: number | null;
  distribution: FeedbackDistribution;
}

export interface AdminSessionFeedbackStatsView {
  submission_id: string;
  topic_title: string;
  speaker_name: string;
  rating_count: number;
  average_rating: number | null;
}

/** API-82 response. */
export interface AdminEventFeedbackSummaryView {
  event_id: string;
  registered_attendee_count: number;
  overall: AdminOverallFeedbackStatsView;
  sessions: AdminSessionFeedbackStatsView[];
}

export type AdminFeedbackScope = 'event' | 'sessions';

export interface AdminFeedbackSubmissionBrief {
  id: string;
  topic_title: string;
  speaker_name: string;
}

export interface AdminFeedbackAttendeeBrief {
  id: string;
  name: string;
}

export interface AdminFeedbackItemView {
  id: string;
  scope: AdminFeedbackScope;
  rating: number;
  comment: string | null;
  submission: AdminFeedbackSubmissionBrief | null;
  attendee: AdminFeedbackAttendeeBrief;
  created_at: string;
  updated_at: string;
}

/** API-83 response. */
export type AdminFeedbackListResponse = ListResponse<AdminFeedbackItemView>;

/** Finding 11: API-96 System Health Dashboard (`GET /api/v1/admin/ops/health`). */
export interface AdminOpsOutboxHealth {
  pending: number;
  processing: number;
  failed: number;
  oldest_unfinished_age_secs: number;
  expired_leases_5m: number;
}

export interface AdminOpsEmailHealth {
  pending: number;
  sending: number;
  sent_1h: number;
  failed_1h: number;
  pending_stale_1h: number;
  expired_leases_5m: number;
}

export interface AdminOpsQueueHealth {
  queued: number;
  backlog_5m: number;
  failed_1h: number;
  failed_total: number;
  table_missing: boolean;
}

export interface AdminOpsInvariantsHealth {
  registration_counter_drift: number;
  approved_speaker_count_drift: number;
  published_without_outbox: number;
  attendee_without_application: number;
  attendee_decision_mismatch: number;
  attendee_self_review: number;
  active_participation_duplicates: number;
  waitlisted_with_active_conflict: number;
  waitlisted_without_application: number;
  orphan_requested_fallbacks: number;
  activated_fallback_mismatch: number;
  waitlist_promotion_stall: number;
  pending_application_count: number;
  pending_oldest_age_secs: number;
}

export interface AdminOpsStorageCleanupHealth {
  submission_files_stale_pending: number;
  submission_files_unpurged_1h: number;
  submission_files_unpurged_24h: number;
  avatars_stale_pending: number;
  avatars_retired_unpurged_1h: number;
  avatars_retired_unpurged_24h: number;
  event_banners_stale_pending?: number;
  event_banners_retired_unpurged_1h?: number;
  event_banners_retired_unpurged_24h?: number;
}

export interface AdminOpsHealthView {
  healthy: boolean;
  generated_at: string;
  breaches: string[];
  outbox: AdminOpsOutboxHealth;
  email_notifications: AdminOpsEmailHealth;
  queue: AdminOpsQueueHealth;
  invariants: AdminOpsInvariantsHealth;
  storage_cleanup: AdminOpsStorageCleanupHealth;
}

/** Finding 11: API-97 Unified Admin Audit Log (`GET /api/v1/admin/audit-logs`). */
export type AdminAuditAction =
  | 'user.role_changed'
  | 'user.suspended'
  | 'user.reactivated'
  | 'user.verified_by_admin'
  | 'event.published'
  | 'event.cancelled'
  | 'event.draft_deleted'
  | 'waitlist.promoted'
  | 'policy.email_ownership_updated'
  | string;

export type AdminAuditTargetType = 'user' | 'event' | 'registration' | 'policy' | string;

export interface AdminAuditActorView {
  id: string;
  name: string;
}

export interface AdminAuditTargetView {
  type: AdminAuditTargetType;
  id: string;
  display_name: string;
  exists: boolean;
}

export interface AdminAuditLogView {
  id: string;
  action: AdminAuditAction;
  actor: AdminAuditActorView;
  target: AdminAuditTargetView;
  metadata: Record<string, unknown>;
  created_at: string;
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

/** Finding 14: API-98..101 Admin Manual Email Dispatch & Template Test Console. */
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

// ============================================================================
// Wave 3: Targeted Organizer Event Announcements & Participant Broadcasts (Finding 15)
// ============================================================================

export type AnnouncementAudience =
  | 'all_confirmed'
  | 'confirmed_attendees'
  | 'approved_speakers';

export interface AnnouncementDeliveryView {
  total: number;
  pending: number;
  sending: number;
  sent: number;
  failed: number;
  skipped: number;
}

export interface AdminAnnouncementAuthorView {
  id: string;
  name: string;
}

export interface AdminAnnouncementView {
  id: string;
  event_id: string;
  audience: AnnouncementAudience;
  subject: string;
  body_markdown: string;
  email_dispatched: boolean;
  author: AdminAnnouncementAuthorView;
  delivery: AnnouncementDeliveryView | null;
  created_at: string;
}

export interface ParticipantAnnouncementView {
  id: string;
  event_id: string;
  audience: AnnouncementAudience;
  subject: string;
  body_markdown: string;
  author_name: string;
  created_at: string;
}

export interface CreateAnnouncementPayload {
  audience: AnnouncementAudience;
  subject: string;
  body_markdown: string;
  send_email: boolean;
}

// ============================================================================
// Wave 3 Finding 18: Reusable Speaker Profiles & Public Speaker Portfolio (API-105)
// ============================================================================

export interface PublicSpeakerProfileView {
  id: string;
  name: string;
  headline: string | null;
  bio: string | null;
  avatar_url: string | null;
  github_url: string | null;
  linkedin_url: string | null;
  website_url: string | null;
}

export interface SpeakerPortfolioEventView {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
  timezone: string;
  location_type: LocationType;
  venue_name: string | null;
}

export interface SpeakerPortfolioTalkView {
  submission_id: string;
  event: SpeakerPortfolioEventView;
  topic_title: string;
  topic_description: string | null;
  tags: string[];
  estimated_duration_minutes: number | null;
  session_starts_at: string | null;
  session_ends_at: string | null;
  session_room: string | null;
  shared_slide: PublicSharedSlideView | null;
}

export interface SpeakerPortfolioView {
  speaker: PublicSpeakerProfileView;
  talks: SpeakerPortfolioTalkView[];
  total_talks: number;
}
