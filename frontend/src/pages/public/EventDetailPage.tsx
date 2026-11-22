import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { Shield } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { CancelParticipationModal } from '../../components/events/CancelParticipationModal';
import { EventBannerImage } from '../../components/events/EventBannerImage';
import { EventParticipationSidebar } from '../../components/events/EventParticipationSidebar';
import { ParticipationModal } from '../../components/events/ParticipationModal';
import { ProgramTab } from '../../components/events/ProgramTab';
import { RegistrationApplicationModal } from '../../components/events/RegistrationApplicationModal';
import { SpeakerCard } from '../../components/events/SpeakerCard';
import { StickyRegisterBar } from '../../components/events/StickyRegisterBar';
import { EventAnnouncementsTab } from '../../components/announcements/EventAnnouncementsTab';
import { EventFeedbackPanel } from '../../components/feedback/EventFeedbackPanel';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch, listEventAnnouncements } from '../../lib/api';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { computeEffectiveRegistrationStatus, WAITLIST_NOTICE } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventView, ListResponse, ParticipantAnnouncementView, PublicProgramItemView, RegistrationView, ViewerView } from '../../types/api';

export function EventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const { user } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [programPage, setProgramPage] = useState(1);
  const [program, setProgram] = useState<ListResponse<PublicProgramItemView> | null>(null);
  const [programLoading, setProgramLoading] = useState(false);
  const [programError, setProgramError] = useState<string | null>(null);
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
  const [announcements, setAnnouncements] = useState<ListResponse<ParticipantAnnouncementView> | null>(null);
  const [announcementsPage, setAnnouncementsPage] = useState(1);
  const [announcementsLoading, setAnnouncementsLoading] = useState(false);
  const [announcementsError, setAnnouncementsError] = useState<string | null>(null);
  const [announcementsReloadNonce, setAnnouncementsReloadNonce] = useState(0);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const loadReqIdRef = useRef(0);

  const participationForEffects = event?.viewer?.participation ?? null;
  const isConfirmedForAnnouncements =
    participationForEffects?.type === 'attendee' && participationForEffects.status === 'registered';
  const isApprovedSpeakerForAnnouncements =
    participationForEffects?.type === 'speaker' && participationForEffects.status === 'approved';
  const canAccessAnnouncements = Boolean(
    user &&
      event &&
      (event.viewer?.can_manage ||
        isConfirmedForAnnouncements ||
        isApprovedSpeakerForAnnouncements),
  );
  const announcementsEventId = event?.id ?? null;

  useEffect(() => {
    const controller = new AbortController();
    let active = true;
    Promise.resolve().then(() => {
      if (!active) return;
      if (!announcementsEventId || !canAccessAnnouncements) {
        setAnnouncements(null);
        setAnnouncementsError(null);
        setAnnouncementsLoading(false);
        return;
      }
      setAnnouncementsLoading(true);
      setAnnouncementsError(null);
      listEventAnnouncements(announcementsEventId, {
        page: announcementsPage,
        page_size: 20,
        signal: controller.signal,
      })
        .then((res) => {
          if (!active) return;
          setAnnouncements(res);
        })
        .catch((error) => {
          if (!active || (error instanceof DOMException && error.name === 'AbortError')) return;
          setAnnouncementsError(getFriendlyErrorMessage(error));
        })
        .finally(() => {
          if (active) setAnnouncementsLoading(false);
        });
    });
    return () => {
      active = false;
      controller.abort();
    };
  }, [announcementsEventId, canAccessAnnouncements, announcementsPage, announcementsReloadNonce]);

  useDocumentTitle(
    event
      ? event.status === 'cancelled'
        ? `[Canceled] ${event.title}`
        : event.title
      : null,
    {
      preserveInitialServerTitleWhileLoading: loading && !loadError,
      fallbackTitle: !loading && (loadError || !event) ? 'Event not found' : 'Event details',
    },
  );

  useEffect(() => () => icsAbortRef.current?.abort(), []);

  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    const requestId = ++loadReqIdRef.current;
    setLoading(true);
    setLoadError(null);
    setLastClosedReg(null);
    try {
      const loadedEvent = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      if (requestId !== loadReqIdRef.current) return;
      setEvent(loadedEvent);
      setNowMs(Date.now());
      if (user && !loadedEvent.viewer?.participation) {
        apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', { query: { event_id: loadedEvent.id, sort: '-applied_at', page: 1, page_size: 1 } })
          .then((response) => {
            if (requestId !== loadReqIdRef.current) return;
            const latest = response.data[0] ?? null;
            setLastClosedReg(latest && ['rejected', 'cancelled'].includes(latest.status) ? latest : null);
          })
          .catch(() => setLastClosedReg(null));
      }
    } catch (error) {
      if (requestId === loadReqIdRef.current) setLoadError(getFriendlyErrorMessage(error));
    } finally {
      if (requestId === loadReqIdRef.current) setLoading(false);
    }
  }, [eventId, user]);

  const loadProgram = useCallback(async () => {
    if (!eventId) return;
    setProgramLoading(true);
    setProgramError(null);
    try {
      setProgram(await apiFetch<ListResponse<PublicProgramItemView>>(`/api/v1/events/${encodeURIComponent(eventId)}/program`, { query: { page: programPage, page_size: 20 } }));
    } catch (error) { setProgramError(getFriendlyErrorMessage(error)); }
    finally { setProgramLoading(false); }
  }, [eventId, programPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => { if (active) void loadEvent(); });
    return () => { active = false; };
  }, [loadEvent]);
  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => { if (active) void loadProgram(); });
    return () => { active = false; };
  }, [loadProgram]);

  const handleDownloadIcs = async () => {
    if (!event || downloadingIcsRef.current) return;
    downloadingIcsRef.current = true;
    setDownloadingIcs(true);
    setActionError(null);
    const controller = new AbortController();
    icsAbortRef.current = controller;
    try { await downloadEventIcs(event.id, controller.signal); }
    catch (error) { if (!(error instanceof DOMException && error.name === 'AbortError')) setActionError(getFriendlyErrorMessage(error)); }
    finally { downloadingIcsRef.current = false; setDownloadingIcs(false); if (icsAbortRef.current === controller) icsAbortRef.current = null; }
  };

  const openApplyModal = (mode: 'apply' | 'waitlist' = 'apply') => {
    setApplyMode(mode); setApplyNotice(null); setParticipationModalOpen(false); setApplyFormError(null);
    setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setApplyModalOpen(true);
  };

  const handleApplyAttendee = async (reason: string) => {
    if (!event) return;
    setApplyFormError(null); setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setActionBusy(true);
    try {
      if (applyMode === 'waitlist') {
        const joined = await apiFetch<RegistrationView>(`/api/v1/events/${encodeURIComponent(event.id)}/waitlist`, { method: 'POST', body: { reason } });
        setApplyModalOpen(false);
        setActionSuccess(`You joined the waitlist${joined.waitlist_position ? ` at position #${joined.waitlist_position}` : ''}. ${WAITLIST_NOTICE}`);
      } else {
        await apiFetch<RegistrationView>(`/api/v1/events/${encodeURIComponent(event.id)}/registrations`, { method: 'POST', body: { reason } });
        setApplyModalOpen(false);
        setActionSuccess('Registration submitted. We will email you when a decision is made.');
      }
      await loadEvent();
    } catch (error) {
      if (error instanceof ApiError && error.code === 'event_full' && error.errors?.waitlist_available === true && applyMode === 'apply') {
        setApplyMode('waitlist'); setApplyNotice('The event just filled up or already has a waitlist. You can join the waitlist with the same reason.');
      } else if (error instanceof ApiError && error.code === 'event_not_full' && applyMode === 'waitlist') {
        setApplyMode('apply'); setApplyNotice('The event still has space. You can submit a registration application directly.');
      } else if (error instanceof ApiError && error.code === 'validation_failed') {
        setApplyFieldErrors(extractFieldErrors(error)); setApplyFormError(getFriendlyErrorMessage(error));
      } else if (error instanceof ApiError && ['participation_conflict', 'already_registered', 'already_applied', 'already_waitlisted', 'event_full', 'application_limit_reached', 'event_not_open_for_registration'].includes(error.code)) {
        setApplyModalOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent();
      } else setApplyFormError(getFriendlyErrorMessage(error));
    } finally { setActionBusy(false); }
  };

  const handleCancelRegistration = async () => {
    const registrationId = event?.viewer?.participation?.registration_id;
    if (!registrationId) return;
    setActionError(null); setActionSuccess(null); setActionBusy(true);
    try {
      const response = await apiFetch<RegistrationView>(`/api/v1/me/registrations/${encodeURIComponent(registrationId)}/cancel`, { method: 'POST' });
      setCancelConfirmOpen(false);
      setActionSuccess(response.registered_at ? 'Event registration canceled.' : 'Registration application withdrawn.');
      await loadEvent();
    } catch (error) { setCancelConfirmOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent(); }
    finally { setActionBusy(false); }
  };

  if (loading && !event) return (
    <div className="mx-auto grid w-full max-w-(--layout-container-max) grid-cols-4 ui-gap-6 py-7 md:grid-cols-8 lg:grid-cols-12" aria-label="Loading event details" data-slot="event-detail-loading">
      <div className="col-span-4 ui-flex ui-flex-col ui-gap-4 md:col-span-5 lg:col-span-7">
        <div className="h-8 w-1/3 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        <div className="h-16 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        <div className="h-40 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
      </div>
      <div className="col-span-4 h-80 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none md:col-span-3 lg:col-span-5" />
    </div>
  );
  if (loadError || !event) return <Card><Alert tone="destructive">{loadError || 'Event could not be found.'}</Alert><Button className="ui-mt-6" onClick={() => void loadEvent()}>Reload</Button></Card>;

  const isPublished = event.status === 'published';
  const canExportIcs = ['published', 'completed', 'cancelled'].includes(event.status);
  const registrationOpen = event.registration_window?.is_open ?? (isPublished && new Date(event.registration_closes_at ?? event.starts_at).getTime() > nowMs);
  const cancelWindowClosed = new Date(event.cancellation_deadline ?? event.starts_at).getTime() <= nowMs;
  const withdrawWindowClosed = new Date(event.starts_at).getTime() <= nowMs;
  const speakerQuotaFull = event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;
  const waitlistAvailable = event.registration_window?.waitlist_available ?? false;
  const viewerWithAttendeeFlag = event.viewer as
    | (ViewerView & { can_register_as_attendee?: boolean })
    | null
    | undefined;
  const canAttend = isPublished && event.seats_remaining > 0 && registrationOpen && !waitlistAvailable && (viewerWithAttendeeFlag?.can_register_as_attendee ?? true);
  const canJoinWaitlist = isPublished && registrationOpen && waitlistAvailable && (event.viewer?.can_join_waitlist ?? true);
  const canSpeak = isPublished && event.speaker_application_window.is_open && !speakerQuotaFull;
  const participation = event.viewer?.participation ?? null;
  const hasConfirmedAttendee = participation?.type === 'attendee' && participation.status === 'registered';
  const hasPendingAttendee = participation?.type === 'attendee' && participation.status === 'pending';
  const hasWaitlisted = participation?.type === 'attendee' && participation.status === 'waitlisted';
  const hasActiveSpeaker = participation?.type === 'speaker';
  const confirmedEffectiveStatus = hasConfirmedAttendee ? computeEffectiveRegistrationStatus('registered', event.status, event.starts_at, participation.effective_status, nowMs) : 'registered';
  const waitlistEffectiveStatus = hasWaitlisted ? computeEffectiveRegistrationStatus('waitlisted', event.status, event.starts_at, participation.effective_status, nowMs) : 'waitlisted';
  const pendingEffectiveStatus = hasPendingAttendee ? computeEffectiveRegistrationStatus('pending', event.status, event.starts_at, participation.effective_status, nowMs) : 'pending';
  const eventEnded = event.status === 'completed' || new Date(event.ends_at).getTime() <= nowMs;
  const canAccessFeedback = Boolean(user) && hasConfirmedAttendee && ['published', 'completed'].includes(event.status) && eventEnded;
  const tabParam = new URLSearchParams(location.search).get('tab');
  const feedbackOnly = canAccessFeedback && tabParam === 'feedback';
  const announcementsOnly = canAccessAnnouncements && tabParam === 'announcements';
  const cancelModalMode = hasWaitlisted ? 'waitlisted' : hasPendingAttendee ? 'pending' : 'registered';
  const uniqueSpeakers = Array.from(new Map((program?.data ?? []).map((item) => [item.speaker.id, item.speaker])).values());

  let mobileStatus = 'Registration';
  let mobileAction = user ? <Button size="lg" onClick={() => openApplyModal(canJoinWaitlist ? 'waitlist' : 'apply')}>{canJoinWaitlist ? 'Join waitlist' : 'Register'}</Button> : <Button asChild size="lg"><Link to="/login" state={{ from: `${location.pathname}${location.search}` }}>Sign in</Link></Button>;
  if (hasConfirmedAttendee) { mobileStatus = 'Approved'; mobileAction = <Button asChild size="lg"><Link to="/me/participations">View QR ticket</Link></Button>; }
  else if (hasPendingAttendee) { mobileStatus = 'Pending review'; mobileAction = <Button size="lg" disabled aria-disabled="true">Pending review</Button>; }
  else if (hasWaitlisted) { mobileStatus = `Waitlist position: ${participation?.waitlist_position ?? '—'}`; mobileAction = <Button size="lg" variant="outline" onClick={() => setCancelConfirmOpen(true)}>Leave waitlist</Button>; }
  else if (hasActiveSpeaker && participation?.submission_id) { mobileStatus = participation.status === 'approved' ? 'Talk approved' : 'Your submission'; mobileAction = <Button asChild size="lg"><Link to={`/me/submissions/${participation.submission_id}`}>{participation.status === 'approved' ? 'View QR ticket' : participation.status === 'revision_requested' ? 'Edit submission' : participation.status === 'rejected' ? 'View feedback' : 'Talk pending review'}</Link></Button>; }
  else if (!canAttend && !canJoinWaitlist) { mobileStatus = event.status === 'cancelled' ? 'Event canceled' : eventEnded ? 'Event completed' : 'Closed'; mobileAction = <Button size="lg" disabled aria-disabled="true">{mobileStatus}</Button>; }

  return (
    <div
      data-slot="event-detail-page"
      className="event-detail-scroll-safe mx-auto grid w-full max-w-(--layout-container-max) grid-cols-4 ui-gap-4 pt-7 md:grid-cols-8 lg:grid-cols-12"
    >
      <header className="col-span-4 ui-flex ui-flex-col ui-gap-4 md:col-span-5 lg:col-span-7">
        {event.viewer?.can_manage ? <div className="ui-flex ui-justify-end"><Button asChild variant="outline" size="sm"><Link to={`/admin/events/${event.id}`}><Shield className="size-ext-16" aria-hidden="true" />Manage event</Link></Button></div> : null}
        <EventBannerImage banner={event.banner} eventTitle={event.title} decorative eventStatus={event.status} rounded />
        {event.status !== 'published' ? <div className="ui-flex ui-flex-wrap ui-gap-2"><Badge tone="outline">{event.status === 'completed' ? 'Completed' : event.status === 'cancelled' ? 'Canceled' : 'Draft'}</Badge></div> : null}
        <h1 className="ui-m-0 break-words text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{event.title}</h1>
      </header>

      <div className="col-span-4 md:col-span-3 md:col-start-6 md:row-span-6 md:row-start-1 lg:col-span-5 lg:col-start-8">
        <EventParticipationSidebar
          event={event} user={user} locationPathWithSearch={`${location.pathname}${location.search}`}
          canExportIcs={canExportIcs} downloadingIcs={downloadingIcs} isPublished={isPublished}
          cancelWindowClosed={cancelWindowClosed} withdrawWindowClosed={withdrawWindowClosed}
          speakerQuotaFull={speakerQuotaFull} canAttend={canAttend} canJoinWaitlist={canJoinWaitlist}
          canSpeak={canSpeak} actionBusy={actionBusy} participation={participation}
          hasConfirmedAttendee={hasConfirmedAttendee} confirmedEffectiveStatus={confirmedEffectiveStatus}
          hasWaitlisted={hasWaitlisted} waitlistEffectiveStatus={waitlistEffectiveStatus}
          hasPendingAttendee={hasPendingAttendee} pendingEffectiveStatus={pendingEffectiveStatus}
          hasActiveSpeaker={hasActiveSpeaker} lastClosedReg={lastClosedReg}
          onDownloadIcs={handleDownloadIcs} onOpenApplyModal={openApplyModal}
          onOpenCancelConfirm={() => setCancelConfirmOpen(true)} onOpenParticipationCompare={() => setParticipationModalOpen(true)}
        />
      </div>

      <div className="col-span-4 ui-flex ui-flex-col ui-gap-6 md:col-span-5 lg:col-span-7">
        {event.status === 'cancelled' ? <Alert tone="destructive" title="Event canceled">{event.cancellation_reason || 'The organizers canceled this event.'}</Alert> : null}
        {event.status === 'completed' ? <Alert tone="info">This event has ended.</Alert> : null}
        {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
        {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
        {!feedbackOnly && !announcementsOnly ? <>
          <section aria-labelledby="event-description"><h2 id="event-description" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">About this event</h2><SafeMarkdown content={event.description} /></section>
          <section aria-labelledby="event-agenda"><h2 id="event-agenda" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">Agenda</h2><ProgramTab eventId={event.id} eventStartsAt={event.starts_at} eventEndsAt={event.ends_at} program={program} loading={programLoading} error={programError} onRetry={() => void loadProgram()} onPageChange={setProgramPage} /></section>
          <section aria-labelledby="event-speakers"><h2 id="event-speakers" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">Speakers</h2>{programLoading && !program ? <div className="h-24 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" /> : uniqueSpeakers.length ? <div className="grid ui-gap-4 sm:grid-cols-2">{uniqueSpeakers.map((speaker) => <SpeakerCard key={speaker.id} speaker={speaker} />)}</div> : <p className="ui-m-0 text-text-muted">The agenda will be announced soon.</p>}</section>
          <section aria-labelledby="event-venue"><h2 id="event-venue" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">Location</h2><Card compact><p className="ui-m-0 font-medium text-text-strong">{event.location.type === 'online' ? 'Online' : event.location.venue_name || 'Location to be announced'}</p><p className="ui-mt-2 ui-m-0 break-words text-sm text-text-muted">{event.location.type === 'online' ? (event.location.online_url ? 'The online event link appears in the action card.' : 'Online — link available after approval') : event.location.venue_address || 'Address to be announced.'}</p></Card></section>
        </> : null}
        {canAccessAnnouncements && !feedbackOnly ? (
          <section aria-labelledby="event-announcements">
            <div className="ui-mb-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
              <h2 id="event-announcements" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
                Event announcements{announcements ? ` (${announcements.meta.total_items})` : ''}
              </h2>
              {announcementsOnly ? (
                <Button asChild variant="outline" size="sm">
                  <Link to={`/events/${encodeURIComponent(event.id)}`}>Overview</Link>
                </Button>
              ) : null}
            </div>
            <EventAnnouncementsTab
              items={announcements?.data ?? []}
              meta={announcements?.meta ?? { page: announcementsPage, page_size: 20, total_items: 0, total_pages: 1 }}
              loading={announcementsLoading}
              error={announcementsError}
              onPageChange={setAnnouncementsPage}
              onRetry={() => setAnnouncementsReloadNonce((n) => n + 1)}
            />
          </section>
        ) : null}
        {canAccessFeedback && (!feedbackOnly || program) && !announcementsOnly ? <section aria-labelledby="event-feedback"><div className="ui-mb-4 ui-flex ui-items-center ui-justify-between ui-gap-3"><h2 id="event-feedback" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">Event and session feedback</h2><div role="tablist" aria-label="Event feedback"><Button role="tab" aria-selected="true" variant="secondary">Event feedback</Button></div></div><EventFeedbackPanel eventId={event.id} programItems={program?.data} currentUserId={user?.id ?? null} /></section> : null}
      </div>

      <StickyRegisterBar status={mobileStatus}>{mobileAction}</StickyRegisterBar>
      <ParticipationModal open={participationModalOpen} eventTitle={event.title} canAttend={canAttend} canSpeak={canSpeak} registering={actionBusy} onClose={() => setParticipationModalOpen(false)} onRegisterAttendee={() => openApplyModal('apply')} onGoApplySpeaker={() => { setParticipationModalOpen(false); navigate(`/events/${event.id}/apply`); }} />
      {applyModalOpen && user ? <RegistrationApplicationModal open={applyModalOpen} eventTitle={event.title} user={user} isReapply={Boolean(lastClosedReg)} mode={applyMode} notice={applyNotice} submitting={actionBusy} formError={applyFormError} fieldErrors={applyFieldErrors} onClose={() => setApplyModalOpen(false)} onSubmit={handleApplyAttendee} /> : null}
      <CancelParticipationModal open={cancelConfirmOpen} eventTitle={event.title} busy={actionBusy} mode={cancelModalMode} onClose={() => setCancelConfirmOpen(false)} onConfirm={handleCancelRegistration} />
    </div>
  );
}
