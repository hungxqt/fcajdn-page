import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import { formatRetryAfterSeconds, getCheckInErrorMessage, getFriendlyErrorMessage } from '../errors';

describe('Wave 4 error messages & 429 countdown formatting', () => {
  it('formats singular and plural Retry-After countdowns cleanly', () => {
    expect(formatRetryAfterSeconds(1)).toBe('1 second');
    expect(formatRetryAfterSeconds(0.4)).toBe('1 second');
    expect(formatRetryAfterSeconds(15)).toBe('15 seconds');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 429,
          code: 'rate_limited',
          description: 'Too many requests.',
          retryAfterSeconds: 1,
        }),
      ),
    ).toBe('Too many requests. Try again in 1 second.');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 429,
          code: 'too_many_requests',
          description: 'Too many requests.',
          errors: { retry_after_seconds: 12 },
        }),
      ),
    ).toBe('Too many requests. Try again in 12 seconds.');

    // Avoid duplicating "Try again in Xs" for 429 check-in errors.
    expect(
      getCheckInErrorMessage(
        new ApiError({
          status: 429,
          code: 'rate_limited',
          description: 'Rate limited',
          retryAfterSeconds: 1,
        }),
      ),
    ).toBe('Too many requests. Try again in 1 second.');
  });

  it('maps Wave 4 domain errors cleanly', () => {
    const cases: Array<[string, Record<string, unknown> | undefined, RegExp]> = [
      ['cannot_check_in_own_ticket', undefined, /own ticket/i],
      ['attendance_not_verified', undefined, /verified/i],
      ['speaker_resources_locked', undefined, /locked by an organizer/i],
      ['invalid_intake_questions', undefined, /questions changed/i],
      ['check_in_window_closed', undefined, /window.*closed/i],
      ['suppression_already_lifted', undefined, /already been lifted/i],
      ['recipient_email_suppressed', undefined, /suppressed/i],
      ['staff_user_ineligible', { reason: 'email_not_verified' }, /verify their email/i],
      ['staff_limit_reached', { limit: 50 }, /50 active staff/i],
      ['event_not_completed', undefined, /after the event has completed/i],
      ['certificate_ineligible', { reason: 'registration_not_confirmed' }, /confirmed registrations/i],
    ];
    for (const [code, errors, pattern] of cases) {
      expect(
        getFriendlyErrorMessage(
          new ApiError({ status: 409, code, description: 'error', errors }),
        ),
      ).toMatch(pattern);
    }
  });
});
