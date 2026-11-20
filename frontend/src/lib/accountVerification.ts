import { countChars } from './validation';
import type { AccountVerificationMethod, AdminUserView } from '../types/api';

export const VERIFY_REASON_MAX = 1000;
export const VERIFY_ACCOUNT_NOTICE =
  'Admin xác minh tài khoản; không chứng minh sở hữu hộp thư; không duyệt đăng ký sự kiện.';

export function isAccountVerified(
  user: Pick<AdminUserView, 'email_verified'> & Partial<Pick<AdminUserView, 'verification'>>,
): boolean {
  return user.verification ? user.verification.status === 'verified' : user.email_verified;
}

export function getVerificationTimestamp(
  user: Partial<Pick<AdminUserView, 'email_verified_at' | 'verification'>>,
): string | null {
  return user.verification?.verified_at ?? user.email_verified_at ?? null;
}

export function getVerificationMethod(
  user: Partial<Pick<AdminUserView, 'verification'>>,
): AccountVerificationMethod | string | null {
  return user.verification?.method ?? null;
}

export function formatVerificationMethodLabel(
  method: AccountVerificationMethod | string | null | undefined,
  verified: boolean,
): string {
  if (!verified) return 'Chưa xác minh';
  if (method === 'email_link') return 'Qua liên kết email';
  if (method === 'admin_manual') return 'Thủ công bởi Admin';
  if (method == null) return 'Không rõ (dữ liệu trước revision)';
  return method;
}

export function formatAuditSourceLabel(source: string): string {
  switch (source) {
    case 'verify_email':
      return 'Xác minh email ban đầu (verify_email)';
    case 'establish_email_ownership':
      return 'Chứng minh sở hữu hộp thư (establish_email_ownership)';
    case 'email_change':
      return 'Đổi email đã xác minh (email_change)';
    case 'admin_manual':
      return 'Admin xác minh thủ công (admin_manual)';
    default:
      return source;
  }
}

export function validateVerifyReason(reason: string): string | null {
  if (reason.includes('\0')) {
    return 'Lý do chứa ký tự không hợp lệ.';
  }
  const len = countChars(reason.trim());
  if (len > VERIFY_REASON_MAX) {
    return `Lý do xác minh tối đa ${VERIFY_REASON_MAX} ký tự.`;
  }
  return null;
}
