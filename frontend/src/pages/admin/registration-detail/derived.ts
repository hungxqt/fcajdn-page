import { computeEffectiveRegistrationStatus, formatPendingAge } from '../../../lib/format';
import { moderationBlockedReasonLabel } from '../../../lib/moderationHints';
import { countChars } from '../../../lib/validation';
import type { AdminRegistrationView } from '../../../types/api';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function canApproveRegistration(registration: AdminRegistrationView, nowMs: number, busy: boolean) {
  return !busy &&
    registration.review.can_approve &&
    registration.status === 'pending' &&
    registration.event.status === 'published' &&
    Date.parse(registration.event.starts_at) > nowMs;
}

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
  const isPostApproval = registration.status === 'registered';
  const isModeratableStatus = registration.status === 'pending' || registration.status === 'registered';
  const blockedApproveLabel = moderationBlockedReasonLabel(
    registration.review.approve_blocked_reason,
    'attendee',
    'approve',
  );
  const blockedRejectLabel = moderationBlockedReasonLabel(
    registration.review.reject_blocked_reason,
    'attendee',
    'reject',
  );
  const blockedRevokeLabel = moderationBlockedReasonLabel(
    registration.review.revoke_blocked_reason,
    'attendee',
    'revoke',
  );
  const hasPriorApproval = Boolean(
    registration.application?.approved_by ||
      registration.application?.approved_at ||
      registration.application?.approval_note ||
      registration.application?.reviewed_from_status === 'registered',
  );

  return {
    effectiveStatus,
    isPastOrInactiveEvent,
    isPostApproval,
    isModeratableStatus,
    livePendingAge: !isPastOrInactiveEvent && registration.status === 'pending'
      ? formatPendingAge(registration.pending_age_seconds)
      : null,
    blockedLabel: blockedApproveLabel,
    blockedApproveLabel,
    blockedRejectLabel,
    blockedRevokeLabel,
    approveCharCount: countChars(c.approveNote.trim()),
    rejectCharCount: countChars(c.rejectNote.trim()),
    hasPriorApproval,
    isGlobalAdmin: c.user?.role === 'admin',
    canReviewPendingPublished: registration.status === 'pending' && registration.event.status === 'published',
  };
}

export type RegistrationDetailDerived = ReturnType<typeof getRegistrationDetailDerived>;
