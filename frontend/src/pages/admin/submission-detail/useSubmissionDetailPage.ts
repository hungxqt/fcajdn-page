import type { FormEvent } from 'react';
import {
  ApiError,
  apiFetch,
  rejectAdminSpeakerSubmission,
  requestSpeakerSubmissionChanges,
  revokeAdminSpeakerSubmission,
} from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import {
  countChars,
  RESOURCE_URL_MAX_LENGTH,
  validateOptionalHttpsUrl,
} from '../../../lib/validation';
import { toIsoUtcOrNull } from '../../../lib/format';
import {
  extractPresignedDownloadUrl,
  getAdminSubmissionFileDownloadUrl,
  updateAdminSubmissionSchedule,
} from '../../../lib/submissionFilesApi';
import type { AdminSpeakerSubmissionView, LiftRestrictionResponse } from '../../../types/api';
import { useSubmissionDetailData, type SubmissionDetailData } from './useSubmissionDetailData';

export function useSubmissionDetailActions(data: SubmissionDetailData) {
  const {
    submission, approveNote, changesNote, rejectNote, revokeNote, sessionStartsAt, sessionEndsAt,
    sessionRoom, displayOrderStr, eventTimezone, eventStartsAt, eventEndsAt, syncScheduleFields,
    setSubmission, setDownloadingSlide, setActionError, setDownloadUrl, setReviewing,
    setActionSuccess, setNowMs, setChangesNoteError, setChangesNote, setRejectNote, setRejectNoteError,
    setModerationModal, setRevoking, setRevokeNoteError, setRevokeOpen, setRevokeNote, setScheduleFieldErrors,
    setSavingSchedule, setSavingSlideApproval, recordingUrl, repoUrl, resourcesLocked,
    setResourceFieldErrors, setSavingResources, syncResourceFields, loadDetail,
  } = data;
  const handleDownloadSlide = async () => {
    if (!submission?.file) return;
    setDownloadingSlide(true);
    setActionError(null);
    try {
      const res = await getAdminSubmissionFileDownloadUrl(submission.id, submission.file.id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) throw new Error('Could not get the download link.');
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
      setActionSuccess('Speaker proposal approved. The talk is now on the public agenda.');
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReviewing(null);
    }
  };

  const handleRequestChanges = async () => {
    if (!submission) return;
    if (changesNote.includes('\0')) {
      setChangesNoteError('The change request contains invalid characters.');
      return;
    }
    const note = changesNote.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setChangesNoteError('Enter the requested changes (1 to 1000 characters).');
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
      setActionSuccess('Change request sent to the speaker applicant.');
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

  const handleReject = async (noteOverride?: string) => {
    if (!submission) return;
    const raw = noteOverride ?? rejectNote;
    if (raw.includes('\0')) {
      setRejectNoteError('The rejection reason contains invalid characters.');
      return;
    }
    const note = raw.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRejectNoteError('Enter a rejection reason (1 to 1000 characters).');
      return;
    }
    const wasApproved = submission.status === 'approved';
    setRejectNoteError(null);
    setReviewing('reject');
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await rejectAdminSpeakerSubmission(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setRejectNote('');
      setModerationModal(null);
      setActionSuccess(
        wasApproved
          ? 'Approved speaker proposal rejected. The talk was removed from the agenda, the speaker ticket & QR code were invalidated, and the user was notified (re-submission remains allowed unless restricted).'
          : 'Speaker proposal rejected and feedback sent to the applicant. They can submit a new proposal while the window stays open.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRejectNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        setModerationModal(null);
        await loadDetail();
      }
    } finally {
      setReviewing(null);
    }
  };

  const handleRevokeSubmission = async (eOrNote: FormEvent | string) => {
    if (typeof eOrNote !== 'string') {
      eOrNote.preventDefault();
    }
    if (!submission) return;
    const raw = typeof eOrNote === 'string' ? eOrNote : revokeNote;
    if (raw.includes('\0')) {
      setRevokeNoteError('The revocation reason contains invalid characters.');
      return;
    }
    const note = raw.trim();
    const len = countChars(note);
    if (len < 1 || len > 1000) {
      setRevokeNoteError('Enter a reason for revoking participation (1 to 1000 characters).');
      return;
    }
    const wasApproved = submission.status === 'approved';
    setRevokeNoteError(null);
    setRevoking(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await revokeAdminSpeakerSubmission(submission.id, note);
      setSubmission(updated);
      setNowMs(Date.now());
      setModerationModal(null);
      setRevokeOpen(false);
      setRevokeNote('');
      setActionSuccess(
        wasApproved
          ? 'Talk revoked. The topic was removed from the event agenda, the speaker ticket & QR code were invalidated, and self-service registration/speaker submissions for this event are now blocked.'
          : 'Speaker proposal revoked. The user was notified and self-service registration/speaker submissions for this event are now blocked.',
      );
    } catch (err) {
      const fields = extractFieldErrors(err);
      if (fields.review_note) {
        setRevokeNoteError(fields.review_note);
      }
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 409) {
        setModerationModal(null);
        setRevokeOpen(false);
        await loadDetail();
      }
    } finally {
      setRevoking(false);
    }
  };

  const handleRestrictionLifted = async (result: LiftRestrictionResponse) => {
    setActionError(null);
    setSubmission((prev) => (prev ? { ...prev, active_restriction: result.restriction } : prev));
    setActionSuccess(
      result.transitioned
        ? 'Self-service restriction lifted. The user can now apply or submit proposals again while prior revoked history remains preserved.'
        : 'The self-service restriction was already lifted.',
    );
    await loadDetail();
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
      const msg = 'Enter both the session start and end times (or leave both blank).';
      if (!hasStart) errs.session_starts_at = msg;
      if (!hasEnd) errs.session_ends_at = msg;
    } else if (hasStart && hasEnd) {
      startIso = toIsoUtcOrNull(sessionStartsAt, eventTimezone, submission.session_starts_at);
      endIso = toIsoUtcOrNull(sessionEndsAt, eventTimezone, submission.session_ends_at);
      if (!startIso) {
        errs.session_starts_at = 'Session start time is invalid in the event time zone.';
      }
      if (!endIso) {
        errs.session_ends_at = 'Session end time is invalid in the event time zone.';
      }
      if (startIso && endIso) {
        if (new Date(endIso) <= new Date(startIso)) {
          errs.session_ends_at = 'Session end time must be after the session start time.';
        } else {
          if (eventStartsAt && new Date(startIso) < new Date(eventStartsAt)) {
            errs.session_starts_at = 'Session start time cannot be before the event starts.';
          }
          if (eventEndsAt && new Date(endIso) > new Date(eventEndsAt)) {
            errs.session_ends_at = 'Session end time cannot be after the event ends.';
          }
        }
      }
    }

    const cleanRoom = sessionRoom.trim();
    if (cleanRoom.length > 120) {
      errs.session_room = 'Room/stage name must be no more than 120 characters.';
    }

    const parsedOrder = Number(displayOrderStr.trim() === '' ? '0' : displayOrderStr.trim());
    if (!Number.isInteger(parsedOrder) || parsedOrder < 0 || parsedOrder > 10000) {
      errs.display_order = 'Display order must be a whole number from 0 to 10000.';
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
      setActionSuccess('Session schedule saved.');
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
      setActionSuccess('Session time slot cleared.');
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
          ? 'Slide file sharing approved for confirmed attendees.'
          : 'Slide file sharing approval revoked.',
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSlideApproval(false);
    }
  };

  const handleToggleAdminPublicSlideApproval = async (approve: boolean) => {
    if (!submission) return;
    setSavingSlideApproval(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        admin_public_slides_approved: approve,
      });
      setSubmission(updated);
      setActionSuccess(
        approve
          ? 'Public Resource Library slide sharing approved (published after event completion).'
          : 'Public Resource Library slide sharing approval revoked.',
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingSlideApproval(false);
    }
  };

  const handleSaveResources = async (e: FormEvent) => {
    e.preventDefault();
    if (!submission) return;
    setActionError(null);
    setActionSuccess(null);

    const errs: Record<string, string> = {};
    const recErr = validateOptionalHttpsUrl(recordingUrl, 'Recording URL', RESOURCE_URL_MAX_LENGTH);
    if (recErr) errs.recording_url = recErr;
    const repoErr = validateOptionalHttpsUrl(repoUrl, 'Repository URL', RESOURCE_URL_MAX_LENGTH);
    if (repoErr) errs.repo_url = repoErr;

    setResourceFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSavingResources(true);
    try {
      const updated = await updateAdminSubmissionSchedule(submission.id, {
        recording_url: recordingUrl.trim() || null,
        repo_url: repoUrl.trim() || null,
        resources_locked_by_admin: resourcesLocked,
      });
      setSubmission(updated);
      syncResourceFields(updated);
      setActionSuccess('Talk recording and repository links updated.');
    } catch (err) {
      setResourceFieldErrors(extractFieldErrors(err));
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSavingResources(false);
    }
  };

  return {
    handleDownloadSlide, handleApprove, handleRequestChanges, handleReject,
    handleRevokeSubmission, handleRestrictionLifted, handleSaveSchedule, handleClearScheduleSlot,
    handleToggleAdminSlideApproval, handleToggleAdminPublicSlideApproval, handleSaveResources,
  };
}

export function useSubmissionDetailPage() {
  const data = useSubmissionDetailData();
  const actions = useSubmissionDetailActions(data);
  return { ...data, ...actions };
}
export type SubmissionDetailController = ReturnType<typeof useSubmissionDetailPage>;
