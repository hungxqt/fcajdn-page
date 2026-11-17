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

describe('Ticket normalization, QR parsing & check-in error mappings', () => {
  it('enforces exact Section 2 ticket ID normalization and grouped display rules', () => {
    expect(normalizeTicketIdInput(' 7a2f-9c10-bd63-e084-52ac ')).toBe('7A2F9C10BD63E08452AC');
    expect(normalizeTicketIdInput('0000 9c10 bd63 e084 52ac')).toBe('00009C10BD63E08452AC');
    expect(normalizeTicketIdInput('7A2F9C10BD63E08452AG')).toBeNull();
    expect(normalizeTicketIdInput('A'.repeat(65))).toBeNull();
    expect(normalizeTicketIdInput('7A2F–9C10–BD63–E084–52AC')).toBeNull(); // Unicode en-dash rejected
    expect(normalizeTicketIdInput('7A2F9C10BD63E08452A')).toBeNull();

    expect(formatTicketId('00129C10BD63E08452AC')).toBe('0012-9C10-BD63-E084-52AC');
  });

  it('enforces exact Section 2 EH1 QR payload bounds', () => {
    expect(isValidTicketQrPayload('EH1:7A2F9C10BD63E08452AC')).toBe(true);
    expect(isValidTicketQrPayload('EH1:00009C10BD63E08452AC')).toBe(true);
    expect(isValidTicketQrPayload('https://example.test/ticket')).toBe(false);
    expect(isValidTicketQrPayload('EH2:7A2F9C10BD63E08452AC')).toBe(false);
    expect(isValidTicketQrPayload('EH1:7a2f9c10bd63e08452ac')).toBe(false);
    expect(isValidTicketQrPayload(' EH1:7A2F9C10BD63E08452AC ')).toBe(false);
  });

  it('computes 2-hour opening window before starts_at and closing at ends_at', () => {
    const bounds = computeCheckInWindowBounds(
      '2026-12-20T02:00:00Z',
      '2026-12-20T05:00:00Z',
    );
    expect(bounds.opensAtIso).toBe('2026-12-20T00:00:00.000Z');
    expect(bounds.closesAtIso).toBe('2026-12-20T05:00:00.000Z');
  });

  it('maps ticket & check-in error codes, all check_in_unavailable reasons, Retry-After, and uncertain network timeouts', () => {
    const reasons: Record<string, RegExp> = {
      not_published: /chưa được công bố/i,
      cancelled: /đã bị hủy/i,
      completed: /đã kết thúc/i,
      not_open: /Chưa đến thời gian mở cổng check-in/i,
      ended: /quá thời gian kết thúc|qua thời gian kết thúc/i,
    };

    for (const [reason, pattern] of Object.entries(reasons)) {
      const err = new ApiError({
        status: 409,
        code: 'check_in_unavailable',
        description: 'unavailable',
        errors: { reason },
      });
      expect(getFriendlyErrorMessage(err)).toMatch(pattern);
      expect(getCheckInErrorMessage(err)).toMatch(pattern);
    }

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 404, code: 'ticket_not_found', description: '' }),
      ),
    ).toMatch(/Không tìm thấy vé hợp lệ/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'participation_ineligible', description: '' }),
      ),
    ).toMatch(/không còn đủ điều kiện/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'participant_suspended', description: '' }),
      ),
    ).toMatch(/tạm khóa/i);

    expect(
      getCheckInErrorMessage(
        new ApiError({ status: 0, code: 'network_error', description: 'offline' }),
      ),
    ).toBe(CHECK_IN_UNCERTAIN_RETRY_MESSAGE);

    expect(
      getCheckInErrorMessage(
        new ApiError({ status: 408, code: 'http_408', description: 'timeout' }),
      ),
    ).toBe(CHECK_IN_UNCERTAIN_RETRY_MESSAGE);

    expect(
      getCheckInErrorMessage(
        new ApiError({
          status: 429,
          code: 'rate_limited',
          description: 'Too many requests',
          retryAfterSeconds: 6,
        }),
      ),
    ).toMatch(/6 giây/);
  });
});
