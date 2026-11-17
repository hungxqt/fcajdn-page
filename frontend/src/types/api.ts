export type UserRole = 'user' | 'admin';
export type UserStatus = 'active' | 'suspended';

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
  | 'require_email_ownership_for_event_emails';

export interface EmailOwnershipPolicyView {
  require_email_ownership_for_password_reset: boolean;
  require_email_ownership_for_event_emails: boolean;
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
  source: 'verify_email' | 'establish_email_ownership' | 'admin_manual' | string;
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
}

export interface LoginResponse {
  access_token: string;
  token_type: string;
  expires_in: number;
  user: UserView;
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
}

export interface EventViewerView {
  participation: ViewerParticipationView | null;
  can_manage: boolean;
  can_join_waitlist?: boolean;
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

export interface PublicSpeakerView {
  id: string;
  name: string;
  bio: string | null;
}

export interface PublicProgramItemView {
  submission_id: string;
  topic_title: string;
  topic_description: string | null;
  tags: string[];
  estimated_duration_minutes: number | null;
  speaker: PublicSpeakerView;
}

export type RegistrationStatus = 'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled';

export type ApplicationSourceType = 'direct' | 'speaker_fallback';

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
}

export interface AdminRegistrationApplicationDetail {
  reason: string;
  source_type?: ApplicationSourceType;
  source_speaker_submission_id?: string | null;
  waitlisted_at?: string | null;
  promoted_at?: string | null;
  promoted_by?: AdminReviewerSummary | null;
  promotion_override_reason?: string | null;
  reviewed_by: AdminReviewerSummary | null;
  reviewed_at: string | null;
  review_note: string | null;
}

export interface AttendeeView {
  id: string;
  status: RegistrationStatus;
  effective_status?: string;
  applied_at?: string;
  registered_at: string | null;
  attendee: AttendeeProfile;
  application?: AdminRegistrationApplicationDetail | null;
}

export interface AttendeeSummaryView {
  waitlisted?: number;
  pending: number;
  registered: number;
  rejected: number;
  cancelled: number;
  capacity: number;
  seats_remaining: number;
}

export interface AttendeeListResponse extends ListResponse<AttendeeView> {
  summary?: AttendeeSummaryView;
}

export type ApproveBlockedReason =
  | 'own_application'
  | 'event_full'
  | 'event_not_open'
  | 'started'
  | 'applicant_not_active'
  | 'not_pending'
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
}

export interface AdminRegistrationReviewHints {
  can_approve: boolean;
  can_reject: boolean;
  approve_blocked_reason: ApproveBlockedReason;
}

export interface AdminRegistrationView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  applied_at: string;
  registered_at: string | null;
  cancelled_at: string | null;
  applicant: AdminRegistrationApplicantView;
  event: AdminRegistrationEventSummary;
  application: AdminRegistrationApplicationDetail | null;
  review: AdminRegistrationReviewHints;
}

export type SubmissionStatus = 'pending' | 'approved' | 'rejected' | 'withdrawn';

export interface SubmissionEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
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
  submitted_at: string;
  updated_at: string;
  attendee_fallback?: AttendeeFallbackView;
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
  last_login_at: string | null;
  email_verified_at: string | null;
}

export interface AdminUserDetailView extends AdminUserView {
  registration_count: number;
  speaker_submission_count?: number;
  pending_application_count?: number;
  verification_audit?: VerificationAuditView | null;
  ownership_audit?: VerificationAuditView | null;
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

export interface AdminEmailView {
  id: string;
  event_id: string | null;
  user_id: string | null;
  recipient_email: string;
  notification_type: string;
  status: string;
  attempts: number;
  last_error: string | null;
  next_retry_at: string | null;
  created_at: string;
  sent_at: string | null;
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
  attendee_fallback_requested?: boolean;
  attendee_fallback_reason?: string | null;
}

/** v1.7 API-66 item. */
export interface WaitlistItemView {
  id: string;
  event_id: string;
  event_title: string;
  event_starts_at: string;
  event_status: EventStatus;
  event_capacity: number;
  event_registered_count: number;
  seats_remaining: number;
  active_pending_count: number;
  user: { id: string; name: string; email: string; status: UserStatus };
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

/** v1.7 API-68 response. */
export interface PromoteNextResult {
  event_id: string;
  requested_count: number;
  promoted_count: number;
  remaining_eligible_waitlist_count: number;
  promoted: { registration_id: string; user_id: string; promoted_at: string }[];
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
