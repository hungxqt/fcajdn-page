import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { validateReviewNote } from '../../../lib/validation';
import type { AdminRegistrationView } from '../../../types/api';
import { useRegistrationDetailData, type RegistrationDetailData } from './useRegistrationDetailData';

export function useRegistrationDetailActions(data: RegistrationDetailData) {
  const {
    registration, approveNote, rejectNote, revokeNote, load, setRegistration, setApproveNote, setRejectNote,
    setApproveNoteError, setRejectNoteError, setRevokeNoteError, setRevokeNote, setSubmitting, setActionError, setActionSuccess,
    setConfirmOverLimit,
  } = data;

  const handleApprove = async (confirmOverLimit = false) => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setApproveNoteError(null);
    const validationError = validateReviewNote(approveNote, false);
    if (validationError) {
      setApproveNoteError(validationError);
      return;
    }

    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: { ...(approveNote.trim() ? { review_note: approveNote.trim() } : {}), confirm_over_limit: confirmOverLimit },
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setConfirmOverLimit(false);
      setActionSuccess('Attendance application approved. The seat is confirmed and a notification email was queued.');
    } catch (error) {
      if (error instanceof ApiError && error.status === 409 && error.code === 'confirmation_required') {
        setConfirmOverLimit(true);
        setActionError(getFriendlyErrorMessage(error));
      } else {
        const fields = extractFieldErrors(error);
        if (fields.review_note) setApproveNoteError(fields.review_note);
        setActionError(getFriendlyErrorMessage(error));
        if (error instanceof ApiError && error.status === 409) await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleReject = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setRejectNoteError(null);
    const validationError = validateReviewNote(rejectNote, true);
    if (validationError) {
      setRejectNoteError(validationError);
      return;
    }
    setSubmitting('reject');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/reject`,
        { method: 'POST', body: { review_note: rejectNote.trim() } },
      );
      setRegistration(updated);
      setRejectNote('');
      setActionSuccess('Attendance application rejected and the applicant has been notified.');
    } catch (error) {
      const fields = extractFieldErrors(error);
      if (fields.review_note) setRejectNoteError(fields.review_note);
      setActionError(getFriendlyErrorMessage(error));
      if (error instanceof ApiError && error.status === 409) await load();
    } finally {
      setSubmitting(null);
    }
  };

  const handleRevoke = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setRevokeNoteError(null);
    const validationError = validateReviewNote(revokeNote, true);
    if (validationError) {
      setRevokeNoteError(validationError);
      return;
    }
    setSubmitting('revoke');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/revoke`,
        { method: 'POST', body: { review_note: revokeNote.trim() } },
      );
      setRegistration(updated);
      setRevokeNote('');
      setActionSuccess('Attendance revoked. One seat was freed; nobody was promoted automatically, and self-service re-applications are now blocked.');
    } catch (error) {
      const fields = extractFieldErrors(error);
      if (fields.review_note) setRevokeNoteError(fields.review_note);
      setActionError(getFriendlyErrorMessage(error));
      if (error instanceof ApiError && error.status === 409) await load();
    } finally {
      setSubmitting(null);
    }
  };

  return { handleApprove, handleReject, handleRevoke };
}

export function useRegistrationDetailPage() {
  const data = useRegistrationDetailData();
  const actions = useRegistrationDetailActions(data);
  return { ...data, ...actions };
}

export type RegistrationDetailController = ReturnType<typeof useRegistrationDetailPage>;
