import { computeEffectiveRegistrationStatus, formatPendingAge, approveBlockedReasonLabel } from '../../../lib/format';
import { countChars } from '../../../lib/validation';
import type { AdminRegistrationView } from '../../../types/api';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function getRegistrationDetailDerived(c: RegistrationDetailController, registration: AdminRegistrationView) {
  const effectiveStatus = computeEffectiveRegistrationStatus(
    registration.status,
    registration.event.status,
    registration.event.starts_at,
    registration.effective_status,
    c.nowMs,
  );
  const startTime = new Date(registration.event.starts_at).getTime();
  const isPastOrInactiveEvent = registration.event.status !== 'published' || startTime <= c.nowMs;
  return {
    effectiveStatus,
    isPastOrInactiveEvent,
    livePendingAge: !isPastOrInactiveEvent && registration.status === 'pending'
      ? formatPendingAge(registration.pending_age_seconds)
      : null,
    blockedLabel: approveBlockedReasonLabel(registration.review.approve_blocked_reason),
    approveCharCount: countChars(c.approveNote.trim()),
    rejectCharCount: countChars(c.rejectNote.trim()),
    canRevoke: registration.status === 'registered' && registration.event.status === 'published',
    canReviewPendingPublished: registration.status === 'pending' && registration.event.status === 'published',
  };
}

export type RegistrationDetailDerived = ReturnType<typeof getRegistrationDetailDerived>;
