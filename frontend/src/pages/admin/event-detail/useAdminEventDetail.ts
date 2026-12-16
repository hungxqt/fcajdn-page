import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { useEventStream } from '../../../hooks/useEventStream';
import { apiFetch, deleteAdminEvent, downloadApiFile } from '../../../lib/api';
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
  const [attendees, setAttendees] = useState<AttendeeListResponse | null>(null);
  const [attendeesLoading, setAttendeesLoading] = useState(false);
  const [attendeesError, setAttendeesError] = useState<string | null>(null);
  const attendeeRequest = useRef(0);
  const [csvInclude, setCsvInclude] = useState<'confirmed' | 'all'>('confirmed');
  const [exportingCsv, setExportingCsv] = useState(false);
  const exportInFlight = useRef(false);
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
  const loadNotificationSummary = useCallback(async (id: string) => {
    if (!isCurrentEvent(id)) return;
    try {
      const summary = await apiFetch<NotificationSummaryView>(
        `/api/v1/admin/events/${encodeURIComponent(id)}/notification-summary`,
      );
      if (isCurrentEvent(summary.event_id)) setNotifSummary(summary);
    } catch {
      // A summary failure does not prevent viewing or updating the event.
    }
  }, [isCurrentEvent]);
  const loadEvent = useCallback(async (silent = false) => {
    if (!eventId) return;
    await Promise.resolve();
    const skipSpinner = silent && eventRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setLoadError(null);
    }
    try {
      if (isGlobalAdminRef.current) {
        const ev = await apiFetch<AdminEventView>(`/api/v1/admin/events/${encodeURIComponent(eventId)}`);
        if (!ev?.id || !isCurrentEvent(ev.id)) return;
        setEvent(ev);
        setLoadError(null);
        if (ev.status !== 'published') setAttendeeStaleOnly(false);
        if (ev.status !== 'draft') {
          void loadNotificationSummary(ev.id);
        }
      } else {
        const ev = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
        if (!ev?.id || !isCurrentEvent(ev.id)) return;
        if (!ev.viewer?.staff_role) {
          if (!skipSpinner) setLoadError('Access denied: you are not assigned as staff for this event.');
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
      if (!skipSpinner) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [eventId, isCurrentEvent, loadNotificationSummary]);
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
  const loadAttendees = useCallback(async (silent = false) => {
    if (!eventId || !canLoadOrganizerData) return;
    const request = ++attendeeRequest.current;
    await Promise.resolve();
    if (!isCurrentEvent(eventId) || request !== attendeeRequest.current) return;
    const skipSpinner = silent && attendeesRef.current !== null;
    if (!skipSpinner) setAttendeesLoading(true);
    setAttendeesError(null);
    try {
      const res = await apiFetch<AttendeeListResponse>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/registrations`,
        {
          query: {
            status: attendeeStatus,
            reconfirmation_status: reconfirmationStatus || undefined,
            stale_hours: attendeeStatus === 'pending' && attendeeStaleOnly ? 48 : undefined,
            q: attendeeQ || undefined,
            sort: attendeeSort,
            page: attendeePage,
            page_size: 10,
          },
        },
      );
      if (isCurrentEvent(eventId) && request === attendeeRequest.current) setAttendees(res);
    } catch (err) {
      if (isCurrentEvent(eventId) && request === attendeeRequest.current && !skipSpinner) setAttendeesError(getFriendlyErrorMessage(err));
    } finally {
      if (isCurrentEvent(eventId) && request === attendeeRequest.current && !skipSpinner) setAttendeesLoading(false);
    }
  }, [eventId, isCurrentEvent, canLoadOrganizerData, attendeeStatus, reconfirmationStatus, attendeeStaleOnly, attendeeQ, attendeeSort, attendeePage]);
  const handleExportRosterCsv = async () => {
    if (!eventId || exportInFlight.current) return;
    exportInFlight.current = true;
    setExportingCsv(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      await downloadApiFile(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/roster.csv`,
        `event-${eventId}-roster.csv`,
        {
          query: { include: csvInclude },
          accept: 'text/csv, application/json',
        },
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      exportInFlight.current = false;
      setExportingCsv(false);
    }
  };
  const loadEventSubmissions = useCallback(async (silent = false) => {
    if (!eventId || !canLoadOrganizerData) return;
    await Promise.resolve();
    const skipSpinner = silent && submissionsRef.current !== null;
    if (!skipSpinner) setSubsLoading(true);
    try {
      const res = await apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
        '/api/v1/admin/speaker-submissions',
        {
          query: {
            event_id: eventId,
            sort: '-submitted_at',
            page: subPage,
            page_size: 10,
          },
        },
      );
      setSubmissions(res);
    } catch (err) {
      if (!skipSpinner) setActionError(getFriendlyErrorMessage(err));
    } finally {
      if (!skipSpinner) setSubsLoading(false);
    }
  }, [eventId, canLoadOrganizerData, subPage]);
  const resolvedEventId = event?.id ?? eventId ?? '';

  useEventStream({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:detail`, `event:${resolvedEventId}:schedule`] : [],
    enabled: Boolean(resolvedEventId),
    onEvent: () => {
      void loadEvent(true);
      void loadEventSubmissions(true);
    },
    onResync: () => {
      void loadEvent(true);
      void loadEventSubmissions(true);
    },
  });

  useEventStream({
    module: 'realtime.review_queue',
    topics: resolvedEventId ? [`event:${resolvedEventId}:registrations`] : [],
    enabled: Boolean(resolvedEventId && canLoadOrganizerData),
    onEvent: () => {
      void loadAttendees(true);
      void loadEvent(true);
    },
    onResync: () => {
      void loadAttendees(true);
      void loadEvent(true);
    },
  });

  useEventStream({
    module: 'realtime.checkin',
    topics: resolvedEventId ? [`event:${resolvedEventId}:checkins`] : [],
    enabled: Boolean(resolvedEventId && canLoadOrganizerData),
    onEvent: () => {
      void loadAttendees(true);
      void loadEvent(true);
    },
    onResync: () => {
      void loadAttendees(true);
      void loadEvent(true);
    },
  });

  useEventStream({
    module: 'realtime.review_queue',
    topics: resolvedEventId ? [`event:${resolvedEventId}:submissions`] : [],
    enabled: Boolean(resolvedEventId && canLoadOrganizerData),
    onEvent: () => {
      void loadEventSubmissions(true);
      void loadEvent(true);
    },
    onResync: () => {
      void loadEventSubmissions(true);
      void loadEvent(true);
    },
  });

  useEventStream({
    module: 'realtime.announcements',
    topics: resolvedEventId ? [`event:${resolvedEventId}:announcements`] : [],
    enabled: Boolean(resolvedEventId && isGlobalAdmin && event?.status !== 'draft'),
    onEvent: () => {
      if (resolvedEventId) void loadNotificationSummary(resolvedEventId);
    },
    onResync: () => {
      if (resolvedEventId) void loadNotificationSummary(resolvedEventId);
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
    try {
      const updated = await apiFetch<AdminEventView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/publish`,
        { method: 'POST' },
      );
      if (!isCurrentEvent(updated.id)) return;
      setEvent(updated);
      setPublishOpen(false);
      setActionSuccess('Event published and notification emails queued.');
      void loadNotificationSummary(updated.id);
    } catch (err) {
      setPublishOpen(false);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAction(false);
    }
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
      void loadNotificationSummary(updated.id);
    } catch (err) {
      setCancelOpen(false);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAction(false);
    }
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
    setAttendeePage, attendees, attendeesLoading, attendeesError, loadAttendees, loadEvent, csvInclude, setCsvInclude,
    exportingCsv, submissions, setSubPage, subsLoading, notifSummary, loadNotificationSummary, publishOpen,
    setPublishOpen, cancelOpen, setCancelOpen, cancelReason, setCancelReason, deleteOpen,
    setDeleteOpen, deleteError, setDeleteError, cloneOpen, setCloneOpen, manualEmailOpen,
    setManualEmailOpen, busyAction, actionError, actionSuccess, handleExportRosterCsv,
    handlePublish, handleCancelEvent, handleDeleteDraft, refreshAfterBatchReview,
    prepOverdueCount, setPrepOverdueCount,
  };
}

export type AdminEventDetailModel = ReturnType<typeof useAdminEventDetail>;
