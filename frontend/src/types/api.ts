export type UserRole = 'user' | 'admin';
export type UserStatus = 'active' | 'suspended';

export interface UserView {
  id: string;
  email: string;
  name: string;
  role: UserRole;
  status: UserStatus;
  email_verified: boolean;
  created_at: string;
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

export type ViewerParticipationType = 'attendee' | 'speaker';

export interface ViewerParticipationView {
  type: ViewerParticipationType;
  status: string;
  registration_id: string | null;
  submission_id: string | null;
}

export interface EventViewerView {
  participation: ViewerParticipationView | null;
  can_manage: boolean;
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
  speaker_application_window: SpeakerApplicationWindowView;
  speaker_materials_closes_at: string | null;
  max_speakers: number | null;
  approved_speaker_count: number;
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

export type RegistrationStatus = 'registered' | 'cancelled';

export interface RegistrationEventSummary {
  id: string;
  title: string;
  status: EventStatus;
  starts_at: string;
  ends_at: string;
}

export interface RegistrationView {
  id: string;
  status: RegistrationStatus;
  registered_at: string;
  cancelled_at: string | null;
  can_cancel_until: string | null;
  event: RegistrationEventSummary;
  effective_status: string;
}

export interface AttendeeProfile {
  id: string;
  name: string;
  email: string;
}

export interface AttendeeView {
  id: string;
  status: RegistrationStatus;
  registered_at: string;
  attendee: AttendeeProfile;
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

export interface AdminUserView {
  id: string;
  email: string;
  name: string;
  role: UserRole;
  status: UserStatus;
  email_verified: boolean;
  created_at: string;
}

export interface AdminUserDetailView extends AdminUserView {
  suspended_at: string | null;
  suspended_reason: string | null;
  managed_event_count?: number;
  registration_count: number;
  speaker_submission_count?: number;
}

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
}
