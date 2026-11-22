import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { ScrollText } from 'lucide-react';
import { AdminEventAttendeesTab } from '../../components/admin/AdminEventAttendeesTab';
import { AdminEventHeaderStats } from '../../components/admin/AdminEventHeaderStats';
import { AdminEventLifecycleModals } from '../../components/admin/AdminEventLifecycleModals';
import { AdminEventNotificationsTab } from '../../components/admin/AdminEventNotificationsTab';
import { AdminEventAnnouncementsSection } from '../../components/announcements/AdminEventAnnouncementsSection';
import { AdminEventSubmissionsTab } from '../../components/admin/AdminEventSubmissionsTab';
import { CloneEventModal } from '../../components/admin/CloneEventModal';
import { ManualEmailModal } from '../../components/admin/ManualEmailModal';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { AdminEventFeedbackTab } from '../../components/feedback/AdminEventFeedbackTab';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { ApiError, apiFetch, downloadApiFile } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { countChars } from '../../lib/validation';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminEventCapacityView,
  AdminEventView,
  AdminSpeakerSubmissionSummaryView,
  AttendeeListResponse,
  EventView,
  ExtraSlotAllocationView,
  ExtraSlotStatusFilter,
  ListResponse,
  NotificationSummaryView,
  RegistrationStatus,
} from '../../types/api';

export function AdminEventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();
  const { locale, t } = useI18n();
  const user = useSafeAuthUser();
  const [nowMs, setNowMs] = useState(() => Date.now());

  const [event, setEvent] = useState<EventView | AdminEventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  useDocumentTitle(
    matchedEvent
      ? t('routes.adminEventDetailPrefix', { title: matchedEvent.title })
      : t('admin.events.detail.titleFallback'),
  );

  const [activeTab, setActiveTab] = useState<
    'attendees' | 'submissions' | 'notifications' | 'feedback'
  >('attendees');

  // Capacity breakdown (API-85) & Adjust modal (API-84)
  const [capacityBreakdown, setCapacityBreakdown] = useState<AdminEventCapacityView | null>(null);
  const [capacityError, setCapacityError] = useState<string | null>(null);
  const [adjustOpen, setAdjustOpen] = useState(false);
  const [adjustCapacityInput, setAdjustCapacityInput] = useState('');
  const [adjustVenueLimitInput, setAdjustVenueLimitInput] = useState('');
  const [adjustReasonInput, setAdjustReasonInput] = useState('');
  const [adjustFieldErrors, setAdjustFieldErrors] = useState<Record<string, string>>({});
  const [adjustFormError, setAdjustFormError] = useState<string | null>(null);
  const [adjustSubmitting, setAdjustSubmitting] = useState(false);

  // Targeted Extra-Slot Allocations (API-87) & Revoke modal (API-88)
  const [extraSlotFilter, setExtraSlotFilter] = useState<ExtraSlotStatusFilter>('all');
  const [extraSlotsPage, setExtraSlotsPage] = useState(1);
  const [extraSlots, setExtraSlots] = useState<ListResponse<ExtraSlotAllocationView> | null>(null);
  const [extraSlotsLoading, setExtraSlotsLoading] = useState(false);
  const [extraSlotsError, setExtraSlotsError] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<ExtraSlotAllocationView | null>(null);
  const [revokeReason, setRevokeReason] = useState('');
  const [revokeError, setRevokeError] = useState<string | null>(null);
  const [revoking, setRevoking] = useState(false);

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
  const [cloneOpen, setCloneOpen] = useState(false);
  const [manualEmailOpen, setManualEmailOpen] = useState(false);
  const [busyAction, setBusyAction] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const loadCapacityBreakdown = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setCapacityError(null);
    try {
      const res = await apiFetch<AdminEventCapacityView>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/capacity`,
      );
      if (res && typeof res.base_capacity === 'number') {
        setCapacityBreakdown(res);
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        setCapacityBreakdown(null);
        return;
      }
      setCapacityError(getFriendlyErrorMessage(err));
    }
  }, [eventId]);

  const loadExtraSlots = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setExtraSlotsLoading(true);
    setExtraSlotsError(null);
    try {
      const res = await apiFetch<ListResponse<ExtraSlotAllocationView>>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/extra-slots`,
        {
          query: {
            status: extraSlotFilter,
            page: extraSlotsPage,
            page_size: 20,
          },
        },
      );
      if (res && Array.isArray(res.data)) {
        setExtraSlots(res);
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        setExtraSlots(null);
        return;
      }
      setExtraSlotsError(getFriendlyErrorMessage(err));
    } finally {
      setExtraSlotsLoading(false);
    }
  }, [eventId, extraSlotFilter, extraSlotsPage]);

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

  const refreshAfterBatchReview = useCallback(async () => {
    await Promise.all([loadEvent(), loadAttendees(), loadCapacityBreakdown()]);
  }, [loadEvent, loadAttendees, loadCapacityBreakdown]);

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

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadCapacityBreakdown();
    });
    return () => {
      active = false;
    };
  }, [loadCapacityBreakdown]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadExtraSlots();
    });
    return () => {
      active = false;
    };
  }, [loadExtraSlots]);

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
      setEvent(updated);
      setPublishOpen(false);
      setActionSuccess(t('admin.events.detail.actionPublishedQueue'));
      void loadEvent();
      void loadCapacityBreakdown();
    } catch (err) {
      setPublishOpen(false);
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setBusyAction(false);
    }
  };

  const handleCancelEvent = async () => {
    if (!event) return;
    if (!cancelReason.trim()) {
      setActionError(t('admin.events.detail.cancelReasonRequired'));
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
      setEvent(updated);
      setCancelOpen(false);
      setCancelReason('');
      setActionSuccess(t('admin.events.detail.actionCancelledExact'));
      void loadEvent();
      void loadCapacityBreakdown();
      void loadExtraSlots();
    } catch (err) {
      setCancelOpen(false);
      setActionError(getFriendlyErrorMessage(err, locale));
    } finally {
      setBusyAction(false);
    }
  };

  const handleDeleteDraft = async () => {
    if (!event) return;
    setBusyAction(true);
    setActionError(null);
    try {
      await apiFetch(`/api/v1/admin/events/${encodeURIComponent(event.id)}`, {
        method: 'DELETE',
      });
      navigate('/admin/events', { replace: true });
    } catch (err) {
      setDeleteOpen(false);
      setActionError(getFriendlyErrorMessage(err, locale));
      setBusyAction(false);
    }
  };

  const openAdjustModal = () => {
    if (!event) return;
    const baseCap = capacityBreakdown?.base_capacity ?? event.capacity;
    const currentVenueLimit = capacityBreakdown?.venue_capacity_limit ?? null;
    setAdjustCapacityInput(String(baseCap));
    setAdjustVenueLimitInput(currentVenueLimit !== null ? String(currentVenueLimit) : '');
    setAdjustReasonInput('');
    setAdjustFieldErrors({});
    setAdjustFormError(null);
    setAdjustOpen(true);
  };

  const handleAdjustCapacitySubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!event) return;
    setAdjustFieldErrors({});
    setAdjustFormError(null);

    const errs: Record<string, string> = {};
    const capNum = Number(adjustCapacityInput);
    if (!Number.isInteger(capNum) || capNum < 1 || capNum > 100000) {
      errs.capacity = t('admin.events.detail.capBaseRange');
    }

    let venueLimitPayload: number | null | undefined = undefined;
    const trimmedVenue = adjustVenueLimitInput.trim();
    const currentVenueLimit = capacityBreakdown?.venue_capacity_limit ?? null;
    if (trimmedVenue === '') {
      if (currentVenueLimit !== null) {
        venueLimitPayload = null;
      }
    } else {
      const parsedLimit = Number(trimmedVenue);
      if (!Number.isInteger(parsedLimit) || parsedLimit < 1 || parsedLimit > 100000) {
        errs.venue_capacity_limit = t('admin.events.detail.capLimitRange');
      } else {
        venueLimitPayload = parsedLimit;
      }
    }

    const trimmedReason = adjustReasonInput.trim();
    const reasonLen = countChars(trimmedReason);
    if (reasonLen < 1 || reasonLen > 500) {
      errs.reason = t('admin.events.detail.capReasonRequired');
    }

    if (Object.keys(errs).length > 0) {
      setAdjustFieldErrors(errs);
      return;
    }

    setAdjustSubmitting(true);
    try {
      const updatedBreakdown = await apiFetch<AdminEventCapacityView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/capacity`,
        {
          method: 'PATCH',
          body: {
            capacity: capNum,
            ...(venueLimitPayload !== undefined ? { venue_capacity_limit: venueLimitPayload } : {}),
            reason: trimmedReason,
          },
        },
      );
      setCapacityBreakdown(updatedBreakdown);
      setAdjustOpen(false);
      const promotedNote =
        updatedBreakdown.auto_promoted_count > 0
          ? t('admin.events.detail.capPromotedSuffix', {
              count: updatedBreakdown.auto_promoted_count,
            })
          : '';
      setActionSuccess(
        t('admin.events.detail.capUpdated', {
          capacity: updatedBreakdown.base_capacity,
          promotedNote,
        }),
      );
      void loadEvent();
      void loadAttendees();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setAdjustFieldErrors(fields);
      setAdjustFormError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void loadCapacityBreakdown();
      }
    } finally {
      setAdjustSubmitting(false);
    }
  };

  const openRevokeModal = (alloc: ExtraSlotAllocationView) => {
    setRevokeTarget(alloc);
    setRevokeReason('');
    setRevokeError(null);
  };

  const handleRevokeSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!revokeTarget) return;
    const cleanReason = revokeReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setRevokeError(t('admin.events.detail.revokeReasonRequired'));
      return;
    }

    const allocId = revokeTarget.id;
    setRevoking(true);
    setRevokeError(null);
    try {
      await apiFetch<ExtraSlotAllocationView>(
        `/api/v1/admin/extra-slots/${encodeURIComponent(allocId)}/revoke`,
        {
          method: 'POST',
          body: { reason: cleanReason },
        },
      );
      const beneficiaryName = revokeTarget.beneficiary.name;
      setRevokeTarget(null);
      setRevokeReason('');
      setActionSuccess(t('admin.events.detail.revokeSuccess', { name: beneficiaryName }));
      await Promise.all([loadCapacityBreakdown(), loadExtraSlots(), loadEvent(), loadAttendees()]);
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setRevokeError(fields.reason ?? getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void loadCapacityBreakdown();
        void loadExtraSlots();
      }
    } finally {
      setRevoking(false);
    }
  };

  if (loading && !event) {
    return <LoadingState label={t('admin.events.detail.loading')} />;
  }

  if (loadError || !event) {
    return <Alert tone="destructive">{loadError || t('admin.events.detail.notFound')}</Alert>;
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/admin/events" className="text-sm text-subtle link-underline">
          {t('admin.events.detail.backToEventsAdmin')}
        </Link>
        <div className="flex items-center gap-3 flex-wrap">
          <Link
            to={`/admin/audit-logs?target_type=event&target_id=${encodeURIComponent(event.id)}`}
            className="text-sm text-subtle link-underline inline-flex items-center gap-1"
          >
            <ScrollText size={14} aria-hidden="true" />
            {t('admin.events.detail.auditLogsLink')}
          </Link>
          <Link to={`/events/${event.id}`} className="text-sm text-subtle link-underline">
            {t('admin.events.detail.publicLinkView')}
          </Link>
        </div>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <AdminEventHeaderStats
        event={event}
        attendeeSummary={attendees?.summary}
        user={user}
        nowMs={nowMs}
        capacityBreakdown={capacityBreakdown}
        capacityError={capacityError}
        extraSlots={extraSlots}
        extraSlotsLoading={extraSlotsLoading}
        extraSlotsError={extraSlotsError}
        extraSlotFilter={extraSlotFilter}
        adjustOpen={adjustOpen}
        adjustCapacityInput={adjustCapacityInput}
        adjustVenueLimitInput={adjustVenueLimitInput}
        adjustReasonInput={adjustReasonInput}
        adjustFieldErrors={adjustFieldErrors}
        adjustFormError={adjustFormError}
        adjustSubmitting={adjustSubmitting}
        revokeTarget={revokeTarget}
        revokeReason={revokeReason}
        revokeError={revokeError}
        revoking={revoking}
        onOpenClone={() => setCloneOpen(true)}
        onOpenPublish={() => setPublishOpen(true)}
        onOpenDelete={() => setDeleteOpen(true)}
        onOpenCancel={() => setCancelOpen(true)}
        onOpenAdjustModal={openAdjustModal}
        onCloseAdjustModal={() => setAdjustOpen(false)}
        onAdjustCapacityInputChange={(val) => {
          setAdjustCapacityInput(val);
          if (adjustFieldErrors.capacity) {
            setAdjustFieldErrors((prev) => ({ ...prev, capacity: '' }));
          }
        }}
        onAdjustVenueLimitInputChange={(val) => {
          setAdjustVenueLimitInput(val);
          if (adjustFieldErrors.venue_capacity_limit) {
            setAdjustFieldErrors((prev) => ({ ...prev, venue_capacity_limit: '' }));
          }
        }}
        onAdjustReasonInputChange={(val) => {
          setAdjustReasonInput(val);
          if (adjustFieldErrors.reason) {
            setAdjustFieldErrors((prev) => ({ ...prev, reason: '' }));
          }
        }}
        onSubmitAdjustCapacity={(e) => void handleAdjustCapacitySubmit(e)}
        onExtraSlotFilterChange={(filter) => {
          setExtraSlotFilter(filter);
          setExtraSlotsPage(1);
        }}
        onExtraSlotsPageChange={setExtraSlotsPage}
        onOpenRevokeModal={openRevokeModal}
        onCloseRevokeModal={() => setRevokeTarget(null)}
        onRevokeReasonChange={(val) => {
          setRevokeReason(val);
          if (revokeError) setRevokeError(null);
        }}
        onSubmitRevoke={(e) => void handleRevokeSubmit(e)}
      />

      <div className="tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'attendees'}
          className={`tab-btn ${activeTab === 'attendees' ? 'active' : ''}`}
          onClick={() => setActiveTab('attendees')}
        >
          {t('admin.events.detail.tabAttendeesCount', {
            count: attendees?.meta.total_items ?? 0,
          })}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'submissions'}
          className={`tab-btn ${activeTab === 'submissions' ? 'active' : ''}`}
          onClick={() => setActiveTab('submissions')}
        >
          {t('admin.events.detail.tabSubmissionsCount', {
            count: submissions?.meta.total_items ?? 0,
          })}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'notifications'}
          className={`tab-btn ${activeTab === 'notifications' ? 'active' : ''}`}
          onClick={() => setActiveTab('notifications')}
        >
          {t('admin.events.detail.tabNotificationsShort')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'feedback'}
          className={`tab-btn ${activeTab === 'feedback' ? 'active' : ''}`}
          onClick={() => setActiveTab('feedback')}
        >
          {t('admin.events.detail.tabFeedbackShort')}
        </button>
      </div>

      {activeTab === 'attendees' ? (
        <AdminEventAttendeesTab
          event={event}
          attendees={attendees}
          attendeesLoading={attendeesLoading}
          attendeeStatus={attendeeStatus}
          attendeeStaleOnly={attendeeStaleOnly}
          attendeeSearchInput={attendeeSearchInput}
          attendeeSort={attendeeSort}
          csvInclude={csvInclude}
          exportingCsv={exportingCsv}
          generalRegisteredCount={
            attendees?.summary?.general_registered ??
            capacityBreakdown?.general_registered_count ??
            event.registered_count
          }
          onSearchInputChange={setAttendeeSearchInput}
          onStatusChange={(status) => {
            setAttendeeStatus(status);
            if (status !== 'pending') {
              setAttendeeStaleOnly(false);
            }
            setAttendeePage(1);
          }}
          onToggleStaleOnly={() => {
            const next = !(attendeeStatus === 'pending' && attendeeStaleOnly);
            if (next) {
              setAttendeeStatus('pending');
            }
            setAttendeeStaleOnly(next);
            setAttendeePage(1);
          }}
          onFilterStalePending={() => {
            setAttendeeStatus('pending');
            setAttendeeStaleOnly(true);
            setAttendeePage(1);
          }}
          onSortChange={(sort) => {
            setAttendeeSort(sort);
            setAttendeePage(1);
          }}
          onCsvIncludeChange={setCsvInclude}
          onExportRosterCsv={() => void handleExportRosterCsv()}
          onPageChange={setAttendeePage}
          onBatchRefresh={refreshAfterBatchReview}
        />
      ) : null}

      {activeTab === 'submissions' ? (
        <AdminEventSubmissionsTab
          event={event}
          submissions={submissions}
          subsLoading={subsLoading}
          onPageChange={setSubPage}
        />
      ) : null}

      {activeTab === 'notifications' ? (
        <div className="flex flex-col gap-5">
          <AdminEventNotificationsTab
            event={event}
            notifSummary={notifSummary}
            onOpenManualEmail={() => setManualEmailOpen(true)}
          />
          <AdminEventAnnouncementsSection event={event} />
        </div>
      ) : null}

      {activeTab === 'feedback' ? (
        <AdminEventFeedbackTab eventId={event.id} eventStatus={event.status} />
      ) : null}

      <AdminEventLifecycleModals
        event={event}
        busyAction={busyAction}
        publishOpen={publishOpen}
        cancelOpen={cancelOpen}
        cancelReason={cancelReason}
        deleteOpen={deleteOpen}
        onClosePublish={() => setPublishOpen(false)}
        onConfirmPublish={() => void handlePublish()}
        onCloseCancel={() => setCancelOpen(false)}
        onCancelReasonChange={setCancelReason}
        onConfirmCancel={() => void handleCancelEvent()}
        onCloseDelete={() => setDeleteOpen(false)}
        onConfirmDelete={() => void handleDeleteDraft()}
      />

      <CloneEventModal
        open={cloneOpen}
        source={event}
        onClose={() => setCloneOpen(false)}
      />

      <ManualEmailModal
        open={manualEmailOpen}
        onClose={() => setManualEmailOpen(false)}
        initialEvent={{ id: event.id, title: event.title, status: event.status }}
        onDispatched={() => {
          if (event.status !== 'draft') {
            apiFetch<NotificationSummaryView>(
              `/api/v1/admin/events/${encodeURIComponent(event.id)}/notification-summary`,
            )
              .then((ns) => setNotifSummary(ns))
              .catch(() => undefined);
          }
        }}
      />
    </div>
  );
}
