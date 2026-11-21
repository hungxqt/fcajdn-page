import {
  computeEffectiveRegistrationStatus,
  formatPendingAge,
  promotionModeLabel,
  capacitySourceLabel,
  approveBlockedReasonLabel,
} from '../../../lib/format';
import { countChars } from '../../../lib/validation';
import type { AdminRegistrationView } from '../../../types/api';
import type { RegistrationDetailController } from './useRegistrationDetailPage';

export function getRegistrationDetailDerived(
  c: RegistrationDetailController,
  registration: AdminRegistrationView,
) {
  const { nowMs, user, approveNote, rejectNote } = c;
  const effectiveStatus = computeEffectiveRegistrationStatus(
    registration.status,
    registration.event.status,
    registration.event.starts_at,
    registration.effective_status,
    nowMs,
  );
  const eventStartsMs = new Date(registration.event.starts_at).getTime();
  const isPastOrInactiveEvent =
    effectiveStatus === 'application_expired' ||
    effectiveStatus === 'waitlist_expired' ||
    effectiveStatus === 'event_completed' ||
    effectiveStatus === 'event_cancelled' ||
    registration.event.status !== 'published' ||
    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

  // Never mark past/started/completed/cancelled applications as stalled
  const isStalledLive = Boolean(
    registration.is_stalled && registration.status === 'pending' && !isPastOrInactiveEvent,
  );
  const livePendingAge =
    !isPastOrInactiveEvent && registration.status === 'pending'
      ? formatPendingAge(registration.pending_age_seconds)
      : null;

  const resolvedCategory =
    registration.queue_category ??
    (registration.extra_slot || registration.capacity_source === 'targeted_extra'
      ? 'targeted_extra'
      : registration.application?.waitlisted_at
        ? 'promoted_waitlist'
        : 'direct_pending');
  const promoModeText = promotionModeLabel(registration.application?.promotion_mode);
  const confirmedSourceText = capacitySourceLabel(registration.capacity_source);

  const blockedLabel = approveBlockedReasonLabel(registration.review.approve_blocked_reason);
  const approveCharCount = countChars(approveNote.trim());
  const rejectCharCount = countChars(rejectNote.trim());
  const canReviewPendingPublished =
    registration.status === 'pending' && registration.event.status === 'published';

  const canApproveWithPriorityOverride = Boolean(
    canReviewPendingPublished &&
    !isPastOrInactiveEvent &&
    !registration.review.can_approve &&
    registration.review.can_approve_with_priority_override,
  );

  const isOwnApplication =
    Boolean(user && user.id === registration.applicant.id) ||
    registration.review.approve_blocked_reason === 'own_application';

  const extraSlotEffectiveStatus =
    registration.extra_slot?.effective_status ?? registration.extra_slot?.status ?? null;
  const hasActiveAllocatedExtraSlot =
    extraSlotEffectiveStatus === 'allocated' && !isPastOrInactiveEvent;
  const canGrantExtraSlot = Boolean(
    registration.status === 'pending' &&
    !isPastOrInactiveEvent &&
    registration.applicant.status === 'active' &&
    !isOwnApplication &&
    !hasActiveAllocatedExtraSlot &&
    extraSlotEffectiveStatus !== 'consumed',
  );
  const canRevokeExtraSlot = Boolean(
    registration.status === 'pending' &&
    registration.extra_slot &&
    hasActiveAllocatedExtraSlot &&
    !isOwnApplication,
  );

  return {
    effectiveStatus, isPastOrInactiveEvent, isStalledLive, livePendingAge, resolvedCategory,
    promoModeText, confirmedSourceText, blockedLabel, approveCharCount, rejectCharCount,
    canReviewPendingPublished, canApproveWithPriorityOverride, isOwnApplication,
    extraSlotEffectiveStatus, hasActiveAllocatedExtraSlot, canGrantExtraSlot, canRevokeExtraSlot
  };
}
export type RegistrationDetailDerived = ReturnType<typeof getRegistrationDetailDerived>;
