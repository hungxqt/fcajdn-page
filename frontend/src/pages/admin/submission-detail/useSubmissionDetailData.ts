import { useCallback, useEffect, useRef, useState } from 'react';
import { useParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { DEFAULT_DISPLAY_TIME_ZONE, toDatetimeLocalValue } from '../../../lib/format';
import type { AdminSpeakerSubmissionView, EventView } from '../../../types/api';

export function useSubmissionDetailData() {
  const { submissionId } = useParams<{ submissionId: string; }>();
  const user = useSafeAuthUser();

  const [submission, setSubmission] = useState<AdminSpeakerSubmissionView | null>(null);
  const [eventInfo, setEventInfo] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const [approveNote, setApproveNote] = useState('');
  const [changesNote, setChangesNote] = useState('');
  const [changesNoteError, setChangesNoteError] = useState<string | null>(null);
  const [rejectNote, setRejectNote] = useState('');
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [moderationModal, setModerationModal] = useState<'reject' | 'revoke' | null>(null);
  const [reviewing, setReviewing] = useState<'approve' | 'reject' | 'request_changes' | null>(
    null,
  );
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const [revokeOpen, setRevokeOpen] = useState(false);
  const [revokeNote, setRevokeNote] = useState('');
  const [revokeNoteError, setRevokeNoteError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState(false);

  const [downloadingSlide, setDownloadingSlide] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);

  // Schedule & Slide-sharing state (API-73)
  const [sessionStartsAt, setSessionStartsAt] = useState('');
  const [sessionEndsAt, setSessionEndsAt] = useState('');
  const [sessionRoom, setSessionRoom] = useState('');
  const [displayOrderStr, setDisplayOrderStr] = useState('0');
  const scheduleEditedRef = useRef(false);
  const [scheduleFieldErrors, setScheduleFieldErrors] = useState<Record<string, string>>({});
  const [savingSchedule, setSavingSchedule] = useState(false);
  const [savingSlideApproval, setSavingSlideApproval] = useState(false);

  // Talk recording & repository resources (Finding 27)
  const [recordingUrl, setRecordingUrl] = useState('');
  const [repoUrl, setRepoUrl] = useState('');
  const [resourcesLocked, setResourcesLocked] = useState(false);
  const [resourceFieldErrors, setResourceFieldErrors] = useState<Record<string, string>>({});
  const [savingResources, setSavingResources] = useState(false);

  const syncScheduleFields = useCallback(
    (sub: AdminSpeakerSubmissionView, tz: string) => {
      setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, tz));
      setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, tz));
      setSessionRoom(sub.session_room ?? '');
      setDisplayOrderStr(String(sub.display_order ?? 0));
      scheduleEditedRef.current = false;
      setScheduleFieldErrors({});
    },
    [],
  );

  const syncResourceFields = useCallback((sub: AdminSpeakerSubmissionView) => {
    setRecordingUrl(sub.recording_url ?? '');
    setRepoUrl(sub.repo_url ?? '');
    setResourcesLocked(Boolean(sub.resources_locked_by_admin));
    setResourceFieldErrors({});
  }, []);

  const loadDetail = useCallback(async () => {
    if (!submissionId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const sub = await apiFetch<AdminSpeakerSubmissionView>(
        `/api/v1/admin/speaker-submissions/${encodeURIComponent(submissionId)}`,
      );
      setSubmission(sub);
      setNowMs(Date.now());
      const initialTz = sub.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
      syncScheduleFields(sub, initialTz);
      syncResourceFields(sub);

      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(sub.event.id)}`)
        .then((ev) => {
          setEventInfo(ev);
          const resolvedTz = ev.timezone || initialTz;
          if (!scheduleEditedRef.current && resolvedTz !== initialTz) {
            setSessionStartsAt(toDatetimeLocalValue(sub.session_starts_at, resolvedTz));
            setSessionEndsAt(toDatetimeLocalValue(sub.session_ends_at, resolvedTz));
          }
        })
        .catch(() => undefined);
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [submissionId, syncResourceFields, syncScheduleFields]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadDetail();
    });
    return () => {
      active = false;
    };
  }, [loadDetail]);

  const eventTimezone =
    eventInfo?.timezone || submission?.event.timezone || DEFAULT_DISPLAY_TIME_ZONE;
  const eventStartsAt = eventInfo?.starts_at || submission?.event.starts_at || null;
  const eventEndsAt = eventInfo?.ends_at || submission?.event.ends_at || null;

  return {
    submissionId, user, submission, setSubmission, eventInfo, loading, loadError, nowMs, setNowMs,
    approveNote, setApproveNote, changesNote, setChangesNote, changesNoteError, setChangesNoteError,
    rejectNote, setRejectNote, rejectNoteError, setRejectNoteError, moderationModal, setModerationModal,
    reviewing, setReviewing,
    actionError, setActionError, actionSuccess, setActionSuccess, revokeOpen, setRevokeOpen,
    revokeNote, setRevokeNote, revokeNoteError, setRevokeNoteError, revoking, setRevoking,
    downloadingSlide, setDownloadingSlide, downloadUrl, setDownloadUrl, sessionStartsAt,
    setSessionStartsAt, sessionEndsAt, setSessionEndsAt, sessionRoom, setSessionRoom,
    displayOrderStr, setDisplayOrderStr, scheduleFieldErrors, setScheduleFieldErrors,
    savingSchedule, setSavingSchedule, savingSlideApproval, setSavingSlideApproval,
    recordingUrl, setRecordingUrl, repoUrl, setRepoUrl, resourcesLocked, setResourcesLocked,
    resourceFieldErrors, setResourceFieldErrors, savingResources, setSavingResources,
    syncScheduleFields, syncResourceFields, loadDetail, eventTimezone, eventStartsAt, eventEndsAt,
    markScheduleEdited: () => { scheduleEditedRef.current = true; },
  };
}
export type SubmissionDetailData = ReturnType<typeof useSubmissionDetailData>;
