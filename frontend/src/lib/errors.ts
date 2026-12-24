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
  csrf_invalid: 'Your security token expired or did not match. Refresh the page and try again.',
  csrf_origin_rejected: 'This request origin is not permitted.',
  account_context_mismatch:
    'This browser is now signed in to a different account than this tab shows. Reload the page to continue.',
  invalid_account_context: 'This page sent an invalid account identity. Reload the page and try again.',
  account_group_changed:
    'The list of accounts on this browser changed while you were working. Try again.',
  account_group_invalid: 'This browser no longer has a list of signed-in accounts. Sign in to continue.',
  account_group_in_sync: 'The list of accounts on this browser is already up to date.',
  multi_account_disabled: 'Using several accounts on one browser is turned off on this site.',
  account_not_found: 'That account is no longer on this browser’s list of accounts.',
  account_unavailable: 'This account is suspended or deactivated, so you cannot switch to it.',
  account_reauth_required: 'Sign in to this account again to use it.',
  account_limit_reached:
    'This browser already holds the most accounts it can (5). Remove an account to add or switch to another one.',
  reauth_account_mismatch:
    'You signed in as a different account than the one you chose. Sign in as that account to continue.',
  kiosk_requires_single_account:
    'Kiosk mode needs a browser with only one signed-in account. Remove the other accounts first.',
  sign_out_failed: 'Sign-out failed, you are still signed in. Try again.',
  invalid_role: 'Select a valid role.',
  last_admin_protected: 'The last active admin cannot be demoted.',
  cannot_review_own_submission: 'You cannot review your own proposal.',
  cannot_check_in_own_ticket: 'You cannot check in using your own ticket.',
  attendance_not_verified: 'Check-in attendance must be verified before issuing a certificate.',
  speaker_resources_locked: 'Speaker resource links are locked by an organizer and cannot be edited.',
  invalid_intake_questions: 'The registration form questions changed while you were applying. Review the updated questions and try again.',
  already_speaker: 'You already have a speaker proposal for this event.',
  application_already_pending: 'A registration application is already pending review.',
  application_not_pending: 'This application is no longer pending review.',

  not_found: 'The requested resource could not be found.',
  export_count_changed: 'The number of matching registrations has changed. Review the updated count and confirm the export again.',
  event_not_found: 'This event does not exist or has been removed.',
  event_not_open_for_registration: 'Registration is not open for this event.',
  registration_window_closed: 'The registration deadline has passed.',
  cancellation_window_closed: 'The cancellation deadline for this event has passed.',
  withdrawal_window_closed: 'Applications cannot be withdrawn after the event starts.',
  attendee_already_checked_in: 'This participant has already checked in, so this participation can no longer be canceled, withdrawn, rejected, or revoked.',
  already_registered: 'You are already registered for this event.',
  already_applied: 'Your registration application is already pending review.',
  registration_revoked: 'Your participation access for this event was revoked by an organizer. Self-service registration, speaker proposals, and co-speaker invitations for this event are blocked unless an admin lifts the restriction.',
  registration_not_pending: 'This registration is no longer pending review.',
  registration_not_active: 'This registration is no longer active and cannot be canceled or withdrawn.',
  application_limit_reached: 'You reached the registration application limit for this event.',
  participation_conflict: 'An active application of this type already exists for this event.',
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
  resource_not_found: 'This resource could not be found or is no longer available.',
  duplicate_open_report: 'You already have an open report for this resource.',
  requires_slide_sharing: 'Enable attendee slide sharing before allowing public post-event downloads.',
  requires_admin_share_approval: 'Approve attendee slide sharing before approving public post-event downloads.',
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
  network_error: 'Network connection interrupted. Check your internet connection and try again.',
  request_timeout: 'The request took too long to complete on the current network.',

  event_banner_payload_too_large: 'The cover image exceeds the 5 MiB size limit.',
  event_photo_payload_too_large: 'This photo exceeds the 10 MiB upload size limit.',
  photo_quota_exceeded: 'This event has reached the maximum limit of 120 photos.',
  takedown_already_pending: 'You already have a pending removal request for this photo.',
  takedown_already_resolved: 'This removal request has already been resolved.',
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
  check_in_window_closed: 'The check-in and offline sync window for this event has closed.',
  invalid_ticket_id: 'Enter a valid 20-character hexadecimal ticket code using 0–9 and A–F.',
  invalid_qr_payload: 'The QR code is invalid.',
  invalid_outcome: 'Select a valid check-in result filter.',
  kiosk_session_locked: 'This device is locked to check-in kiosk mode. Unlock it with the exit PIN to leave.',
  kiosk_manual_lookup_disabled: 'Manual guest lookup is disabled on this kiosk.',
  kiosk_badge_print_disabled: 'Badge printing is disabled on this kiosk.',
  invalid_kiosk_pin: 'The exit PIN is incorrect.',
  invalid_kiosk_pin_format: 'Enter a 6 to 8 numeric digit PIN.',
  kiosk_not_configured: 'Configure a 6 to 8 digit kiosk exit PIN before locking this device.',
  kiosk_unlock_cooldown: 'Too many incorrect unlock attempts. Wait before trying again.',
  event_not_open_for_kiosk: 'Draft or canceled events cannot enter check-in kiosk mode.',
  min_length: 'Enter at least 3 characters to search.',
  invalid_badge_layout: 'Select a supported badge sheet or thermal label layout.',
  invalid_badge_role: 'Select a valid badge role filter.',
  user_not_found: 'No account was found matching that identifier.',
  suppression_already_lifted: 'This email suppression has already been lifted.',
  recipient_email_suppressed: 'Email delivery to this address is suppressed due to a previous bounce or complaint.',
  staff_user_ineligible: 'This user is not eligible to be assigned as event staff.',
  staff_limit_reached: 'This event has reached the maximum number of active event staff assignments.',
  event_not_completed: 'Certificates are available only after the event has completed.',
  certificate_ineligible: 'Your participation is not eligible for a certificate.',
  event_not_eligible_for_draw: 'Lucky draw is available only for published or completed events with at least one checked-in attendee.',
  prize_quantity_filled: 'All winner slots for this prize category have already been drawn.',
  no_eligible_participants: 'No eligible checked-in attendees remain under the current exclusion rules.',
  insufficient_eligible_participants: 'Fewer eligible checked-in attendees remain than requested for this draw.',
  quantity_below_won_count: 'Prize quantity cannot be lowered below the number of active winners.',
  prize_has_winners: 'This prize already has winner records and cannot be archived.',
  winner_already_forfeited: 'This winner has already been marked absent and forfeited.',
  poll_not_found: 'This live poll could not be found.',
  poll_ineligible: 'You are not eligible to vote in this poll right now.',
  poll_anonymous: 'Individual voter identities are not available for anonymous polls.',
  poll_not_open: 'This poll is no longer accepting votes.',
  poll_already_voted: 'Your vote has already been recorded for this poll.',
  poll_already_opened_immutable: 'Questions, options, and anonymity cannot be changed after a poll has opened.',
  poll_not_quiz: 'Answer keys can only be revealed on quiz polls.',
  poll_limit_reached: 'This event has reached the maximum of 50 polls.',
  referral_code_not_found: 'That referral code could not be found.',
  referral_code_already_exists: 'Another referral code in this scope already uses that code.',
  invalid_field_type: 'Select a valid question type.',
  question_type_immutable: 'Question type cannot be changed after answers have been submitted.',

  feedback_unavailable: 'Feedback is not available for this event.',
  feedback_window_closed: 'The deadline to submit or edit feedback has passed.',
  feedback_digest_unavailable: 'Your feedback digest will be available once this talk is approved and the event ends.',
  feedback_ineligible: 'Only approved attendees can submit feedback for this event.',
  cannot_rate_own_session: 'You cannot rate your own session.',
  attendance_required_for_feedback: 'You must be checked in at the event before submitting feedback.',
  invalid_scope: 'Select a valid feedback scope.',
  invalid_rating: 'Select a rating from 1 to 5 stars.',

  capacity_exceeds_venue_limit: 'The target capacity exceeds the venue capacity limit.',

  concurrent_upload_in_progress: 'An event cover upload is still in progress. Wait a moment and try again.',
  banner_upload_in_progress: 'An event cover upload is still in progress. Wait a moment and try again.',
  precondition_failed: 'This data was updated elsewhere. Refresh the page and try again.',
  banner_version_conflict: 'The event cover was updated elsewhere. Refresh the event and try again.',
  banner_unavailable: 'The event cover is not available in storage.',
  account_deactivated: 'This account is deactivated.',
  cannot_deactivate_last_admin: 'The last active admin account cannot be deactivated.',
  same_as_current: 'The new email address must differ from your current address.',
  starts_in_past: 'The start time must be in the future.',
  registration_closes_in_past: 'The registration deadline has already passed. Edit the event and set a later deadline before publishing.',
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

  qa_disabled: 'Live Q&A is currently disabled for this event.',
  qa_check_in_required: 'Check in at the event or have an approved speaker session to post a question.',
  live_engagement_disabled: 'Live reactions and presence are turned off for this event.',
  live_interaction_closed: 'Live interaction is not open for this event right now.',
  directory_ineligible: 'Only confirmed attendees, approved speakers, and event organizers can access the networking directory.',
  directory_disabled: 'The attendee networking directory is currently turned off for this event.',
  invalid_tag: 'Tags may only contain ASCII letters, numbers, spaces, underscores, or hyphens, starting and ending with a letter or number.',
  invalid_tag_length: 'Each tag must be between 2 and 50 characters.',
  too_many_tags: 'You have reached the maximum number of tags allowed.',
  invalid_networking_note: 'Networking notes must be single-line without line breaks or control characters.',
  invalid_experience: 'Select a valid cloud experience filter.',
  invalid_occupation: 'Select a valid role/occupation filter.',
  invalid_search: 'The search query contains unsupported characters.',
  question_limit_reached: 'You have reached the maximum number of questions for this event.',
  question_not_found: 'This question could not be found.',
  venue_map_not_found: 'No venue map has been configured for this event yet.',
  recap_not_found: 'No personal recap is available for this event.',
  series_slug_already_exists: 'Another event series already uses that URL slug.',
  event_series_not_found: 'The requested event series could not be found.',
  topic_request_not_found: 'The topic request could not be found.',
  topic_request_not_editable: 'This topic request can no longer be edited.',
  topic_has_linked_submissions:
    'This topic cannot be withdrawn because a speaker proposal is already linked to it.',
  topic_merge_conflict: 'These topics cannot be merged in their current state.',
  co_speaker_already_invited: 'This person has already been invited as a co-speaker.',
  co_speaker_limit_reached: 'This submission has reached the maximum number of co-speakers.',
  co_speaker_conflict: 'That user already participates in this event under a conflicting role.',
  passkey_limit_reached: 'You have reached the maximum number of registered passkeys.',
  passkey_not_found: 'That passkey could not be found.',
  invalid_webauthn_response: 'Passkey verification failed. Try again with your security key or device biometric.',
  webauthn_challenge_invalid: 'Your passkey challenge expired or was already used. Try again.',
  session_not_found: 'That active session was not found.',
  session_cannot_renew: 'This session has reached its maximum lifetime. Sign in again to continue.',
  cannot_revoke_current_session: 'Use Sign out to end your current session.',
  seat_already_released: 'Your RSVP seat was already released and cannot be confirmed again.',
  reconfirmation_window_closed: 'The RSVP reconfirmation window for this event has closed.',
  reconfirmation_not_open: 'RSVP reconfirmation has not opened yet for this event.',
  reconfirmation_policy_locked:
    'RSVP reconfirmation settings cannot be changed after the confirmation request has already been sent.',
  invalid_reconfirmation_action: 'Choose Confirm my seat or Release my seat.',
  invalid_reconfirmation_status: 'That RSVP reconfirmation filter is not recognized.',
  deadline_too_close:
    'The auto-release cutoff must leave time after the confirmation request is sent before the event starts.',
  lab_checklist_item_not_found: 'This checklist item is no longer available.',
  lab_checklist_template_not_found: 'This checklist template could not be found or was archived.',
  lab_checklist_ineligible: 'Only confirmed event attendees and approved speakers can update lab checklist progress.',
  lab_checklist_locked: 'Lab checklist progress cannot be modified after an event has completed or been cancelled.',

  prep_template_not_found: 'That prep checklist template could not be found.',
  prep_template_archived: 'Archived prep checklist templates cannot be applied to an event.',
  prep_template_already_applied: 'This prep template has already been applied to this event.',
  prep_task_not_found: 'That prep checklist task could not be found.',
  prep_task_limit_reached: 'This event has reached the maximum number of prep checklist tasks (150).',
  invalid_prep_assignee: 'Selected assignee must be an active admin or assigned event staff member.',

  sponsor_not_found: 'This sponsor could not be found.',
  sponsor_logo_unavailable: 'The sponsor logo is not available.',
  event_sponsor_not_found: 'This event sponsor attachment could not be found.',
  sponsor_name_taken: 'Another active catalog sponsor already uses this name.',
  sponsor_archived: 'Archived sponsors must be restored before being edited or attached to an event.',
  sponsor_already_attached: 'This sponsor is already attached to this event.',
  sponsor_logo_payload_too_large: 'The sponsor logo exceeds the 2 MiB size limit.',

  chatops_egress_blocked:
    'This webhook destination is blocked. Only HTTPS endpoints on Discord, Slack, or Telegram public hosts are allowed.',
  chatops_endpoint_not_found: 'The requested ChatOps webhook endpoint could not be found.',
  chatops_endpoint_limit_reached:
    'The maximum limit of 20 ChatOps endpoints has been reached. Remove an unused endpoint first.',
  chatops_endpoint_disabled: 'This ChatOps webhook endpoint is currently disabled.',
  chatops_encryption_not_configured:
    'ChatOps webhook encryption or feature flags are not configured on this server.',
  volunteer_role_not_found: 'The requested volunteer role could not be found.',
  volunteer_assignment_not_found: 'This volunteer application could not be found.',
  volunteer_role_closed: 'This volunteer role is no longer accepting applications.',
  volunteer_role_full: 'All volunteer slots for this role have been filled.',
  volunteer_already_applied: 'You already have an active volunteer application or assignment for this event.',
  capacity_below_approved_volunteers: 'Capacity cannot be lower than the number of already approved volunteers.',
  volunteer_role_limit_reached: 'This event has reached the maximum number of volunteer roles.',
  self_review_forbidden: 'You cannot approve, decline, or complete your own volunteer assignment.',

  http_408: 'The request timed out before confirmation was received.',
  http_413: 'The image exceeds the 2 MiB size limit.',
  http_415: 'Select a JPEG, PNG, or WebP image.',
  http_428: 'The current profile photo version is missing. Sync and try again.',
  http_429: 'Too many requests. Wait a moment and try again.',
  http_502: 'Temporary gateway error while reaching the server. Try again shortly.',
  http_503: 'The service is temporarily unavailable. Try again shortly.',
  http_504: 'The server response timed out. Check your session status before trying again.',

  contribution_capability_required: 'You need a contribution role for this. Ask an admin who manages contribution access.',
  contribution_self_adjustment_forbidden: 'You cannot change contribution points on your own record.',
  contribution_total_negative: 'This change would leave the member with a negative all-time total.',
  contribution_entry_not_reversible: 'This entry was already reversed or is itself a reversal.',
  contribution_already_awarded: 'This member already has an active award for this contribution.',
  contribution_event_not_completed: 'Contributions can only be linked to a completed event.',
  contribution_source_not_entitled: 'This source does not meet the conditions for an award.',
  contribution_kind_not_allowed: 'This activity type cannot be used here.',
  idempotency_key_reused: 'This request was already sent with different details. Close the dialog and start again.',
  bulk_preview_stale: 'The award list changed since the preview. Review the new preview and confirm again.',
  rescore_preview_stale: 'The affected entries changed since the preview. Review the new preview and confirm again.',
  rescore_too_large: 'This re-score affects too many entries. Narrow the period and try again.',
  contribution_rule_version_exists: 'A rule version for this activity already starts at that time.',
  contribution_source_not_found: 'This source could not be found for the member.',
  evidence_not_found: 'This evidence file is no longer available. Upload it again.',
  leaderboard_rollout_incomplete: 'The leaderboard cannot be turned on until the rollout steps are complete.',
  contribution_evidence_payload_too_large: 'The file exceeds the 10 MiB limit.',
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

export function formatRetryAfterSeconds(secs: number): string {
  const whole = Math.max(1, Math.ceil(secs));
  return whole === 1 ? '1 second' : `${whole} seconds`;
}

function getContextualErrorMessage(err: ApiError): string | null {
  const reason = err.errors && typeof err.errors.reason === 'string' ? err.errors.reason : null;

  // A4: signing in to an existing admin or event-staff account of this browser needs step-up strength.
  if (err.code === 'account_reauth_required' && reason === 'privileged') {
    return 'This account has admin or event staff access, so it needs a stronger sign-in: your password (with your 2FA code when it is on), a passkey with screen lock or biometrics, or Google.';
  }
  if (err.code === 'account_unavailable' && (reason === 'suspended' || reason === 'deactivated')) {
    return `This account is ${reason}, so you cannot switch to it.`;
  }

  if (err.code === 'poll_ineligible' && reason) {
    switch (reason) {
      case 'sign_in_required':
        return 'Sign in to vote in this poll.';
      case 'email_not_verified':
        return 'Verify your email address before voting.';
      case 'registration_required':
        return 'An approved event registration is required to vote on this poll.';
      case 'check_in_required':
        return 'Check in at the event before voting on this poll.';
      default:
        break;
    }
  }

  if (err.code === 'poll_limit_reached' && err.errors) {
    const limit = Number(err.errors.limit);
    if (Number.isFinite(limit) && limit > 0) {
      return `This event has reached the maximum limit of ${limit} polls.`;
    }
  }

  if (err.code === 'event_not_open_for_registration' && reason) {
    switch (reason) {
      case 'started': return 'The event has started, so approvals and capacity changes are unavailable.';
      case 'registration_closed': return 'The registration deadline has passed.';
      case 'cancelled': return 'The event was canceled, so registrations and reviews are unavailable.';
      case 'completed': return 'The event has ended, so registrations and reviews are unavailable.';
      default: break;
    }
  }

  if (err.code === 'live_interaction_closed' && reason) {
    switch (reason) {
      case 'not_started': return 'Live interaction opens when check-in starts, shortly before the event.';
      case 'ended': return 'The event has ended, so live interaction is closed.';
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

  if (err.code === 'rate_limited' || err.code === 'too_many_requests' || err.code === 'kiosk_unlock_cooldown') {
    const secs = readErrorNumber(err.errors, 'retry_after_seconds') ??
      (typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds)
        ? err.retryAfterSeconds : null);
    if (secs !== null && secs > 0) {
      return err.code === 'kiosk_unlock_cooldown'
        ? `Too many failed unlock attempts. Try again in ${formatRetryAfterSeconds(secs)}.`
        : `Too many requests. Try again in ${formatRetryAfterSeconds(secs)}.`;
    }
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

  if (err.code === 'feedback_digest_unavailable' && reason) {
    switch (reason) {
      case 'event_cancelled':
      case 'cancelled': return 'Feedback digest is unavailable because the event was canceled.';
      case 'event_not_ended':
      case 'not_ended': return 'Feedback digest opens after the event ends.';
      case 'submission_not_approved': return 'Feedback digest is available only for approved talks.';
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

  if (err.code === 'capacity_exceeds_venue_limit' && err.errors) {
    const limit = readErrorNumber(err.errors, 'venue_capacity_limit') ??
      readErrorNumber(err.errors, 'effective_venue_limit');
    if (limit !== null) return `Capacity exceeds the venue limit (${limit}).`;
  }

  if (err.code === 'capacity_below_registrations' && err.errors) {
    const count = readErrorNumber(err.errors, 'registered_count');
    if (count !== null) return `Capacity cannot be lower than the ${count} confirmed attendees.`;
  }

  if (err.code === 'staff_user_ineligible' && reason) {
    switch (reason) {
      case 'not_active': return 'This account is suspended or deactivated and cannot be assigned as staff.';
      case 'email_not_verified': return 'This user must verify their email address before taking a staff role.';
      case 'already_global_admin': return 'Global admins already have full access to all events.';
      default: break;
    }
  }

  if (err.code === 'staff_limit_reached' && err.errors) {
    const limit = readErrorNumber(err.errors, 'limit');
    if (limit !== null) return `This event has reached the limit of ${limit} active staff members.`;
  }

  if (err.code === 'certificate_ineligible' && reason) {
    switch (reason) {
      case 'registration_not_confirmed': return 'Only confirmed registrations are eligible for an attendance certificate.';
      case 'submission_not_approved': return 'Only approved speaker proposals are eligible for a speaker certificate.';
      default: break;
    }
  }
  if (err.code === 'insufficient_eligible_participants') {
    const requested = typeof err.errors?.requested === 'number' ? err.errors.requested : null;
    const available = typeof err.errors?.available === 'number' ? err.errors.available : null;
    if (requested !== null && available !== null) {
      return `Only ${available} eligible checked-in attendee${available === 1 ? '' : 's'} remain (requested ${requested}).`;
    }
  }
  if (err.code === 'quantity_below_won_count') {
    const count = typeof err.errors?.active_winner_count === 'number' ? err.errors.active_winner_count : null;
    if (count !== null) {
      return `Prize quantity cannot be set below the ${count} existing winner${count === 1 ? '' : 's'}.`;
    }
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
  if (err instanceof ApiError &&
      err.code !== 'rate_limited' &&
      err.code !== 'too_many_requests' &&
      err.code !== 'announcement_rate_limited' &&
      typeof err.retryAfterSeconds === 'number' &&
      Number.isFinite(err.retryAfterSeconds) &&
      err.retryAfterSeconds > 0) {
    return `${base} Try again in ${formatRetryAfterSeconds(err.retryAfterSeconds)}.`;
  }
  return base;
}

const POLL_VALIDATION_FIELDS = new Set([
  'question',
  'options',
  'max_selections',
  'explanation',
  'display_order',
  'option_ids',
  'poll_kind',
  'eligibility_mode',
  'results_visibility',
  'allow_multiple',
]);

function mappedFieldMessage(field: string, first: Partial<FieldValidationError> | string): string {
  if (
    typeof first === 'object' &&
    first &&
    POLL_VALIDATION_FIELDS.has(field) &&
    typeof first.message === 'string' &&
    first.message.trim().length > 0
  ) {
    return first.message;
  }
  if (typeof first === 'object' && first) {
    if (field === 'new_password' && first.code === 'same_as_current') {
      return 'The new password must differ from your current password.';
    }
    if (first.code === 'out_of_range' || first.code === 'range') {
      if (field === 'overall_rating' || field === 'rating') {
        return 'Select a rating from 1 to 5 stars.';
      }
      if (field === 'estimated_duration_minutes') {
        return 'Enter a talk duration between 5 and 480 minutes.';
      }
    }
  }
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
          return mappedFieldMessage(field, first);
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
    if (API_ERROR_CODE_MESSAGES[err.code]) return API_ERROR_CODE_MESSAGES[err.code];
    if (ERROR_MESSAGES[err.code]) return ERROR_MESSAGES[err.code];
    return GENERIC_ERROR_MESSAGE;
  }
  if (err instanceof DOMException && err.name === 'AbortError') return GENERIC_ERROR_MESSAGE;
  if (err instanceof Error) return err.message;
  return GENERIC_ERROR_MESSAGE;
}

export function getRateLimitRetrySeconds(err: unknown): number | null {
  if (!(err instanceof ApiError)) return null;
  if (err.status !== 429 && err.code !== 'rate_limited' && err.code !== 'too_many_requests') {
    return null;
  }
  const fromBody = readErrorNumber(err.errors, 'retry_after_seconds');
  if (fromBody !== null && fromBody > 0) {
    return Math.max(1, Math.ceil(fromBody));
  }
  if (typeof err.retryAfterSeconds === 'number' && Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0) {
    return Math.max(1, Math.ceil(err.retryAfterSeconds));
  }
  return 6;
}

export type AuthFailureKind =
  | 'cancelled'
  | 'network_unavailable'
  | 'timeout'
  | 'rate_limited'
  | 'invalid_credentials'
  | 'account_suspended'
  | 'account_deactivated'
  | 'email_not_verified'
  | 'csrf_invalid'
  | 'server_error'
  | 'validation'
  | 'unknown';

export function classifyAuthFailure(err: unknown): AuthFailureKind {
  if ((err instanceof DOMException && err.name === 'AbortError') || (err instanceof Error && err.name === 'AbortError')) {
    return 'cancelled';
  }
  if (!(err instanceof ApiError)) {
    return 'unknown';
  }
  if (err.code === 'network_error' || err.status === 0) {
    return 'network_unavailable';
  }
  if (err.code === 'request_timeout' || err.code === 'http_408' || err.status === 408) {
    return 'timeout';
  }
  if (err.code === 'rate_limited' || err.code === 'too_many_requests' || err.status === 429) {
    return 'rate_limited';
  }
  if (err.code === 'invalid_credentials' || err.code === 'invalid_mfa_code' || err.code === 'invalid_mfa_challenge_token') {
    return 'invalid_credentials';
  }
  if (err.code === 'account_suspended') return 'account_suspended';
  if (err.code === 'account_deactivated') return 'account_deactivated';
  if (err.code === 'email_not_verified') return 'email_not_verified';
  if (err.code === 'csrf_invalid' || err.code === 'csrf_origin_rejected') return 'csrf_invalid';
  if (err.code === 'validation_failed') return 'validation';
  if (err.status >= 500 || err.status === 502 || err.status === 503 || err.status === 504) {
    return 'server_error';
  }
  return 'unknown';
}

export function extractFieldErrors(err: unknown): Record<string, string> {
  if (!(err instanceof ApiError) || !err.errors) return {};
  const result: Record<string, string> = {};
  for (const [field, value] of Object.entries(err.errors)) {
    if (Array.isArray(value) && value.length > 0) {
      const first = value[0] as Partial<FieldValidationError> | string;
      result[field] = mappedFieldMessage(field, first);
    } else if (typeof value === 'string') {
      result[field] = GENERIC_FIELD_ERROR_MESSAGE;
    }
  }
  return result;
}

export type StepUpAllowedMethod = 'password' | 'passkey' | 'google_oauth';

const OAUTH_QUERY_ERROR_MESSAGES: Record<string, string> = {
  cancelled: 'Google sign-in was cancelled. No changes were made to your account.',
  invalid_state: 'Your Google sign-in session expired or is invalid. Please try again.',
  binding_mismatch:
    'For your security, Google sign-in must start and finish in the same browser window.',
  session_changed:
    'Your active session changed while authenticating with Google. Please try again.',
  exchange_failed: 'Could not complete sign-in with Google. Please try again.',
  provider_unavailable: 'Google Sign-In is temporarily unavailable. Please try again shortly.',
  email_not_verified:
    'Your Google account does not have a verified primary email address required for sign-in.',
  token_invalid: 'Google authentication could not be verified. Please try again.',
  link_required:
    'An account with that email already exists. Sign in with your existing method first, then link Google in Account settings.',
  already_linked: 'That Google account is already linked to another user.',
  subject_mismatch:
    'You authenticated with a different Google account than the one linked to this profile.',
  account_suspended: 'This account has been suspended and cannot sign in.',
  account_deactivated: 'This account has been deactivated and cannot sign in.',
  account_locked:
    'This account is temporarily locked after multiple failed authentication attempts. Please try again later.',
  provider_disabled: 'Google Sign-In is currently disabled on this platform.',
  multi_account_disabled: 'Adding accounts is turned off on this site, so the Google account was not added.',
  reauth_account_mismatch:
    'You chose a different Google account than the one you were signing in to again. Choose that account to continue.',
  account_limit_reached:
    'This browser already holds the most accounts it can (5). Remove an account, then add the Google account again.',
  account_group_changed:
    'The list of accounts on this browser changed while you were signing in with Google. Try again.',
  account_reauth_required:
    'This account has admin or event staff access. Verify it’s you with a stronger sign-in to add it again.',
  account_not_found: 'That account is no longer on this browser’s list of accounts.',
};

const API_ERROR_CODE_MESSAGES: Record<string, string> = {
  oauth_provider_disabled: 'Google Sign-In is currently disabled on this platform.',
  oauth_state_invalid: 'Your Google sign-in request expired or was already used. Please try again.',
  oauth_binding_mismatch:
    'For your security, Google OAuth must complete in the same browser session where it started.',
  oauth_token_invalid: 'Could not verify the response from Google. Please try again.',
  oauth_email_not_verified:
    'Your Google account email must be verified before linking or signing in.',
  oauth_identity_already_linked:
    'This Google account or another Google identity is already linked.',
  oauth_account_link_required:
    'An account with this email already exists. Sign in first, then link Google from Account settings.',
  oauth_identity_not_linked: 'No Google account is linked to your profile.',
  last_credential_protected:
    'You cannot remove your only remaining sign-in method. Add another authentication method first.',
  password_already_set:
    'A local password is already configured. Use Change password to update it.',
  password_not_set: 'This account does not have a local password yet.',
  step_up_required: 'Verify your identity to continue with this security-sensitive action.',
  step_up_invalid:
    'Your security verification expired or is invalid for this action. Please verify again.',
};

export function getOAuthErrorMessage(code: string | null | undefined): string | null {
  if (!code) return null;
  return (
    OAUTH_QUERY_ERROR_MESSAGES[code] ??
    API_ERROR_CODE_MESSAGES[code] ??
    'Google authentication could not be completed. Please try again.'
  );
}

export interface StepUpRequiredDetails {
  action: string;
  allowedMethods: StepUpAllowedMethod[];
  reason?: string;
}

export function parseStepUpRequiredError(err: unknown): StepUpRequiredDetails | null {
  if (!(err instanceof ApiError) || err.code !== 'step_up_required') {
    return null;
  }
  const rawErrors = err.errors ?? {};
  const action = typeof rawErrors.action === 'string' && rawErrors.action.trim()
    ? rawErrors.action.trim()
    : 'sensitive_action';
  const rawMethods = Array.isArray(rawErrors.allowed_methods) ? rawErrors.allowed_methods : [];
  const allowedMethods = rawMethods.filter(
    (m): m is StepUpAllowedMethod =>
      m === 'password' || m === 'passkey' || m === 'google_oauth',
  );
  const reason = typeof rawErrors.reason === 'string' && rawErrors.reason.trim()
    ? rawErrors.reason.trim()
    : undefined;
  return {
    action,
    allowedMethods: allowedMethods.length > 0 ? allowedMethods : ['password', 'passkey', 'google_oauth'],
    reason,
  };
}
