import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { useEventStream, useEventStreamSubscriptions } from '../../../hooks/useEventStream';
import { useRefreshCoordinator } from '../../../hooks/useRefreshCoordinator';
import { apiFetch, deleteAdminEvent } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { hasMinSearchTermLength } from '../../../lib/search';
import type {
  AdminEventView,
  AdminSpeakerSubmissionSummaryView,
  AttendeeListResponse,
  EventView,
  ListResponse,
  NotificationSummaryView,
  ReconfirmationStatus,
  RegistrationStatus,
} from '../../../types/api';

export type AdminEventTab =
  | 'attendees'
  | 'agenda'
  | 'submissions'
  | 'notifications'
  | 'feedback'
  | 'staff'
  | 'recap'
  | 'photos'
  | 'sponsors'
  | 'resources'
  | 'attribution'
  | 'intake'
  | 'live'
  | 'prep-checklist'
  | 'lab-checklist'
  | 'volunteers'
  | 'lucky-draw';

function normalizeInitialTab(raw: string | null): AdminEventTab {
  if (
    raw === 'agenda' ||
    raw === 'submissions' ||
    raw === 'notifications' ||
    raw === 'feedback' ||
    raw === 'staff' ||
    raw === 'recap' ||
    raw === 'photos' ||
    raw === 'sponsors' ||
    raw === 'resources' ||
    raw === 'attribution' ||
    raw === 'intake' ||
    raw === 'live' ||
    raw === 'prep-checklist' ||
    raw === 'lab-checklist' ||
    raw === 'volunteers' ||
    raw === 'lucky-draw'
  ) {
    return raw;
  }
  if (raw === 'announcements') {
    return 'notifications';
  }
  return 'attendees';
}

function buildAttendeeFilters(
  status: RegistrationStatus,
  reconfirmationStatus: ReconfirmationStatus | '',
  staleOnly: boolean,
  q: string,
  sort: 'applied_at' | '-applied_at',
) {
  return {
    status,
    reconfirmation_status: reconfirmationStatus || undefined,
    stale_hours: status === 'pending' && staleOnly ? 48 : undefined,
    q: q || undefined,
    sort,
  };
}

export type AttendeeFilters = Readonly<ReturnType<typeof buildAttendeeFilters>>;

export function useAdminEventDetail() {
  const { eventId } = useParams<{ eventId: string }>();
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const user = useSafeAuthUser();
  const isGlobalAdmin = !user || user.role === 'admin';
  const isGlobalAdminRef = useRef(isGlobalAdmin);
  useLayoutEffect(() => {
    isGlobalAdminRef.current = isGlobalAdmin;
  }, [isGlobalAdmin]);
  const [nowMs] = useState(() => Date.now());
  const routeMounted = useRef(false);
  useLayoutEffect(() => {
    routeMounted.current = true;
    return () => {
      routeMounted.current = false;
    };
  }, []);
  const isCurrentEvent = useCallback(
    (id: string) => routeMounted.current && id.toLowerCase() === eventId?.toLowerCase(),
    [eventId],
  );
  const [event, setEvent] = useState<AdminEventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<AdminEventTab>(() =>
    normalizeInitialTab(searchParams.get('tab')),
  );
  // Attendees
  const [attendeeStatus, setAttendeeStatusState] = useState<RegistrationStatus>('registered');
  const [reconfirmationStatus, setReconfirmationStatusState] = useState<ReconfirmationStatus | ''>('');
  const [attendeeStaleOnly, setAttendeeStaleOnly] = useState(false);

  const setAttendeeStatus = useCallback((next: RegistrationStatus) => {
    setAttendeeStatusState(next);
    setReconfirmationStatusState((prev) => {
      if (!prev) return '';
      if (next === 'cancelled' && (prev === 'released' || prev === 'auto_released' || prev === 'not_requested')) {
        return prev;
      }
      if (next === 'registered' && (prev === 'pending' || prev === 'confirmed' || prev === 'not_requested')) {
        return prev;
      }
      return '';
    });
  }, []);

  const setReconfirmationStatus = useCallback((next: ReconfirmationStatus | '') => {
    setReconfirmationStatusState(next);
    if (next === 'released' || next === 'auto_released') {
      setAttendeeStatusState('cancelled');
    } else if (next === 'pending' || next === 'confirmed') {
      setAttendeeStatusState('registered');
    }
  }, []);

  const [attendeeSearchInput, setAttendeeSearchInput] = useState('');
  const [attendeeQ, setAttendeeQ] = useState('');
  const [attendeeSort, setAttendeeSort] = useState<'-applied_at' | 'applied_at'>('-applied_at');
  const [attendeePage, setAttendeePage] = useState(1);

  const openFreedSeatPendingQueue = useCallback(() => {
    setActiveTab('attendees');
    setAttendeeStatusState('pending');
    setReconfirmationStatusState('');
    setAttendeeStaleOnly(false);
    setAttendeeSort('applied_at');
    setAttendeePage(1);
  }, []);
  const [attendeeResult, setAttendeeResult] = useState<{
    key: string;
    response: AttendeeListResponse;
  } | null>(null);
  const attendees = attendeeResult?.response ?? null;
  const [attendeesLoading, setAttendeesLoading] = useState(false);
  const [attendeesError, setAttendeesError] = useState<string | null>(null);
  // Submissions for this event
  const [submissions, setSubmissions] =
    useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [subPage, setSubPage] = useState(1);
  const [subsLoading, setSubsLoading] = useState(false);
  // Notification summary
  const [notifSummary, setNotifSummary] = useState<NotificationSummaryView | null>(null);
  const [prepOverdueCount, setPrepOverdueCount] = useState<number | null>(null);

  // Lifecycle & utility modals
  const [publishOpen, setPublishOpen] = useState(false);
  const [cancelOpen, setCancelOpen] = useState(false);
  const [cancelReason, setCancelReason] = useState('');
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [cloneOpen, setCloneOpen] = useState(false);
  const [manualEmailOpen, setManualEmailOpen] = useState(false);
  const [busyAction, setBusyAction] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const eventCoordinator = useRefreshCoordinator();
  const attendeesCoordinator = useRefreshCoordinator();
  const submissionsCoordinator = useRefreshCoordinator();
  const notifCoordinator = useRefreshCoordinator();
  const eventRef = useRef(event);
  const attendeesRef = useRef(attendees);
  const submissionsRef = useRef(submissions);
  useEffect(() => {
    eventRef.current = event;
  }, [event]);
  useEffect(() => {
    attendeesRef.current = attendees;
  }, [attendees]);
  useEffect(() => {
    submissionsRef.current = submissions;
  }, [submissions]);
  const loadNotificationSummary = useCallback((id: string, silent = false) => {
    if (!isCurrentEvent(id)) return;
    if (silent) {
      notifCoordinator.requestSilent(async (handle) => {
        try {
          const summary = await apiFetch<NotificationSummaryView>(
            `/api/v1/admin/events/${encodeURIComponent(id)}/notification-summary`,
            { signal: handle.signal },
          );
          if (handle.isCurrent() && isCurrentEvent(summary.event_id)) {
            setNotifSummary(summary);
          }
        } catch {
          // A summary failure does not prevent viewing or updating the event.
        }
      });
      return;
    }
    const handle = notifCoordinator.beginNormal();
    void apiFetch<NotificationSummaryView>(
      `/api/v1/admin/events/${encodeURIComponent(id)}/notification-summary`,
      { signal: handle.signal },
    )
      .then((summary) => {
        if (handle.isCurrent() && isCurrentEvent(summary.event_id)) {
          setNotifSummary(summary);
        }
      })
      .catch(() => {
        // A summary failure does not prevent viewing or updating the event.
      })
      .finally(() => {
        handle.finish();
      });
  }, [isCurrentEvent, notifCoordinator]);

  const applyLoadedEvent = useCallback((loaded: AdminEventView) => {
    setEvent(loaded);
    setLoadError(null);
    if (loaded.status !== 'published') setAttendeeStaleOnly(false);
    if (loaded.status !== 'draft') {
      loadNotificationSummary(loaded.id, true);
    }
  }, [loadNotificationSummary]);

  const loadEvent = useCallback(async (silent = false) => {
    if (!eventId) return;
    if (silent && eventRef.current !== null) {
      eventCoordinator.requestSilent(async (handle) => {
        try {
          if (isGlobalAdminRef.current) {
            const ev = await apiFetch<AdminEventView>(
              `/api/v1/admin/events/${encodeURIComponent(eventId)}`,
              { signal: handle.signal },
            );
            if (!ev?.id || !handle.isCurrent() || !isCurrentEvent(ev.id)) return;
            applyLoadedEvent(ev);
          } else {
            const ev = await apiFetch<EventView>(
              `/api/v1/events/${encodeURIComponent(eventId)}`,
              { signal: handle.signal },
            );
            if (!ev?.id || !handle.isCurrent() || !isCurrentEvent(ev.id)) return;
            if (!ev.viewer?.staff_role) return;
            setEvent({
              ...ev,
              venue_capacity_limit: ev.capacity,
              stale_pending_count: 0,
              pending_application_count: 0,
              finalized_at: null,
              rsvp_reconfirmation_enabled: false,
              rsvp_reconfirmation_lead_hours: 48,
              rsvp_reconfirmation_auto_release_enabled: false,
              rsvp_reconfirmation_deadline_hours: null,
              rsvp_reconfirmation_sent_at: null,
            });
            setLoadError(null);
            if (ev.status !== 'published') setAttendeeStaleOnly(false);
          }
        } catch {
          // Retain current event state on non-blocking background failure.
        }
      });
      return;
    }

    const handle = eventCoordinator.beginNormal();
    setLoading(true);
    setLoadError(null);
    try {
      if (isGlobalAdminRef.current) {
        const ev = await apiFetch<AdminEventView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}`,
          { signal: handle.signal },
        );
        if (!ev?.id || !handle.isCurrent() || !isCurrentEvent(ev.id)) return;
        applyLoadedEvent(ev);
      } else {
        const ev = await apiFetch<EventView>(
          `/api/v1/events/${encodeURIComponent(eventId)}`,
          { signal: handle.signal },
        );
        if (!ev?.id || !handle.isCurrent() || !isCurrentEvent(ev.id)) return;
        if (!ev.viewer?.staff_role) {
          setLoadError('Access denied: you are not assigned as staff for this event.');
          return;
        }
        setEvent({
          ...ev,
          venue_capacity_limit: ev.capacity,
          stale_pending_count: 0,
          pending_application_count: 0,
          finalized_at: null,
          rsvp_reconfirmation_enabled: false,
          rsvp_reconfirmation_lead_hours: 48,
          rsvp_reconfirmation_auto_release_enabled: false,
          rsvp_reconfirmation_deadline_hours: null,
          rsvp_reconfirmation_sent_at: null,
        });
        setLoadError(null);
        if (ev.status !== 'published') setAttendeeStaleOnly(false);
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && handle.isCurrent()) {
        setLoadError(getFriendlyErrorMessage(err));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setLoading(false);
    }
  }, [applyLoadedEvent, eventCoordinator, eventId, isCurrentEvent]);
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = attendeeSearchInput.trim();
      if (trimmed.length === 0) {
        if (attendeeQ !== '') {
          setAttendeeQ('');
          setAttendeePage(1);
        }
      } else if (hasMinSearchTermLength(trimmed) && trimmed !== attendeeQ) {
        setAttendeeQ(trimmed);
        setAttendeePage(1);
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [attendeeSearchInput, attendeeQ]);
  const canLoadOrganizerData = isGlobalAdmin || event?.viewer?.staff_role === 'co_organizer';
  const attendeeFilters = useMemo(
    () => buildAttendeeFilters(attendeeStatus, reconfirmationStatus, attendeeStaleOnly, attendeeQ, attendeeSort),
    [attendeeStatus, reconfirmationStatus, attendeeStaleOnly, attendeeQ, attendeeSort],
  );
  const attendeeRequestKey = JSON.stringify([eventId, attendeeFilters, attendeePage, canLoadOrganizerData]);
  const currentAttendeeRequestKey = useRef(attendeeRequestKey);
  useLayoutEffect(() => {
    currentAttendeeRequestKey.current = attendeeRequestKey;
  }, [attendeeRequestKey]);

  const loadAttendees = useCallback(async (silent = false) => {
    if (!eventId || !canLoadOrganizerData || currentAttendeeRequestKey.current !== attendeeRequestKey) return;
    const query = { ...attendeeFilters, page: attendeePage, page_size: 10 };
    const path = `/api/v1/admin/events/${encodeURIComponent(eventId)}/registrations`;
    const isCurrentRequest = () =>
      isCurrentEvent(eventId) && currentAttendeeRequestKey.current === attendeeRequestKey;

    if (silent && attendeesRef.current !== null) {
      attendeesCoordinator.requestSilent(async (handle) => {
        try {
          const res = await apiFetch<AttendeeListResponse>(path, { query, signal: handle.signal });
          if (handle.isCurrent() && isCurrentRequest()) {
            setAttendeeResult({ key: attendeeRequestKey, response: res });
            setAttendeesError(null);
          }
        } catch {
          // Retain current attendees and error state on non-blocking background failure.
        }
      });
      return;
    }

    const handle = attendeesCoordinator.beginNormal();
    setAttendeesLoading(true);
    setAttendeesError(null);
    try {
      const res = await apiFetch<AttendeeListResponse>(path, { query, signal: handle.signal });
      if (handle.isCurrent() && isCurrentRequest()) {
        setAttendeeResult({ key: attendeeRequestKey, response: res });
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && handle.isCurrent() && isCurrentRequest()) {
        setAttendeesError(getFriendlyErrorMessage(err));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setAttendeesLoading(false);
    }
  }, [attendeesCoordinator, eventId, isCurrentEvent, canLoadOrganizerData, attendeeFilters, attendeePage, attendeeRequestKey]);

  const total = attendees?.meta?.total_items;
  const hasAppliedAttendeeResult =
    attendeeResult?.key === attendeeRequestKey &&
    !attendeesLoading &&
    !attendeesError &&
    attendeeSearchInput.trim() === attendeeQ;
  const rosterExport = user?.role === 'admin' && eventId ? {
    eventId,
    filters: attendeeFilters,
    count: hasAppliedAttendeeResult && typeof total === 'number' &&
      Number.isSafeInteger(total) && total >= 0 ? total : null,
    refreshAttendees: loadAttendees,
  } : null;

  const loadEventSubmissions = useCallback(async (silent = false) => {
    if (!eventId || !canLoadOrganizerData) return;
    const query = {
      event_id: eventId,
      sort: '-submitted_at',
      page: subPage,
      page_size: 10,
    };

    if (silent && submissionsRef.current !== null) {
      submissionsCoordinator.requestSilent(async (handle) => {
        try {
          const res = await apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
            '/api/v1/admin/speaker-submissions',
            { query, signal: handle.signal },
          );
          if (handle.isCurrent() && isCurrentEvent(eventId)) {
            setSubmissions(res);
          }
        } catch {
          // Retain current submissions list on background sync failure.
        }
      });
      return;
    }

    const handle = submissionsCoordinator.beginNormal();
    setSubsLoading(true);
    try {
      const res = await apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
        '/api/v1/admin/speaker-submissions',
        { query, signal: handle.signal },
      );
      if (handle.isCurrent() && isCurrentEvent(eventId)) {
        setSubmissions(res);
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && handle.isCurrent()) {
        setActionError(getFriendlyErrorMessage(err));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setSubsLoading(false);
    }
  }, [eventId, canLoadOrganizerData, isCurrentEvent, subPage, submissionsCoordinator]);
  const resolvedEventId = event?.id ?? eventId ?? '';

  useEventStreamSubscriptions({
    subscriptions: [
      {
        module: 'realtime.event_details',
        topics: resolvedEventId ? [`event:${resolvedEventId}:detail`, `event:${resolvedEventId}:schedule`] : [],
      },
      {
        module: 'realtime.review_queue',
        topics: resolvedEventId ? [`event:${resolvedEventId}:registrations`, `event:${resolvedEventId}:submissions`] : [],
        enabled: canLoadOrganizerData,
      },
      {
        module: 'realtime.checkin',
        topics: resolvedEventId ? [`event:${resolvedEventId}:checkins`] : [],
        enabled: canLoadOrganizerData,
      },
    ],
    enabled: Boolean(resolvedEventId),
    onEvent: () => void loadEvent(true),
    onResync: () => void loadEvent(true),
  });

  useEventStreamSubscriptions({
    subscriptions: [
      {
        module: 'realtime.review_queue',
        topics: resolvedEventId ? [`event:${resolvedEventId}:registrations`] : [],
      },
      {
        module: 'realtime.checkin',
        topics: resolvedEventId ? [`event:${resolvedEventId}:checkins`] : [],
      },
    ],
    enabled: Boolean(resolvedEventId && canLoadOrganizerData),
    onEvent: () => void loadAttendees(true),
    onResync: () => void loadAttendees(true),
  });

  useEventStreamSubscriptions({
    subscriptions: [
      {
        module: 'realtime.event_details',
        topics: resolvedEventId ? [`event:${resolvedEventId}:detail`, `event:${resolvedEventId}:schedule`] : [],
      },
      {
        module: 'realtime.review_queue',
        topics: resolvedEventId ? [`event:${resolvedEventId}:submissions`] : [],
      },
    ],
    enabled: Boolean(resolvedEventId && canLoadOrganizerData),
    onEvent: () => void loadEventSubmissions(true),
    onResync: () => void loadEventSubmissions(true),
  });

  useEventStream({
    module: 'realtime.announcements',
    topics: resolvedEventId ? [`event:${resolvedEventId}:announcements`] : [],
    enabled: Boolean(resolvedEventId && isGlobalAdmin && event?.status !== 'draft'),
    onEvent: () => {
      if (resolvedEventId) loadNotificationSummary(resolvedEventId, true);
    },
    onResync: () => {
      if (resolvedEventId) loadNotificationSummary(resolvedEventId, true);
    },
  });
  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEvent();
    });
    return () => {
      active = false;
    };
  }, [loadEvent]);

  const refreshAfterBatchReview = useCallback(async () => {
    await Promise.all([loadEvent(), loadAttendees()]);
  }, [loadEvent, loadAttendees]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadAttendees();
    });
    return () => {
      active = false;
    };
  }, [loadAttendees]);
  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEventSubmissions();
    });
    return () => {
      active = false;
    };
  }, [loadEventSubmissions]);
  const handlePublish = async () => {
    if (!event) return;
    setBusyAction(true);
    setActionError(null);
    setActionSuccess(null);
    await eventCoordinator.runMutation(async () => {
      try {
        const updated = await apiFetch<AdminEventView>(
          `/api/v1/admin/events/${encodeURIComponent(event.id)}/publish`,
          { method: 'POST' },
        );
        if (!isCurrentEvent(updated.id)) return;
        setEvent(updated);
        setPublishOpen(false);
        setActionSuccess('Event published and notification emails queued.');
        loadNotificationSummary(updated.id, true);
      } catch (err) {
        setPublishOpen(false);
        setActionError(getFriendlyErrorMessage(err));
      } finally {
        setBusyAction(false);
      }
    });
  };
  const handleCancelEvent = async () => {
    if (!event) return;
    if (!cancelReason.trim()) {
      setActionError('Enter a reason for canceling the event.');
      return;
    }
    setBusyAction(true);
    setActionError(null);
    setActionSuccess(null);
    await eventCoordinator.runMutation(async () => {
      try {
        const updated = await apiFetch<AdminEventView>(
          `/api/v1/admin/events/${encodeURIComponent(event.id)}/cancel`,
          { method: 'POST', body: { reason: cancelReason.trim() } },
        );
        if (!isCurrentEvent(updated.id)) return;
        setEvent(updated);
        setAttendeeStaleOnly(false);
        setCancelOpen(false);
        setCancelReason('');
        setActionSuccess('Event canceled.');
        loadNotificationSummary(updated.id, true);
      } catch (err) {
        setCancelOpen(false);
        setActionError(getFriendlyErrorMessage(err));
      } finally {
        setBusyAction(false);
      }
    });
  };
  const handleDeleteDraft = async () => {
    if (!event) return;
    setBusyAction(true);
    setActionError(null);
    setDeleteError(null);
    try {
      await deleteAdminEvent(event.id);
      if (!isCurrentEvent(event.id)) return;
      navigate('/admin/events', {
        replace: true,
        state: { notice: `Removed "${event.title}".` },
      });
    } catch (err) {
      setDeleteError(getFriendlyErrorMessage(err));
      setBusyAction(false);
    }
  };
  return {
    eventId, user, isGlobalAdmin, nowMs, event, loading, loadError, activeTab, setActiveTab, attendeeStatus,
    setAttendeeStatus, reconfirmationStatus, setReconfirmationStatus, openFreedSeatPendingQueue,
    attendeeStaleOnly, setAttendeeStaleOnly, attendeeSearchInput,
    setAttendeeSearchInput, attendeeSort, setAttendeeSort,
    setAttendeePage, attendees, attendeesLoading, attendeesError, loadAttendees, loadEvent, rosterExport,
    submissions, setSubPage, subsLoading, notifSummary, loadNotificationSummary, publishOpen,
    setPublishOpen, cancelOpen, setCancelOpen, cancelReason, setCancelReason, deleteOpen,
    setDeleteOpen, deleteError, setDeleteError, cloneOpen, setCloneOpen, manualEmailOpen,
    setManualEmailOpen, busyAction, actionError, actionSuccess,
    handlePublish, handleCancelEvent, handleDeleteDraft, refreshAfterBatchReview,
    prepOverdueCount, setPrepOverdueCount,
  };
}

export type AdminEventDetailModel = ReturnType<typeof useAdminEventDetail>;
