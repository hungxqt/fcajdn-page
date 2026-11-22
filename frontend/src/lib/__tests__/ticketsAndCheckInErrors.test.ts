import { describe, expect, it } from 'vitest';
import { ApiError } from '../api';
import {
  CHECK_IN_UNCERTAIN_RETRY_MESSAGE,
  getCheckInErrorMessage,
  getFriendlyErrorMessage,
} from '../errors';
import {
  computeCheckInWindowBounds,
  formatTicketId,
  isValidTicketQrPayload,
  normalizeTicketIdInput,
} from '../tickets';

describe('Ticket normalization, QR parsing, and check-in error mappings', () => {
  it('enforces exact ticket ID normalization and grouped display rules', () => {
    expect(normalizeTicketIdInput(' 7a2f-9c10-bd63-e084-52ac ')).toBe('7A2F9C10BD63E08452AC');
    expect(normalizeTicketIdInput('0000 9c10 bd63 e084 52ac')).toBe('00009C10BD63E08452AC');
    expect(normalizeTicketIdInput('7A2F9C10BD63E08452AG')).toBeNull();
    expect(normalizeTicketIdInput('A'.repeat(65))).toBeNull();
    expect(normalizeTicketIdInput('7A2F–9C10–BD63–E084–52AC')).toBeNull();
    expect(normalizeTicketIdInput('7A2F9C10BD63E08452A')).toBeNull();
    expect(formatTicketId('00129C10BD63E08452AC')).toBe('0012-9C10-BD63-E084-52AC');
  });

  it('enforces exact EH1 QR payload bounds', () => {
    expect(isValidTicketQrPayload('EH1:7A2F9C10BD63E08452AC')).toBe(true);
    expect(isValidTicketQrPayload('EH1:00009C10BD63E08452AC')).toBe(true);
    expect(isValidTicketQrPayload('https://example.test/ticket')).toBe(false);
    expect(isValidTicketQrPayload('EH2:7A2F9C10BD63E08452AC')).toBe(false);
    expect(isValidTicketQrPayload('EH1:7a2f9c10bd63e08452ac')).toBe(false);
    expect(isValidTicketQrPayload(' EH1:7A2F9C10BD63E08452AC ')).toBe(false);
  });

  it('computes the two-hour opening window and closes at ends_at', () => {
    const bounds = computeCheckInWindowBounds('2026-12-20T02:00:00Z', '2026-12-20T05:00:00Z');
    expect(bounds.opensAtIso).toBe('2026-12-20T00:00:00.000Z');
    expect(bounds.closesAtIso).toBe('2026-12-20T05:00:00.000Z');
  });

  it('maps ticket and check-in errors, reasons, retry delays, and uncertain failures', () => {
    const reasons: Record<string, RegExp> = {
      not_published: /not published/i,
      cancelled: /was canceled/i,
      completed: /has ended/i,
      not_open: /opens two hours/i,
      ended: /end time has passed/i,
    };
    for (const [reason, pattern] of Object.entries(reasons)) {
      const err = new ApiError({
        status: 409, code: 'check_in_unavailable', description: 'unavailable', errors: { reason },
      });
      expect(getFriendlyErrorMessage(err)).toMatch(pattern);
      expect(getCheckInErrorMessage(err)).toMatch(pattern);
    }
    expect(getFriendlyErrorMessage(new ApiError({ status: 404, code: 'ticket_not_found', description: '' })))
      .toMatch(/No valid ticket/i);
    expect(getFriendlyErrorMessage(new ApiError({ status: 409, code: 'participation_ineligible', description: '' })))
      .toMatch(/no longer eligible/i);
    expect(getFriendlyErrorMessage(new ApiError({ status: 409, code: 'participant_suspended', description: '' })))
      .toMatch(/suspended/i);
    expect(getCheckInErrorMessage(new ApiError({ status: 0, code: 'network_error', description: 'offline' })))
      .toBe(CHECK_IN_UNCERTAIN_RETRY_MESSAGE);
    expect(getCheckInErrorMessage(new ApiError({ status: 408, code: 'http_408', description: 'timeout' })))
      .toBe(CHECK_IN_UNCERTAIN_RETRY_MESSAGE);
    expect(getCheckInErrorMessage(new ApiError({
      status: 429, code: 'rate_limited', description: 'Too many requests', retryAfterSeconds: 6,
    }))).toMatch(/6 seconds/);
  });
});
