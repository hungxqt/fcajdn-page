import type { FormEvent } from 'react';
import { apiFetch, requestSpeakerSubmissionChanges, revokeAdminSpeakerSubmission } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { countChars } from '../../../lib/validation';
import { toIsoUtcOrNull } from '../../../lib/format';
import {
  extractPresignedDownloadUrl,
  getAdminSubmissionFileDownloadUrl,
  updateAdminSubmissionSchedule,
} from '../../../lib/submissionFilesApi';
import type { AdminSpeakerSubmissionView } from '../../../types/api';
import { useSubmissionDetailData, type SubmissionDetailData } from './useSubmissionDetailData';

export function useSubmissionDetailActions(data: SubmissionDetailData) {
  const {
    submission, approveNote, changesNote, rejectNote, revokeNote, sessionStartsAt, sessionEndsAt,
    sessionRoom, displayOrderStr, eventTimezone, eventStartsAt, eventEndsAt, syncScheduleFields,
    setSubmission, setDownloadingSlide, setActionError, setDownloadUrl, setReviewing,
    setActionSuccess, setNowMs, setChangesNoteError, setChangesNote, setRejectNoteError,
    setRevoking, setRevokeNoteError, setRevokeOpen, setRevokeNote, setScheduleFieldErrors,
    setSavingSchedule, setSavingSlideApproval,
  } = data;
  const handleDownloadSlide = async () => {
    if (!submission?.file) return;
    setDownloadingSlide(true);
    setActionError(null);
    try {
      const res = await getAdminSubmissionFileDownloadUrl(submission.id, submission.file.id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) throw new Error('Không nhận được liên kết tải xuống.');
      setDownloadUrl(url);
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingSlide(false);
    }
  };

  const handleApprove = async () => {
    if (!submission) return;
    setReviewing('approve');
    setActionError(null);
    setActionSuccess(null);
    try {
      const note = approveNote.trim();
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/approve`,
        {
          method: 'POST',
          // Backend ValidJson requires a JSON object body even when review_note is omitted.
          body: note ? { review_note: note } : {},
        },
      );
      setSubmission(updated);
      setNowMs(Date.now());
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã phê duyệt đề xuất diễn giả. Bài nói đã được đưa lên chương trình công khai.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleRequestChanges = async () => {
    if (!submission) return;
    if (changesNote.includes('\0')) {
      setChangesNoteError('Nội dung yêu cầu chỉnh sửa chứa ký tự không hợp lệ.');
      return;
    }
    const note = changesNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setChangesNoteError('Vui lòng nhập nội dung yêu cầu chỉnh sửa (từ 1 đến 1000 ký tự).');
      return;
    }
    setChangesNoteError(null);
    setReviewing('request_changes');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await requestSpeakerSubmissionChanges(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setChangesNote('');
      setActionSuccess('Đã gửi yêu cầu chỉnh sửa tới ứng viên diễn giả.');
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setChangesNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleReject = async () => {
    if (!submission) return;
    if (rejectNote.includes('\0')) {
      setRejectNoteError('Lý do từ chối chứa ký tự không hợp lệ.');
      return;
    }
    const note = rejectNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRejectNoteError('Vui lòng nhập lý do từ chối (từ 1 đến 1000 ký tự).');
      return;
    }
    setRejectNoteError(null);
    setReviewing('reject');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submission.id)}/reject`,
        {
          method: 'POST',
          body: { review_note: note },
        },
      );
      setSubmission(updated);
      setNowMs(Date.now());
      setActionSuccess('Đã từ chối đề xuất diễn giả và lưu phản hồi cho ứng viên.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleRevokeSubmission = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    if (revokeNote.includes('\0')) {
      setRevokeNoteError('Lý do thu hồi chứa ký tự không hợp lệ.');
      return;
    }
    const note = revokeNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRevokeNoteError('Vui lòng nhập lý do thu hồi bài trình bày (từ 1 đến 1000 ký tự).');
      return;
    }
    setRevokeNoteError(null);
    setRevoking(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await revokeAdminSpeakerSubmission(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setRevokeOpen(false);
      setRevokeNote('');
      setActionSuccess(
        'Đã thu hồi bài trình bày. Chủ đề đã được gỡ khỏi chương trình sự kiện và vé diễn giả không còn hiệu lực.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRevokeNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setRevoking(false);
    }
  };

  const handleSaveSchedule = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    setActionError(null);
    setActionSuccess(null);

    const errs: Record<string, string> = {};
    const hasStart = sessionStartsAt.trim().length > 0;
    const hasEnd = sessionEndsAt.trim().length > 0;

    let startIso: string | null = null;
    let endIso: string | null = null;

    if (hasStart !== hasEnd) {
      const msg = 'Cần nhập đầy đủ cả giờ bắt đầu và giờ kết thúc phiên (hoặc để trống cả hai).';
      if (!hasStart) errs.session_starts_at = msg;
      if (!hasEnd) errs.session_ends_at = msg;
    } else if (hasStart && hasEnd) {
      startIso = toIsoUtcOrNull(sessionStartsAt, eventTimezone, submission.session_starts_at);
      endIso = toIsoUtcOrNull(sessionEndsAt, eventTimezone, submission.session_ends_at);
      if (!startIso) {
        errs.session_starts_at = 'Giờ bắt đầu phiên không hợp lệ trong múi giờ sự kiện.';
      }
      if (!endIso) {
        errs.session_ends_at = 'Giờ kết thúc phiên không hợp lệ trong múi giờ sự kiện.';
      }
      if (startIso && endIso) {
        if (new Date(endIso) <= new Date(startIso)) {
          errs.session_ends_at = 'Giờ kết thúc phiên phải sau giờ bắt đầu phiên.';
        } else {
          if (eventStartsAt && new Date(startIso) < new Date(eventStartsAt)) {
            errs.session_starts_at = 'Giờ bắt đầu phiên không được trước lúc sự kiện bắt đầu.';
          }
          if (eventEndsAt && new Date(endIso) > new Date(eventEndsAt)) {
            errs.session_ends_at = 'Giờ kết thúc phiên không được sau lúc sự kiện kết thúc.';
          }
        }
      }
    }

    const cleanRoom = sessionRoom.trim();
    if (cleanRoom.length > 120) {
      errs.session_room = 'Tên phòng/sân khấu tối đa 120 ký tự.';
    }

    const parsedOrder = Number(displayOrderStr.trim() === '' ? '0' : displayOrderStr.trim());
    if (!Number.isInteger(parsedOrder) || parsedOrder < 0 || parsedOrder > 10000) {
      errs.display_order = 'Thứ tự hiển thị phải là số nguyên từ 0 đến 10000.';
    }

    setScheduleFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingSchedule(true);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: startIso,
        session_ends_at: endIso,
        session_room: cleanRoom || null,
        display_order: parsedOrder,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã lưu lịch trình phiên trình bày.');
    } catch (err) {
      setScheduleFieldErrors(extractFieldErrors(err));
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleClearScheduleSlot = async () => {
    if (!submission) return;
    setSavingSchedule(true);
    setActionError(null);
    setActionSuccess(null);
    setScheduleFieldErrors({});
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        session_starts_at: null,
        session_ends_at: null,
      });
      setSubmission(updated);
      syncScheduleFields(updated, eventTimezone);
      setActionSuccess('Đã xóa khung giờ phiên trình bày.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSchedule(false);
    }
  };

  const handleToggleAdminSlideApproval = async (approve: boolean) => {
    if (!submission) return;
    setSavingSlideApproval(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        admin_share_slides_approved: approve,
      });
      setSubmission(updated);
      setActionSuccess(
        approve
          ? 'Đã phê duyệt chia sẻ tệp slide cho người tham dự đã xác nhận.'
          : 'Đã thu hồi phê duyệt chia sẻ tệp slide.',
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSlideApproval(false);
    }
  };

  return {
    handleDownloadSlide, handleApprove, handleRequestChanges, handleReject,
    handleRevokeSubmission, handleSaveSchedule, handleClearScheduleSlot,
    handleToggleAdminSlideApproval
  };
}

export function useSubmissionDetailPage() {
  const data = useSubmissionDetailData();
  const actions = useSubmissionDetailActions(data);
  return { ...data, ...actions };
}
export type SubmissionDetailController = ReturnType<typeof useSubmissionDetailPage>;
