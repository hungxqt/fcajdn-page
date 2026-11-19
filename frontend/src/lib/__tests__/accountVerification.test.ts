import { describe, expect, it } from 'vitest';
import {
  formatAuditSourceLabel,
  formatVerificationMethodLabel,
  getVerificationMethod,
  getVerificationTimestamp,
  isAccountVerified,
  validateVerifyReason,
  VERIFY_REASON_MAX,
} from '../accountVerification';

describe('accountVerification helpers', () => {
  it('evaluates verification status, method, and timestamp with legacy fallback', () => {
    expect(
      isAccountVerified({
        email_verified: true,
        verification: { status: 'unverified', method: null, verified_at: null },
      }),
    ).toBe(false);
    expect(isAccountVerified({ email_verified: true })).toBe(true);

    expect(
      getVerificationTimestamp({
        email_verified_at: '2026-01-01T00:00:00Z',
        verification: { status: 'verified', method: 'admin_manual', verified_at: '2026-02-01T00:00:00Z' },
      }),
    ).toBe('2026-02-01T00:00:00Z');
    expect(
      getVerificationTimestamp({
        email_verified_at: '2026-01-01T00:00:00Z',
      }),
    ).toBe('2026-01-01T00:00:00Z');

    expect(
      getVerificationMethod({
        verification: { status: 'verified', method: 'email_link', verified_at: '2026-01-01T00:00:00Z' },
      }),
    ).toBe('email_link');
    expect(getVerificationMethod({})).toBeNull();
  });

  it('formats verification method and audit source labels including email_change', () => {
    expect(formatVerificationMethodLabel('email_link', false)).toBe('Chưa xác minh');
    expect(formatVerificationMethodLabel('email_link', true)).toBe('Qua liên kết email');
    expect(formatVerificationMethodLabel('admin_manual', true)).toBe('Thủ công bởi Admin');
    expect(formatVerificationMethodLabel(null, true)).toBe('Không rõ (dữ liệu trước revision)');

    expect(formatAuditSourceLabel('verify_email')).toContain('verify_email');
    expect(formatAuditSourceLabel('establish_email_ownership')).toContain(
      'establish_email_ownership',
    );
    expect(formatAuditSourceLabel('email_change')).toBe(
      'Đổi email đã xác minh (email_change)',
    );
    expect(formatAuditSourceLabel('admin_manual')).toContain('admin_manual');
    expect(formatAuditSourceLabel('custom_source')).toBe('custom_source');
  });

  it('validates verify reason length and rejects NUL bytes', () => {
    expect(validateVerifyReason('')).toBeNull();
    expect(validateVerifyReason('Đã kiểm tra giấy tờ')).toBeNull();
    expect(validateVerifyReason('a\0b')).toBe('Lý do chứa ký tự không hợp lệ.');
    expect(validateVerifyReason('x'.repeat(VERIFY_REASON_MAX + 1))).toContain(
      String(VERIFY_REASON_MAX),
    );
  });
});
