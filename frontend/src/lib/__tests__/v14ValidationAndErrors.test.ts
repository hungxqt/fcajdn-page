import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { getFriendlyErrorMessage } from '../errors';
import {
  approveBlockedReasonLabel,
  computeEffectiveRegistrationStatus,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../format';
import { countChars, validateRegistrationReason, validateReviewNote } from '../validation';

describe('v1.4 validation helpers', () => {
  it('validates attendee application reasons with Unicode character counting', () => {
    expect(validateRegistrationReason('   ')).toBe('Enter why you want to attend this event.');
    expect(validateRegistrationReason('Too short')).toContain('at least 10 characters');
    expect(validateRegistrationReason('abc\0defghijkl')).toContain('invalid character');
    expect(countChars('😀'.repeat(10))).toBe(10);
    expect(validateRegistrationReason('😀'.repeat(10))).toBeNull();
    expect(validateRegistrationReason('a'.repeat(1001))).toContain('no more than 1000 characters');
    expect(validateRegistrationReason('  I want to learn from practical experience  ')).toBeNull();
  });

  it('validates optional approval notes and required rejection reasons', () => {
    expect(validateReviewNote('   ', false)).toBeNull();
    expect(validateReviewNote('   ', true)).toContain('Enter a rejection reason');
    expect(validateReviewNote('note\0invalid', false)).toContain('invalid character');
    expect(validateReviewNote('a'.repeat(1001), true)).toContain('no more than 1000 characters');
    expect(validateReviewNote('  The event is full for this topic.  ', true)).toBeNull();
  });
});

describe('curated registration formatters and effective statuses', () => {
  it('computes effective registration statuses including expired, canceled, and completed', () => {
    const now = Date.parse('2026-11-16T10:00:00Z');
    expect(computeEffectiveRegistrationStatus(
      'pending', 'published', '2026-11-16T09:00:00Z', undefined, now,
    )).toBe('application_expired');
    expect(computeEffectiveRegistrationStatus(
      'pending', 'published', '2026-11-16T12:00:00Z', undefined, now,
    )).toBe('pending');
    expect(computeEffectiveRegistrationStatus(
      'pending', 'cancelled', '2026-11-16T12:00:00Z', undefined, now,
    )).toBe('event_cancelled');
    expect(computeEffectiveRegistrationStatus(
      'registered', 'completed', '2026-11-16T08:00:00Z', undefined, now,
    )).toBe('event_completed');
    expect(computeEffectiveRegistrationStatus(
      'rejected', 'completed', '2026-11-16T08:00:00Z', undefined, now,
    )).toBe('rejected');
    expect(registrationStatusLabel('pending')).toBe('Pending review');
    expect(registrationStatusLabel('registered')).toBe('Approved');
    expect(registrationStatusLabel('application_expired')).toBe('Application expired');
    expect(registrationStatusBadgeTone('registered')).toBe('ink');
    expect(registrationStatusBadgeTone('rejected')).toBe('destructive');
    expect(registrationStatusBadgeTone('application_expired')).toBe('outline');
  });

  it('maps approve_blocked_reason codes to friendly English explanations', () => {
    expect(approveBlockedReasonLabel('own_application')).toContain('your own application');
    expect(approveBlockedReasonLabel('started')).toContain('has started');
    expect(approveBlockedReasonLabel('applicant_not_active')).toContain('suspended');
    expect(approveBlockedReasonLabel('event_not_open')).toContain('no longer published');
    expect(approveBlockedReasonLabel('not_pending')).toContain('pending review');
    expect(approveBlockedReasonLabel(null)).toBeNull();
  });
});

describe('v1.4 error code mappings', () => {
  it('maps registration errors and contextual reason or limit payloads', () => {
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'already_applied', description: 'raw backend text',
    }))).toContain('pending review');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'registration_revoked', description: 'raw backend text',
    }))).toContain('revoked');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'registration_not_pending', description: 'raw backend text',
    }))).toContain('no longer pending review');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'registration_not_active', description: 'raw backend text',
    }))).toContain('no longer active');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409, code: 'withdrawal_window_closed', description: 'raw backend text',
    }))).toContain('cannot be withdrawn');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409,
      code: 'application_limit_reached',
      description: 'raw backend text',
      errors: { limit: 3 },
    }))).toContain('limit of 3');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409,
      code: 'event_not_open_for_registration',
      description: 'raw backend text',
      errors: { reason: 'started' },
    }))).toContain('event has started');
    expect(getFriendlyErrorMessage(new ApiError({
      status: 409,
      code: 'event_not_open_for_registration',
      description: 'raw backend text',
      errors: { reason: 'registration_closed' },
    }))).toContain('registration deadline has passed');
  });
});
