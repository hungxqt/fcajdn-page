import { countChars } from './validation';
import type { AccountVerificationMethod, AdminUserView } from '../types/api';

export const VERIFY_REASON_MAX = 1000;
export const VERIFY_ACCOUNT_NOTICE =
  'Admin verification confirms the account only. It does not prove email ownership or approve event registration.';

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
  if (!verified) return 'Not verified';
  if (method === 'email_link') return 'Via email link';
  if (method === 'admin_manual') return 'Manually by admin';
  if (method === 'google_oauth') return 'Via Google Sign-In';
  if (method == null) return 'Unknown (legacy data)';
  return method;
}

export function formatAuditSourceLabel(source: string): string {
  switch (source) {
    case 'verify_email':
      return 'Initial email verification (verify_email)';
    case 'establish_email_ownership':
      return 'Email ownership verification (establish_email_ownership)';
    case 'email_change':
      return 'Verified email change (email_change)';
    case 'admin_manual':
      return 'Manual admin verification (admin_manual)';
    case 'google_oauth':
      return 'Verified Google identity (google_oauth)';
    default:
      return source;
  }
}

export function validateVerifyReason(reason: string): string | null {
  if (reason.includes('\0')) {
    return 'The reason contains an invalid character.';
  }
  const len = countChars(reason.trim());
  if (len > VERIFY_REASON_MAX) {
    return `The verification reason must be no more than ${VERIFY_REASON_MAX} characters.`;
  }
  return null;
}
