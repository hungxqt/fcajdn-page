import { useCallback, useEffect, useRef, useState } from 'react';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { useEventStreamSubscriptions } from '../../../hooks/useEventStream';
import { useRefreshCoordinator } from '../../../hooks/useRefreshCoordinator';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import type { AdminRegistrationView, EventStatus, RegistrationStatus } from '../../../types/api';

export interface OverLimitSnapshot {
  status: RegistrationStatus;
  eventStatus: EventStatus;
  startsAt: string;
  capacity: number;
  registeredCount: number;
  seatsRemaining: number;
  canApprove: boolean;
}

export interface ModerationSnapshot {
  registrationId: string;
  status: RegistrationStatus;
  action: 'reject' | 'revoke';
  canReject: boolean;
  canRevoke: boolean;
  hasCheckedIn: boolean;
}

function buildOverLimitSnapshot(reg: AdminRegistrationView): OverLimitSnapshot {
  return {
    status: reg.status,
    eventStatus: reg.event.status,
    startsAt: reg.event.starts_at,
    capacity: reg.event.capacity,
    registeredCount: reg.event.registered_count,
    seatsRemaining: reg.event.seats_remaining,
    canApprove: reg.review.can_approve,
  };
}

function sameOverLimitSnapshot(a: OverLimitSnapshot, b: AdminRegistrationView): boolean {
  return (
    a.status === b.status &&
    a.eventStatus === b.event.status &&
    a.startsAt === b.event.starts_at &&
    a.capacity === b.event.capacity &&
    a.registeredCount === b.event.registered_count &&
    a.seatsRemaining === b.event.seats_remaining &&
    a.canApprove === b.review.can_approve
  );
}

export function useRegistrationDetailData(registrationId: string | undefined) {
  const user = useSafeAuthUser();
  const [registration, setRegistration] = useState<AdminRegistrationView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approveNote, setApproveNote] = useState('');
  const [rejectNote, setRejectNote] = useState('');
  const [revokeNote, setRevokeNote] = useState('');
  const [moderationModal, setModerationModal] = useState<'reject' | 'revoke' | null>(null);
  const [moderationSnapshot, setModerationSnapshot] = useState<ModerationSnapshot | null>(null);
  const [revokeNoteError, setRevokeNoteError] = useState<string | null>(null);
  const [approveNoteError, setApproveNoteError] = useState<string | null>(null);
  const [rejectNoteError, setRejectNoteError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState<'approve' | 'reject' | 'revoke' | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [confirmOverLimit, setConfirmOverLimit] = useState(false);
  const [overLimitNotice, setOverLimitNotice] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const coordinator = useRefreshCoordinator();
  const regRef = useRef(registration);
  const overLimitSnapshotRef = useRef<OverLimitSnapshot | null>(null);
  useEffect(() => {
    regRef.current = registration;
  }, [registration]);

  const captureOverLimitSnapshot = useCallback((reg: AdminRegistrationView) => {
    overLimitSnapshotRef.current = buildOverLimitSnapshot(reg);
  }, []);

  const clearOverLimitConfirmation = useCallback(() => {
    overLimitSnapshotRef.current = null;
    setConfirmOverLimit(false);
    setOverLimitNotice(null);
  }, []);

  const openModerationModal = useCallback((action: 'reject' | 'revoke') => {
    const current = registration ?? regRef.current;
    if (!current) return;
    if (action === 'reject') {
      setRejectNote('');
      setRejectNoteError(null);
    } else {
      setRevokeNote('');
      setRevokeNoteError(null);
    }
    setModerationSnapshot({
      registrationId: current.id,
      status: current.status,
      action,
      canReject: current.review.can_reject,
      canRevoke: current.review.can_revoke,
      hasCheckedIn: current.has_checked_in,
    });
    setModerationModal(action);
  }, [registration]);

  const closeModerationModal = useCallback(() => {
    setModerationModal(null);
    setModerationSnapshot(null);
  }, []);

  const load = useCallback(async (silent = false) => {
    if (!registrationId) return;
    const targetId = registrationId;

    if (silent && regRef.current !== null) {
      coordinator.requestSilent(async (handle) => {
        try {
          const response = await apiFetch<AdminRegistrationView>(
            `/api/v1/admin/registrations/${encodeURIComponent(targetId)}`,
            { signal: handle.signal },
          );
          if (!handle.isCurrent()) return;
          setRegistration(response);
          setLoadError(null);
          setNowMs(Date.now());
          if (overLimitSnapshotRef.current && !sameOverLimitSnapshot(overLimitSnapshotRef.current, response)) {
            overLimitSnapshotRef.current = null;
            setConfirmOverLimit(false);
            setOverLimitNotice(
              'Event capacity, schedule, or registration status changed while waiting to confirm. Review the updated details before approving.',
            );
          }
        } catch {
          // Non-blocking background sync preserves UI state on transient failures.
        }
      });
      return;
    }

    const handle = coordinator.beginNormal();
    setLoading(true);
    overLimitSnapshotRef.current = null;
    setConfirmOverLimit(false);
    setOverLimitNotice(null);
    setLoadError(null);
    try {
      const response = await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(targetId)}`,
        { signal: handle.signal },
      );
      if (!handle.isCurrent()) return;
      setRegistration(response);
      setLoadError(null);
      setNowMs(Date.now());
    } catch (error) {
      if (!(error instanceof DOMException && error.name === 'AbortError') && handle.isCurrent()) {
        setLoadError(getFriendlyErrorMessage(error));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setLoading(false);
    }
  }, [coordinator, registrationId]);

  useEffect(() => {
    Promise.resolve().then(() => void load());
  }, [load]);

  const regEventId = registration?.event?.id ?? null;

  useEventStreamSubscriptions({
    subscriptions: [
      {
        module: 'realtime.review_queue',
        topics: regEventId ? [`event:${regEventId}:registrations`] : [],
      },
      {
        module: 'realtime.event_details',
        topics: regEventId ? [`event:${regEventId}:detail`] : [],
      },
      {
        module: 'realtime.checkin',
        topics: regEventId ? [`event:${regEventId}:checkins`] : [],
      },
    ],
    enabled: Boolean(regEventId),
    onEvent: () => void load(true),
    onResync: () => void load(true),
  });

  const approvalDeadline = registration?.status === 'pending' && registration.event.status === 'published'
    ? Date.parse(registration.event.starts_at)
    : null;
  useEffect(() => {
    if (approvalDeadline === null || !Number.isFinite(approvalDeadline)) return;
    let timer: number;
    const updateAtStart = () => {
      const now = Date.now();
      if (now >= approvalDeadline) {
        setNowMs(now);
      } else {
        timer = window.setTimeout(updateAtStart, Math.min(approvalDeadline - now, 2_147_483_647));
      }
    };
    timer = window.setTimeout(updateAtStart, Math.min(Math.max(0, approvalDeadline - Date.now()), 2_147_483_647));
    return () => window.clearTimeout(timer);
  }, [approvalDeadline]);

  let moderationConflict = false;
  let moderationConflictWarning: string | null = null;
  if (moderationModal !== null && moderationSnapshot !== null) {
    if (!registration || registration.id !== moderationSnapshot.registrationId) {
      moderationConflict = true;
      moderationConflictWarning = 'This registration could not be matched cleanly after refresh. Close this dialog and reload before acting.';
    } else if (registration.status !== moderationSnapshot.status) {
      moderationConflict = true;
      moderationConflictWarning = `This registration changed from "${moderationSnapshot.status}" to "${registration.status}" while this dialog was open. Close this dialog and review the updated status before continuing.`;
    } else if (registration.has_checked_in && !moderationSnapshot.hasCheckedIn) {
      moderationConflict = true;
      moderationConflictWarning = 'A check-in was recorded while this dialog was open. Checked-in attendees cannot be rejected or revoked here.';
    } else if (
      (moderationSnapshot.action === 'reject' && !registration.review.can_reject) ||
      (moderationSnapshot.action === 'revoke' && !registration.review.can_revoke)
    ) {
      moderationConflict = true;
      moderationConflictWarning = 'This moderation action is no longer permitted after the latest update. Close this dialog to view the current state.';
    }
  }

  return {
    user, registrationId, registration, setRegistration, loading, loadError, approveNote, setApproveNote,
    rejectNote, setRejectNote, revokeNote, setRevokeNote, moderationModal, setModerationModal,
    moderationSnapshot, moderationConflict, moderationConflictWarning, openModerationModal, closeModerationModal,
    revokeNoteError, setRevokeNoteError, approveNoteError, setApproveNoteError, rejectNoteError,
    setRejectNoteError, submitting, setSubmitting, actionError, setActionError, actionSuccess,
    setActionSuccess, confirmOverLimit, setConfirmOverLimit, overLimitNotice, setOverLimitNotice,
    captureOverLimitSnapshot, clearOverLimitConfirmation, coordinator, nowMs, load,
  };
}

export type RegistrationDetailData = ReturnType<typeof useRegistrationDetailData>;
