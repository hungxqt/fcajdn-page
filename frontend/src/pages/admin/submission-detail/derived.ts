import { computeEffectiveSubmissionStatus } from '../../../lib/format';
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
  const isSelfSubmission = user?.id === submission.applicant.id;
  const isEventPublished = submission.event.status === 'published';
  const isEventPublishedOrCompleted =
    submission.event.status === 'published' || submission.event.status === 'completed';
  const isPendingOrRevision =
    submission.status === 'pending' || submission.status === 'revision_requested';
  const eventStartMs = Date.parse(submission.event.starts_at);
  const isEventUpcoming = Number.isNaN(eventStartMs) || eventStartMs > nowMs;
  const canReview = isPendingOrRevision && isEventPublished && !isSelfSubmission;
  const canRequestChanges =
    submission.status === 'pending' && isEventPublished && !isSelfSubmission;
  const canShowRevoke =
    submission.status === 'approved' && isEventPublished && isEventUpcoming;

  const hasActiveFile = Boolean(submission.file && submission.file.status === 'active');
  const speakerOptIn = Boolean(submission.speaker_share_slides);
  const adminSlideApproved = Boolean(submission.admin_share_slides_approved);
  const canApproveSlides =
    isEventPublished && hasActiveFile && !isSelfSubmission && !savingSlideApproval;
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
    effective, isSelfSubmission, isEventPublished, isEventPublishedOrCompleted, isPendingOrRevision, isEventUpcoming,
    canReview, canRequestChanges, canShowRevoke, hasActiveFile, speakerOptIn, adminSlideApproved,
    canApproveSlides, canClearSlot
  };
}
export type SubmissionDetailDerived = ReturnType<typeof getSubmissionDetailDerived>;
