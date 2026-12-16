import {
  ApiError,
  approveAdminRegistration,
  rejectAdminRegistration,
  revokeAdminRegistration,
} from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { validateReviewNote } from '../../../lib/validation';
import type { LiftRestrictionResponse } from '../../../types/api';
import { canApproveRegistration } from './derived';
import { useRegistrationDetailData, type RegistrationDetailData } from './useRegistrationDetailData';

export function useRegistrationDetailActions(data: RegistrationDetailData) {
  const {
    registration, approveNote, rejectNote, revokeNote, load, setRegistration, setApproveNote, setRejectNote,
    setApproveNoteError, setRejectNoteError, setRevokeNoteError, setRevokeNote, closeModerationModal,
    setSubmitting, setActionError, setActionSuccess, setConfirmOverLimit, setOverLimitNotice,
    captureOverLimitSnapshot, clearOverLimitConfirmation, moderationSnapshot, moderationConflict,
    moderationConflictWarning, coordinator,
  } = data;

  const handleApprove = async (confirmOverLimit = false) => {
    if (!registration || !canApproveRegistration(registration, Date.now(), data.loading || data.submitting !== null)
      || confirmOverLimit !== data.confirmOverLimit) return;
    setActionError(null);
    setActionSuccess(null);
    setApproveNoteError(null);
    setOverLimitNotice(null);
    const validationError = validateReviewNote(approveNote, false);
    if (validationError) {
      setApproveNoteError(validationError);
      return;
    }

    setSubmitting('approve');
    await coordinator.runMutation(async () => {
      try {
        const updated = await approveAdminRegistration(registration.id, {
          ...(approveNote.trim() ? { review_note: approveNote.trim() } : {}),
          confirm_over_limit: confirmOverLimit,
        });
        setRegistration(updated);
        setApproveNote('');
        clearOverLimitConfirmation();
        setActionSuccess('Attendance application approved. The seat is confirmed and a notification email was queued.');
      } catch (error) {
        if (error instanceof ApiError && error.status === 409 && error.code === 'confirmation_required') {
          captureOverLimitSnapshot(registration);
          setConfirmOverLimit(true);
        } else {
          clearOverLimitConfirmation();
          const fields = extractFieldErrors(error);
          if (fields.review_note) setApproveNoteError(fields.review_note);
          setActionError(getFriendlyErrorMessage(error));
          if (error instanceof ApiError && error.status === 409) await load();
        }
      } finally {
        setSubmitting(null);
      }
    });
  };

  const handleReject = async (noteOverride?: string) => {
    if (!registration) return;
    if (moderationConflict || !registration.review.can_reject) {
      setRejectNoteError(
        moderationConflictWarning ?? 'This registration can no longer be rejected in its current state.',
      );
      return;
    }
    const rawNote = noteOverride ?? rejectNote;
    const expectedStatus = moderationSnapshot?.action === 'reject'
      ? moderationSnapshot.status
      : registration.status;
    const wasRegistered = expectedStatus === 'registered';
    setActionError(null);
    setActionSuccess(null);
    setRejectNoteError(null);
    const validationError = validateReviewNote(rawNote, true);
    if (validationError) {
      setRejectNoteError(validationError);
      return;
    }
    setSubmitting('reject');
    await coordinator.runMutation(async () => {
      try {
        const updated = await rejectAdminRegistration(registration.id, rawNote.trim(), expectedStatus);
        setRegistration(updated);
        setRejectNote('');
        closeModerationModal();
        clearOverLimitConfirmation();
        setActionSuccess(
          wasRegistered
            ? 'Approved registration rejected. One seat was freed, any active ticket & QR code were invalidated, and the user has been notified (re-applications remain allowed unless restricted).'
            : 'Attendance application rejected and the applicant has been notified. They can apply again while registration is open.',
        );
      } catch (error) {
        const fields = extractFieldErrors(error);
        if (fields.review_note) setRejectNoteError(fields.review_note);
        setActionError(getFriendlyErrorMessage(error));
        if (error instanceof ApiError && error.status === 409) {
          closeModerationModal();
          await load();
        }
      } finally {
        setSubmitting(null);
      }
    });
  };

  const handleRevoke = async (noteOverride?: string) => {
    if (!registration) return;
    if (moderationConflict || !registration.review.can_revoke) {
      setRevokeNoteError(
        moderationConflictWarning ?? 'This registration can no longer be revoked in its current state.',
      );
      return;
    }
    const rawNote = noteOverride ?? revokeNote;
    const expectedStatus = moderationSnapshot?.action === 'revoke'
      ? moderationSnapshot.status
      : registration.status;
    const wasRegistered = expectedStatus === 'registered';
    setActionError(null);
    setActionSuccess(null);
    setRevokeNoteError(null);
    const validationError = validateReviewNote(rawNote, true);
    if (validationError) {
      setRevokeNoteError(validationError);
      return;
    }
    setSubmitting('revoke');
    await coordinator.runMutation(async () => {
      try {
        const updated = await revokeAdminRegistration(registration.id, rawNote.trim(), expectedStatus);
        setRegistration(updated);
        setRevokeNote('');
        closeModerationModal();
        clearOverLimitConfirmation();
        setActionSuccess(
          wasRegistered
            ? 'Attendance revoked. One seat was freed, nobody was promoted automatically, any active ticket & QR code were invalidated, and self-service participation for this event is now blocked.'
            : 'Application revoked. Nobody was promoted automatically, the applicant was notified, and self-service participation for this event is now blocked.',
        );
      } catch (error) {
        const fields = extractFieldErrors(error);
        if (fields.review_note) setRevokeNoteError(fields.review_note);
        setActionError(getFriendlyErrorMessage(error));
        if (error instanceof ApiError && error.status === 409) {
          closeModerationModal();
          await load();
        }
      } finally {
        setSubmitting(null);
      }
    });
  };

  const handleRestrictionLifted = async (result: LiftRestrictionResponse) => {
    setActionError(null);
    await coordinator.runMutation(async () => {
      setRegistration((prev) => (prev ? { ...prev, active_restriction: result.restriction } : prev));
      setActionSuccess(
        result.transitioned
          ? 'Self-service restriction lifted. The user can now apply again while prior revoked history remains preserved.'
          : 'The self-service restriction was already lifted.',
      );
      await load();
    });
  };

  return { handleApprove, handleReject, handleRevoke, handleRestrictionLifted };
}

export function useRegistrationDetailPage(registrationId: string | undefined) {
  const data = useRegistrationDetailData(registrationId);
  const actions = useRegistrationDetailActions(data);
  return { ...data, ...actions };
}

export type RegistrationDetailController = ReturnType<typeof useRegistrationDetailPage>;
