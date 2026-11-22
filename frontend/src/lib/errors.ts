import { ApiError } from './api';
import type { FieldValidationError } from '../types/api';

const GENERIC_ERROR_MESSAGE = 'Something went wrong. Please try again.';
const GENERIC_FIELD_ERROR_MESSAGE = 'Enter a valid value.';

const ERROR_MESSAGES: Record<string, string> = {
  invalid_credentials: 'The email or password is incorrect.',
  email_not_verified: 'Verify your email before signing in.',
  account_suspended: 'Your account is suspended.',
  email_already_exists: 'This email address is already registered.',
  invalid_current_password: 'The current password is incorrect.',
  password_unchanged: 'The new password must differ from the current password.',
  invalid_token: 'This link is invalid or has expired.',
  token_expired: 'This link has expired. Request a new email.',
  token_already_used: 'This link has already been used.',
  unauthorized: 'Your session has expired. Sign in again.',
  forbidden: 'You do not have permission to do this.',
  invalid_role: 'Select a valid role.',
  last_admin_protected: 'The last active admin cannot be demoted.',
  cannot_review_own_submission: 'You cannot review your own proposal.',
  already_speaker: 'You already have a speaker proposal for this event.',
  application_already_pending: 'A registration application is already pending review.',
  application_not_pending: 'This application is no longer pending review.',

  not_found: 'The requested resource could not be found.',
  event_not_found: 'This event does not exist or has been removed.',
  event_not_open_for_registration: 'Registration is not open for this event.',
  registration_window_closed: 'The registration deadline has passed.',
  cancellation_window_closed: 'The cancellation deadline for this event has passed.',
  withdrawal_window_closed: 'Applications cannot be withdrawn after the event starts.',
  event_full: 'This event is full or already has a waitlist.',
  event_not_full: 'This event still has space. Submit a registration instead of joining the waitlist.',
  already_waitlisted: 'You are already on the waitlist for this event.',
  registration_not_waitlisted: 'This registration is no longer waitlisted.',
  waitlist_fifo_violation: 'This application is not first on the waitlist. Use a priority override and provide a reason if needed.',
  registration_window_closed_for_fallback: 'Attendee fallback cannot be enabled after registration closes.',
  already_registered: 'You are already registered for this event.',
  already_applied: 'Your registration application is already pending review.',
  registration_not_pending: 'This registration is no longer pending review.',
  registration_not_active: 'This registration was rejected and cannot be canceled or withdrawn.',
  application_limit_reached: 'You reached the registration application limit for this event.',
  participation_conflict: 'You can have only one role, attendee or speaker, for each event.',
  already_cancelled: 'This registration was already canceled.',
  invalid_event_state: 'This action is not available in the event’s current state.',
  invalid_state_transition: 'The current status does not allow this action.',
  capacity_below_registrations: 'Capacity cannot be lower than the number of confirmed attendees.',
  cannot_edit_non_draft_or_published: 'Completed or canceled events cannot be edited.',
  cannot_delete_non_draft: 'Only draft events can be deleted.',

  speaker_applications_disabled: 'This event is not accepting speaker proposals.',
  speaker_application_window_closed: 'The speaker proposal deadline has passed.',
  event_not_open_for_speaker_applications: 'This event is not accepting speaker proposals.',
  speaker_quota_full: 'This event has reached its speaker limit.',
  speaker_limit_reached: 'This event has reached its approved speaker limit.',
  speaker_limit_below_approved: 'The speaker limit cannot be lower than the number already approved.',
  submission_not_found: 'The speaker proposal could not be found.',
  submission_not_editable: 'This proposal cannot be edited in its current state.',
  submission_not_withdrawable: 'This proposal cannot be withdrawn in its current state.',
  submission_already_reviewed: 'This proposal has already been reviewed.',
  submission_not_pending: 'This proposal is no longer pending review.',
  submission_not_approved: 'Only approved proposals can be scheduled or approved for material sharing.',
  submission_not_eligible_for_sharing: 'Slide sharing cannot be changed for this proposal.',
  session_schedule_out_of_bounds: 'An approved session falls outside the new event schedule. Update the session schedule first.',
  slide_file_required: 'Upload an active slide file before approving material sharing.',
  slides_not_available: 'Presentation materials are not available for download.',
  at_least_one_field_required: 'Provide at least one field to update.',
  session_time_pair_required: 'Enter both the session start and end times, or leave both blank.',
  end_before_start: 'The session end time must be after the start time.',
  outside_event_window: 'The session must be scheduled within the event time.',
  out_of_range: 'The display order must be between 0 and 10,000.',
  invalid_status: 'Select a valid status filter.',
  invalid_notification_type: 'Select a valid notification type.',
  submission_invalid_state: 'This action is not available for the proposal’s current state.',
  applicant_not_active: 'The applicant account is suspended.',
  review_note_required: 'Enter a reason for rejecting this proposal.',
  materials_window_closed: 'The deadline to upload or edit slides has passed.',
  upload_limit_reached: 'You reached the hourly slide upload limit. Try again later.',
  upload_expired: 'The upload session expired. Select the file and upload it again.',
  upload_not_pending: 'The upload session is no longer waiting to be completed.',
  extension_not_allowed: 'Only .pdf and .pptx files are accepted.',
  content_type_mismatch: 'The file type does not match its extension.',
  file_too_large: 'The file exceeds the 25 MB size limit.',
  unsupported_file_type: 'Only .pdf and .pptx files are accepted.',
  file_missing: 'The file is not available in storage yet. Try again.',
  file_size_mismatch: 'The uploaded file size does not match. Upload the file again.',
  file_signature_mismatch: 'The file is not a valid PDF or PPTX.',
  storage_unavailable: 'File storage is temporarily unavailable. Try again shortly.',
  storage_not_configured: 'File storage is not configured.',
  service_unavailable: 'The service is temporarily unavailable. Try again shortly.',
  internal_server_error: GENERIC_ERROR_MESSAGE,
  invalid_time: 'Select a valid time filter.',
  invalid_sort: 'Select a valid sort option.',
  invalid_event_id: 'The event ID is invalid.',
  too_many_requests: 'Too many requests. Wait a moment and try again.',
  rate_limited: 'Too many requests. Wait a moment and try again.',
  network_error: 'Could not connect to the server. Check your connection and try again.',

  payload_too_large: 'The image exceeds the 2 MiB size limit.',
  unsupported_media_type: 'Select a JPEG, PNG, or WebP image.',
  precondition_required: 'The current profile photo version is missing. Sync and try again.',
  avatar_version_conflict: 'The profile photo was updated elsewhere. Refresh its status before continuing.',
  avatar_upload_in_progress: 'A profile photo upload is still in progress.',
  avatar_upload_expired: 'The profile photo upload expired. Start a new upload.',
  avatar_upload_retired: 'This profile photo upload has ended. Start a new upload.',
  avatar_already_committed: 'This profile photo upload was already saved.',
  avatar_unavailable: 'The profile photo is not available in storage.',
  confirmation_required: 'Confirm this action before continuing.',
  at_least_one_setting_required: 'Select at least one setting to update.',
  invalid_request: 'The request data is invalid.',
  mime_mismatch: 'The file content is not a JPEG, PNG, or WebP image.',
  invalid_image: 'The file is damaged or is not a valid image. Select another file.',
  dimensions_out_of_range: 'Each image dimension must be between 32 and 4,096 pixels.',
  animated_image: 'Animated images are not supported. Select a static JPEG, PNG, or WebP image.',
  invalid_precondition: 'The profile photo version in If-Match is invalid.',

  ticket_not_issued: 'A ticket has not been issued for this registration.',
  ticket_not_found: 'No valid ticket was found for the selected event.',
  participation_ineligible: 'This ticket is no longer eligible for check-in.',
  participant_suspended: 'The participant account is suspended and cannot check in.',
  check_in_unavailable: 'Check-in is not available for this event.',
  invalid_ticket_id: 'Enter a valid 20-character hexadecimal ticket code using 0–9 and A–F.',
  invalid_qr_payload: 'The QR code is invalid.',
  invalid_outcome: 'Select a valid check-in result filter.',

  feedback_unavailable: 'Feedback is not available for this event.',
  feedback_window_closed: 'The deadline to submit or edit feedback has passed.',
  feedback_ineligible: 'Only approved attendees can submit feedback for this event.',
  cannot_rate_own_session: 'You cannot rate your own session.',
  attendance_required_for_feedback: 'You must be checked in at the event before submitting feedback.',
  invalid_scope: 'Select a valid feedback scope.',
  invalid_rating: 'Select a rating from 1 to 5 stars.',

  approval_priority_violation: 'An eligible earlier applicant must be reviewed first.',
  over_capacity_confirmation_required: 'The requested promotions exceed the open general review slots. Confirm the override to continue.',
  pending_backlog_limit_reached: 'This event has reached its pending review backlog limit.',
  capacity_exceeds_venue_limit: 'Effective capacity exceeds the venue capacity limit.',
  extra_slot_already_allocated: 'This applicant already has an active extra slot for this event.',
  extra_slot_ineligible_status: 'Extra slots can be assigned only to waitlisted or pending applications.',
  extra_slot_not_revocable: 'This extra slot is no longer open for review and cannot be revoked.',
  invalid_lifecycle: 'Select a valid lifecycle filter.',
  invalid_queue_category: 'Select a valid queue category.',

  concurrent_upload_in_progress: 'An event cover upload is still in progress. Wait a moment and try again.',
  banner_upload_in_progress: 'An event cover upload is still in progress. Wait a moment and try again.',
  precondition_failed: 'This data was updated elsewhere. Refresh the page and try again.',
  banner_version_conflict: 'The event cover was updated elsewhere. Refresh the event and try again.',
  banner_unavailable: 'The event cover is not available in storage.',
  account_deactivated: 'This account is deactivated.',
  cannot_deactivate_last_admin: 'The last active admin account cannot be deactivated.',
  same_as_current: 'The new email address must differ from your current address.',
  starts_in_past: 'The start time must be in the future.',
  after_starts_at: 'The end time must be after the start time.',
  timestamp_overflow: 'This date is outside the supported range.',
  invalid_include: 'Select a valid CSV export scope.',
  invalid_type: 'Select a valid participant type.',
  invalid_action: 'Select a valid action type.',
  invalid_target_type: 'Select a valid target type.',
  invalid_uuid: 'Enter a valid UUID.',
  after_from: 'The end time must be the same as or after the start time.',
  file_integrity_mismatch: 'The stored file no longer matches its original integrity signature. Contact the organizers or upload a new file.',
  test_recipient_restricted: 'This environment can send test emails only to an active admin address.',
  user_not_active: 'The recipient account is not active.',
  already_verified: 'This account has already verified its email.',
  user_email_not_verified: 'The recipient must verify their email before receiving this email.',
  email_ownership_already_proven: 'This user has already verified email ownership.',
  email_ownership_unproven: 'The recipient must verify email ownership before this email can be sent.',
  recipient_opted_out: 'The recipient opted out of new event emails.',
  event_status_mismatch: 'The event status does not match the selected email type.',
  event_already_started: 'This email cannot be sent after the event starts.',
  participation_not_found: 'The user has no matching participation record for this event.',
  participation_status_mismatch: 'The recipient’s registration or proposal status does not match the selected email type.',
  fallback_not_unavailable: 'The speaker fallback is not unavailable.',
  email_already_in_flight: 'This email is queued or already being sent.',
  outbox_already_in_flight: 'This event notification batch is already queued.',
  announcement_ineligible: 'Only confirmed attendees and approved speakers can view event announcements.',
  announcement_unavailable: 'Announcements cannot be sent for this event in its current state.',
  announcement_rate_limited: 'You have reached the announcement rate limit for this event. Try again later.',
  invalid_mfa_code: 'The verification or recovery code is incorrect.',
  admin_mfa_enrollment_required: 'Admins must enable two-factor authentication (2FA) before accessing the admin area.',
  mfa_already_enabled: 'Two-factor authentication (2FA) is already enabled on this account.',
  mfa_not_enabled: 'Two-factor authentication (2FA) is not enabled on this account.',
  mfa_setup_required: 'No pending 2FA setup session exists. Generate a new QR code.',
  mfa_setup_expired: 'Your 2FA setup session has expired. Generate a new QR code.',
  caller_mfa_required_first: 'Enable two-factor authentication (2FA) on your own account before requiring it for all admins.',
  last_mfa_admin_protected: 'The last active MFA-enabled admin cannot disable 2FA or be demoted while 2FA is required for admins.',
  invalid_totp_code: 'The verification code must be 6 digits.',
  invalid_recovery_code: 'Enter a valid recovery code.',
  mfa_factor_required: 'Enter a 6-digit verification code or a recovery code.',
  invalid_mfa_challenge_token: 'Your two-factor verification session is invalid or has expired.',

  http_408: 'The request timed out. Check the current status before trying again.',
  http_413: 'The image exceeds the 2 MiB size limit.',
  http_415: 'Select a JPEG, PNG, or WebP image.',
  http_428: 'The current profile photo version is missing. Sync and try again.',
  http_429: 'Too many requests. Wait a moment and try again.',
  http_502: 'The server response was interrupted. Check the current status.',
  http_503: 'The service is temporarily unavailable. Try again shortly.',
  http_504: 'The server response timed out. Check the current status.',
};

const FALLBACK_VALIDATION_MESSAGES: Record<string, string> = {
  required: 'This field is required.',
  length: 'This value has an invalid length.',
  contains_nul: 'This value contains an invalid character.',
  url: 'Enter a valid URL.',
  https_required: 'Links must use https://.',
};

export function readErrorNumber(
  errors: Record<string, unknown> | undefined,
  key: string,
): number | null {
  if (!errors) return null;
  const raw = errors[key];
  if (typeof raw === 'number' && Number.isFinite(raw)) return raw;
  if (typeof raw === 'string' && raw.trim() !== '') {
    const parsed = Number(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  if (Array.isArray(raw) && raw.length > 0) {
    const first = raw[0] as Partial<FieldValidationError> | undefined;
    if (typeof first?.code === 'string' && first.code.trim() !== '') {
      const parsed = Number(first.code);
      if (Number.isFinite(parsed)) return parsed;
    }
  }
  return null;
}

function getContextualErrorMessage(err: ApiError): string | null {
  const reason = err.errors && typeof err.errors.reason === 'string' ? err.errors.reason : null;

  if (err.code === 'event_not_open_for_registration' && reason) {
    switch (reason) {
      case 'started': return 'The event has started, so approvals and capacity changes are unavailable.';
      case 'registration_closed': return 'The registration deadline has passed.';
      case 'cancelled': return 'The event was canceled, so registrations and reviews are unavailable.';
      case 'completed': return 'The event has ended, so registrations and reviews are unavailable.';
      default: break;
    }
  }

  if (err.code === 'event_not_open_for_speaker_applications' && reason) {
    switch (reason) {
      case 'disabled': return 'This event is not accepting speaker proposals.';
      case 'closed': return 'The speaker proposal deadline has passed.';
      case 'started': return 'The event has started, so this action is unavailable.';
      case 'cancelled': return 'The event was canceled.';
      case 'completed': return 'The event has ended.';
      default: break;
    }
  }

  if (err.code === 'rate_limited' || err.code === 'too_many_requests') {
    const secs = readErrorNumber(err.errors, 'retry_after_seconds') ??
      (typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds)
        ? err.retryAfterSeconds : null);
    if (secs !== null && secs > 0) return `Too many requests. Try again in ${secs} seconds.`;
  }

  if (err.code === 'application_limit_reached') {
    const limit = err.errors && typeof err.errors.limit === 'number' ? err.errors.limit : null;
    if (limit !== null) return `You reached the limit of ${limit} registration applications for this event.`;
  }

  if (err.code === 'invalid_request' && err.errors) {
    const ifMatch = err.errors.if_match;
    if (Array.isArray(ifMatch) && ifMatch.length > 0) {
      const first = ifMatch[0] as Partial<FieldValidationError> | undefined;
      if (first?.code && ERROR_MESSAGES[first.code]) return ERROR_MESSAGES[first.code];
    }
  }

  if (err.code === 'service_unavailable' && err.errors && typeof err.errors.upload === 'object' && err.errors.upload) {
    const uploadInfo = err.errors.upload as Record<string, unknown>;
    if (uploadInfo.state === 'retired') return 'The image could not be saved. The previous image is unchanged. Try again.';
  }

  if (err.code === 'check_in_unavailable' && reason) {
    switch (reason) {
      case 'not_published': return 'The event is not published, so check-in is closed.';
      case 'cancelled': return 'The event was canceled, so check-in is unavailable.';
      case 'completed': return 'The event has ended, so check-in is closed.';
      case 'not_open': return 'Check-in opens two hours before the event starts.';
      case 'ended': return 'The event end time has passed, so check-in is closed.';
      default: break;
    }
  }

  if (err.code === 'session_schedule_out_of_bounds') {
    const count = err.errors && typeof err.errors.out_of_bounds_count === 'number'
      ? err.errors.out_of_bounds_count : null;
    if (count !== null && count > 0) return `${count} approved sessions fall outside the new event schedule. Update those sessions first.`;
  }

  if (err.code === 'slides_not_available' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled': return 'Presentation materials are unavailable because the event was canceled.';
      case 'event_not_started':
      case 'not_started': return 'Presentation materials are available after the event starts.';
      case 'not_shared': return 'The presentation materials for this session are not shared publicly.';
      default: break;
    }
  }

  if (err.code === 'feedback_unavailable' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled': return 'Feedback is unavailable because the event was canceled.';
      case 'event_not_ended':
      case 'not_ended': return 'Feedback opens after the event ends.';
      default: break;
    }
  }

  if (err.code === 'announcement_unavailable' && reason) {
    switch (reason) {
      case 'feature_disabled': return 'Event announcements are currently disabled.';
      case 'event_cancelled': return 'Announcements cannot be sent for a canceled event.';
      case 'event_not_published': return 'Announcements can be sent only after the event is published.';
      default: break;
    }
  }

  if (err.code === 'announcement_rate_limited' && err.errors) {
    const retryAfter = readErrorNumber(err.errors, 'retry_after_seconds');
    const limit = readErrorNumber(err.errors, 'limit');
    if (reason === 'window_cap' && limit !== null && retryAfter !== null) {
      return `This event reached its limit of ${limit} announcements in 24 hours. Try again in ${retryAfter} seconds.`;
    }
    if (retryAfter !== null) {
      return `An announcement was recently sent for this event. Wait ${retryAfter} seconds before sending another.`;
    }
  }

  if (err.code === 'approval_priority_violation' && err.errors) {
    const rank = readErrorNumber(err.errors, 'priority_rank');
    const ahead = readErrorNumber(err.errors, 'ahead_count');
    if (rank !== null && ahead !== null && ahead > 0) {
      return `This applicant is ranked #${rank}, with ${ahead} eligible earlier applicants ahead. Confirm the priority override and provide a reason.`;
    }
  }

  if (err.code === 'over_capacity_confirmation_required' && err.errors) {
    const cand = readErrorNumber(err.errors, 'candidate_promote_count');
    const open = readErrorNumber(err.errors, 'open_general_review_slots');
    const over = readErrorNumber(err.errors, 'over_capacity_count') ??
      (cand !== null && open !== null ? Math.max(1, cand - open) : null);
    if (cand !== null && open !== null && over !== null) {
      return `You are moving ${cand} applicants to review, but only ${open} general review slots are open, exceeding capacity by ${over}. Confirm to continue.`;
    }
  }

  if (err.code === 'pending_backlog_limit_reached' && err.errors) {
    const maxAdd = readErrorNumber(err.errors, 'max_allowed_additional');
    if (maxAdd !== null) {
      return maxAdd > 0
        ? `This exceeds the pending review backlog limit. You can move up to ${maxAdd} more applications.`
        : 'This event has reached its pending review backlog limit. Review current applications before adding more.';
    }
    const cap = readErrorNumber(err.errors, 'effective_pending_cap');
    if (cap !== null) return `Pending applications exceed this event’s backlog limit of ${cap}.`;
  }

  if (err.code === 'capacity_exceeds_venue_limit' && err.errors) {
    const limit = readErrorNumber(err.errors, 'venue_capacity_limit') ??
      readErrorNumber(err.errors, 'effective_venue_limit');
    const eff = readErrorNumber(err.errors, 'effective_capacity');
    if (limit !== null && eff !== null) return `Effective capacity (${eff}) exceeds the venue limit (${limit}).`;
    if (limit !== null) return `Capacity exceeds the venue limit (${limit}).`;
  }

  if (err.code === 'capacity_below_registrations' && err.errors) {
    const count = readErrorNumber(err.errors, 'general_registered_count');
    if (count !== null) return `General capacity cannot be lower than the ${count} confirmed general attendees.`;
  }

  if (err.code === 'extra_slot_not_revocable' && err.errors) {
    const current = typeof err.errors.current_status === 'string' ? err.errors.current_status : null;
    if (current === 'consumed') return 'This extra slot was used to confirm attendance and cannot be revoked.';
    if (current === 'expired') return 'This extra slot expired when the event ended and cannot be revoked.';
    if (current === 'revoked') return 'This extra slot was already revoked.';
  }

  return null;
}

export const CHECK_IN_UNCERTAIN_RETRY_MESSAGE =
  'Result not confirmed. Retry with the same ticket code.';

export function isUncertainCheckInError(err: unknown): boolean {
  if (err instanceof DOMException && err.name === 'AbortError') return true;
  if (err instanceof ApiError) {
    return err.status === 0 || err.code === 'network_error' || err.status === 408 ||
      err.code === 'http_408' || err.status === 502 || err.code === 'http_502' ||
      err.status === 504 || err.code === 'http_504';
  }
  return false;
}

export function getCheckInErrorMessage(err: unknown): string {
  if (isUncertainCheckInError(err)) return CHECK_IN_UNCERTAIN_RETRY_MESSAGE;
  const base = getFriendlyErrorMessage(err);
  if (err instanceof ApiError && typeof err.retryAfterSeconds === 'number' &&
      Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0) {
    return `${base} Try again in ${err.retryAfterSeconds} seconds.`;
  }
  return base;
}

function mappedFieldMessage(first: Partial<FieldValidationError> | string): string {
  if (typeof first === 'string') return GENERIC_FIELD_ERROR_MESSAGE;
  if (first.code && ERROR_MESSAGES[first.code]) return ERROR_MESSAGES[first.code];
  if (first.code && FALLBACK_VALIDATION_MESSAGES[first.code]) return FALLBACK_VALIDATION_MESSAGES[first.code];
  return GENERIC_FIELD_ERROR_MESSAGE;
}

export function getFriendlyErrorMessage(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.code === 'validation_failed' && err.errors) {
      for (const [field, value] of Object.entries(err.errors)) {
        if (Array.isArray(value) && value.length > 0) {
          const first = value[0] as Partial<FieldValidationError> | string;
          if (typeof first === 'object' && first &&
              (field === 'overall_rating' || field === 'rating') &&
              (first.code === 'out_of_range' || first.code === 'range')) {
            return 'Select a rating from 1 to 5 stars.';
          }
          return mappedFieldMessage(first);
        }
      }
    }
    if (err.code === 'event_full' && err.errors) {
      const seatsRemaining = Number(err.errors.seats_remaining);
      const requestedCount = Number(err.errors.requested_count);
      if (Number.isFinite(seatsRemaining) && Number.isFinite(requestedCount)) {
        return `Only ${seatsRemaining} seats remain, but you selected ${requestedCount} applications to approve.`;
      }
    }
    if (
      err.code === 'invalid_state_transition' &&
      err.errors &&
      Array.isArray(err.errors.conflicting_registrations)
    ) {
      const count = err.errors.conflicting_registrations.length;
      if (count > 0) {
        return `${count} selected applications are no longer eligible for this batch action. Refreshing the queue.`;
      }
    }
    if (
      err.code === 'applicant_not_active' &&
      err.errors &&
      Array.isArray(err.errors.registration_ids)
    ) {
      const count = err.errors.registration_ids.length;
      if (count > 0) {
        return `${count} selected accounts are suspended or deactivated.`;
      }
    }
    const contextual = getContextualErrorMessage(err);
    if (contextual) return contextual;
    if (ERROR_MESSAGES[err.code]) return ERROR_MESSAGES[err.code];
    return GENERIC_ERROR_MESSAGE;
  }
  if (err instanceof DOMException && err.name === 'AbortError') return GENERIC_ERROR_MESSAGE;
  if (err instanceof Error) return err.message;
  return GENERIC_ERROR_MESSAGE;
}

export function extractFieldErrors(err: unknown): Record<string, string> {
  if (!(err instanceof ApiError) || !err.errors) return {};
  const result: Record<string, string> = {};
  for (const [field, value] of Object.entries(err.errors)) {
    if (Array.isArray(value) && value.length > 0) {
      const first = value[0] as Partial<FieldValidationError> | string;
      if (typeof first === 'object' && first &&
          (field === 'overall_rating' || field === 'rating') &&
          (first.code === 'out_of_range' || first.code === 'range')) {
        result[field] = 'Select a rating from 1 to 5 stars.';
      } else {
        result[field] = mappedFieldMessage(first);
      }
    } else if (typeof value === 'string') {
      result[field] = GENERIC_FIELD_ERROR_MESSAGE;
    }
  }
  return result;
}
