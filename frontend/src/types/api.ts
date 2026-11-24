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

export type OccupationStatus = 'student' | 'working';
export type CloudExperienceBand = 'lt_1' | '1_3' | '3_5' | 'gt_5';

export interface ProfileView {
  occupation_status: OccupationStatus | null;
  school_name: string | null;
  cloud_experience_band: CloudExperienceBand | null;
  job_title: string | null;
  company_name: string | null;
  linkedin_url: string | null;
  facebook_url: string | null;
  complete: boolean;
  missing_fields: string[];
}

export interface ProfileUpdatePayload {
  occupation_status?: OccupationStatus | null;
  school_name?: string | null;
  cloud_experience_band?: CloudExperienceBand | null;
  job_title?: string | null;
  company_name?: string | null;
  linkedin_url?: string | null;
  facebook_url?: string | null;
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
  profile?: ProfileView;
}

export interface LoginResponse {
  user: UserView;
  expires_in: number;
  csrf_token: string;
}

export interface CsrfTokenResponse {
  csrf_token: string;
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
  opens_at?: string | null;
  closes_at: string | null;
  is_open: boolean;
}

export type ViewerParticipationType = 'attendee' | 'speaker';

export interface ViewerParticipationView {
  type: ViewerParticipationType;
  status: string;
  registration_id: string | null;
  submission_id: string | null;
  effective_status?: string;
}

export interface EventViewerView {
  participation: ViewerParticipationView | null;
  attendee_participation?: ViewerParticipationView | null;
  speaker_participation?: ViewerParticipationView | null;
  can_manage: boolean;
  can_register_as_attendee?: boolean;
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
  selection_criteria_note?: string | null;
  starts_at: string;
  ends_at: string;
  timezone: string;
  location: LocationView;
  capacity: number;
  registered_count: number | null;
  seats_remaining: number | null;
  registration_opens_at?: string | null;
  registration_closes_at: string | null;
  registration_window?: RegistrationWindowView;
  speaker_application_window: SpeakerApplicationWindowView;
  speaker_materials_closes_at: string | null;
  max_speakers: number | null;
  approved_speaker_count: number;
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

/** Admin-only event figures: the real room limit and the pending application count. */
export interface AdminEventFigures {
  venue_capacity_limit: number;
  pending_application_count: number;
  finalized_at: string | null;
}

export interface AdminEventSummaryView extends EventSummaryView, AdminEventFigures {}

export interface AdminEventView extends EventView, AdminEventFigures {}

export interface PublicSpeakerView {
  id: string;
  name: string;
  bio: string | null;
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

/** Admin-entered agenda slot (`/events/{id}/agenda`, `/admin/events/{id}/agenda`). */
export interface AgendaItemView {
  id: string;
  starts_at: string;
  ends_at: string;
  title: string;
  description: string | null;
  speaker_name: string | null;
  room: string | null;
  display_order: number;
}

export type RegistrationStatus = 'pending' | 'registered' | 'rejected' | 'cancelled' | 'revoked';

export interface RegistrationEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
}

export interface RegistrationApplicationView {
  reason: string;
  reviewed_at: string | null;
}

export type RegistrationClosedReason =
  | 'converted_to_speaker'
  | 'withdrawn'
  | 'rejected_by_admin'
  | 'revoked_by_admin';

export interface RegistrationView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  /** Why a closed attendee row was closed; `converted_to_speaker` means a speaker approval replaced it. */
  closed_reason?: RegistrationClosedReason | null;
  applied_at?: string;
  registered_at: string | null;
  cancelled_at: string | null;
  can_cancel_until: string | null;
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
  checked_in_at?: string | null;
  check_in_method?: CheckInMethod | string | null;
  attendee: AttendeeProfile;
  application?: AdminRegistrationApplicationDetail | null;
}

export interface AttendeeSummaryView {
  pending: number;
  registered: number;
  checked_in?: number;
  rejected: number;
  cancelled: number;
  revoked?: number;
  capacity: number;
  seats_remaining: number;
}

export type AttendeeSummary = AttendeeSummaryView;

export interface AttendeeListResponse extends ListResponse<AttendeeView> {
  summary?: AttendeeSummaryView;
}

export type ApproveBlockedReason =
  | 'own_application'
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
  /** Selection profile: visible to Admins only. */
  occupation_status: OccupationStatus | null;
  school_name: string | null;
  job_title: string | null;
  company_name: string | null;
  cloud_experience_band: CloudExperienceBand | null;
  linkedin_url: string | null;
  facebook_url: string | null;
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

export type AdminReviewHintsView = AdminRegistrationReviewHints;

export interface ApplicantAttendanceBriefView {
  checked_in_count: number;
  tracked_completed_registered_count: number;
  no_show_count: number;
}

export interface AdminRegistrationView {
  id: string;
  status: RegistrationStatus;
  effective_status: string;
  pending_age_seconds?: number | null;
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
  /** Repeat after `409 confirmation_required` to approve over the target or room limit. */
  confirm_over_limit?: boolean;
}

export type AdminRegistrationSort =
  | 'applied_at'
  | '-applied_at'
  | 'links_first';

export interface AdminRegistrationsQueryParams {
  event_id?: string;
  status?: RegistrationStatus;
  q?: string;
  sort?: AdminRegistrationSort;
  occupation_status?: OccupationStatus;
  cloud_experience_band?: CloudExperienceBand;
  has_links?: boolean;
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
  attendee_application_result?: 'created' | 'already_exists' | 'not_requested';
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
  | 'speaker_submission_received'
  | 'speaker_submission_reviewed'
  | 'speaker_submission_revoked'
  | 'speaker_submission_revision_requested'
  | 'event_cancelled'
  | 'event_schedule_changed'
  | 'event_reminder_24h';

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
  registration_opens_at?: string | null;
  registration_closes_at?: string | null;
  selection_criteria_note?: string | null;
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
  apply_as_attendee?: boolean;
  attendee_reason?: string | null;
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

/** Finding 11: API-101 System Health Dashboard (`GET /api/v1/admin/ops/health`). */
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

/** Finding 11: API-102 Unified Admin Audit Log (`GET /api/v1/admin/audit-logs`). */
export type AdminAuditAction =
  | 'user.role_changed'
  | 'user.suspended'
  | 'user.reactivated'
  | 'user.verified_by_admin'
  | 'event.published'
  | 'event.cancelled'
  | 'event.draft_deleted'
  | 'event.deleted'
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
