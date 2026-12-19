import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  CalendarCheck,
  CalendarClock,
  CalendarX,
  CircleCheck,
  CircleX,
  Clock,
  FilePen,
  Radio,
  Shield,
  type LucideIcon,
} from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { CancelRegistrationModal } from '../../components/participations/CancelRegistrationModal';
import { EventBannerImage } from '../../components/events/EventBannerImage';
import { EventLiveInteractionSection } from '../../components/events/EventLiveInteractionSection';
import { useEventMaterialRows } from '../../components/events/useEventMaterialRows';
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
import { useRealtime } from '../../context/RealtimeContext';
import { useEventStream, useEventStreamSubscriptions } from '../../hooks/useEventStream';
import { useRefreshCoordinator } from '../../hooks/useRefreshCoordinator';
import { ApiError, apiFetch, listEventAnnouncements, respondMyRsvpReconfirmation } from '../../lib/api';
import { visibleOnlineUrl } from '../../lib/onlineAccess';
import { buildRegistrationAttributionPayload, clearStoredAttribution } from '../../lib/attribution';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { EVENT_FEEDBACK_ID, EVENT_FEEDBACK_HASH } from '../../lib/eventQr';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  calendarAction,
  eventStatusDescriptor,
  eventTimeline,
  liveFeatureAvailability,
  nextTimelineBoundaryMs,
  type EventStatusKind,
} from '../../lib/eventLifecycle';
import { submissionStatusLabel } from '../../lib/format';
import { isProfileIncompleteError, missingProfileItems, missingProfileLabels, profileRedirectPath } from '../../lib/profile';
import { attendeeDescription, attendeeKind, attendeeLabel } from '../../lib/myEvents';
import { loginPath } from '../../lib/redirect';
import { clearRegistrationDraft } from '../../lib/registrationDraft';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { AfterThisEventSection } from '../../components/events/AfterThisEventSection';
import type { AgendaItemView, EventView, IntakeAnswerInput, ListResponse, ParticipantAnnouncementView, PublicProgramItemView, PublicSpeakerView, RegistrationView, RsvpReconfirmationAction } from '../../types/api';

/** Upper bound of one `setTimeout` (2^31 - 1 ms). */
const MAX_TIMER_DELAY_MS = 2_147_483_647;

/** A returning tab re-reads the event when its copy is older than this and live updates are off. */
const REVALIDATE_AFTER_MS = 30_000;

const STATUS_ICONS: Record<EventStatusKind, LucideIcon> = {
  draft: FilePen,
  upcoming: CalendarClock,
  registration_open: CalendarCheck,
  registration_closed: CalendarX,
  starting_soon: Clock,
  live: Radio,
  ended: CircleCheck,
  completed: CircleCheck,
  cancelled: CircleX,
};

/** Primary speakers and co-speakers of the program, each once, in program order. */
function programSpeakers(items: PublicProgramItemView[]): PublicSpeakerView[] {
  const speakers = new Map<string, PublicSpeakerView>();
  for (const item of items) {
    for (const speaker of [item.speaker, ...(item.co_speakers ?? [])]) {
      if (!speakers.has(speaker.id)) speakers.set(speaker.id, speaker);
    }
  }
  return [...speakers.values()];
}

/** Published materials (slides, recordings, recap) before the hub that replaces them after the event. */
function EventMaterialsSection({
  event,
  program,
  eventPath,
}: {
  event: EventView;
  program: ListResponse<PublicProgramItemView> | null;
  eventPath: string;
}) {
  const { rows, slideDownloadError } = useEventMaterialRows({ event, program, eventPath });
  if (rows.length === 0 && !slideDownloadError) return null;
  return (
    <section aria-labelledby="event-materials-heading" data-slot="event-materials">
      <h2 id="event-materials-heading" className="ui-m-0 ui-mb-3 text-lg font-semibold tracking-heading text-text-strong">
        Event materials
      </h2>
      {slideDownloadError ? <Alert tone="destructive" className="ui-mb-3">{slideDownloadError}</Alert> : null}
      {rows.length > 0 ? (
        <ul className="ui-m-0 list-none divide-y divide-border-hairline border-0 border-y border-solid border-border-hairline p-0">
          {rows}
        </ul>
      ) : null}
    </section>
  );
}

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
  const { user, loading: authLoading } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const feedbackAnchorRef = useRef<HTMLElement>(null);
  const scrolledToFeedback = useRef(false);
  const feedbackHash = location.hash === EVENT_FEEDBACK_HASH;
  const searchParams = new URLSearchParams(location.search);
  const resumeFeedback = searchParams.get('feedback') === '1';
  const tabParam = searchParams.get('tab');
  const scrollToFeedback = useCallback(() => {
    const anchor = feedbackAnchorRef.current;
    if (scrolledToFeedback.current || !anchor?.scrollIntoView) return;
    scrolledToFeedback.current = true;
    anchor.scrollIntoView({ block: 'start' });
  }, []);

  useEffect(() => {
    if (!feedbackHash) scrolledToFeedback.current = false;
  }, [feedbackHash]);

  useEffect(() => {
    if (!resumeFeedback) return;
    const params = new URLSearchParams(location.search);
    params.delete('feedback');
    navigate(
      { pathname: location.pathname, search: params.toString(), hash: EVENT_FEEDBACK_HASH },
      { replace: true },
    );
  }, [resumeFeedback, location.pathname, location.search, navigate]);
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
  const lastLoadedAtRef = useRef(0);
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

  // `nowMs` decides the phase, registration, live features and feedback. Re-read the clock once
  // when the next time boundary passes (one timer, no polling) and whenever the tab returns.
  const nextBoundaryMs = event ? nextTimelineBoundaryMs(event, nowMs) : null;
  useEffect(() => {
    if (nextBoundaryMs === null) return undefined;
    // Browsers cap timeouts at ~24.8 days; a longer wait re-arms from the refreshed clock.
    const delay = Math.min(Math.max(0, nextBoundaryMs - Date.now()) + 50, MAX_TIMER_DELAY_MS);
    const timer = window.setTimeout(() => setNowMs(Date.now()), delay);
    return () => window.clearTimeout(timer);
  }, [nextBoundaryMs]);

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
          lastLoadedAtRef.current = Date.now();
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
      lastLoadedAtRef.current = Date.now();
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
      setAgendaItems(Array.isArray(agendaRes.data) ? agendaRes.data : []);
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

  // Live updates arrive over SSE. When they are off or not connected, a tab that comes back
  // re-reads the event so organizer changes (feature switches, schedule) show without a reload.
  const { status: realtimeStatus, isModuleEnabled } = useRealtime();
  const detailsSyncedLive = realtimeStatus === 'live' && isModuleEnabled('realtime.event_details');
  const revalidateRef = useRef({ detailsSyncedLive, loadEvent, loadProgram });
  useEffect(() => {
    revalidateRef.current = { detailsSyncedLive, loadEvent, loadProgram };
  }, [detailsSyncedLive, loadEvent, loadProgram]);
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === 'hidden') return;
      setNowMs(Date.now());
      const latest = revalidateRef.current;
      if (latest.detailsSyncedLive || Date.now() - lastLoadedAtRef.current < REVALIDATE_AFTER_MS) return;
      void latest.loadEvent(false, true);
      void latest.loadProgram(true);
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, []);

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
    // Show fields that need updating as soon as the form opens.
    const profile = user?.profile;
    const missing = profile && !profile.complete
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

  const timeline = event ? eventTimeline(event, nowMs) : null;
  const canAccessFeedback = Boolean(
    user && event && hasConfirmedAttendee &&
    ['published', 'completed'].includes(event.status) && timeline?.ended,
  );
  const programSettled = Boolean(program || programError);
  const feedbackPageReady = Boolean(event && (!loadError || confirmation));
  useEffect(() => {
    if (feedbackHash && feedbackPageReady && !authLoading && programSettled && (!canAccessFeedback || !program)) {
      scrollToFeedback();
    }
  }, [feedbackHash, feedbackPageReady, authLoading, programSettled, canAccessFeedback, program, scrollToFeedback]);

  if (loading && !event) return (
    <div className="event-detail-layout mx-auto w-full max-w-(--layout-container-max) pt-7" aria-label="Loading event details" data-slot="event-detail-loading">
      <div className="event-detail-header ui-flex ui-flex-col ui-gap-4">
        <div className="h-8 w-1/3 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        <div className="h-16 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
      </div>
      <div className="event-detail-overview h-40 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
      <div className="event-detail-sidebar h-80 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
    </div>
  );
  if (!event || !timeline || (loadError && !confirmation)) return <Card><Alert tone="destructive">{loadError || 'Event could not be found.'}</Alert><Button className="ui-mt-6" onClick={() => void loadEvent()}>Reload</Button></Card>;

  // Publish status, registration state and event phase are separate inputs; every section reads
  // them from the same timeline instead of re-deriving them from `event.status`.
  const { phase } = timeline;
  const statusDescriptor = eventStatusDescriptor(event, timeline);
  const StatusIcon = STATUS_ICONS[statusDescriptor.kind];
  const liveAvailability = liveFeatureAvailability(event, timeline);
  const calendar = calendarAction(timeline);
  const isPublished = event.status === 'published';
  const eventStarted = timeline.started;
  const eventEnded = timeline.ended;
  const beforeStart = phase === 'upcoming';
  const announcesSoon = phase === 'draft' || phase === 'upcoming';
  const attendee = attendeeParticipation ?? confirmation;
  const attendeeStatus = attendee ? attendeeKind(attendee, isPublished && eventStarted) : null;
  const speakerParticipation = event.viewer?.speaker_participation ?? (event.viewer?.participation?.type === 'speaker' ? event.viewer.participation : null);
  const isRestricted = Boolean(event.viewer?.self_service_restricted);
  const hasLiveAttendee = attendeeStatus === 'pending' || attendeeStatus === 'registered' || attendeeStatus === 'expired';
  const hasActiveSpeaker = Boolean(
    speakerParticipation &&
      ['pending', 'revision_requested', 'approved'].includes(speakerParticipation.status),
  );
  const canAttend = isPublished && timeline.registration === 'open' && !isRestricted && !hasLiveAttendee && !awaitingApplicationRefresh;
  const canSpeak = timeline.speakerProposalsOpen && !isRestricted && !hasActiveSpeaker;
  const feedbackOnly = feedbackHash || resumeFeedback || (canAccessFeedback && tabParam === 'feedback');
  const announcementsOnly = canAccessAnnouncements && tabParam === 'announcements';
  const focusedView = feedbackOnly || announcementsOnly;
  const speakers = programSpeakers(program?.data ?? []);
  const programPending = programLoading && !program;

  const eventPath = `${location.pathname}${location.search}`;
  const attendeeCheckedIn = Boolean(attendeeParticipation?.checked_in);
  // Cancel is offered only on a published event, before it starts, and before check-in (UX-01, BUG-03).
  const canCancelAttendee = isPublished && !eventStarted && !attendeeCheckedIn && Boolean(attendeeParticipation?.registration_id) && !loadError;
  const speakerApproved = speakerParticipation?.status === 'approved';
  const ticketPath = `/me/events/${encodeURIComponent(event.id)}#ticket`;
  const applyPath = `/events/${encodeURIComponent(event.id)}/apply`;
  const onlineJoinHref = timeline.liveWindowOpen ? visibleOnlineUrl(event) : null;

  const canApply = canAttend && !speakerApproved;
  const canPropose = canSpeak && !attendeeStatus;
  const applyAgain = attendeeStatus === 'not_selected'
    || Boolean(lastClosedReg && lastClosedReg.closed_reason !== 'converted_to_speaker');
  const mobileStatus = isRestricted
    ? 'Access revoked'
    : attendeeStatus
      ? attendeeCheckedIn && attendeeStatus === 'registered' ? 'Checked in' : attendeeLabel(attendeeStatus)
      : speakerParticipation
        ? `Speaker proposal: ${submissionStatusLabel(speakerParticipation.effective_status || speakerParticipation.status)}`
        : canApply && canPropose ? 'Choose a role' : undefined;
  const speakerTicketPath = speakerApproved && speakerParticipation?.submission_id
    ? `/me/submissions/${encodeURIComponent(speakerParticipation.submission_id)}` : null;
  // The strongest action across both roles. The sticky bar shows it only while the same action
  // in the sidebar (`observedAction`) is out of view.
  let mobileAction: React.ReactNode = null;
  let observedAction: ParticipationAction | undefined;
  if (onlineJoinHref && !(attendeeStatus === 'registered' && event.location.type === 'hybrid')) {
    observedAction = 'join-online';
    mobileAction = <Button asChild size="lg"><a href={onlineJoinHref} target="_blank" rel="noopener noreferrer">Join online</a></Button>;
  } else if (attendeeStatus === 'registered' && !eventEnded) {
    observedAction = 'attendee-ticket';
    mobileAction = <Button asChild size="lg"><Link to={ticketPath}>View ticket</Link></Button>;
  } else if (speakerTicketPath && !eventEnded) {
    observedAction = 'speaker-ticket';
    mobileAction = <Button asChild size="lg"><Link to={speakerTicketPath}>View speaker ticket</Link></Button>;
  } else if (canApply) {
    observedAction = 'attendee';
    mobileAction = user
      ? <Button size="lg" loading={actionBusy} onClick={openApplyModal}>{applyAgain ? 'Apply again' : APPLY_TO_ATTEND}</Button>
      : <Button asChild size="lg"><Link to={loginPath(eventPath)}>{APPLY_TO_ATTEND}</Link></Button>;
  } else if (canPropose) {
    observedAction = 'speaker';
    mobileAction = (
      <Button asChild size="lg">
        <Link to={user ? applyPath : loginPath(applyPath)}>{speakerParticipation ? 'Submit a new speaker proposal' : 'Submit a speaker proposal'}</Link>
      </Button>
    );
  }
  const hasMobileBar = (phase === 'upcoming' || phase === 'live') && !focusedView && Boolean(mobileAction || mobileStatus);
  const showMobileBar = !mobileAction || Boolean(inlineAction && offscreenAction === inlineAction);
  const reviewNotice = observedAction === 'attendee' ? APPLICATION_REVIEW_NOTICE : undefined;

  const closeApplication = () => {
    setApplyModalOpen(false);
    const opener = applicationOpener.current;
    if (opener?.isConnected && !opener.closest('[inert]')) return;
    applicationFocusTimer.current = window.setTimeout(() => inlineAction?.focus(), 0);
  };

  // Once an event is over, an empty agenda or speaker list will never be "announced soon".
  const hasAgendaContent = agendaItems.length > 0 || (program?.data.length ?? 0) > 0;
  const showAgenda = hasAgendaContent || programPending || Boolean(programError) || announcesSoon;
  const showSpeakers = speakers.length > 0 || programPending || announcesSoon;
  const showLiveInteraction = liveAvailability.qa !== 'off' || liveAvailability.polls !== 'off' || liveAvailability.engagement;

  const sectionHeading = 'ui-m-0 ui-mb-3 text-lg font-semibold tracking-heading text-text-strong';

  const announcementsSection = canAccessAnnouncements && phase !== 'draft' && (announcementsOnly || (announcements?.meta.total_items ?? 0) > 0 || Boolean(announcementsError)) ? (
    <section aria-labelledby="event-announcements" data-slot="event-announcements">
      <div className="ui-mb-3 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <h2 id="event-announcements" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          Event announcements{announcements?.meta.total_items ? ` (${announcements.meta.total_items})` : ''}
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
  ) : null;

  const directorySection = canAccessDirectory ? (
    <section aria-labelledby="event-directory-callout" className="ui-flex ui-flex-col ui-gap-3 sm:flex-row sm:items-center sm:justify-between" data-slot="event-directory">
      <div className="ui-flex ui-flex-col ui-gap-1">
        <h2 id="event-directory-callout" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          Attendee networking directory
        </h2>
        <p className="ui-m-0 text-sm text-text-muted">
          Connect with confirmed participants and speakers who opted in for this event.
        </p>
      </div>
      <Button asChild variant="outline">
        <Link to={`/events/${encodeURIComponent(event.id)}/directory`}>Open networking directory</Link>
      </Button>
    </section>
  ) : null;

  const liveSection = showLiveInteraction ? (
    <EventLiveInteractionSection
      eventId={event.id}
      availability={liveAvailability}
      qaRequireCheckIn={event.qa_require_check_in}
      programItems={program?.data}
      locationPathWithSearch={eventPath}
    />
  ) : null;

  let phaseSections: ReactNode = null;
  if (phase === 'upcoming' || phase === 'live') {
    phaseSections = (
      <>
        {announcementsSection}
        {liveSection}
        <EventMaterialsSection event={event} program={program} eventPath={eventPath} />
        <EventLabPrerequisitesPreview eventId={event.id} />
        <EventVenueMapSection eventId={event.id} />
        {directorySection}
        <EventVolunteerSection
          eventId={event.id}
          eventStatus={event.status}
          eventStartsAt={event.starts_at}
          locationPathWithSearch={eventPath}
          isAuthenticated={Boolean(user)}
        />
        <EventSponsorsSection eventId={event.id} variant="full" />
      </>
    );
  } else if (phase === 'ended') {
    phaseSections = (
      <>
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
        {liveSection}
        {announcementsSection}
        {directorySection}
        <EventSponsorsSection eventId={event.id} variant="recap" />
      </>
    );
  } else if (phase === 'cancelled') {
    phaseSections = announcementsSection;
  }

  const feedbackUnavailable = phase === 'cancelled'
    ? 'This event was canceled, so feedback is not accepted.'
    : !eventEnded
      ? 'Feedback opens as soon as the event ends.'
      : !user
        ? 'Sign in to leave feedback for this event.'
        : 'Only attendees with a confirmed spot can submit feedback for this event.';

  const focusedContent = feedbackOnly ? (
    <div className="ui-flex ui-flex-col ui-gap-4" data-slot="event-feedback-view">
      <Link
        to={`/events/${encodeURIComponent(event.id)}`}
        className="ui-inline-flex min-h-control-lg w-fit ui-items-center ui-gap-2 text-sm font-medium text-text-muted no-underline hover:text-text-strong hover:underline"
      >
        <ArrowLeft className="size-ext-16" aria-hidden="true" />
        Back to event
      </Link>
      <section
        ref={feedbackAnchorRef}
        id={EVENT_FEEDBACK_ID}
        aria-label="Event feedback"
        className="event-feedback-anchor"
      >
        {authLoading || !programSettled ? (
          <Card><LoadingState label="Loading feedback form…" /></Card>
        ) : !canAccessFeedback ? (
          <Card>
            <h2 className="section-title">Event feedback</h2>
            <Alert tone="info">{feedbackUnavailable}</Alert>
            {!user && eventEnded && phase !== 'cancelled' ? (
              <Button asChild className="mt-4">
                <Link to={loginPath(`/events/${encodeURIComponent(event.id)}?feedback=1`)}>Sign in</Link>
              </Button>
            ) : null}
          </Card>
        ) : program ? (
          <EventFeedbackPanel
            key={user?.id}
            eventId={event.id}
            programItems={program.data}
            currentUserId={user?.id ?? null}
            onReady={feedbackHash ? scrollToFeedback : undefined}
          />
        ) : (
          <Card>
            <Alert
              tone="destructive"
              title="Could not load the event program"
              action={<Button size="sm" variant="secondary" onClick={() => void loadProgram()}>Try again</Button>}
            >
              {programError}
            </Alert>
          </Card>
        )}
      </section>
    </div>
  ) : announcementsOnly ? announcementsSection : null;

  return (
    <div
      data-slot="event-detail-page"
      data-phase={phase}
      className="event-detail-layout mx-auto w-full max-w-(--layout-container-max) pt-7"
    >
      <header className="event-detail-header ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <Link
            to="/events"
            className="ui-inline-flex min-h-control-lg ui-items-center ui-gap-2 rounded-sm text-sm font-medium text-text-muted no-underline hover:text-text-strong hover:underline focus-visible:shadow-focus focus-visible:outline-hidden"
          >
            <ArrowLeft className="size-ext-16" aria-hidden="true" />
            Back to all events
          </Link>
          {event.viewer?.can_manage && user?.role === 'admin' ? <Button asChild variant="outline" size="sm"><Link to={`/admin/events/${event.id}`}><Shield className="size-ext-16" aria-hidden="true" />Manage event</Link></Button> : null}
        </div>
        <div className="ui-flex ui-flex-col ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <Badge tone={statusDescriptor.tone} data-slot="event-status" data-status={statusDescriptor.kind}>
              <StatusIcon className="size-ext-16 shrink-0" aria-hidden="true" />
              {statusDescriptor.label}
            </Badge>
          </div>
          <h1 className="ui-m-0 break-words text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{event.title}</h1>
          {event.series || event.topic_tags?.length ? (
            <ul className="ui-m-0 ui-flex ui-flex-wrap ui-items-center ui-gap-2 p-0 list-none" aria-label="Topics">
              {event.series ? (
                <li>
                  <Link to={`/series/${encodeURIComponent(event.series.slug)}`} className="no-underline">
                    <Badge tone="ink">Series: {event.series.title}</Badge>
                  </Link>
                </li>
              ) : null}
              {(event.topic_tags ?? []).map((tag) => (
                <li key={tag}>
                  <Link to={`/events?tag=${encodeURIComponent(tag)}`} className="no-underline">
                    <Badge tone="outline">#{tag}</Badge>
                  </Link>
                </li>
              ))}
            </ul>
          ) : null}
        </div>
        {phase === 'cancelled' ? <Alert tone="destructive" title="Event canceled">{event.cancellation_reason || 'The organizers canceled this event.'}</Alert> : null}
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
      </header>

      <EventParticipationSidebar
        event={event} timeline={timeline} user={user} locationPathWithSearch={eventPath}
        calendar={calendar} downloadingIcs={downloadingIcs} canCancel={canCancelAttendee}
        canAttend={canAttend} canSpeak={canSpeak} actionBusy={actionBusy}
        attendee={attendeeStatus} speaker={speakerParticipation} lastClosedReg={lastClosedReg} checkedIn={attendeeCheckedIn}
        isRestricted={isRestricted} viewerRestriction={event.viewer?.restriction ?? null}
        reconfirmStatus={attendeeParticipation?.reconfirmation_status ?? null}
        canReconfirm={Boolean(attendeeParticipation?.can_reconfirm)}
        reconfirmationDeadlineAt={attendeeParticipation?.reconfirmation_auto_release_deadline_at ?? null}
        actionError={actionError} actionSuccess={actionSuccess}
        observedAction={observedAction} onActionElement={setInlineAction}
        onDownloadIcs={handleDownloadIcs} onOpenApplyModal={openApplyModal}
        onCancelAttendee={() => setCancelConfirmOpen(true)}
        onConfirmSeat={() => void handleReconfirmAttendee('confirm')}
        onReleaseSeat={() => setReleaseConfirmOpen(true)}
      />

      {/* After the sidebar in the DOM: phones read the title, then registration (decision first),
          then the description and the agenda; wide screens give the sidebar its own column. */}
      {!focusedView ? (
        <div className="event-detail-overview event-detail-stack">
          {event.banner ? (
            <EventBannerImage banner={event.banner} eventTitle={event.title} decorative eventStatus={event.status} rounded />
          ) : null}
          <section aria-labelledby="event-description">
            <h2 id="event-description" className={sectionHeading}>About this event</h2>
            <SafeMarkdown content={event.description} />
            {beforeStart && event.selection_criteria_note ? (
              <div className="ui-mt-6">
                <h3 id="selection-criteria" className="ui-m-0 ui-mb-2 text-base font-semibold text-text-strong">How applications are reviewed</h3>
                <SafeMarkdown content={event.selection_criteria_note} />
              </div>
            ) : null}
          </section>
        </div>
      ) : null}

      <div className="event-detail-content event-detail-stack">
        {focusedView ? focusedContent : (
          <>
            {showAgenda ? (
              <section aria-labelledby="event-agenda">
                <h2 id="event-agenda" className={sectionHeading}>Agenda</h2>
                <ProgramTab
                  eventId={event.id}
                  eventStartsAt={event.starts_at}
                  eventEndsAt={event.ends_at}
                  program={program}
                  agendaItems={agendaItems}
                  loading={programLoading}
                  error={programError}
                  onRetry={() => void loadProgram()}
                  onPageChange={setProgramPage}
                  allowCalendarExport={beforeStart}
                />
              </section>
            ) : null}
            {showSpeakers ? (
              <section aria-labelledby="event-speakers">
                <h2 id="event-speakers" className={sectionHeading}>Speakers</h2>
                {programPending ? (
                  <div className="h-24 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
                ) : speakers.length > 0 ? (
                  <ul className="ui-m-0 grid list-none ui-gap-6 p-0 sm:grid-cols-2">
                    {speakers.map((speaker) => <SpeakerCard key={speaker.id} speaker={speaker} />)}
                  </ul>
                ) : (
                  <p className="ui-m-0 text-text-muted">Speakers will be announced soon.</p>
                )}
              </section>
            ) : null}
            {phaseSections}
          </>
        )}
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
        applicationWindowClosed={timeline.registration !== 'open'}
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
