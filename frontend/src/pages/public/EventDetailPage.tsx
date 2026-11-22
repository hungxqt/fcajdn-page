import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { Shield } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { CancelParticipationModal } from '../../components/events/CancelParticipationModal';
import { EventHeroCard } from '../../components/events/EventHeroCard';
import { EventParticipationSidebar } from '../../components/events/EventParticipationSidebar';
import { ParticipationModal } from '../../components/events/ParticipationModal';
import { ProgramTab } from '../../components/events/ProgramTab';
import { RegistrationApplicationModal } from '../../components/events/RegistrationApplicationModal';
import { EventFeedbackPanel } from '../../components/feedback/EventFeedbackPanel';
import { EventAnnouncementsTab } from '../../components/announcements/EventAnnouncementsTab';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, apiFetch, listEventAnnouncements } from '../../lib/api';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  announcementAudienceLabel,
  computeEffectiveRegistrationStatus,
  formatEventDateTime,
  getWaitlistNotice,
} from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  EventView,
  ListResponse,
  ParticipantAnnouncementView,
  PublicProgramItemView,
  RegistrationView,
} from '../../types/api';

type EventDetailTab = 'overview' | 'program' | 'announcements' | 'feedback';

function parseRequestedEventTab(search: string): EventDetailTab {
  const requested = new URLSearchParams(search).get('tab');
  if (requested === 'program' || requested === 'announcements' || requested === 'feedback') {
    return requested;
  }
  return 'overview';
}

export function EventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const { user } = useAuth();
  const { locale, t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();

  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [tabState, setTabState] = useState<{
    search: string;
    tab: EventDetailTab;
  }>(() => ({
    search: location.search,
    tab: parseRequestedEventTab(location.search),
  }));
  const activeTab =
    tabState.search === location.search
      ? tabState.tab
      : parseRequestedEventTab(location.search);
  const selectTab = (tab: EventDetailTab) => {
    setTabState({ search: location.search, tab });
  };
  const [programPage, setProgramPage] = useState(1);
  const [program, setProgram] = useState<ListResponse<PublicProgramItemView> | null>(null);
  const [programLoading, setProgramLoading] = useState(false);
  const [programError, setProgramError] = useState<string | null>(null);

  const [announcementsPage, setAnnouncementsPage] = useState(1);
  const [announcementsData, setAnnouncementsData] =
    useState<ListResponse<ParticipantAnnouncementView> | null>(null);
  const [announcementsLoading, setAnnouncementsLoading] = useState(false);
  const [announcementsError, setAnnouncementsError] = useState<string | null>(null);

  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [downloadingIcs, setDownloadingIcs] = useState(false);
  const downloadingIcsRef = useRef(false);
  const icsAbortRef = useRef<AbortController | null>(null);

  const [participationModalOpen, setParticipationModalOpen] = useState(false);
  const [applyModalOpen, setApplyModalOpen] = useState(false);
  const [applyMode, setApplyMode] = useState<'apply' | 'waitlist'>('apply');
  const [applyNotice, setApplyNotice] = useState<string | null>(null);
  const [applyFormError, setApplyFormError] = useState<string | null>(null);
  const [applyFieldErrors, setApplyFieldErrors] = useState<Record<string, string>>({});
  const [cancelConfirmOpen, setCancelConfirmOpen] = useState(false);
  const [lastClosedReg, setLastClosedReg] = useState<RegistrationView | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const loadReqIdRef = useRef(0);

  const matchedEvent =
    event && eventId && event.id.toLowerCase() === eventId.toLowerCase() ? event : null;
  const pageTitle = matchedEvent
    ? matchedEvent.status === 'cancelled'
      ? t('routes.eventCancelledPrefix', { title: matchedEvent.title })
      : matchedEvent.title
    : loadError || (!loading && !matchedEvent)
      ? t('routes.eventNotFound')
      : null;

  useDocumentTitle(pageTitle, {
    preserveInitialServerTitleWhileLoading: true,
    fallbackTitle: t('routes.eventDetail'),
  });

  useEffect(() => {
    return () => {
      icsAbortRef.current?.abort();
    };
  }, []);

  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    const reqId = ++loadReqIdRef.current;
    await Promise.resolve();
    if (reqId !== loadReqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    setLastClosedReg(null);
    try {
      const ev = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      if (reqId !== loadReqIdRef.current) return;
      setEvent(ev);
      setNowMs(Date.now());
      if (user && !ev.viewer?.participation) {
        apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
          query: {
            event_id: ev.id,
            sort: '-applied_at',
            page: 1,
            page_size: 1,
          },
        })
          .then((res) => {
            if (reqId !== loadReqIdRef.current) return;
            const latest = res.data[0] ?? null;
            if (latest && (latest.status === 'rejected' || latest.status === 'cancelled')) {
              setLastClosedReg(latest);
            } else {
              setLastClosedReg(null);
            }
          })
          .catch(() => {
            if (reqId !== loadReqIdRef.current) return;
            setLastClosedReg(null);
          });
      }
    } catch (err) {
      if (reqId !== loadReqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === loadReqIdRef.current) {
        setLoading(false);
      }
    }
  }, [eventId, user]);

  const loadProgram = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setProgramLoading(true);
    setProgramError(null);
    try {
      const res = await apiFetch<ListResponse<PublicProgramItemView>>(
        `/api/v1/events/${encodeURIComponent(eventId)}/program`,
        { query: { page: programPage, page_size: 20 } },
      );
      setProgram(res);
    } catch (err) {
      setProgramError(getFriendlyErrorMessage(err));
    } finally {
      setProgramLoading(false);
    }
  }, [eventId, programPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEvent();
    });
    return () => {
      active = false;
    };
  }, [loadEvent]);

  const canAccessAnnouncements =
    Boolean(user) &&
    Boolean(event) &&
    event?.status !== 'draft' &&
    (Boolean(event?.viewer?.can_manage) ||
      (event?.viewer?.participation?.type === 'attendee' &&
        event.viewer.participation.status === 'registered') ||
      (event?.viewer?.participation?.type === 'speaker' &&
        event.viewer.participation.status === 'approved'));

  const loadAnnouncements = useCallback(
    async (signal?: AbortSignal) => {
      await Promise.resolve();
      if (signal?.aborted) return;
      if (!eventId || !canAccessAnnouncements) {
        setAnnouncementsData(null);
        setAnnouncementsError(null);
        setAnnouncementsLoading(false);
        return;
      }
      setAnnouncementsLoading(true);
      setAnnouncementsError(null);
      try {
        const res = await listEventAnnouncements(eventId, {
          page: announcementsPage,
          page_size: 10,
          signal,
        });
        setAnnouncementsData(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        setAnnouncementsError(getFriendlyErrorMessage(err));
      } finally {
        setAnnouncementsLoading(false);
      }
    },
    [announcementsPage, canAccessAnnouncements, eventId],
  );

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadProgram();
    });
    return () => {
      active = false;
    };
  }, [loadProgram]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAnnouncements(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAnnouncements]);

  const handleDownloadIcs = async () => {
    if (!event || downloadingIcsRef.current) return;
    downloadingIcsRef.current = true;
    setDownloadingIcs(true);
    setActionError(null);
    const controller = new AbortController();
    icsAbortRef.current = controller;
    try {
      await downloadEventIcs(event.id, controller.signal);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      downloadingIcsRef.current = false;
      setDownloadingIcs(false);
      if (icsAbortRef.current === controller) {
        icsAbortRef.current = null;
      }
    }
  };

  const openApplyModal = (mode: 'apply' | 'waitlist' = 'apply') => {
    setApplyMode(mode);
    setApplyNotice(null);
    setParticipationModalOpen(false);
    setApplyFormError(null);
    setApplyFieldErrors({});
    setActionError(null);
    setActionSuccess(null);
    setApplyModalOpen(true);
  };

  const handleApplyAttendee = async (reason: string) => {
    if (!event) return;
    setApplyFormError(null);
    setApplyFieldErrors({});
    setActionError(null);
    setActionSuccess(null);
    setActionBusy(true);
    try {
      if (applyMode === 'waitlist') {
        const joined = await apiFetch<RegistrationView>(
          `/api/v1/events/${encodeURIComponent(event.id)}/waitlist`,
          {
            method: 'POST',
            body: { reason },
          },
        );
        setApplyModalOpen(false);
        setActionSuccess(
          t('pub.detail.joinedWaitlistSuccess', {
            pos: joined.waitlist_position
              ? t('pub.detail.waitlistPositionSuffix', { pos: joined.waitlist_position })
              : '',
            notice: getWaitlistNotice(locale),
          }),
        );
      } else {
        await apiFetch<RegistrationView>(
          `/api/v1/events/${encodeURIComponent(event.id)}/registrations`,
          {
            method: 'POST',
            body: { reason },
          },
        );
        setApplyModalOpen(false);
        setActionSuccess(t('pub.detail.submittedApplicationSuccess'));
      }
      await loadEvent();
    } catch (err) {
      if (
        err instanceof ApiError &&
        err.code === 'event_full' &&
        err.errors?.waitlist_available === true &&
        applyMode === 'apply'
      ) {
        setApplyMode('waitlist');
        setApplyNotice(t('pub.detail.switchedToWaitlistNotice'));
      } else if (err instanceof ApiError && err.code === 'event_not_full' && applyMode === 'waitlist') {
        setApplyMode('apply');
        setApplyNotice(t('pub.detail.switchedToApplyNotice'));
      } else if (err instanceof ApiError && err.code === 'validation_failed') {
        setApplyFieldErrors(extractFieldErrors(err));
        setApplyFormError(getFriendlyErrorMessage(err));
      } else if (
        err instanceof ApiError &&
        (err.code === 'participation_conflict' ||
          err.code === 'already_registered' ||
          err.code === 'already_applied' ||
          err.code === 'already_waitlisted' ||
          err.code === 'event_full' ||
          err.code === 'application_limit_reached' ||
          err.code === 'event_not_open_for_registration')
      ) {
        setApplyModalOpen(false);
        setActionError(getFriendlyErrorMessage(err));
        await loadEvent();
      } else {
        setApplyFormError(getFriendlyErrorMessage(err));
      }
    } finally {
      setActionBusy(false);
    }
  };

  const handleCancelRegistration = async () => {
    const regId = event?.viewer?.participation?.registration_id;
    if (!regId) return;
    setActionError(null);
    setActionSuccess(null);
    setActionBusy(true);
    try {
      const res = await apiFetch<RegistrationView>(
        `/api/v1/me/registrations/${encodeURIComponent(regId)}/cancel`,
        {
          method: 'POST',
        },
      );
      setCancelConfirmOpen(false);
      setActionSuccess(
        res.registered_at
          ? t('pub.detail.cancelledRegSuccess')
          : t('pub.detail.withdrewRegSuccess'),
      );
      await loadEvent();
    } catch (err) {
      setCancelConfirmOpen(false);
      setActionError(getFriendlyErrorMessage(err));
      if (
        err instanceof ApiError &&
        (err.code === 'withdrawal_window_closed' ||
          err.code === 'cancellation_window_closed' ||
          err.code === 'registration_not_active' ||
          err.code === 'event_not_open_for_registration')
      ) {
        await loadEvent();
      }
    } finally {
      setActionBusy(false);
    }
  };

  if (loading && !event) {
    return <LoadingState label={t('pub.detail.loading')} />;
  }

  if (loadError || !event) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || t('pub.detail.notFoundFallback')}</Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            {t('pub.detail.backToListBtn')}
          </Link>
        </div>
      </Card>
    );
  }

  const isPublished = event.status === 'published';
  const canExportIcs =
    event.status === 'published' ||
    event.status === 'completed' ||
    event.status === 'cancelled';
  const regWindowOpen = event.registration_window
    ? event.registration_window.is_open
    : isPublished &&
      new Date(event.registration_closes_at ?? event.starts_at).getTime() > nowMs;
  const cancelWindowClosed =
    new Date(event.cancellation_deadline ?? event.starts_at).getTime() <= nowMs;
  const withdrawWindowClosed = new Date(event.starts_at).getTime() <= nowMs;
  const speakerQuotaFull =
    event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  const waitlistAvailable = event.registration_window?.waitlist_available ?? false;
  const canAttend =
    isPublished &&
    event.seats_remaining > 0 &&
    regWindowOpen &&
    !waitlistAvailable;
  const canJoinWaitlist =
    isPublished && regWindowOpen && waitlistAvailable && (event.viewer?.can_join_waitlist ?? true);
  const canSpeak = isPublished && event.speaker_application_window.is_open && !speakerQuotaFull;

  const participation = event.viewer?.participation ?? null;
  const hasConfirmedAttendee =
    participation?.type === 'attendee' && participation.status === 'registered';
  const confirmedEffectiveStatus = hasConfirmedAttendee
    ? computeEffectiveRegistrationStatus(
        'registered',
        event.status,
        event.starts_at,
        participation?.effective_status,
        nowMs,
      )
    : 'registered';
  const hasPendingAttendee =
    participation?.type === 'attendee' && participation.status === 'pending';
  const hasWaitlisted =
    participation?.type === 'attendee' && participation.status === 'waitlisted';
  const waitlistEffectiveStatus = hasWaitlisted
    ? computeEffectiveRegistrationStatus(
        'waitlisted',
        event.status,
        event.starts_at,
        participation?.effective_status,
        nowMs,
      )
    : 'waitlisted';
  const hasActiveSpeaker =
    participation?.type === 'speaker' &&
    (participation.status === 'pending' || participation.status === 'approved');
  const pendingEffectiveStatus = hasPendingAttendee
    ? computeEffectiveRegistrationStatus(
        'pending',
        event.status,
        event.starts_at,
        participation?.effective_status,
        nowMs,
      )
    : 'pending';

  const programCount = program?.meta.total_items ?? event.approved_speaker_count;
  const eventEnded =
    event.status === 'completed' || new Date(event.ends_at).getTime() <= nowMs;
  const canAccessFeedback =
    Boolean(user) &&
    hasConfirmedAttendee &&
    (event.status === 'published' || event.status === 'completed') &&
    eventEnded;
  const resolvedTab =
    (activeTab === 'feedback' && !canAccessFeedback) ||
    (activeTab === 'announcements' && !canAccessAnnouncements)
      ? 'overview'
      : activeTab;
  const announcementCount = announcementsData?.meta.total_items ?? 0;
  const latestAnnouncement = announcementsData?.data[0] ?? null;
  const cancelModalMode = hasWaitlisted
    ? 'waitlisted'
    : hasPendingAttendee
      ? 'pending'
      : 'registered';

  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/events" className="text-sm text-subtle link-underline">
          {t('pub.detail.backToList')}
        </Link>

        {event.viewer?.can_manage ? (
          <Link to={`/admin/events/${event.id}`} className="btn btn-outline btn-sm">
            <Shield size={14} aria-hidden="true" />
            {t('pub.detail.manageAdminBtn')}
          </Link>
        ) : null}
      </div>

      {event.status === 'cancelled' ? (
        <Alert tone="destructive" title={t('pub.detail.cancelledTitle')}>
          {event.cancellation_reason
            ? t('pub.detail.cancelledReasonPrefix', { reason: event.cancellation_reason })
            : t('pub.detail.cancelledDefault')}
          {event.cancelled_at
            ? ` (${formatEventDateTime(event.cancelled_at)})`
            : ''}
        </Alert>
      ) : null}

      {event.status === 'completed' ? (
        <Alert tone="info">{t('pub.detail.completedAlert')}</Alert>
      ) : null}

      {event.status === 'draft' ? (
        <Alert tone="warning">
          {t('pub.detail.draftAlert')}
        </Alert>
      ) : null}

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <div className="grid-3 items-start">
        <div className="col-span-2 flex flex-col gap-5">
          <EventHeroCard
            event={event}
            hasConfirmedAttendee={hasConfirmedAttendee}
            participation={participation}
          />

          <div className="tabs" role="tablist" aria-label={t('pub.detail.tabsAria')}>
            <button
              type="button"
              role="tab"
              aria-selected={resolvedTab === 'overview'}
              className={`tab-btn ${resolvedTab === 'overview' ? 'active' : ''}`}
              onClick={() => selectTab('overview')}
            >
              {t('pub.detail.tabOverview')}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={resolvedTab === 'program'}
              className={`tab-btn ${resolvedTab === 'program' ? 'active' : ''}`}
              onClick={() => selectTab('program')}
            >
              {t('pub.detail.tabProgram', { count: programCount })}
            </button>
            {canAccessAnnouncements ? (
              <button
                type="button"
                role="tab"
                aria-selected={resolvedTab === 'announcements'}
                className={`tab-btn ${resolvedTab === 'announcements' ? 'active' : ''}`}
                onClick={() => selectTab('announcements')}
              >
                {announcementCount > 0
                  ? t('pub.detail.tabAnnouncementsCount', { count: announcementCount })
                  : t('pub.detail.tabAnnouncements')}
              </button>
            ) : null}
            {canAccessFeedback ? (
              <button
                type="button"
                role="tab"
                aria-selected={resolvedTab === 'feedback'}
                className={`tab-btn ${resolvedTab === 'feedback' ? 'active' : ''}`}
                onClick={() => selectTab('feedback')}
              >
                {t('pub.detail.tabFeedback')}
              </button>
            ) : null}
          </div>

          {resolvedTab === 'overview' ? (
            <>
              <Card>
                <h2 className="section-title">{t('pub.detail.overviewHeading')}</h2>
                <SafeMarkdown content={event.description} />
              </Card>
              {canAccessAnnouncements && latestAnnouncement ? (
                <Card>
                  <div className="announcement-card-header">
                    <div>
                      <h2 className="section-title m-0">{t('pub.detail.latestAnnouncementHeading')}</h2>
                      <p className="text-sm font-semibold mt-2 mb-0">
                        {latestAnnouncement.subject}
                      </p>
                      <div className="announcement-meta-row mt-1">
                        <span>{latestAnnouncement.author_name}</span>
                        <span aria-hidden="true">·</span>
                        <span>{formatEventDateTime(latestAnnouncement.created_at)}</span>
                        <span aria-hidden="true">·</span>
                        <span>{announcementAudienceLabel(latestAnnouncement.audience)}</span>
                      </div>
                    </div>
                    <button
                      type="button"
                      className="btn btn-outline btn-sm"
                      onClick={() => selectTab('announcements')}
                    >
                      {t('pub.detail.viewAllAnnouncements', { count: announcementCount })}
                    </button>
                  </div>
                  <div className="mt-3">
                    <SafeMarkdown content={latestAnnouncement.body_markdown} />
                  </div>
                </Card>
              ) : null}
              {canAccessFeedback ? (
                <EventFeedbackPanel
                  eventId={event.id}
                  programItems={program ? program.data : undefined}
                  currentUserId={user?.id ?? null}
                />
              ) : null}
            </>
          ) : resolvedTab === 'announcements' && canAccessAnnouncements ? (
            <EventAnnouncementsTab
              items={announcementsData?.data ?? []}
              meta={
                announcementsData?.meta ?? {
                  page: announcementsPage,
                  page_size: 10,
                  total_pages: 0,
                  total_items: 0,
                }
              }
              loading={announcementsLoading}
              error={announcementsError}
              onPageChange={setAnnouncementsPage}
              onRetry={() => void loadAnnouncements()}
            />
          ) : resolvedTab === 'feedback' && canAccessFeedback ? (
            <EventFeedbackPanel
              eventId={event.id}
              programItems={program ? program.data : undefined}
              currentUserId={user?.id ?? null}
            />
          ) : (
            <ProgramTab
              eventId={event.id}
              eventStartsAt={event.starts_at}
              eventEndsAt={event.ends_at}
              program={program}
              loading={programLoading}
              error={programError}
              onPageChange={setProgramPage}
            />
          )}
        </div>

        <EventParticipationSidebar
          event={event}
          user={user}
          locationPathWithSearch={`${location.pathname}${location.search}`}
          canExportIcs={canExportIcs}
          downloadingIcs={downloadingIcs}
          isPublished={isPublished}
          cancelWindowClosed={cancelWindowClosed}
          withdrawWindowClosed={withdrawWindowClosed}
          speakerQuotaFull={speakerQuotaFull}
          canAttend={canAttend}
          canJoinWaitlist={canJoinWaitlist}
          canSpeak={canSpeak}
          actionBusy={actionBusy}
          participation={participation}
          hasConfirmedAttendee={hasConfirmedAttendee}
          confirmedEffectiveStatus={confirmedEffectiveStatus}
          hasWaitlisted={hasWaitlisted}
          waitlistEffectiveStatus={waitlistEffectiveStatus}
          hasPendingAttendee={hasPendingAttendee}
          pendingEffectiveStatus={pendingEffectiveStatus}
          hasActiveSpeaker={hasActiveSpeaker}
          lastClosedReg={lastClosedReg}
          onDownloadIcs={handleDownloadIcs}
          onOpenApplyModal={openApplyModal}
          onOpenCancelConfirm={() => setCancelConfirmOpen(true)}
          onOpenParticipationCompare={() => setParticipationModalOpen(true)}
        />
      </div>

      <ParticipationModal
        open={participationModalOpen}
        eventTitle={event.title}
        canAttend={canAttend}
        canSpeak={canSpeak}
        registering={actionBusy}
        onClose={() => setParticipationModalOpen(false)}
        onRegisterAttendee={() => openApplyModal('apply')}
        onGoApplySpeaker={() => {
          setParticipationModalOpen(false);
          navigate(`/events/${event.id}/apply`);
        }}
      />

      {applyModalOpen ? (
        <RegistrationApplicationModal
          open={applyModalOpen}
          eventTitle={event.title}
          isReapply={Boolean(lastClosedReg)}
          mode={applyMode}
          notice={applyNotice}
          submitting={actionBusy}
          formError={applyFormError}
          fieldErrors={applyFieldErrors}
          onClose={() => setApplyModalOpen(false)}
          onSubmit={handleApplyAttendee}
        />
      ) : null}

      <CancelParticipationModal
        open={cancelConfirmOpen}
        eventTitle={event.title}
        busy={actionBusy}
        mode={cancelModalMode}
        onClose={() => setCancelConfirmOpen(false)}
        onConfirm={handleCancelRegistration}
      />
    </div>
  );
}
