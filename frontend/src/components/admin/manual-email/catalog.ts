import type { ManualEmailType } from '../../../types/api';

type EmailCatalogGroup = 'auth' | 'event' | 'participation' | 'system';

export interface ManualEmailTypeSpec {
  value: ManualEmailType;
  group: EmailCatalogGroup;
  label: string;
  precondition: string;
  requiresEvent: boolean;
  supportsAudience: boolean;
  previewOnly?: boolean;
  optionalSubmission?: boolean;
  hasDecisionVariant?: boolean;
  hasFallbackVariant?: boolean;
  hasLocationVariant?: boolean;
  hasTopicVariant?: boolean;
  hasOutcomeVariant?: boolean;
}

export const MANUAL_EMAIL_CATALOG: readonly ManualEmailTypeSpec[] = [
  // 1. Account & verification (5)
  {
    value: 'verification',
    group: 'auth',
    label: 'Registration email verification (verification)',
    precondition:
      'Database requirement: the account is active and its email is not verified (email_verified_at IS NULL). Resend rate limits apply.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'password_reset',
    group: 'auth',
    label: 'Password reset (password_reset)',
    precondition:
      'Database requirement: the account is active, its email is verified, and email ownership is proven if the security policy requires it.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_ownership',
    group: 'auth',
    label: 'Email ownership verification (email_ownership)',
    precondition:
      'Database requirement: the account is active, the original email is verified, and email ownership is not yet proven.',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_change_confirm',
    group: 'auth',
    label: 'Email change confirmation (email_change_confirm)',
    precondition:
      'Database requirement: the account is active, the original email is verified, and an email change is awaiting confirmation (pending_email IS NOT NULL).',
    requiresEvent: false,
    supportsAudience: false,
  },
  {
    value: 'email_change_notice',
    group: 'auth',
    label: 'Email change alert to the old mailbox (email_change_notice)',
    precondition:
      'Database requirement: the account is active, the original email is verified, and an email change is awaiting confirmation (pending_email IS NOT NULL).',
    requiresEvent: false,
    supportsAudience: false,
  },
  // 2. General event emails (5)
  {
    value: 'event_published',
    group: 'event',
    label: 'New event published (event_published)',
    precondition:
      'Database requirement: the event is published. When sending to one recipient, the account must have event notification emails enabled (email_enabled = true).',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_cancelled',
    group: 'event',
    label: 'Event cancellation notice (event_cancelled)',
    precondition:
      'Database requirement: the event is canceled (cancelled). The recipient must have a valid participation (registered/approved/pending/waitlisted).',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_schedule_changed',
    group: 'event',
    label: 'Schedule change notice (event_schedule_changed)',
    precondition:
      'Database requirement: the event is published and has not started. Recipients are confirmed attendees or approved speakers.',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_reminder_24h',
    group: 'event',
    label: '24-hour reminder (event_reminder_24h)',
    precondition:
      'Database requirement: the event is published and has not started. Recipients are confirmed attendees or approved speakers.',
    requiresEvent: true,
    supportsAudience: true,
    hasLocationVariant: true,
  },
  {
    value: 'event_announcement',
    group: 'event',
    label: 'Organizer event announcement (event_announcement)',
    precondition:
      'Sent from the Event Announcements panel to confirmed attendees and/or approved speakers. Preview and test send only.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
  },
  // 3. Registrations / Waitlist / Speakers (7)
  {
    value: 'attendee_application_received',
    group: 'participation',
    label: 'Attendance application received (attendee_application_received)',
    precondition:
      'Database requirement: the event is published; the recipient has an attendance application in pending status that has not been promoted from the waitlist.',
    requiresEvent: true,
    supportsAudience: false,
    hasFallbackVariant: true,
    hasLocationVariant: true,
  },
  {
    value: 'attendee_application_reviewed',
    group: 'participation',
    label: 'Attendance review result (attendee_application_reviewed)',
    precondition:
      'Database requirement: the event is published; the recipient has a registration that is approved (registered) or rejected (rejected). The decision in the email comes from the database.',
    requiresEvent: true,
    supportsAudience: false,
    hasDecisionVariant: true,
    hasFallbackVariant: true,
    hasLocationVariant: true,
  },
  {
    value: 'waitlist_joined',
    group: 'participation',
    label: 'Waitlist confirmation (waitlist_joined)',
    precondition:
      'Database requirement: the event is published; the recipient is on the waitlist (waitlisted).',
    requiresEvent: true,
    supportsAudience: false,
    hasLocationVariant: true,
  },
  {
    value: 'waitlist_promoted',
    group: 'participation',
    label: 'Waitlist promotion notice (waitlist_promoted)',
    precondition:
      'Database requirement: the event is published; the recipient has a pending application that was promoted from the waitlist (promoted_at IS NOT NULL).',
    requiresEvent: true,
    supportsAudience: false,
    hasLocationVariant: true,
  },
  {
    value: 'speaker_fallback_unavailable',
    group: 'participation',
    label: 'Fallback attendee slot unavailable (speaker_fallback_unavailable)',
    precondition:
      'Database requirement: the speaker has a fallback record (speaker_submission_fallbacks) in unavailable status with an outcome reason.',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
    hasOutcomeVariant: true,
  },
  {
    value: 'speaker_submission_received',
    group: 'participation',
    label: 'Speaker proposal received (speaker_submission_received)',
    precondition:
      'Database requirement: the event is published; the recipient has a speaker proposal pending review (pending).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_reviewed',
    group: 'participation',
    label: 'Speaker proposal review result (speaker_submission_reviewed)',
    precondition:
      'Database requirement: the event is published; the recipient has a speaker proposal that is approved (approved) or rejected (rejected).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasDecisionVariant: true,
    hasLocationVariant: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_revision_requested',
    group: 'participation',
    label: 'Speaker proposal changes requested (speaker_submission_revision_requested)',
    precondition:
      'Database requirement: the event is published; the recipient has a speaker proposal in changes requested status (revision_requested).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasTopicVariant: true,
  },
  {
    value: 'speaker_submission_revoked',
    group: 'participation',
    label: 'Talk revocation notice (speaker_submission_revoked)',
    precondition:
      'Database requirement: the event is published; the recipient has a speaker proposal that was revoked (revoked).',
    requiresEvent: true,
    supportsAudience: false,
    optionalSubmission: true,
    hasTopicVariant: true,
  },
  // 4. Automatic system notifications (2, preview and test send only)
  {
    value: 'extra_slot_allocated',
    group: 'system',
    label: 'Extra review slot allocated (extra_slot_allocated)',
    precondition:
      'Email sent automatically by the system when an admin allocates a targeted extra slot. Preview and test send only.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
  },
  {
    value: 'admin_stalled_pending_alert',
    group: 'system',
    label: 'Overdue pending application alert (admin_stalled_pending_alert)',
    precondition:
      'Email sent automatically by a scheduled task to admins when pending applications exceed the threshold. Preview and test send only.',
    requiresEvent: true,
    supportsAudience: false,
    previewOnly: true,
  },
];

export const AUTH_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'auth');
export const EVENT_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'event');
export const PARTICIPATION_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'participation');
export const SYSTEM_SPECS = MANUAL_EMAIL_CATALOG.filter((s) => s.group === 'system');

export function getSpec(emailType: ManualEmailType): ManualEmailTypeSpec {
  return (
    MANUAL_EMAIL_CATALOG.find((item) => item.value === emailType) ?? MANUAL_EMAIL_CATALOG[0]
  );
}
