import { useCallback, useEffect, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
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
  RegistrationStatus,
} from '../../../types/api';
import { useEventCapacity } from './useEventCapacity';

type AdminEventTab = 'attendees' | 'submissions' | 'notifications' | 'feedback';

function normalizeInitialTab(raw: string | null): AdminEventTab {
  if (raw === 'submissions' || raw === 'notifications' || raw === 'feedback') {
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
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [event, setEvent] = useState<EventView | AdminEventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<AdminEventTab>(() =>
    normalizeInitialTab(searchParams.get('tab')),
  );
  // Attendees
  const [attendeeStatus, setAttendeeStatus] = useState<RegistrationStatus>('registered');
  const [attendeeStaleOnly, setAttendeeStaleOnly] = useState(false);
  const [attendeeSearchInput, setAttendeeSearchInput] = useState('');
  const [attendeeQ, setAttendeeQ] = useState('');
  const [attendeeSort, setAttendeeSort] = useState<'-applied_at' | 'applied_at'>('-applied_at');
  const [attendeePage, setAttendeePage] = useState(1);
  const [attendees, setAttendees] = useState<AttendeeListResponse | null>(null);
  const [attendeesLoading, setAttendeesLoading] = useState(false);
  const [csvInclude, setCsvInclude] = useState<'confirmed' | 'all'>('confirmed');
  const [exportingCsv, setExportingCsv] = useState(false);
  // Submissions for this event
  const [submissions, setSubmissions] =
    useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [subPage, setSubPage] = useState(1);
  const [subsLoading, setSubsLoading] = useState(false);
  // Notification summary
  const [notifSummary, setNotifSummary] = useState<NotificationSummaryView | null>(null);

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
  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const ev = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      setNowMs(Date.now());
      setEvent(ev);
      if (ev.status !== 'draft') {
        apiFetch<NotificationSummaryView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/notification-summary`,
        )
          .then((ns) => setNotifSummary(ns))
          .catch(() => undefined);
      }
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [eventId]);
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
  const loadAttendees = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setAttendeesLoading(true);
    try {
      const res = await apiFetch<AttendeeListResponse>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/registrations`,
        {
          query: {
            status: attendeeStatus,
            stale_hours: attendeeStatus === 'pending' && attendeeStaleOnly ? 48 : undefined,
            q: attendeeQ || undefined,
            sort: attendeeSort,
            page: attendeePage,
            page_size: 20,
          },
        },
      );
      setAttendees(res);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setAttendeesLoading(false);
    }
  }, [eventId, attendeeStatus, attendeeStaleOnly, attendeeQ, attendeeSort, attendeePage]);
  const handleExportRosterCsv = async () => {
    if (!eventId) return;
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
      setExportingCsv(false);
    }
  };
  const loadEventSubmissions = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setSubsLoading(true);
    try {
      const res = await apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
        '/api/v1/admin/speaker-submissions',
        {
          query: {
            event_id: eventId,
            sort: '-submitted_at',
            page: subPage,
            page_size: 20,
          },
        },
      );
      setSubmissions(res);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSubsLoading(false);
    }
  }, [eventId, subPage]);
  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEvent();
    });
    return () => {
      active = false;
    };
  }, [loadEvent]);

  const capacity = useEventCapacity({
    eventId,
    event,
    refreshEvent: loadEvent,
    refreshAttendees: loadAttendees,
    setActionSuccess,
  });
  const { loadCapacityBreakdown } = capacity;
  const refreshAfterBatchReview = useCallback(async () => {
    await Promise.all([loadEvent(), loadAttendees(), loadCapacityBreakdown()]);
  }, [loadEvent, loadAttendees, loadCapacityBreakdown]);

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
      const updated = await apiFetch<EventView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/publish`,
        { method: 'POST' },
      );
      setEvent(updated);
      setPublishOpen(false);
      setActionSuccess('Event published and notification emails queued.');
      void loadEvent();
      void capacity.loadCapacityBreakdown();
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
      const updated = await apiFetch<EventView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/cancel`,
        { method: 'POST', body: { reason: cancelReason.trim() } },
      );
      setEvent(updated);
      setCancelOpen(false);
      setCancelReason('');
      setActionSuccess('Event canceled.');
      void loadEvent();
      void capacity.loadCapacityBreakdown();
      void capacity.loadExtraSlots();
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
    eventId, user, nowMs, event, loading, loadError, activeTab, setActiveTab, attendeeStatus,
    setAttendeeStatus, attendeeStaleOnly, setAttendeeStaleOnly, attendeeSearchInput,
    setAttendeeSearchInput, attendeeSort, setAttendeeSort,
    setAttendeePage, attendees, attendeesLoading, csvInclude, setCsvInclude,
    exportingCsv, submissions, setSubPage, subsLoading, notifSummary, setNotifSummary, publishOpen,
    setPublishOpen, cancelOpen, setCancelOpen, cancelReason, setCancelReason, deleteOpen,
    setDeleteOpen, deleteError, setDeleteError, cloneOpen, setCloneOpen, manualEmailOpen,
    setManualEmailOpen, busyAction, actionError, actionSuccess, handleExportRosterCsv,
    handlePublish, handleCancelEvent, handleDeleteDraft, refreshAfterBatchReview, ...capacity,
  };
}

export type AdminEventDetailModel = ReturnType<typeof useAdminEventDetail>;
