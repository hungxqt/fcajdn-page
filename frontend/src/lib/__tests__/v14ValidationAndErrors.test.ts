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
  it('validates attendee application reason with Unicode character counting', () => {
    expect(validateRegistrationReason('   ')).toBe('Vui lòng nhập lý do tham gia sự kiện.');
    expect(validateRegistrationReason('Quá ngắn')).toContain('tối thiểu 10 ký tự');
    expect(validateRegistrationReason('abc\0defghijkl')).toContain('ký tự không hợp lệ');
    expect(countChars('😀'.repeat(10))).toBe(10);
    expect(validateRegistrationReason('😀'.repeat(10))).toBeNull();
    expect(validateRegistrationReason('a'.repeat(1001))).toContain('tối đa 1000 ký tự');
    expect(validateRegistrationReason('  Tôi muốn học hỏi kinh nghiệm thực tế  ')).toBeNull();
  });

  it('validates admin review notes for optional approve vs mandatory reject', () => {
    expect(validateReviewNote('   ', false)).toBeNull();
    expect(validateReviewNote('   ', true)).toContain('Vui lòng nhập lý do từ chối');
    expect(validateReviewNote('Ghi chú\0lỗi', false)).toContain('ký tự không hợp lệ');
    expect(validateReviewNote('a'.repeat(1001), true)).toContain('tối đa 1000 ký tự');
    expect(validateReviewNote('  Sự kiện đã đủ người cho chủ đề này.  ', true)).toBeNull();
  });
});

describe('v1.4 formatters and effective registration statuses', () => {
  it('computes effective registration statuses including expired, cancelled, and completed', () => {
    const now = Date.parse('2026-11-16T10:00:00Z');

    expect(
      computeEffectiveRegistrationStatus(
        'pending',
        'published',
        '2026-11-16T09:00:00Z',
        undefined,
        now,
      ),
    ).toBe('application_expired');

    expect(
      computeEffectiveRegistrationStatus(
        'pending',
        'published',
        '2026-11-16T12:00:00Z',
        undefined,
        now,
      ),
    ).toBe('pending');

    expect(
      computeEffectiveRegistrationStatus(
        'pending',
        'cancelled',
        '2026-11-16T12:00:00Z',
        undefined,
        now,
      ),
    ).toBe('event_cancelled');

    expect(
      computeEffectiveRegistrationStatus(
        'registered',
        'completed',
        '2026-11-16T08:00:00Z',
        undefined,
        now,
      ),
    ).toBe('event_completed');

    expect(
      computeEffectiveRegistrationStatus(
        'rejected',
        'completed',
        '2026-11-16T08:00:00Z',
        undefined,
        now,
      ),
    ).toBe('rejected');

    expect(registrationStatusLabel('pending')).toBe('Đang chờ duyệt');
    expect(registrationStatusLabel('registered')).toBe('Đã được duyệt tham dự');
    expect(registrationStatusLabel('application_expired')).toBe('Đơn hết hạn xử lý');
    expect(registrationStatusBadgeTone('registered')).toBe('ink');
    expect(registrationStatusBadgeTone('rejected')).toBe('destructive');
    expect(registrationStatusBadgeTone('application_expired')).toBe('outline');
  });

  it('maps approve_blocked_reason codes to friendly Vietnamese explanations', () => {
    expect(approveBlockedReasonLabel('own_application')).toContain('tự duyệt');
    expect(approveBlockedReasonLabel('event_full')).toContain('đủ sức chứa');
    expect(approveBlockedReasonLabel('started')).toContain('đã bắt đầu');
    expect(approveBlockedReasonLabel('applicant_not_active')).toContain('tạm khóa');
    expect(approveBlockedReasonLabel('event_not_open')).toContain('không còn ở trạng thái');
    expect(approveBlockedReasonLabel('not_pending')).toContain('chờ duyệt');
    expect(approveBlockedReasonLabel(null)).toBeNull();
  });
});

describe('v1.4 error code mappings', () => {
  it('maps attendee application errors and contextual reason/limit payloads', () => {
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'already_applied', description: 'Pending exists' }),
      ),
    ).toContain('chờ duyệt');
    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'registration_not_pending',
          description: 'Not pending',
        }),
      ),
    ).toContain('không còn ở trạng thái chờ duyệt');
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'registration_not_active', description: 'Rejected' }),
      ),
    ).toContain('từ chối');
    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'withdrawal_window_closed', description: 'Started' }),
      ),
    ).toContain('rút đơn');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'application_limit_reached',
          description: 'Limit reached',
          errors: { limit: 3 },
        }),
      ),
    ).toContain('3 lần nộp đơn');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'event_not_open_for_registration',
          description: 'Started',
          errors: { reason: 'started' },
        }),
      ),
    ).toContain('Sự kiện đã bắt đầu');

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'event_not_open_for_registration',
          description: 'Closed',
          errors: { reason: 'registration_closed' },
        }),
      ),
    ).toContain('quá thời hạn nộp đơn');
  });
});
