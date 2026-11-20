import type { FormEvent } from 'react';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../../lib/errors';
import { countChars, validateReviewNote } from '../../../lib/validation';
import type { AdminRegistrationView, ExtraSlotAllocationView, GrantExtraSlotsResult } from '../../../types/api';
import { useRegistrationDetailData, type RegistrationDetailData } from './useRegistrationDetailData';

export function useRegistrationDetailActions(data: RegistrationDetailData) {
  const {
    registration, approveNote, rejectNote, overrideReason, grantReason, revokeReason, load,
    setRegistration, setApproveNote, setRejectNote, setApproveNoteError, setRejectNoteError,
    setSubmitting, setActionError, setActionSuccess, setPriorityModalOpen, setOverrideReason,
    setOverrideReasonError, setOverrideModalError, setOverrideRankHint, setGrantModalOpen,
    setGrantReason, setGrantError, setGrantSubmitting, setRevokeModalOpen, setRevokeReason,
    setRevokeError, setRevokeSubmitting,
  } = data;
  const openPriorityModal = (rank?: number | null, ahead?: number | null) => {
    setOverrideRankHint({
      rank: rank ?? registration?.priority_rank ?? null,
      ahead: ahead ?? registration?.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReasonError(null);
    setOverrideModalError(null);
    setPriorityModalOpen(true);
  };

  const handleApprove = async () => {
    if (!registration) return;
    setActionError(null);
    setActionSuccess(null);
    setApproveNoteError(null);

    const errMsg = validateReviewNote(approveNote, false);
    if (errMsg) {
      setApproveNoteError(errMsg);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: trimmedNote ? { review_note: trimmedNote } : {},
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setActionSuccess(
        'Đã phê duyệt đơn đăng ký tham dự. Người nộp đã được ghi nhận giữ chỗ và thông báo email đã được gửi.',
      );
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? registration.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? registration.ahead_count ?? null;
        openPriorityModal(rank, ahead);
        void load();
        return;
      }
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
    setOverrideReasonError(null);
    setOverrideModalError(null);

    const cleanOverride = overrideReason.trim();
    const overrideLen = countChars(cleanOverride);
    if (overrideLen < 1 || overrideLen > 500) {
      setOverrideReasonError('Vui lòng nhập lý do duyệt vượt thứ tự ưu tiên (1 đến 500 ký tự).');
      return;
    }

    const noteErr = validateReviewNote(approveNote, false);
    if (noteErr) {
      setApproveNoteError(noteErr);
      setOverrideModalError(noteErr);
      return;
    }

    const trimmedNote = approveNote.trim();
    setSubmitting('approve');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanOverride,
            ...(trimmedNote ? { review_note: trimmedNote } : {}),
          },
        },
      );
      setRegistration(updated);
      setApproveNote('');
      setPriorityModalOpen(false);
      setActionSuccess(
        'Đã phê duyệt vượt thứ tự ưu tiên và lưu vào nhật ký kiểm toán. Vé tham dự đã được phát hành.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.override_reason) {
        setOverrideReasonError(fields.override_reason);
      }
      if (fields.review_note) {
        setApproveNoteError(fields.review_note);
      }
      setOverrideModalError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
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

    const errMsg = validateReviewNote(rejectNote, true);
    if (errMsg) {
      setRejectNoteError(errMsg);
      return;
    }

    setSubmitting('reject');
    try {
      const updated = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(registration.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: rejectNote.trim() },
        },
      );
      setRegistration(updated);
      setRejectNote('');
      setActionSuccess('Đã từ chối đơn đăng ký tham dự.');
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRejectNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        await load();
      }
    } finally {
      setSubmitting(null);
    }
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!registration) return;
    const cleanReason = grantReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setGrantError('Vui lòng nhập lý do cấp suất bổ sung (1 đến 500 ký tự).');
      return;
    }

    setGrantSubmitting(true);
    setGrantError(null);
    try {
      await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(registration.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [registration.id],
            grant_reason: cleanReason,
          },
        },
      );
      setGrantModalOpen(false);
      setGrantReason('');
      setActionSuccess(
        'Đã cấp suất bổ sung đích danh cho đơn đang chờ duyệt. Hãy nhấn Phê duyệt đơn bên dưới để xác nhận chỗ và cấp vé.',
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const handleRevokeExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const allocId = registration?.extra_slot?.allocation_id;
    if (!registration || !allocId) return;
    const cleanReason = revokeReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setRevokeError('Vui lòng nhập lý do thu hồi suất bổ sung (1 đến 500 ký tự).');
      return;
    }

    setRevokeSubmitting(true);
    setRevokeError(null);
    try {
      await apiFetch<ExtraSlotAllocationView>(
        `/api/v1/admin/extra-slots/${encodeURIComponent(allocId)}/revoke`,
        {
          method: 'POST',
          body: { reason: cleanReason },
        },
      );
      setRevokeModalOpen(false);
      setRevokeReason('');
      setActionSuccess(
        'Đã thu hồi suất bổ sung đích danh. Đơn vẫn giữ trạng thái chờ duyệt và quay lại thứ tự ưu tiên trên sức chứa chung.',
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setRevokeError(fields.reason ?? getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setRevokeSubmitting(false);
    }
  };

  return {
    openPriorityModal, handleApprove, handlePriorityOverrideSubmit, handleReject,
    handleGrantExtraSubmit, handleRevokeExtraSubmit
  };
}

export function useRegistrationDetailPage() {
  const data = useRegistrationDetailData();
  const actions = useRegistrationDetailActions(data);
  return { ...data, ...actions };
}
export type RegistrationDetailController = ReturnType<typeof useRegistrationDetailPage>;
