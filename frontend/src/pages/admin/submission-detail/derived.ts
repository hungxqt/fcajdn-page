import { computeEffectiveSubmissionStatus } from '../../../lib/format';
import { moderationBlockedReasonLabel } from '../../../lib/moderationHints';
import type { AdminSpeakerSubmissionView } from '../../../types/api';
import type { SubmissionDetailController } from './useSubmissionDetailPage';

export function getSubmissionDetailDerived(
  c: SubmissionDetailController,
  submission: AdminSpeakerSubmissionView,
) {
  const {
    user,
    nowMs,
    savingSlideApproval,
    savingSchedule,
    sessionStartsAt,
    sessionEndsAt,
  } = c;
  const effective = computeEffectiveSubmissionStatus(
    submission.status,
    submission.event.status,
    submission.effective_status,
  );
  const isSelfSubmission =
    user?.id === submission.applicant.id ||
    submission.review.approve_blocked_reason === 'own_submission' ||
    submission.review.reject_blocked_reason === 'own_submission' ||
    submission.review.revoke_blocked_reason === 'own_submission';
  const isEventPublished = submission.event.status === 'published';
  const isEventPublishedOrCompleted =
    submission.event.status === 'published' || submission.event.status === 'completed';
  const isPendingOrRevision =
    submission.status === 'pending' || submission.status === 'revision_requested';
  const isPostApproval = submission.status === 'approved';
  const isModeratableStatus = isPendingOrRevision || isPostApproval;
  const eventStartMs = Date.parse(submission.event.starts_at);
  const isEventUpcoming = Number.isNaN(eventStartMs) || eventStartMs > nowMs;

  const canApprove = submission.review.can_approve;
  const canRequestChanges = submission.review.can_request_changes;
  const canReject = submission.review.can_reject;
  const canRevoke = submission.review.can_revoke;
  const canReview = (canApprove || canReject) && isPendingOrRevision && isEventPublished && !isSelfSubmission;
  const canShowRevoke = canRevoke || (isModeratableStatus && isEventPublished);

  const blockedApproveLabel = moderationBlockedReasonLabel(
    submission.review.approve_blocked_reason,
    'speaker',
    'approve',
  );
  const blockedRequestChangesLabel = moderationBlockedReasonLabel(
    submission.review.request_changes_blocked_reason,
    'speaker',
    'request_changes',
  );
  const blockedRejectLabel = moderationBlockedReasonLabel(
    submission.review.reject_blocked_reason,
    'speaker',
    'reject',
  );
  const blockedRevokeLabel = moderationBlockedReasonLabel(
    submission.review.revoke_blocked_reason,
    'speaker',
    'revoke',
  );

  const hasPriorApproval = Boolean(
    submission.approved_by ||
      submission.approved_at ||
      submission.approval_note ||
      submission.reviewed_from_status === 'approved',
  );

  const hasActiveFile = Boolean(submission.file && submission.file.status === 'active');
  const speakerOptIn = Boolean(submission.speaker_share_slides);
  const adminSlideApproved = Boolean(submission.admin_share_slides_approved);
  const speakerAllowPublicSlides = Boolean(submission.speaker_allow_public_slides);
  const adminPublicSlidesApproved = Boolean(submission.admin_public_slides_approved);
  const canApproveSlides =
    isEventPublished && hasActiveFile && !isSelfSubmission && !savingSlideApproval;
  const canTogglePublicSlides =
    isEventPublishedOrCompleted &&
    !isSelfSubmission &&
    !savingSlideApproval &&
    (adminPublicSlidesApproved || (hasActiveFile && adminSlideApproved));
  const canClearSlot =
    isEventPublished &&
    !savingSchedule &&
    Boolean(
      submission.session_starts_at ||
      submission.session_ends_at ||
      sessionStartsAt.trim() ||
      sessionEndsAt.trim(),
    );

  return {
    effective, isSelfSubmission, isEventPublished, isEventPublishedOrCompleted,
    isPendingOrRevision, isPostApproval, isModeratableStatus, isEventUpcoming,
    canReview, canApprove, canRequestChanges, canReject, canRevoke, canShowRevoke,
    blockedApproveLabel, blockedRequestChangesLabel, blockedRejectLabel, blockedRevokeLabel,
    hasPriorApproval, isGlobalAdmin: user?.role === 'admin',
    hasActiveFile, speakerOptIn, adminSlideApproved, speakerAllowPublicSlides,
    adminPublicSlidesApproved, canApproveSlides, canTogglePublicSlides, canClearSlot,
  };
}
export type SubmissionDetailDerived = ReturnType<typeof getSubmissionDetailDerived>;
