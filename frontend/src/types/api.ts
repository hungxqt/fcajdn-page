// Canonical backend response DTOs generated from Rust (`src/views/*.rs`) via `ts-rs`.
// Regenerate with `cargo test --test ts_bindings -- --test-threads=1` (`tests/ts_bindings.rs`).
export * from './generated';

import type {
  AdminApplicantBrief,
  AdminApplicationDetailView,
  AdminEmailView,
  AdminEventView,
  AdminFeedbackAttendeeBriefView,
  AdminFeedbackItemView,
  AdminFeedbackSubmissionBriefView,
  AdminOpsEmailHealthView,
  AdminOpsInvariantsHealthView,
  AdminOpsOutboxHealthView,
  AdminOpsQueueHealthView,
  AdminOpsStorageCleanupHealthView,
  AdminRegistrationEventBrief,
  AdminRegistrationView,
  AdminReviewHintsView,
  AdminUserView,
  AdminVerifyAccountView,
  AnnouncementAudience,
  ApplicantView,
  AttendeeBrief,
  AttendeeSummaryView,
  AttendeeView,
  CheckInActorView,
  CheckInParticipantView,
  CheckInResponseView,
  DownloadUrlView,
  EmailEventView,
  FeedbackDistributionView,
  InitUploadView,
  ListResponse,
  LoginResponse,
  MyRegistrationApplicationView,
  PreferenceView,
  PreferencesResponse,
  PublicProgramSpeakerView,
  RegistrationEventBrief,
  ReviewerView,
  SharedSlideProgramView,
  SpeakerDigestEventMetricsView,
  SpeakerDigestSessionMetricsView,
  SpeakerDigestTalkContextView,
  SubmissionEventView,
  SubmissionFileView,
  TicketEventView,
  TicketParticipantView,
  UnsubscribeView,
  UploadTargetView,
  UserAttendanceEventBriefView,
  UserAttendanceHistoryItemView,
  UserRegistrationHistoryItemView,
  UserView,
  ViewerParticipationView,
  ViewerView,
  AdminEventStaffListResponse,
  AdminEventStaffView,
  AdminEventStaffSummaryView,
  AdminEventStaffUserView,
  StaffActorBriefView,
  StaffEventSummaryView,
  StaffLocationView,
  EventStaffRole,
  EmailSuppressionListResponse,
  EmailSuppressionView,
  EmailSuppressionSummaryView,
  SuppressionActorView,
  UserNotificationListResponse,
  UserNotificationView,
  MarkNotificationReadResponse,
  MarkAllNotificationsReadResponse,
  CertificateOwnerView,
  CertificatePublicView,
  AdminIntakeQuestionView,
  AdminIntakeQuestionsResponse,
  IntakeQuestionView,
  LiftRestrictionResponse,
  ApplicationAnswerView,
  ParticipationRestrictionView,
  SpeakerReviewHintsView,
  ViewerRestrictionView,
  CheckInPackResponse,
  CheckInPackEntryView,
  CheckInPackEventView,
  SyncCheckInsResponse,
  SyncCheckInItemView,
  BadgeItemView,
  BadgeLayout,
  BadgeRoleKind,
  BadgeRosterResponse,
  KioskConfigView,
  KioskEventSummaryView,
  KioskLockResponse,
  KioskLookupItemView,
  KioskLookupResponse,
  UnlockKioskRequest,
  UpsertKioskConfigRequest,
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
export type AccountVerificationMethod = 'email_link' | 'admin_manual' | 'google_oauth' | null;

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

export type OccupationStatus = 'student' | 'working';
export type CloudExperienceBand = 'lt_1' | '1_3' | '3_5' | 'gt_5';

export interface ProfileUpdatePayload {
  occupation_status?: OccupationStatus | null;
  school_name?: string | null;
  cloud_experience_band?: CloudExperienceBand | null;
  job_title?: string | null;
  company_name?: string | null;
  linkedin_url?: string | null;
  facebook_url?: string | null;
}

export interface LoginMfaRequiredResponse {
  status: 'mfa_required';
  mfa_challenge_token: string;
  expires_in: number;
}

export type LoginFlowOutcome =
  | { status: 'authenticated'; user: UserView }
  | { status: 'mfa_required'; mfaChallengeToken?: string; expiresIn: number };

export type StepUpCredentialPayload = {
  current_password?: string | null;
  step_up_token?: string | null;
};

export type { LinkedOAuthIdentityView } from './generated/LinkedOAuthIdentityView';
export type { OAuthStartResponse } from './generated/OAuthStartResponse';
export type { SecurityMethodsView } from './generated/SecurityMethodsView';
export type { StepUpPasskeyOptionsResponse } from './generated/StepUpPasskeyOptionsResponse';
export type { StepUpProofResponse } from './generated/StepUpProofResponse';
export type { StepUpStatusResponse } from './generated/StepUpStatusResponse';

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

export type ViewerParticipationType = 'attendee' | 'speaker' | 'co_speaker';
export type EventViewerView = ViewerView;

/** Admin-only event figures: the real room limit and the pending application count. */
export type AdminEventFigures = Pick<
  AdminEventView,
  'venue_capacity_limit' | 'pending_application_count' | 'finalized_at'
>;

export type PublicSpeakerView = PublicProgramSpeakerView;
export type PublicSharedSlideView = SharedSlideProgramView;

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
export type ReconfirmationStatus =
  | 'not_requested'
  | 'pending'
  | 'confirmed'
  | 'released'
  | 'auto_released';

export type {
  RsvpReconfirmationInspectView,
  RsvpReconfirmationResponseView,
  ReconfirmationCountsView,
} from './generated';

export type RsvpReconfirmationAction = 'confirm' | 'release';
export type RegistrationClosedReason =
  | 'converted_to_speaker'
  | 'withdrawn'
  | 'rejected_by_admin'
  | 'revoked_by_admin';

export type RegistrationEventSummary = RegistrationEventBrief;
export type RegistrationApplicationView = MyRegistrationApplicationView;
export type AttendeeProfile = AttendeeBrief;
export type AttendeeSummary = AttendeeSummaryView;

export interface AttendeeListResponse extends ListResponse<AttendeeView> {
  summary?: AttendeeSummaryView;
}

export interface AdminRegistrationListResponse extends ListResponse<AdminRegistrationView> {
  stale_pending_count?: number;
}

export type AdminRegistrationApplicationDetail = AdminApplicationDetailView;

export type BatchReviewDecision = 'approve' | 'reject';
export type BatchReviewItemOutcomeKind =
  | 'approved'
  | 'rejected'
  | 'already_registered'
  | 'already_rejected';

export type ApproveBlockedReason =
  | AdminReviewHintsView['approve_blocked_reason']
  | SpeakerReviewHintsView['approve_blocked_reason']
  | 'event_started';

export type ModerationBlockReason =
  | ApproveBlockedReason
  | AdminReviewHintsView['reject_blocked_reason']
  | AdminReviewHintsView['revoke_blocked_reason']
  | SpeakerReviewHintsView['request_changes_blocked_reason']
  | SpeakerReviewHintsView['reject_blocked_reason']
  | SpeakerReviewHintsView['revoke_blocked_reason'];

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

export type UploadPresignInstruction = UploadTargetView;
export type SubmissionUploadInitResponse = InitUploadView;
export type SubmissionDownloadUrlResponse = DownloadUrlView;

export type AdminApplicantView = ApplicantView;
export type AdminReviewerSummary = ReviewerView;

export type NotificationPreferenceView = PreferenceView;
export type NotificationPreferenceListResponse = PreferencesResponse;
export type UnsubscribeResponse = UnsubscribeView;

export type AdminVerificationFilter = 'all' | 'verified' | 'unverified';
export type AdminVerifyAccountResult = AdminVerifyAccountView;

export type EmailNotificationType = AdminEmailView['notification_type'];
export type AdminEmailEventBrief = EmailEventView;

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
export type UserRegistrationHistoryResponse = ListResponse<UserRegistrationHistoryItemView>;

export type FeedbackStarRating = 1 | 2 | 3 | 4 | 5;
export type FeedbackDistribution = FeedbackDistributionView;
export type SpeakerDigestTalkContext = SpeakerDigestTalkContextView;
export type SpeakerDigestSessionMetrics = SpeakerDigestSessionMetricsView;
export type SpeakerDigestEventMetrics = SpeakerDigestEventMetricsView;
export type FeedbackUnavailableReason =
  | 'event_cancelled'
  | 'event_not_ended'
  | 'submission_not_approved'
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
  | 'event.staff_assigned'
  | 'event.staff_revoked'
  | 'event.finalized'
  | 'waitlist.promoted'
  | 'attendee.manually_added'
  | 'attendee.rejected'
  | 'attendee.revoked'
  | 'speaker.rejected'
  | 'speaker.revoked'
  | 'participation_restriction.lifted'
  | 'policy.email_ownership_updated'
  | 'policy.realtime_feature_flags_updated'
  | 'policy.multi_account_updated'
  | 'event_series.created'
  | 'event_series.updated'
  | 'topic_request.moderated'
  | 'topic_request.merged'
  | 'qa.moderated'
  | 'venue_map.updated'
  | 'check_in.recorded'
  | 'check_in.offline_discarded'
  | 'lucky_draw.prize_created'
  | 'lucky_draw.prize_updated'
  | 'lucky_draw.prize_archived'
  | 'lucky_draw.executed'
  | 'lucky_draw.winner_claimed'
  | 'lucky_draw.winner_forfeited'
  | 'chatops.endpoint_created'
  | 'chatops.endpoint_updated'
  | 'chatops.endpoint_deleted'
  | 'chatops.test_sent'
  | string;

export type AdminAuditTargetType =
  | 'user'
  | 'event'
  | 'registration'
  | 'speaker_submission'
  | 'policy'
  | 'event_series'
  | 'topic_request'
  | 'lucky_draw'
  | 'chatops_endpoint'
  | string;

export type AdminAnnouncementAuthorView = ReviewerView;

// Re-export unused-locally type symbols explicitly so `ViewerParticipationView` and
// `AdminUserView`/`SubmissionFileView` stay visibly cross-referenced cleanly.
export type {
  AdminUserView,
  SubmissionFileView,
  ViewerParticipationView,
};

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
  technical_interests?: string[];
  personalization_enabled?: boolean;
}

export interface CloneEventPayload {
  title?: string | null;
  starts_at: string;
  ends_at?: string | null;
  include_prep_checklist?: boolean;
  include_sponsors?: boolean;
  include_volunteer_roles?: boolean;
}

export interface IntakeAnswerInput {
  question_id: string;
  value: string | string[] | boolean;
}

export interface RegistrationApplyPayload {
  reason: string;
  answers?: IntakeAnswerInput[];
}

export interface BatchReviewRegistrationsPayload {
  decision: BatchReviewDecision;
  registration_ids: string[];
  review_note?: string | null;
  confirm_over_limit?: boolean;
}

export interface ApproveRegistrationParams {
  review_note?: string;
  /** Repeat after `409 confirmation_required` to approve over the target or room limit. */
  confirm_over_limit?: boolean;
}

export type AdminRegistrationSort = 'applied_at' | '-applied_at' | 'links_first';

export interface AdminRegistrationsQueryParams {
  event_id?: string;
  status?: RegistrationStatus;
  stale_hours?: number;
  q?: string;
  sort?: AdminRegistrationSort;
  occupation_status?: OccupationStatus;
  cloud_experience_band?: CloudExperienceBand;
  has_links?: boolean;
  page?: number;
  page_size?: number;
}

export interface AdminSubmissionSchedulePatchPayload {
  session_starts_at?: string | null;
  session_ends_at?: string | null;
  session_room?: string | null;
  display_order?: number;
  admin_share_slides_approved?: boolean;
  admin_public_slides_approved?: boolean;
  recording_url?: string | null;
  repo_url?: string | null;
  resources_locked_by_admin?: boolean;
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
  registration_opens_at?: string | null;
  registration_closes_at?: string | null;
  selection_criteria_note?: string | null;
  speaker_applications_enabled?: boolean;
  speaker_application_closes_at?: string | null;
  speaker_materials_closes_at?: string | null;
  max_speakers?: number | null;
  series_id?: string | null;
  topic_tags?: string[];
  qa_enabled?: boolean;
  qa_require_check_in?: boolean;
  networking_directory_enabled?: boolean;
  live_engagement_enabled?: boolean;
  rsvp_reconfirmation_enabled?: boolean;
  rsvp_reconfirmation_lead_hours?: number | null;
  rsvp_reconfirmation_auto_release_enabled?: boolean;
  rsvp_reconfirmation_deadline_hours?: number | null;
}

/** An edit sends only the fields that changed, so it never overwrites settings saved elsewhere. */
export type EventPatchPayload = Partial<EventMutationPayload>;

export interface SubmissionPayload {
  topic_title: string;
  topic_description?: string | null;
  speaker_bio?: string | null;
  tags?: string[];
  estimated_duration_minutes?: number | null;
  notes_to_admin?: string | null;
  speaker_share_slides?: boolean;
  speaker_allow_public_slides?: boolean;
  apply_as_attendee?: boolean;
  attendee_reason?: string | null;
  save_as_default_bio?: boolean;
  topic_request_id?: string | null;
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

export interface ModerationReasonPayload {
  review_note: string;
}

export interface LiftParticipationRestrictionPayload {
  reason: string;
}

export interface EmailPreviewVariant {
  decision?: 'approved' | 'rejected';
  after_approval?: boolean;
  review_note?: string;
  revoke_note?: string;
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
  preview_qr_ticket_id?: string | null;
  preview_qr_payload?: string | null;
  preview_qr_png_base64?: string | null;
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

// ============================================================================
// Wave 4: Scoped Staff, Notifications, Deliverability, Knowledge Hub & Offline Check-In
// ============================================================================

export type {
  AdminEventStaffListResponse,
  AdminEventStaffView,
  AdminEventStaffSummaryView,
  AdminEventStaffUserView,
  StaffActorBriefView,
  StaffEventSummaryView,
  StaffLocationView,
  EventStaffRole,
  EmailSuppressionListResponse,
  EmailSuppressionView,
  EmailSuppressionSummaryView,
  SuppressionActorView,
  UserNotificationListResponse,
  UserNotificationView,
  MarkNotificationReadResponse,
  MarkAllNotificationsReadResponse,
  CertificateOwnerView,
  CertificatePublicView,
  AdminIntakeQuestionView,
  AdminIntakeQuestionsResponse,
  IntakeQuestionView,
  LiftRestrictionResponse,
  ApplicationAnswerView,
  ParticipationRestrictionView,
  SpeakerReviewHintsView,
  ViewerRestrictionView,
  CheckInPackResponse,
  CheckInPackEntryView,
  CheckInPackEventView,
  SyncCheckInsResponse,
  SyncCheckInItemView,
  BadgeItemView,
  BadgeLayout,
  BadgeRoleKind,
  BadgeRosterResponse,
  KioskConfigView,
  KioskEventSummaryView,
  KioskLockResponse,
  KioskLookupItemView,
  KioskLookupResponse,
  UnlockKioskRequest,
  UpsertKioskConfigRequest,
};

export interface AssignEventStaffPayload {
  email?: string | null;
  user_id?: string | null;
  staff_role: EventStaffRole;
}

export interface ListMyStaffEventsParams {
  status?: 'upcoming' | 'past' | 'all' | 'published' | 'completed' | 'cancelled';
  staff_role?: EventStaffRole;
  q?: string;
  sort?: string;
  page?: number;
  page_size?: number;
}

export interface ListEmailSuppressionsParams {
  status?: 'active' | 'lifted' | 'all';
  reason?: 'hard_bounce' | 'complaint' | 'manual_admin';
  q?: string;
  page?: number;
  page_size?: number;
}

export interface LiftEmailSuppressionPayload {
  lift_reason: string;
}

export interface ListMyNotificationsParams {
  unread_only?: boolean;
  page?: number;
  page_size?: number;
}

export interface UpdateEventRecapPayload {
  recap_markdown?: string | null;
  recording_url?: string | null;
}

export interface UpdateSpeakerResourcesPayload {
  recording_url?: string | null;
  repo_url?: string | null;
}

export type IntakeFieldType = AdminIntakeQuestionView['field_type'];

export interface UpsertIntakeQuestionInput {
  id?: string | null;
  label: string;
  help_text?: string | null;
  field_type: IntakeFieldType;
  options: string[];
  is_required: boolean;
}

export interface PutIntakeQuestionsPayload {
  questions: UpsertIntakeQuestionInput[];
}

export interface SyncCheckInEntryInput {
  ticket_id: string;
  method: CheckInMethod;
  scanned_at: string;
}

export interface SyncCheckInsPayload {
  entries: SyncCheckInEntryInput[];
}

// ============================================================================
// Wave 5: Sessions, Passkeys, Data Export, Co-Speakers, Q&A, Analytics, Series,
// Calendar Feeds, Topic Bank, Badges, Reactions, Presence, Venue Maps, Recaps, UI Hints
// ============================================================================

import type {
  ActiveSessionView,
  ActiveSessionsListResponse,
  AdminAnalyticsOverviewView,
  AdminAttributionChannelView,
  AdminDistributionBucketView,
  AdminEngagementAnalyticsView,
  AdminLiveEventAnalyticsView,
  AdminOpsFrictionView,
  AdminOpsChatopsHealthView,
  AdminResourceAnalyticsView,
  AdminSpeakerAnalyticsView,
  AdminTopicAnalyticsView,
  AdminTopicHighlightView,
  AdminVolunteerAnalyticsView,
  AttributionCampaignRowView,
  AttributionFunnelRowView,
  AttributionSummaryView,
  ChatopsDeliveryListResponse,
  ChatopsDeliveryStatus,
  ChatopsDeliveryView,
  ChatopsEndpointListResponse,
  ChatopsEndpointView,
  ChatopsProvider,
  ChatopsTestPingResponse,
  ChatopsThresholdConfig,
  ChatopsTriggerType,
  CoSpeakerInviteView,
  CreateChatopsEndpointRequest,
  EventAttributionOverviewView,
  EventPresenceSummaryView,
  EventQuestionListResponse,
  EventQuestionView,
  EventReactionsSummaryView,
  EventSeriesDetailView,
  EventSeriesListResponse,
  EventSeriesSummaryView,
  EventSeriesView,
  EventLabChecklistItemView,
  EventLabChecklistView,
  EventVenueMapView,
  ExportCalendarFeedView,
  AdminEventLabChecklistView,
  AdminEventLabReadinessView,
  AdminLabChecklistItemStatView,
  ApplyLabChecklistTemplateRequest,
  ApplyLabTemplateMode,
  CreateLabChecklistTemplateRequest,
  LabChecklistCategoryDto,
  LabChecklistItemInput,
  LabChecklistTemplateItemView,
  LabChecklistTemplateListResponse,
  LabChecklistTemplateView,
  ReplaceEventLabChecklistRequest,
  ToggleLabChecklistProgressRequest,
  UpdateLabChecklistTemplateRequest,
  UpdateChatopsEndpointRequest,
  ExportMemberProfileView,
  LegacySpeakerImportSuggestionView,
  MemberActivityTab,
  MemberAttendanceItemView,
  MemberBadgeItemView,
  MemberCertificateItemView,
  MemberLinksView,
  MemberProfessionalInfoView,
  MemberProfileActivityPageView,
  MemberProfileSectionsView,
  MemberProfileSettingsView,
  MemberProfileSummaryView,
  MemberProfileView,
  MemberProfileVisibilityView,
  MemberTalkItemView,
  MemberVisibilityPatchParams,
  MemberVolunteerItemView,
  UpdateMemberProfileParams,
  MyBadgesResponse,
  MyCalendarFeedView,
  MyCoSpeakerInvitationView,
  PasskeyAuthenticationOptionsResponse,
  PasskeyRegistrationOptionsResponse,
  PasskeyView,
  PasskeysListResponse,
  PersonalDataExportView,
  QuestionUpvoteResponseView,
  EventRecommendationsResponse,
  RecommendationMode,
  RecommendationReasonKind,
  RecommendationReasonView,
  RecommendedEventItemView,
  ReferralCodeListResponse,
  ReferralCodeView,
  SessionRenewResponse,
  SubscriptionPreferenceView,
  SubscriptionsResponse,
  TopicRequestView,
  TopicVoteResponseView,
  UiHintsResponse,
  UserBadgeView,
  UserEventRecapView,
  MyEventRecapSummaryView,
  VenueMapZone,
  PrepCategory,
  PrepTaskStatus,
  PrepAssigneeRoleLabel,
  PrepAssigneeOptionView,
  PrepTemplateItemView,
  PrepTemplateSummaryView,
  PrepTemplateDetailView,
  PrepTemplateListResponse,
  PrepTaskView,
  PrepChecklistSummaryView,
  PublicCommunityImpactView,
  PublicImpactHeadlineView,
  PublicImpactPeriodPointView,
  PublicResourceImpactView,
  PublicSeriesHighlightView,
  PublicSpeakerImpactView,
  PublicTagImpactView,
  PublicTopicImpactView,
  PublicVolunteerImpactView,
  EventPrepChecklistResponse,
  PrepTemplateItemInput,
  CreatePrepTemplateRequest,
  UpdatePrepTemplateRequest,
  ArchivePrepTemplateRequest,
  ApplyPrepTemplateRequest,
  CreatePrepTaskRequest,
  UpdatePrepTaskRequest,
  ReorderPrepTasksRequest,
} from './generated';

export type {
  ActiveSessionView,
  ActiveSessionsListResponse,
  AdminAnalyticsOverviewView,
  AdminAttributionChannelView,
  AdminDistributionBucketView,
  AdminEngagementAnalyticsView,
  AdminLiveEventAnalyticsView,
  AdminOpsFrictionView,
  AdminOpsChatopsHealthView,
  AdminResourceAnalyticsView,
  AdminSpeakerAnalyticsView,
  AdminTopicAnalyticsView,
  AdminTopicHighlightView,
  AdminVolunteerAnalyticsView,
  AttributionCampaignRowView,
  AttributionFunnelRowView,
  AttributionSummaryView,
  ChatopsDeliveryListResponse,
  ChatopsDeliveryStatus,
  ChatopsDeliveryView,
  ChatopsEndpointListResponse,
  ChatopsEndpointView,
  ChatopsProvider,
  ChatopsTestPingResponse,
  ChatopsThresholdConfig,
  ChatopsTriggerType,
  CoSpeakerInviteView,
  CreateChatopsEndpointRequest,
  EventAttributionOverviewView,
  EventPresenceSummaryView,
  EventQuestionListResponse,
  EventQuestionView,
  EventReactionsSummaryView,
  EventSeriesDetailView,
  EventSeriesListResponse,
  EventSeriesSummaryView,
  EventSeriesView,
  EventLabChecklistItemView,
  EventLabChecklistView,
  EventVenueMapView,
  ExportCalendarFeedView,
  AdminEventLabChecklistView,
  AdminEventLabReadinessView,
  AdminLabChecklistItemStatView,
  ApplyLabChecklistTemplateRequest,
  ApplyLabTemplateMode,
  CreateLabChecklistTemplateRequest,
  LabChecklistCategoryDto,
  LabChecklistItemInput,
  LabChecklistTemplateItemView,
  LabChecklistTemplateListResponse,
  LabChecklistTemplateView,
  ReplaceEventLabChecklistRequest,
  ToggleLabChecklistProgressRequest,
  UpdateLabChecklistTemplateRequest,
  UpdateChatopsEndpointRequest,
  ExportMemberProfileView,
  LegacySpeakerImportSuggestionView,
  MemberActivityTab,
  MemberAttendanceItemView,
  MemberBadgeItemView,
  MemberCertificateItemView,
  MemberLinksView,
  MemberProfessionalInfoView,
  MemberProfileActivityPageView,
  MemberProfileSectionsView,
  MemberProfileSettingsView,
  MemberProfileSummaryView,
  MemberProfileView,
  MemberProfileVisibilityView,
  MemberTalkItemView,
  MemberVisibilityPatchParams,
  MemberVolunteerItemView,
  UpdateMemberProfileParams,
  MyBadgesResponse,
  MyCalendarFeedView,
  MyCoSpeakerInvitationView,
  PasskeyAuthenticationOptionsResponse,
  PasskeyRegistrationOptionsResponse,
  PasskeyView,
  PasskeysListResponse,
  PersonalDataExportView,
  QuestionUpvoteResponseView,
  EventRecommendationsResponse,
  RecommendationMode,
  RecommendationReasonKind,
  RecommendationReasonView,
  RecommendedEventItemView,
  ReferralCodeListResponse,
  ReferralCodeView,
  SessionRenewResponse,
  SubscriptionPreferenceView,
  SubscriptionsResponse,
  TopicRequestView,
  TopicVoteResponseView,
  UiHintsResponse,
  UserBadgeView,
  UserEventRecapView,
  MyEventRecapSummaryView,
  VenueMapZone,
  PrepCategory,
  PrepTaskStatus,
  PrepAssigneeRoleLabel,
  PrepAssigneeOptionView,
  PrepTemplateItemView,
  PrepTemplateSummaryView,
  PrepTemplateDetailView,
  PrepTemplateListResponse,
  PrepTaskView,
  PrepChecklistSummaryView,
  PublicCommunityImpactView,
  PublicImpactHeadlineView,
  PublicImpactPeriodPointView,
  PublicResourceImpactView,
  PublicSeriesHighlightView,
  PublicSpeakerImpactView,
  PublicTagImpactView,
  PublicTopicImpactView,
  PublicVolunteerImpactView,
  EventPrepChecklistResponse,
  PrepTemplateItemInput,
  CreatePrepTemplateRequest,
  UpdatePrepTemplateRequest,
  ArchivePrepTemplateRequest,
  ApplyPrepTemplateRequest,
  CreatePrepTaskRequest,
  UpdatePrepTaskRequest,
  ReorderPrepTasksRequest,
};

export type ReactionKind = 'applause' | 'insightful' | 'question' | 'fire' | 'heart';
export type LabChecklistCategory = LabChecklistCategoryDto;
export type PresenceSurface = 'event' | 'qa' | 'program';
export type TopicRequestStatus = TopicRequestView['status'];
export type QuestionModerationStatus = 'open' | 'answered' | 'hidden';

export interface FinishPasskeyRegistrationPayload {
  challenge_id: string;
  nickname?: string | null;
  credential: Record<string, unknown>;
}

export interface FinishPasskeyAuthenticationPayload {
  challenge_id: string;
  credential: Record<string, unknown>;
}

export interface InviteCoSpeakerPayload {
  email: string;
}

export interface AcceptCoSpeakerPayload {
  speaker_bio?: string | null;
}

export interface UpsertNotificationSubscriptionPayload {
  series_id?: string | null;
  topic_tag?: string | null;
  email_enabled?: boolean;
}

export interface CreateSeriesPayload {
  slug: string;
  title: string;
  description?: string | null;
  region?: string | null;
}

export interface UpdateSeriesPayload {
  slug?: string;
  title?: string;
  description?: string | null;
  region?: string | null;
  is_archived?: boolean;
}

export interface CreateTopicRequestPayload {
  title: string;
  description?: string | null;
  tags?: string[];
}

export interface UpdateTopicRequestPayload {
  title?: string;
  description?: string | null;
  tags?: string[];
}

export interface ModerateTopicRequestPayload {
  status?: TopicRequestStatus;
  target_event_id?: string | null;
  moderation_note?: string | null;
}

export interface SpeakerInterestPayload {
  note?: string | null;
}

export interface MergeTopicRequestPayload {
  target_topic_id: string;
  moderation_note?: string | null;
}

export interface CreateQuestionPayload {
  body: string;
  is_anonymous?: boolean;
  submission_id?: string | null;
}

export interface ModerateQuestionPayload {
  is_pinned?: boolean;
  status?: QuestionModerationStatus;
}

export interface UpsertVenueMapPayload {
  title: string;
  width: number;
  height: number;
  zones: VenueMapZone[];
}

export interface UpsertDirectoryConsentPayload {
  opted_in: boolean;
  show_linkedin: boolean;
  show_github: boolean;
  focus_tags: string[];
  networking_note?: string | null;
  save_tags_to_profile?: boolean;
}

export interface DirectoryQueryParams {
  q?: string;
  role?: string;
  experience?: string;
  occupation?: string;
  tag?: string;
  page?: number;
  per_page?: number;
}

export interface CreateReferralCodePayload {
  code: string;
  label: string;
  partner_category?: string;
  event_id?: string | null;
  is_active?: boolean;
}

export interface UpdateReferralCodePayload {
  label?: string;
  partner_category?: string;
  is_active?: boolean;
}

export interface ListChatopsEndpointsParams {
  event_id?: string;
  provider?: ChatopsProvider;
}

export interface ListChatopsDeliveriesParams {
  endpoint_id?: string;
  event_id?: string;
  status?: ChatopsDeliveryStatus;
  trigger_type?: ChatopsTriggerType;
  page?: number;
  page_size?: number;
}
