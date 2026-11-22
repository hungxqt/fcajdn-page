import { countChars } from './validation';
import { getCurrentLocale, translate } from '../i18n/localeStore';
import type { AccountVerificationMethod, AdminUserView } from '../types/api';

export const VERIFY_REASON_MAX = 1000;
export const VERIFY_ACCOUNT_NOTICE =
  'Admin xác minh tài khoản; không chứng minh sở hữu hộp thư; không duyệt đăng ký sự kiện.';

export function getVerifyAccountNotice(): string {
  return translate(getCurrentLocale(), 'accountVerification.shortNotice');
}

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
  const loc = getCurrentLocale();
  if (!verified) return translate(loc, 'accountVerification.methodUnverified');
  if (method === 'email_link') return translate(loc, 'accountVerification.methodEmailLink');
  if (method === 'admin_manual') return translate(loc, 'accountVerification.methodAdminManual');
  if (method == null) return translate(loc, 'accountVerification.methodUnknown');
  return method;
}

export function formatAuditSourceLabel(source: string): string {
  const loc = getCurrentLocale();
  switch (source) {
    case 'verify_email':
      return translate(loc, 'accountVerification.auditSources.verify_email');
    case 'establish_email_ownership':
      return translate(loc, 'accountVerification.auditSources.establish_email_ownership');
    case 'email_change':
      return translate(loc, 'accountVerification.auditSources.email_change');
    case 'admin_manual':
      return translate(loc, 'accountVerification.auditSources.admin_manual');
    default:
      return source;
  }
}

export function validateVerifyReason(reason: string): string | null {
  const loc = getCurrentLocale();
  if (reason.includes('\0')) {
    return translate(loc, 'accountVerification.invalidChars');
  }
  const len = countChars(reason.trim());
  if (len > VERIFY_REASON_MAX) {
    return translate(loc, 'accountVerification.reasonMaxError', { max: VERIFY_REASON_MAX });
  }
  return null;
}
