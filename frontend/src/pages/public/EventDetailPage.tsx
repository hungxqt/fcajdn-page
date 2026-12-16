import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { Code2, ExternalLink, Shield, Video } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { CancelRegistrationModal } from '../../components/participations/CancelRegistrationModal';
import { EventBannerImage } from '../../components/events/EventBannerImage';
import { EventLiveInteractionSection } from '../../components/events/EventLiveInteractionSection';
import { EventLabPrerequisitesPreview } from '../../components/lab/EventLabPrerequisitesPreview';
import { EventVenueMapSection } from '../../components/events/EventVenueMapSection';
import { EventSponsorsSection } from '../../components/sponsors/EventSponsorsSection';
import { EventVolunteerSection } from '../../components/volunteers/EventVolunteerSection';
import { EventParticipationSidebar } from '../../components/events/EventParticipationSidebar';
import { ProgramTab } from '../../components/events/ProgramTab';
import { RegistrationApplicationModal } from '../../components/events/RegistrationApplicationModal';
import { SpeakerCard } from '../../components/events/SpeakerCard';
import { StickyRegisterBar } from '../../components/events/StickyRegisterBar';
import { APPLICATION_REVIEW_NOTICE, APPLY_TO_ATTEND, type ParticipationAction } from '../../components/events/attendeeApplicationCopy';
import { EventAnnouncementsTab } from '../../components/announcements/EventAnnouncementsTab';
import { EventFeedbackPanel } from '../../components/feedback/EventFeedbackPanel';
import { useAuth } from '../../context/AuthContext';
import { useEventStream, useEventStreamSubscriptions } from '../../hooks/useEventStream';
import { useRefreshCoordinator } from '../../hooks/useRefreshCoordinator';
import { ApiError, apiFetch, listEventAnnouncements, respondMyRsvpReconfirmation } from '../../lib/api';
import { buildRegistrationAttributionPayload, clearStoredAttribution } from '../../lib/attribution';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { isProfileIncompleteError, missingProfileItems, missingProfileLabels, profileRedirectPath } from '../../lib/profile';
import { attendeeDescription, attendeeKind, attendeeLabel } from '../../lib/myEvents';
import { loginPath } from '../../lib/redirect';
import { clearRegistrationDraft } from '../../lib/registrationDraft';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { RESOURCE_URL_MAX_LENGTH, toSafeHttpsHref } from '../../lib/validation';
import { AfterThisEventSection } from '../../components/events/AfterThisEventSection';
import type { AgendaItemView, EventView, IntakeAnswerInput, ListResponse, ParticipantAnnouncementView, PublicProgramItemView, RegistrationView, RsvpReconfirmationAction } from '../../types/api';

/** Upper bound of one `setTimeout` (2^31 - 1 ms). */
const MAX_TIMER_DELAY_MS = 2_147_483_647;

/** The event page with `apply=1`, so coming back from the profile page reopens the registration form. */
function resumeApplyPath(pathname: string, search: string): string {
  const params = new URLSearchParams(search);
  params.set('apply', '1');
  return `${pathname}?${params.toString()}`;
}

export function EventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  return <EventDetail key={eventId} eventId={eventId} />;
}

function EventDetail({ eventId }: { eventId?: string }) {
  const { user } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [programPage, setProgramPage] = useState(1);
  const [program, setProgram] = useState<ListResponse<PublicProgramItemView> | null>(null);
  const [agendaItems, setAgendaItems] = useState<AgendaItemView[]>([]);
  const [programLoading, setProgramLoading] = useState(false);
  const [programError, setProgramError] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [submittedApplication, setSubmittedApplication] = useState<{ registration: RegistrationView; userId: string } | null>(null);
  const confirmationRef = useRef<HTMLHeadingElement>(null);
  const [downloadingIcs, setDownloadingIcs] = useState(false);
  const downloadingIcsRef = useRef(false);
  const icsAbortRef = useRef<AbortController | null>(null);
  const [applyModalOpen, setApplyModalOpen] = useState(false);
  const [inlineAction, setInlineAction] = useState<HTMLElement | null>(null);
  const [offscreenAction, setOffscreenAction] = useState<HTMLElement | null>(null);
  const applicationOpener = useRef<HTMLElement | null>(null);
  const applicationFocusTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (!inlineAction || typeof IntersectionObserver === 'undefined') return;
    const rootStyle = getComputedStyle(document.documentElement);
    const headerHeight = rootStyle.getPropertyValue('--layout-header-height-mobile').trim() || '0px';
    let active = true;
    const observer = new IntersectionObserver(([entry]) => {
      if (!active || !entry) return;
      if (entry.isIntersecting && document.activeElement?.closest('[data-slot="sticky-register-bar"]')) {
        inlineAction.focus({ preventScroll: true });
      }
      setOffscreenAction(entry.isIntersecting ? null : inlineAction);
    }, { rootMargin: `-${headerHeight} 0px 0px`, threshold: 0 });
    observer.observe(inlineAction);
    return () => {
      active = false;
      observer.disconnect();
    };
  }, [inlineAction]);

  useEffect(() => () => window.clearTimeout(applicationFocusTimer.current), []);
  const [applyFormError, setApplyFormError] = useState<string | null>(null);
  const [applyFieldErrors, setApplyFieldErrors] = useState<Record<string, string>>({});
  const [applyMissingProfile, setApplyMissingProfile] = useState<string[] | null>(null);
  const [cancelConfirmOpen, setCancelConfirmOpen] = useState(false);
  const [releaseConfirmOpen, setReleaseConfirmOpen] = useState(false);
  const [lastClosedReg, setLastClosedReg] = useState<RegistrationView | null>(null);
  const [announcements, setAnnouncements] = useState<ListResponse<ParticipantAnnouncementView> | null>(null);
  const [announcementsPage, setAnnouncementsPage] = useState(1);
  const [announcementsLoading, setAnnouncementsLoading] = useState(false);
  const [announcementsError, setAnnouncementsError] = useState<string | null>(null);
  const [announcementsReloadNonce, setAnnouncementsReloadNonce] = useState(0);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const eventCoordinator = useRefreshCoordinator();
  const programCoordinator = useRefreshCoordinator();
  const announcementsCoordinator = useRefreshCoordinator();
  const eventRef = useRef(event);
  const programRef = useRef(program);
  const announcementsRef = useRef(announcements);
  useEffect(() => {
    eventRef.current = event;
  }, [event]);
  useEffect(() => {
    programRef.current = program;
  }, [program]);
  useEffect(() => {
    announcementsRef.current = announcements;
  }, [announcements]);
  const confirmation = submittedApplication?.userId === user?.id ? submittedApplication?.registration : null;

  useEffect(() => {
    if (!confirmation) return;
    // The dialog restores focus when it closes. Focus the result after its cleanup.
    const timer = window.setTimeout(() => confirmationRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [confirmation]);

  const viewerAttendee = event?.viewer?.attendee_participation ?? (event?.viewer?.participation?.type === 'attendee' ? event.viewer.participation : null);
  // A refresh may still show the previous application. Only the same ID can replace the POST result.
  const awaitingApplicationRefresh = Boolean(confirmation && viewerAttendee?.registration_id !== confirmation.id);
  const attendeeParticipation = awaitingApplicationRefresh ? null : viewerAttendee;
  const speakerForAnnouncements = event?.viewer?.speaker_participation ?? (event?.viewer?.participation?.type === 'speaker' ? event.viewer.participation : null);
  const hasConfirmedAttendee = attendeeParticipation?.status === 'registered';
  const isApprovedSpeakerForAnnouncements = speakerForAnnouncements?.status === 'approved';
  const isApprovedCoSpeaker =
    event?.viewer?.co_speaker_participation?.status === 'approved' ||
    (event?.viewer?.participation?.type === 'co_speaker' &&
      event?.viewer?.participation?.status === 'approved');
  const canAccessDirectory = Boolean(
    user &&
      event &&
      event.status !== 'draft' &&
      event.status !== 'cancelled' &&
      event.networking_directory_enabled &&
      (event.viewer?.can_manage ||
        Boolean(event.viewer?.staff_role) ||
        hasConfirmedAttendee ||
        isApprovedSpeakerForAnnouncements ||
        isApprovedCoSpeaker),
  );
  const canAccessAnnouncements = Boolean(
    user &&
      event &&
      (event.viewer?.can_manage ||
        hasConfirmedAttendee ||
        isApprovedSpeakerForAnnouncements),
  );
  const announcementsEventId = event?.id ?? null;

  const loadAnnouncementsNormal = useCallback(() => {
    if (!announcementsEventId || !canAccessAnnouncements) {
      announcementsCoordinator.cancelSilent();
      setAnnouncements(null);
      setAnnouncementsError(null);
      setAnnouncementsLoading(false);
      return;
    }
    const handle = announcementsCoordinator.beginNormal();
    setAnnouncementsLoading(true);
    setAnnouncementsError(null);
    void listEventAnnouncements(announcementsEventId, {
      page: announcementsPage,
      page_size: 20,
      signal: handle.signal,
    })
      .then((res) => {
        if (!handle.isCurrent()) return;
        setAnnouncements(res);
        setAnnouncementsError(null);
      })
      .catch((error) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        if (handle.isCurrent()) {
          setAnnouncementsError(getFriendlyErrorMessage(error));
        }
      })
      .finally(() => {
        const shouldClear = handle.isLatestNormal();
        handle.finish();
        if (shouldClear) setAnnouncementsLoading(false);
      });
  }, [announcementsEventId, canAccessAnnouncements, announcementsPage, announcementsCoordinator]);

  useEffect(() => {
    Promise.resolve().then(() => {
      loadAnnouncementsNormal();
    });
  }, [loadAnnouncementsNormal, announcementsReloadNonce]);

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

  // `nowMs` decides cancel, registration and feedback state. Re-read the clock once when the next
  // time boundary passes (one timer, no polling) and whenever the tab becomes visible again.
  const nextBoundaryMs = event
    ? [event.registration_closes_at, event.starts_at, event.ends_at]
      .map((iso) => (iso ? new Date(iso).getTime() : Number.NaN))
      .filter((ms) => Number.isFinite(ms) && ms > nowMs)
      .sort((a, b) => a - b)[0] ?? null
    : null;
  useEffect(() => {
    if (nextBoundaryMs === null) return undefined;
    // Browsers cap timeouts at ~24.8 days; a longer wait re-arms from the refreshed clock.
    const delay = Math.min(Math.max(0, nextBoundaryMs - Date.now()) + 50, MAX_TIMER_DELAY_MS);
    const timer = window.setTimeout(() => setNowMs(Date.now()), delay);
    return () => window.clearTimeout(timer);
  }, [nextBoundaryMs]);
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState !== 'hidden') setNowMs(Date.now());
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, []);

  const loadEvent = useCallback(async (retainError = false, silent = false) => {
    if (!eventId) return;
    if (silent && eventRef.current !== null) {
      eventCoordinator.requestSilent(async (handle) => {
        try {
          const loadedEvent = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, {
            signal: handle.signal,
          });
          if (!handle.isCurrent()) return;
          setEvent(loadedEvent);
          setLoadError(null);
          setNowMs(Date.now());
          if (user && !loadedEvent.viewer?.attendee_participation && loadedEvent.viewer?.participation?.type !== 'attendee') {
            apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
              query: { event_id: loadedEvent.id, sort: '-applied_at', page: 1, page_size: 1 },
              signal: handle.signal,
            })
              .then((response) => {
                if (!handle.isCurrent()) return;
                const latest = response.data[0] ?? null;
                setLastClosedReg(latest && ['rejected', 'cancelled', 'revoked'].includes(latest.status) ? latest : null);
              })
              .catch(() => {
                // Non-blocking background check retains existing lastClosedReg on failure.
              });
          }
        } catch {
          // Preserve existing UI during transient background refresh errors.
        }
      });
      return;
    }

    const handle = eventCoordinator.beginNormal();
    setLoading(true);
    if (!retainError) setLoadError(null);
    setLastClosedReg(null);
    try {
      const loadedEvent = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, {
        signal: handle.signal,
      });
      if (!handle.isCurrent()) return;
      setEvent(loadedEvent);
      setLoadError(null);
      setNowMs(Date.now());
      if (user && !loadedEvent.viewer?.attendee_participation && loadedEvent.viewer?.participation?.type !== 'attendee') {
        apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
          query: { event_id: loadedEvent.id, sort: '-applied_at', page: 1, page_size: 1 },
          signal: handle.signal,
        })
          .then((response) => {
            if (!handle.isCurrent()) return;
            const latest = response.data[0] ?? null;
            setLastClosedReg(latest && ['rejected', 'cancelled', 'revoked'].includes(latest.status) ? latest : null);
          })
          .catch(() => {
            if (handle.isCurrent()) setLastClosedReg(null);
          });
      }
    } catch (error) {
      if (!(error instanceof DOMException && error.name === 'AbortError') && handle.isCurrent()) {
        setLoadError(getFriendlyErrorMessage(error));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setLoading(false);
    }
  }, [eventId, eventCoordinator, user]);

  const loadProgram = useCallback(async (silent = false) => {
    if (!eventId) return;
    if (silent && programRef.current !== null) {
      programCoordinator.requestSilent(async (handle) => {
        try {
          const [programRes, agendaRes] = await Promise.all([
            apiFetch<ListResponse<PublicProgramItemView>>(`/api/v1/events/${encodeURIComponent(eventId)}/program`, {
              query: { page: programPage, page_size: 20 },
              signal: handle.signal,
            }),
            apiFetch<{ data: AgendaItemView[] }>(`/api/v1/events/${encodeURIComponent(eventId)}/agenda`, {
              signal: handle.signal,
            }).catch(() => ({ data: [] as AgendaItemView[] })),
          ]);
          if (!handle.isCurrent()) return;
          setProgram(programRes);
          setAgendaItems(agendaRes.data);
          setProgramError(null);
        } catch {
          // Preserve existing program view on silent failure.
        }
      });
      return;
    }

    const handle = programCoordinator.beginNormal();
    setProgramLoading(true);
    setProgramError(null);
    try {
      const [programRes, agendaRes] = await Promise.all([
        apiFetch<ListResponse<PublicProgramItemView>>(`/api/v1/events/${encodeURIComponent(eventId)}/program`, {
          query: { page: programPage, page_size: 20 },
          signal: handle.signal,
        }),
        apiFetch<{ data: AgendaItemView[] }>(`/api/v1/events/${encodeURIComponent(eventId)}/agenda`, {
          signal: handle.signal,
        }).catch(() => ({ data: [] as AgendaItemView[] })),
      ]);
      if (!handle.isCurrent()) return;
      setProgram(programRes);
      setAgendaItems(agendaRes.data);
      setProgramError(null);
    } catch (error) {
      if (!(error instanceof DOMException && error.name === 'AbortError') && handle.isCurrent()) {
        setProgramError(getFriendlyErrorMessage(error));
      }
    } finally {
      const shouldClear = handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setProgramLoading(false);
    }
  }, [eventId, programCoordinator, programPage]);

  const resolvedEventId = event?.id ?? eventId ?? '';

  const reloadAnnouncementsSilent = useCallback(() => {
    if (!announcementsEventId || !canAccessAnnouncements) return;
    if (announcementsRef.current === null) {
      loadAnnouncementsNormal();
      return;
    }
    const targetEventId = announcementsEventId;
    const targetPage = announcementsPage;
    announcementsCoordinator.requestSilent(async (handle) => {
      try {
        const res = await listEventAnnouncements(targetEventId, {
          page: targetPage,
          page_size: 20,
          signal: handle.signal,
        });
        if (!handle.isCurrent()) return;
        setAnnouncements(res);
        setAnnouncementsError(null);
      } catch {
        // Non-blocking background sync preserves announcements state.
      }
    });
  }, [announcementsCoordinator, announcementsEventId, announcementsPage, canAccessAnnouncements, loadAnnouncementsNormal]);

  useEventStreamSubscriptions({
    subscriptions: [
      {
        module: 'realtime.event_details',
        topics: resolvedEventId ? [`event:${resolvedEventId}:detail`] : [],
      },
      {
        module: 'realtime.event_resources',
        topics: resolvedEventId ? [`event:${resolvedEventId}:resources`] : [],
      },
      {
        module: 'realtime.attendee_registration',
        topics: ['me:registrations', 'me:tickets'],
        enabled: Boolean(user),
      },
      {
        module: 'realtime.speaker_proposals',
        topics: ['me:submissions'],
        enabled: Boolean(user),
      },
    ],
    enabled: Boolean(resolvedEventId),
    onEvent: () => void loadEvent(false, true),
    onResync: () => void loadEvent(false, true),
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:schedule`] : [],
    enabled: Boolean(resolvedEventId),
    onEvent: () => void loadProgram(true),
    onResync: () => void loadProgram(true),
  });

  useEventStream({
    module: 'realtime.announcements',
    topics: announcementsEventId ? [`event:${announcementsEventId}:announcements`] : [],
    enabled: Boolean(canAccessAnnouncements && announcementsEventId),
    onEvent: reloadAnnouncementsSilent,
    onResync: reloadAnnouncementsSilent,
  });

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

  const openApplyModal = useCallback(() => {
    if (awaitingApplicationRefresh) return;
    // 3.1 · 3: show what the profile is missing as soon as the form opens, not after submitting.
    const profile = user?.profile;
    const missing = profile && !profile.complete && profile.missing_fields.length > 0
      ? missingProfileLabels(profile.missing_fields)
      : null;
    applicationOpener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setApplyFormError(null); setApplyMissingProfile(missing);
    setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setApplyModalOpen(true);
  }, [awaitingApplicationRefresh, user]);

  // Back from the profile page (`?apply=1`): reopen the form with the saved draft, once.
  const resumeApply = new URLSearchParams(location.search).get('apply') === '1';
  const resumeReady = Boolean(resumeApply && event && user);
  useEffect(() => {
    if (!resumeReady) return undefined;
    let active = true;
    Promise.resolve().then(() => {
      if (!active) return;
      const params = new URLSearchParams(location.search);
      params.delete('apply');
      const query = params.toString();
      navigate({ pathname: location.pathname, search: query ? `?${query}` : '', hash: location.hash }, { replace: true });
      openApplyModal();
    });
    return () => { active = false; };
  }, [resumeReady, location.pathname, location.search, location.hash, navigate, openApplyModal]);

  const handleApplyAttendee = async ({
    reason,
    answers,
    selfReportedSource,
  }: {
    reason: string;
    answers: IntakeAnswerInput[];
    selfReportedSource?: string;
  }) => {
    if (!event || !user || actionBusy || awaitingApplicationRefresh) return;
    setApplyFormError(null); setApplyMissingProfile(null); setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setActionBusy(true);
    await eventCoordinator.runMutation(async () => {
      try {
        const attribution = buildRegistrationAttributionPayload(selfReportedSource);
        const registration = await apiFetch<RegistrationView>(`/api/v1/events/${encodeURIComponent(event.id)}/registrations`, {
          method: 'POST',
          body: {
            reason,
            ...(answers.length > 0 ? { answers } : {}),
            ...(attribution ? { attribution } : {}),
          },
        });
        clearRegistrationDraft(user.id, event.id);
        clearStoredAttribution();
        setApplyModalOpen(false);
        setSubmittedApplication({ registration, userId: user.id });
        await loadEvent();
      } catch (error) {
        if (isProfileIncompleteError(error)) {
          // Stay in the modal so the typed reason is kept; the user opens the profile form on purpose.
          setApplyMissingProfile(missingProfileItems(error));
        } else if (error instanceof ApiError && error.code === 'validation_failed') {
          setApplyFieldErrors(extractFieldErrors(error)); setApplyFormError(getFriendlyErrorMessage(error));
        } else if (error instanceof ApiError && error.code === 'invalid_intake_questions') {
          // Reload latest active questions while preserving user inputs inside the open modal.
          setApplyFormError(getFriendlyErrorMessage(error));
          void loadEvent();
        } else if (error instanceof ApiError && ['participation_conflict', 'already_registered', 'already_applied', 'event_full', 'application_limit_reached', 'event_not_open_for_registration', 'registration_revoked'].includes(error.code)) {
          setApplyModalOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent();
        } else setApplyFormError(getFriendlyErrorMessage(error));
      } finally { setActionBusy(false); }
    });
  };

  const handleCancelRegistration = async () => {
    if (!attendeeParticipation?.registration_id || actionBusy) return;
    const registrationId = attendeeParticipation.registration_id;
    setActionError(null); setActionSuccess(null); setActionBusy(true);
    await eventCoordinator.runMutation(async () => {
      try {
        const response = await apiFetch<RegistrationView>(`/api/v1/me/registrations/${encodeURIComponent(registrationId)}/cancel`, { method: 'POST' });
        setCancelConfirmOpen(false);
        setSubmittedApplication(null);
        setActionSuccess(response.registered_at ? 'Event registration canceled.' : 'Registration application withdrawn.');
        await loadEvent();
      } catch (error) { setCancelConfirmOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent(); }
      finally { setActionBusy(false); }
    });
  };

  const handleReconfirmAttendee = async (action: RsvpReconfirmationAction) => {
    if (!attendeeParticipation?.registration_id || actionBusy) return;
    const registrationId = attendeeParticipation.registration_id;
    setActionError(null); setActionSuccess(null); setActionBusy(true);
    await eventCoordinator.runMutation(async () => {
      try {
        const res = await respondMyRsvpReconfirmation(registrationId, action);
        setReleaseConfirmOpen(false);
        setActionSuccess(
          res.reconfirmation_status === 'confirmed'
            ? 'Attendance confirmed. Your QR ticket remains active.'
            : 'Seat released and QR ticket invalidated.',
        );
        await loadEvent();
      } catch (error) {
        setReleaseConfirmOpen(false);
        setActionError(getFriendlyErrorMessage(error));
        await loadEvent();
      } finally {
        setActionBusy(false);
      }
    });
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
  if (!event || (loadError && !confirmation)) return <Card><Alert tone="destructive">{loadError || 'Event could not be found.'}</Alert><Button className="ui-mt-6" onClick={() => void loadEvent()}>Reload</Button></Card>;

  const isPublished = event.status === 'published';
  const canExportIcs = ['published', 'completed', 'cancelled'].includes(event.status);
  const eventStarted = Date.parse(event.starts_at) <= nowMs;
  const registrationClosesAt = event.registration_window?.closes_at ?? event.registration_closes_at ?? event.starts_at;
  const registrationOpen = !eventStarted && Date.parse(registrationClosesAt) > nowMs && event.registration_window?.is_open !== false;
  const attendee = attendeeParticipation ?? confirmation;
  const attendeeStatus = attendee ? attendeeKind(attendee, isPublished && eventStarted) : null;
  const speakerParticipation = event.viewer?.speaker_participation ?? (event.viewer?.participation?.type === 'speaker' ? event.viewer.participation : null);
  const isRestricted = Boolean(event.viewer?.self_service_restricted);
  const hasLiveAttendee = attendeeStatus === 'pending' || attendeeStatus === 'registered' || attendeeStatus === 'expired';
  const hasActiveSpeaker = Boolean(
    speakerParticipation &&
      ['pending', 'revision_requested', 'approved'].includes(speakerParticipation.status),
  );
  const canAttend = isPublished && registrationOpen && !isRestricted && !hasLiveAttendee && !awaitingApplicationRefresh;
  const canSpeak = isPublished && event.speaker_application_window.is_open && !isRestricted && !hasActiveSpeaker;
  const eventEnded = event.status === 'completed' || new Date(event.ends_at).getTime() <= nowMs;
  const canAccessFeedback = Boolean(user) && hasConfirmedAttendee && ['published', 'completed'].includes(event.status) && eventEnded;
  const tabParam = new URLSearchParams(location.search).get('tab');
  const feedbackOnly = canAccessFeedback && tabParam === 'feedback';
  const announcementsOnly = canAccessAnnouncements && tabParam === 'announcements';
  const uniqueSpeakers = Array.from(new Map((program?.data ?? []).map((item) => [item.speaker.id, item.speaker])).values());
  const safeEventRecordingHref = toSafeHttpsHref(event.recording_url, RESOURCE_URL_MAX_LENGTH);
  const resourceTalks = (program?.data ?? [])
    .map((item) => ({
      item,
      recordingHref: toSafeHttpsHref(item.recording_url, RESOURCE_URL_MAX_LENGTH),
      repoHref: toSafeHttpsHref(item.repo_url, RESOURCE_URL_MAX_LENGTH),
    }))
    .filter((entry) => Boolean(entry.recordingHref || entry.repoHref));
  const showKnowledgeHub =
    event.status !== 'completed' &&
    Boolean(safeEventRecordingHref || event.recap_markdown?.trim() || resourceTalks.length > 0);

  const eventPath = `${location.pathname}${location.search}`;
  const attendeeCheckedIn = Boolean(attendeeParticipation?.checked_in);
  // Cancel is offered only on a published event, before it starts, and before check-in (UX-01, BUG-03).
  const canCancelAttendee = isPublished && !eventStarted && !attendeeCheckedIn && Boolean(attendeeParticipation?.registration_id) && !loadError;
  const speakerApproved = speakerParticipation?.status === 'approved';
  const ticketPath = `/me/events/${encodeURIComponent(event.id)}#ticket`;

  const canApply = canAttend && !speakerApproved;
  const canPropose = canSpeak && !attendeeStatus;
  const applyAgain = attendeeStatus === 'not_selected'
    || Boolean(lastClosedReg && lastClosedReg.closed_reason !== 'converted_to_speaker');
  const mobileStatus = isRestricted
    ? 'Access revoked'
    : attendeeStatus
      ? attendeeCheckedIn && attendeeStatus === 'registered' ? 'Checked in' : attendeeLabel(attendeeStatus)
      : speakerParticipation
        ? `Speaker proposal: ${speakerParticipation.status}`
        : canApply && canPropose ? 'Choose a role' : undefined;
  const speakerTicketPath = speakerApproved && speakerParticipation.submission_id
    ? `/me/submissions/${encodeURIComponent(speakerParticipation.submission_id)}` : null;
  let mobileAction: React.ReactNode = null;
  let observedAction: ParticipationAction | undefined;
  if (attendeeStatus === 'registered') {
    observedAction = 'attendee-ticket';
    mobileAction = <Button asChild size="lg"><Link to={ticketPath}>View ticket</Link></Button>;
  } else if (speakerTicketPath) {
    observedAction = 'speaker-ticket';
    mobileAction = <Button asChild size="lg"><Link to={speakerTicketPath}>View speaker ticket</Link></Button>;
  } else if (canApply) {
    observedAction = 'attendee';
    mobileAction = user
      ? <Button size="lg" loading={actionBusy} onClick={openApplyModal}>{applyAgain ? 'Apply again' : APPLY_TO_ATTEND}</Button>
      : <Button asChild size="lg"><Link to={loginPath(eventPath)}>{APPLY_TO_ATTEND}</Link></Button>;
  } else if (canPropose) {
    observedAction = 'speaker';
    mobileAction = user
      ? <Button asChild size="lg"><Link to={`/events/${event.id}/apply`}>{speakerParticipation ? 'Submit a new speaker proposal' : 'Submit a speaker proposal'}</Link></Button>
      : <Button asChild size="lg"><Link to={loginPath(eventPath)}>Sign in to participate</Link></Button>;
  }
  const isCompleted = event.status === 'completed';
  const hasMobileBar = !isCompleted && Boolean(mobileAction || mobileStatus);
  const showMobileBar = !mobileAction || Boolean(inlineAction && offscreenAction === inlineAction);
  const reviewNotice = observedAction === 'attendee' ? APPLICATION_REVIEW_NOTICE : undefined;

  const closeApplication = () => {
    setApplyModalOpen(false);
    const opener = applicationOpener.current;
    if (opener?.isConnected && !opener.closest('[inert]')) return;
    applicationFocusTimer.current = window.setTimeout(() => inlineAction?.focus(), 0);
  };

  const aboutSection = (
    <section aria-labelledby="event-description">
      <h2 id="event-description" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">About this event</h2>
      <SafeMarkdown content={event.description} />
    </section>
  );

  const secondarySections = (
    <>
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {!feedbackOnly && !announcementsOnly ? (
        <>
          {isCompleted ? (
            <AfterThisEventSection
              event={event}
              program={program}
              programLoading={programLoading}
              programError={programError}
              onRetryProgram={() => void loadProgram()}
              canAccessFeedback={canAccessFeedback}
              nowMs={nowMs}
              eventPath={eventPath}
            />
          ) : null}
          {!isCompleted && event.selection_criteria_note ? <section aria-labelledby="selection-criteria"><h2 id="selection-criteria" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">How applications are reviewed</h2><SafeMarkdown content={event.selection_criteria_note} /></section> : null}
          {!isCompleted ? aboutSection : null}
          <section aria-labelledby="event-agenda"><h2 id="event-agenda" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">Agenda</h2><ProgramTab eventId={event.id} eventStartsAt={event.starts_at} eventEndsAt={event.ends_at} program={program} agendaItems={agendaItems} loading={programLoading} error={programError} onRetry={() => void loadProgram()} onPageChange={setProgramPage} /></section>
          {!isCompleted || programLoading || uniqueSpeakers.length > 0 ? (
            <section aria-labelledby="event-speakers"><h2 id="event-speakers" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">Speakers</h2>{programLoading && !program ? <div className="h-24 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" /> : uniqueSpeakers.length ? <div className="grid ui-gap-4 sm:grid-cols-2">{uniqueSpeakers.map((speaker) => <SpeakerCard key={speaker.id} speaker={speaker} />)}</div> : <p className="ui-m-0 text-text-muted">The speakers will be announced soon.</p>}</section>
          ) : null}
          {!isCompleted ? <EventSponsorsSection eventId={event.id} variant="full" /> : null}
          <EventVolunteerSection
            eventId={event.id}
            eventStatus={event.status}
            eventStartsAt={event.starts_at}
            locationPathWithSearch={eventPath}
            isAuthenticated={Boolean(user)}
          />
          {showKnowledgeHub ? (
            <section aria-labelledby="event-knowledge-hub" data-slot="event-knowledge-hub">
              <h2 id="event-knowledge-hub" className="ui-mb-4 text-lg font-semibold tracking-heading text-text-strong">
                Event recap &amp; recordings
              </h2>
              <div className="ui-flex ui-flex-col ui-gap-4">
                {safeEventRecordingHref ? (
                  <div>
                    <a
                      href={safeEventRecordingHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-2 rounded-sm border border-solid border-border-hairline bg-surface-base px-4 py-2 text-sm font-medium text-text-strong no-underline hover:border-border-strong hover:underline"
                    >
                      <Video size={16} aria-hidden="true" />
                      Watch event recording
                      <ExternalLink size={14} aria-hidden="true" />
                    </a>
                  </div>
                ) : null}
                {event.recap_markdown?.trim() ? (
                  <Card>
                    <SafeMarkdown content={event.recap_markdown} />
                  </Card>
                ) : null}
                {resourceTalks.length > 0 ? (
                  <Card>
                    <h3 className="ui-m-0 ui-mb-3 text-base font-semibold text-text-strong">
                      Session materials
                    </h3>
                    <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0">
                      {resourceTalks.map(({ item, recordingHref, repoHref }) => (
                        <li
                          key={item.submission_id}
                          className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 py-3 first:pt-0 last:pb-0"
                        >
                          <div className="min-w-0">
                            <div className="font-medium text-text-strong">{item.topic_title}</div>
                            <div className="text-xs text-text-subtle">{item.speaker.name}</div>
                          </div>
                          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3">
                            {recordingHref ? (
                              <a
                                href={recordingHref}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                              >
                                <Video size={14} aria-hidden="true" />
                                Recording
                                <ExternalLink size={12} aria-hidden="true" />
                              </a>
                            ) : null}
                            {repoHref ? (
                              <a
                                href={repoHref}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="inline-flex items-center gap-1.5 text-sm font-medium text-text-strong underline underline-offset-4"
                              >
                                <Code2 size={14} aria-hidden="true" />
                                Repository
                                <ExternalLink size={12} aria-hidden="true" />
                              </a>
                            ) : null}
                          </div>
                        </li>
                      ))}
                    </ul>
                  </Card>
                ) : null}
              </div>
            </section>
          ) : null}
          <EventLabPrerequisitesPreview eventId={event.id} />
          <EventVenueMapSection eventId={event.id} />
          {canAccessDirectory ? (
            <section aria-labelledby="event-directory-callout">
              <Card>
                <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                  <div className="flex flex-col gap-1">
                    <h2
                      id="event-directory-callout"
                      className="ui-m-0 text-base font-semibold text-text-strong"
                    >
                      Attendee Networking Directory
                    </h2>
                    <p className="ui-m-0 text-sm text-text-muted">
                      Connect with fellow confirmed participants and speakers who opted in for this event.
                    </p>
                  </div>
                  <Button asChild variant="outline" size="md">
                    <Link to={`/events/${encodeURIComponent(event.id)}/directory`}>
                      Open networking directory
                    </Link>
                  </Button>
                </div>
              </Card>
            </section>
          ) : null}
          <EventLiveInteractionSection
            eventId={event.id}
            eventStatus={event.status}
            qaEnabled={event.qa_enabled ?? true}
            qaRequireCheckIn={event.qa_require_check_in ?? false}
            programItems={program?.data}
            locationPathWithSearch={`${location.pathname}${location.search}`}
          />
        </>
      ) : null}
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
      {canAccessFeedback && (!isCompleted || feedbackOnly) && (!feedbackOnly || program) && !announcementsOnly ? <section aria-labelledby="event-feedback"><div className="ui-mb-4 ui-flex ui-items-center ui-justify-between ui-gap-3"><h2 id="event-feedback" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">Event and session feedback</h2><div role="tablist" aria-label="Event feedback"><Button role="tab" aria-selected="true" variant="secondary">Event feedback</Button></div></div><EventFeedbackPanel eventId={event.id} programItems={program?.data} currentUserId={user?.id ?? null} /></section> : null}
    </>
  );

  return (
    <div
      data-slot="event-detail-page"
      className="mx-auto grid w-full max-w-(--layout-container-max) grid-cols-1 ui-gap-6 pt-7 lg:grid-cols-12"
    >
      <header className="min-w-0 ui-flex ui-flex-col ui-gap-4 lg:col-span-7">
        {event.viewer?.can_manage && user?.role === 'admin' ? <div className="ui-flex ui-justify-end"><Button asChild variant="outline" size="sm"><Link to={`/admin/events/${event.id}`}><Shield className="size-ext-16" aria-hidden="true" />Manage event</Link></Button></div> : null}
        <div className="wave5-parallax-wrapper rounded-md">
          <div className="wave5-parallax-layer">
            <EventBannerImage banner={event.banner} eventTitle={event.title} decorative eventStatus={event.status} rounded />
          </div>
        </div>
        {event.status !== 'published' ? <div className="ui-flex ui-flex-wrap ui-gap-2"><Badge tone="outline">{event.status === 'completed' ? 'Completed' : event.status === 'cancelled' ? 'Canceled' : 'Draft'}</Badge></div> : null}
        <h1 className="ui-m-0 break-words text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{event.title}</h1>
        {event.series || event.topic_tags?.length ? (
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            {event.series ? (
              <Link
                to={`/series/${encodeURIComponent(event.series.slug)}`}
                className="no-underline"
              >
                <Badge tone="ink">Series: {event.series.title}</Badge>
              </Link>
            ) : null}
            {(event.topic_tags ?? []).map((tag) => (
              <Link
                key={tag}
                to={`/events?tag=${encodeURIComponent(tag)}`}
                className="no-underline"
              >
                <Badge tone="outline">#{tag}</Badge>
              </Link>
            ))}
          </div>
        ) : null}
        {confirmation && attendeeStatus ? (
          <section aria-labelledby="application-confirmation-title">
            <Card className="ui-flex ui-flex-col ui-gap-3">
              <h2
                id="application-confirmation-title"
                ref={confirmationRef}
                tabIndex={-1}
                aria-describedby="application-confirmation-details"
                className="ui-m-0 scroll-mt-[calc(var(--layout-header-height)+var(--spacing-4))] text-lg font-semibold text-text-strong focus-visible:shadow-focus"
              >
                Application submitted
              </h2>
              <p id="application-confirmation-details" className="ui-m-0 wrap-anywhere text-sm text-text-muted">
                <strong className="text-text-strong">{confirmation.event.title}</strong>
                {' · '}{attendeeLabel(attendeeStatus)}.
                {attendeeStatus === 'pending' ? ' You don’t have a ticket yet.' : null}
                {attendeeStatus === 'registered' ? ' View your ticket in My events.' : null}
                {attendeeStatus === 'expired' ? ` ${attendeeDescription(attendeeStatus)}` : null}
              </p>
              <div>
                <Button asChild>
                  <Link to={`/me/events/${encodeURIComponent(confirmation.event.id)}`}>View my application</Link>
                </Button>
              </div>
            </Card>
          </section>
        ) : null}
        {loadError || awaitingApplicationRefresh ? (
          <Alert
            tone={loadError ? 'destructive' : 'info'}
            action={
              <Button variant="outline" loading={loading} onClick={() => void loadEvent(true)}>
                Retry event details
              </Button>
            }
          >
            {loadError ? 'Could not refresh event details.' : loading ? 'Refreshing event details…' : 'Your application hasn’t appeared in the event details yet.'}
          </Alert>
        ) : null}
        {isCompleted && !feedbackOnly && !announcementsOnly ? aboutSection : null}
      </header>

      <div className={isCompleted ? 'min-w-0 lg:col-span-5 lg:col-start-8 lg:row-start-1' : 'min-w-0 lg:col-span-5 lg:col-start-8 lg:row-span-6 lg:row-start-1'}>
        <EventParticipationSidebar
          event={event} user={user} locationPathWithSearch={eventPath}
          canExportIcs={canExportIcs} downloadingIcs={downloadingIcs} canCancel={canCancelAttendee}
          canAttend={canAttend} canSpeak={canSpeak} actionBusy={actionBusy}
          attendee={attendeeStatus} speaker={speakerParticipation} lastClosedReg={lastClosedReg} checkedIn={attendeeCheckedIn}
          isRestricted={isRestricted} viewerRestriction={event.viewer?.restriction ?? null}
          reconfirmStatus={attendeeParticipation?.reconfirmation_status ?? null}
          canReconfirm={Boolean(attendeeParticipation?.can_reconfirm)}
          reconfirmationDeadlineAt={attendeeParticipation?.reconfirmation_auto_release_deadline_at ?? null}
          observedAction={observedAction} onActionElement={setInlineAction}
          onDownloadIcs={handleDownloadIcs} onOpenApplyModal={openApplyModal}
          onCancelAttendee={() => setCancelConfirmOpen(true)}
          onConfirmSeat={() => void handleReconfirmAttendee('confirm')}
          onReleaseSeat={() => setReleaseConfirmOpen(true)}
        />
      </div>

      <div className={isCompleted ? 'min-w-0 ui-flex ui-flex-col ui-gap-6 lg:col-span-12' : 'min-w-0 ui-flex ui-flex-col ui-gap-6 lg:col-span-7'}>
        {event.status === 'cancelled' ? <Alert tone="destructive" title="Event canceled">{event.cancellation_reason || 'The organizers canceled this event.'}</Alert> : null}
        {secondarySections}
      </div>

      {hasMobileBar ? (
        <StickyRegisterBar
          visible={showMobileBar}
          status={mobileStatus}
          reviewNotice={reviewNotice}
          description={attendeeStatus === 'expired' && !isRestricted ? attendeeDescription(attendeeStatus) : undefined}
        >
          {mobileAction}
        </StickyRegisterBar>
      ) : null}
      {applyModalOpen && user ? <RegistrationApplicationModal key={user.id} open={applyModalOpen} eventTitle={event.title} user={user} questions={event.intake_questions ?? []} draftKey={event.id} isReapply={Boolean(attendeeParticipation?.status === 'rejected' || lastClosedReg?.status === 'cancelled' || lastClosedReg?.status === 'rejected')} submitting={actionBusy} formError={applyFormError} fieldErrors={applyFieldErrors} missingProfileItems={applyMissingProfile} onUpdateProfile={() => navigate(profileRedirectPath(resumeApplyPath(location.pathname, location.search)))} onClose={closeApplication} onSubmit={handleApplyAttendee} /> : null}
      <CancelRegistrationModal
        open={cancelConfirmOpen}
        eventTitle={event.title}
        mode={attendeeStatus === 'registered' ? 'registered' : 'pending'}
        applicationWindowClosed={!registrationOpen}
        busy={actionBusy}
        onClose={() => setCancelConfirmOpen(false)}
        onConfirm={handleCancelRegistration}
      />
      <ConfirmDialog
        open={releaseConfirmOpen}
        title="Release your RSVP seat?"
        description={`Releasing your seat for ${event.title} cancels your registration and invalidates your QR ticket so another applicant can attend.`}
        confirmLabel="Release my seat"
        cancelLabel="Keep my seat"
        destructive
        busy={actionBusy}
        onConfirm={() => void handleReconfirmAttendee('release')}
        onCancel={() => {
          if (!actionBusy) setReleaseConfirmOpen(false);
        }}
      />
    </div>
  );
}
