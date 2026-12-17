import { useCallback, useEffect, useMemo, useState } from 'react';
import { ArrowLeft, Award, Calendar, Clock, ExternalLink, Info, MapPin, MessageSquare, RefreshCw, Users, WifiOff } from 'lucide-react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { CancelRegistrationModal } from '../participations/CancelRegistrationModal';
import { DirectoryConsentModal } from '../directory/DirectoryConsentModal';
import { IntakeAnswersList } from '../events/IntakeAnswersList';
import { EventPersonalRecapCard } from './EventPersonalRecapCard';
import { EventVolunteerSection } from '../volunteers/EventVolunteerSection';
import { AttendeeLabChecklistCard } from '../lab/AttendeeLabChecklistCard';
import { ActiveTicketHero } from '../tickets/ActiveTicketHero';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { StatusPill } from '../ui/StatusPill';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import {
  formatEventDateTime,
  reconfirmationStatusLabel,
  reconfirmationStatusTone,
} from '../../lib/format';
import { useMyEvents } from '../../hooks/useMyEvents';
import { useParticipationTicket } from '../../hooks/useParticipationTicket';
import { useScreenWakeLock } from '../../hooks/useScreenWakeLock';
import {
  apiFetch,
  getMyDirectoryConsent,
  getTagSuggestions,
  respondMyRsvpReconfirmation,
} from '../../lib/api';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventCardDate, formatEventLocation, formatEventTime, formatEventTimeRange } from '../../lib/eventFormat';
import { ATTENDEE_TONE_KEY, attendeeDescription, attendeeKind, attendeeLabel, findMyEvent, type MyEvent } from '../../lib/myEvents';
import { registrationTone, submissionTone } from '../../lib/statusTone';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useEventStarted } from '../../lib/useEventStarted';
import type {
  DirectoryConsentView,
  EventView,
  RegistrationView,
  RsvpReconfirmationAction,
  TagSuggestionView,
} from '../../types/api';
import { AccountFrame } from './AccountFrame';

const FEEDBACK_WINDOW_MS = 30 * 24 * 60 * 60 * 1000;

/** Re-render every `intervalMs` so time-based states (check-in window) change while the page stays open. */
function useNow(intervalMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(id);
  }, [intervalMs]);
  return now;
}

/**
 * Participation whose ticket the page shows: the approved attendee registration, otherwise the
 * participation of an approved speaker proposal (speakers check in with the same QR ticket).
 */
function ticketParticipationId(entry: MyEvent | null): string | null {
  if (!entry) return null;
  const registration = entry.attendee?.registration;
  if (entry.attendee?.kind === 'registered' && registration?.status === 'registered') return registration.id;
  const submission = entry.speaker?.submission;
  if (entry.speaker?.status === 'approved' && submission?.participation_id) return submission.participation_id;
  return null;
}

/** Everything about one event for the signed-in member: ticket, registration, speaker entry. */
export function EventParticipationView() {
  const { eventId = '' } = useParams<{ eventId: string }>();
  const location = useLocation();
  const navigate = useNavigate();
  const { entries, loading, error, loadedAt, reload } = useMyEvents();
  const entry: MyEvent | null = useMemo(() => findMyEvent(entries, eventId), [entries, eventId]);
  useDocumentTitle(entry ? `${entry.event.title} — My events` : null, {
    fallbackTitle: 'My events',
  });
  const attendee = entry?.attendee ?? null;
  const speaker = entry?.speaker ?? null;
  const registration = attendee?.registration ?? null;
  const eventStarted = useEventStarted(entry?.event.starts_at);
  const attendeeStatus = registration ? attendeeKind(registration, entry?.event.status === 'published' && eventStarted) : null;

  const [loadedDetail, setLoadedDetail] = useState<{ eventId: string; view: EventView } | null>(null);
  // Only the response for the current URL counts; a failed reload must not show the previous event.
  const detail = loadedDetail?.eventId === eventId ? loadedDetail.view : null;
  const participationId = ticketParticipationId(entry);
  const resolvedEventId = detail?.id ?? entry?.event.id ?? eventId;
  const ticket = useParticipationTicket(participationId, { eventId: resolvedEventId });
  const clockMs = useNow(30_000);
  const [cancelTarget, setCancelTarget] = useState<RegistrationView | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [downloadingIcs, setDownloadingIcs] = useState(false);

  const loadDetail = useCallback(
    (signal?: AbortSignal) => {
      if (!eventId) return;
      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, { signal })
        .then((view) => {
          if (!signal?.aborted) setLoadedDetail({ eventId, view });
        })
        .catch(() => undefined);
    },
    [eventId],
  );

  useEffect(() => {
    if (!eventId) return undefined;
    const controller = new AbortController();
    loadDetail(controller.signal);
    return () => controller.abort();
  }, [eventId, loadDetail]);

  useEventStream({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:detail`] : [],
    enabled: Boolean(resolvedEventId),
    onEvent: () => loadDetail(),
    onResync: () => loadDetail(),
  });

  const ticketReady = ticket.state.status === 'ready';
  const readyTicket = ticket.state.status === 'ready' ? ticket.state.ticket : null;
  // At the gate: the ticket can be scanned now and has not been used, so it goes first and the screen stays on.
  const atGate = Boolean(
    readyTicket &&
      readyTicket.admission_status === 'eligible' &&
      !readyTicket.checked_in_at &&
      clockMs >= new Date(readyTicket.check_in_opens_at).getTime() &&
      clockMs < new Date(readyTicket.check_in_closes_at).getTime(),
  );
  useScreenWakeLock(atGate);
  useEffect(() => {
    if (location.hash === '#ticket' && ticketReady) {
      document.getElementById('ticket')?.scrollIntoView?.({ block: 'start' });
    }
  }, [location.hash, ticketReady]);

  const [reconfirmBusy, setReconfirmBusy] = useState<RsvpReconfirmationAction | null>(null);
  const [releaseTarget, setReleaseTarget] = useState<RegistrationView | null>(null);
  const [directoryConsent, setDirectoryConsent] = useState<DirectoryConsentView | null>(null);
  const [directorySuggestions, setDirectorySuggestions] = useState<TagSuggestionView[]>([]);
  const [directoryModalOpen, setDirectoryModalOpen] = useState(false);

  const isConfirmedDirectoryParticipant = Boolean(
    entry &&
    (attendeeStatus === 'registered' ||
      entry.speaker?.submission.status === 'approved' ||
      detail?.viewer?.co_speaker_participation?.status === 'approved' ||
      (detail?.viewer?.participation?.type === 'co_speaker' &&
        detail?.viewer?.participation?.status === 'approved')),
  );
  const directoryAvailable = Boolean(
    entry &&
    eventId &&
    isConfirmedDirectoryParticipant &&
    entry.event.status !== 'draft' &&
    entry.event.status !== 'cancelled' &&
    // Shown only once the event detail confirms the organizer switch is on.
    detail?.networking_directory_enabled === true,
  );

  useEffect(() => {
    if (!eventId || !isConfirmedDirectoryParticipant) return undefined;
    const controller = new AbortController();
    Promise.all([
      getMyDirectoryConsent(eventId, controller.signal),
      getTagSuggestions(controller.signal).catch(() => ({ tags: [] as TagSuggestionView[] })),
    ])
      .then(([consent, tagRes]) => {
        if (!controller.signal.aborted) {
          setDirectoryConsent(consent);
          setDirectorySuggestions(tagRes.tags);
        }
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [eventId, isConfirmedDirectoryParticipant]);

  const handleReconfirm = async (target: RegistrationView, action: RsvpReconfirmationAction) => {
    if (reconfirmBusy) return;
    setReconfirmBusy(action);
    setActionError(null);
    setSuccess(null);
    try {
      const res = await respondMyRsvpReconfirmation(target.id, action);
      setReleaseTarget(null);
      setSuccess(
        res.reconfirmation_status === 'confirmed'
          ? 'Attendance confirmed. Your QR ticket remains active.'
          : 'Seat released and QR ticket invalidated.',
      );
    } catch (err) {
      setReleaseTarget(null);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setReconfirmBusy(null);
      await reload();
    }
  };

  // History is used for Back; a page opened directly (no previous entry in this app) falls back to the list.
  const goBack = () => {
    if (location.key !== 'default') navigate(-1);
    else navigate('/me');
  };

  const confirmCancel = async () => {
    if (!cancelTarget || eventStarted) return;
    setCancelling(true);
    setActionError(null);
    setSuccess(null);
    try {
      const res = await apiFetch<RegistrationView>(
        `/api/v1/me/registrations/${encodeURIComponent(cancelTarget.id)}/cancel`,
        { method: 'POST' },
      );
      setCancelTarget(null);
      setSuccess(res.registered_at ? 'Registration canceled.' : 'Registration application withdrawn.');
    } catch (err) {
      setCancelTarget(null);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setCancelling(false);
      await reload();
    }
  };

  const downloadIcs = async () => {
    setDownloadingIcs(true);
    setActionError(null);
    try {
      await downloadEventIcs(eventId);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setDownloadingIcs(false);
    }
  };

  const backButton = (
    <div>
      <Button variant="secondary" size="sm" className="min-h-ext-48" onClick={goBack}>
        <ArrowLeft className="size-ext-16" aria-hidden="true" />
        Back
      </Button>
    </div>
  );

  if (loading && !entry) {
    return (
      <AccountFrame>
        {backButton}
        <div className="grid ui-gap-3" role="status" aria-label="Loading your event">
          <div className="h-ext-64 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
          <div className="h-ext-220 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        </div>
      </AccountFrame>
    );
  }

  if (error && !entry) {
    return (
      <AccountFrame>
        {backButton}
        <Alert
          tone="destructive"
          action={
            <Button variant="outline" size="sm" onClick={() => void reload()}>
              <RefreshCw className="size-ext-16" aria-hidden="true" /> Try again
            </Button>
          }
        >
          Could not load this event. {error}
        </Alert>
      </AccountFrame>
    );
  }

  if (!entry) {
    return (
      <AccountFrame>
        {backButton}
        <div className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <h1 className="m-0 text-lg font-semibold text-text-strong">You have no participation in this event</h1>
          <p className="ui-m-0 text-sm text-text-muted">
            You have not applied to attend or speak at this event, or it is not in your account.
          </p>
          <div className="ui-flex ui-flex-wrap ui-gap-3">
            <Button asChild className="min-h-ext-48 w-full sm:w-auto">
              <Link to={`/events/${encodeURIComponent(eventId)}`}>View event page</Link>
            </Button>
            <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
              <Link to="/me">My events</Link>
            </Button>
          </div>
        </div>
        <EventVolunteerSection
          eventId={eventId}
          eventStatus={detail?.status ?? 'published'}
          eventStartsAt={detail?.starts_at ?? ''}
          locationPathWithSearch={`${location.pathname}${location.search}`}
          isAuthenticated
        />
      </AccountFrame>
    );
  }

  const { event } = entry;
  const nowMs = loadedAt;
  const startsMs = new Date(event.starts_at).getTime();
  const endsMs = new Date(event.ends_at).getTime();
  const past = Number.isFinite(endsMs) && endsMs <= nowMs;
  const published = event.status === 'published';
  const date = formatEventCardDate(event.starts_at);
  const dateLabel = [date.weekday, [date.monthDay, date.year].filter(Boolean).join(', ')].filter(Boolean).join(', ');

  const checkedIn = ticket.state.status === 'ready' && Boolean(ticket.state.ticket.checked_in_at);
  // The API refuses changes once the event has started, so the controls are hidden from then on.
  const cancelWindowOpen =
    !eventStarted &&
    (!registration?.can_cancel_until || new Date(registration.can_cancel_until).getTime() > nowMs);
  const canWithdraw = attendeeStatus === 'pending' && registration?.status === 'pending' && published && cancelWindowOpen;
  // Cancel is hidden once the ticket says the attendee checked in, and until that is known (no flash of a button
  // that disappears). The API has no guard, so this is a UI rule only.
  const ticketKnown = ticket.state.status !== 'loading' && ticket.state.status !== 'idle';
  const canCancel =
    attendeeStatus === 'registered' && registration?.status === 'registered' && published && cancelWindowOpen && ticketKnown && !checkedIn;
  const isRestricted = Boolean(detail?.viewer?.self_service_restricted);
  const isConfirmedParticipant =
    attendeeStatus === 'registered' ||
    speaker?.submission.status === 'approved' ||
    detail?.viewer?.co_speaker_participation?.status === 'approved';
  const canReapply =
    !isRestricted &&
    (attendeeStatus === 'canceled' || attendeeStatus === 'not_selected') &&
    published &&
    Number.isFinite(startsMs) &&
    !eventStarted &&
    detail?.registration_window?.is_open !== false;
  const registrationClosesAt = detail?.registration_window?.closes_at ?? detail?.registration_closes_at;
  const applicationWindowClosed = detail?.registration_window?.is_open === false ||
    (registrationClosesAt != null && Date.parse(registrationClosesAt) <= clockMs);
  // Same rules as the old list rows: attendees only for upcoming events, approved speakers also afterwards.
  const icsEventStatusOk =
    event.status === 'published' || event.status === 'completed' || event.status === 'cancelled';
  const canExportIcs =
    icsEventStatusOk && ((attendeeStatus === 'registered' && !past) || speaker?.submission.status === 'approved');
  const canGiveFeedback =
    attendeeStatus === 'registered' &&
    (event.status === 'published' || event.status === 'completed') &&
    Number.isFinite(endsMs) &&
    nowMs >= endsMs &&
    nowMs < endsMs + FEEDBACK_WINDOW_MS;

  const ticketSection = participationId ? (
    <section
      id="ticket"
      aria-labelledby="ticket-title"
      className="ui-flex ui-flex-col ui-gap-3 scroll-mt-24"
      data-slot="ticket-section"
      data-gate={atGate ? 'true' : undefined}
    >
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <h2 id="ticket-title" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          {atGate ? 'Your ticket · Check-in is open' : 'Your ticket'}
        </h2>
        {ticket.state.status === 'ready' ? (
          <Button variant="secondary" size="sm" className="min-h-ext-48" loading={ticket.revalidating} onClick={() => void ticket.reload(true)}>
            <RefreshCw className="size-ext-16" aria-hidden="true" />
            Refresh status
          </Button>
        ) : null}
      </div>
      {ticket.refreshFailed ? (
        <div
          role="status"
          className="ui-flex ui-items-start ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4 text-sm text-text-default"
          data-slot="ticket-offline"
        >
          <WifiOff className="mt-0.5 size-ext-16 shrink-0" aria-hidden="true" />
          <span>
            You appear to be offline, so the ticket status could not be updated. This QR code is still the one
            loaded{ticket.loadedAt ? ` at ${formatEventTime(new Date(ticket.loadedAt).toISOString())}` : ''}. You can still
            show it at the entrance.
          </span>
        </div>
      ) : null}
      {ticket.state.status === 'ready' ? (
        <ActiveTicketHero ticket={ticket.state.ticket} compact embedded headingLevel="h2" location={detail?.location ?? null} />
      ) : ticket.state.status === 'not_issued' ? (
        <Alert tone="info">Your application is approved, but your ticket has not been issued yet. Try again later.</Alert>
      ) : ticket.state.status === 'error' ? (
        <Alert
          tone="destructive"
          action={
            <Button variant="outline" size="sm" onClick={() => void ticket.reload(false)}>
              Try again
            </Button>
          }
        >
          Could not load your ticket. {getFriendlyErrorMessage(ticket.state.error)}
        </Alert>
      ) : (
        <div className="h-ext-220 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" role="status" aria-label="Loading ticket" />
      )}
    </section>
  ) : null;

  return (
    <AccountFrame>
      {backButton}

      {atGate ? ticketSection : null}

      <header className="ui-flex ui-flex-col ui-gap-3" data-slot="event-view-header">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          {attendeeStatus ? (
            <StatusPill tone={registrationTone(ATTENDEE_TONE_KEY[attendeeStatus])}>{attendeeLabel(attendeeStatus)}</StatusPill>
          ) : null}
          {speaker ? <StatusPill tone={submissionTone(speaker.status)}>{speaker.label}</StatusPill> : null}
        </div>
        <h1 className="m-0 break-words text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-4xl">
          {event.title}
        </h1>
        <div className="flex flex-col gap-2 text-sm text-text-subtle">
          <span className="flex items-center gap-2 font-mono tabular-nums" data-slot="event-date">
            <Calendar className="size-ext-16 shrink-0" aria-hidden="true" />
            {dateLabel}
          </span>
          <span className="flex items-center gap-2 font-mono tabular-nums" data-slot="event-time">
            <Clock className="size-ext-16 shrink-0" aria-hidden="true" />
            <span className="sr-only">Time </span>
            <span>{formatEventTimeRange(event.starts_at, event.ends_at)}</span>
            <span className="text-xs">GMT+7</span>
          </span>
          {detail?.location ? (
            <span className="flex items-start gap-2">
              <MapPin className="mt-0.5 size-ext-16 shrink-0" aria-hidden="true" />
              <span className="min-w-0 break-words">{formatEventLocation(detail.location)}</span>
            </span>
          ) : null}
        </div>
        <div>
          <Link
            to={`/events/${encodeURIComponent(event.id)}`}
            className="ui-flex min-h-ext-48 w-fit ui-items-center ui-gap-2 text-sm font-medium text-text-strong underline underline-offset-2 outline-none focus-visible:shadow-focus"
          >
            View event page <ExternalLink className="size-ext-16" aria-hidden="true" />
          </Link>
        </div>
      </header>

      {success ? <Alert tone="success">{success}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {isRestricted && attendeeStatus !== 'revoked' ? (
        <Alert tone="destructive">
          Your access for this event was revoked by an organizer. Self-service registration, speaker proposals, and co-speaker invitations for this event are blocked unless lifted by an admin.
        </Alert>
      ) : null}

      {atGate ? null : ticketSection}

      <section aria-labelledby="registration-title" className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
        <h2 id="registration-title" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">Registration</h2>
        {attendeeStatus ? (
          <>
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <StatusPill tone={registrationTone(ATTENDEE_TONE_KEY[attendeeStatus])}>{attendeeLabel(attendeeStatus)}</StatusPill>
              {registration?.reconfirmation_status &&
              registration.reconfirmation_status !== 'not_requested' ? (
                <StatusPill tone={reconfirmationStatusTone(registration.reconfirmation_status)}>
                  {reconfirmationStatusLabel(registration.reconfirmation_status)}
                </StatusPill>
              ) : null}
            </div>
            {registration?.can_reconfirm && registration.reconfirmation_status === 'pending' ? (
              <Alert
                tone={registration.reconfirmation_auto_release_deadline_at ? 'warning' : 'info'}
                title="Confirm your attendance"
              >
                <div className="ui-flex ui-flex-col ui-gap-3">
                  <p className="ui-m-0">
                    {registration.reconfirmation_auto_release_deadline_at
                      ? `Please confirm by ${formatEventDateTime(registration.reconfirmation_auto_release_deadline_at)} (GMT+7) to keep your seat, or release it if you can no longer attend.`
                      : 'Let the organizers know if you still plan to attend, or release your seat for someone waiting.'}
                  </p>
                  <div className="ui-flex ui-flex-col ui-gap-2 sm:flex-row sm:flex-wrap">
                    <Button
                      type="button"
                      className="min-h-ext-48 w-full sm:w-auto"
                      loading={reconfirmBusy === 'confirm'}
                      disabled={reconfirmBusy !== null}
                      onClick={() => void handleReconfirm(registration, 'confirm')}
                    >
                      Confirm my seat
                    </Button>
                    <Button
                      type="button"
                      variant="destructive-outline"
                      className="min-h-ext-48 w-full sm:w-auto"
                      loading={reconfirmBusy === 'release'}
                      disabled={reconfirmBusy !== null}
                      onClick={() => setReleaseTarget(registration)}
                    >
                      Release my seat
                    </Button>
                  </div>
                </div>
              </Alert>
            ) : null}
            <p className="ui-m-0 text-sm text-text-muted">{attendeeDescription(attendeeStatus)}</p>
            {registration?.application?.reason ? (
              <div>
                <div className="text-xs font-medium uppercase [letter-spacing:var(--typography-caption-letter-spacing)] text-text-subtle">Your reason</div>
                <p className="ui-m-0 ui-mt-1 whitespace-pre-wrap break-words text-sm text-text-default">{registration.application.reason}</p>
              </div>
            ) : null}
            {registration?.application?.answers?.length ? (
              <IntakeAnswersList answers={registration.application.answers} />
            ) : null}
            {canWithdraw || canCancel || canReapply ? (
              <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap">
                {canWithdraw && registration ? (
                  <Button variant="destructive-outline" className="min-h-ext-48 w-full sm:w-auto" onClick={() => setCancelTarget(registration)}>Withdraw</Button>
                ) : null}
                {canCancel && registration ? (
                  <Button variant="destructive-outline" className="min-h-ext-48 w-full sm:w-auto" onClick={() => setCancelTarget(registration)}>Cancel registration</Button>
                ) : null}
                {canReapply ? (
                  <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
                    <Link to={`/events/${encodeURIComponent(event.id)}`}>Apply again</Link>
                  </Button>
                ) : null}
              </div>
            ) : null}
            {event.status === 'completed' && attendeeStatus === 'registered' && checkedIn && registration?.id ? (
              <div>
                <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
                  <Link to={`/me/participations/${encodeURIComponent(registration.id)}/certificate`}>
                    <Award className="size-ext-16" aria-hidden="true" />
                    View attendance certificate
                  </Link>
                </Button>
              </div>
            ) : null}
          </>
        ) : entry.convertedToSpeaker ? (
          <p className="ui-m-0 ui-flex ui-gap-2 text-sm text-text-muted" role="note">
            <Info className="size-ext-16 shrink-0" aria-hidden="true" />
            You are speaking at this event.
          </p>
        ) : (
          <p className="ui-m-0 text-sm text-text-muted">You have not applied to attend this event.</p>
        )}
      </section>

      {speaker ? (
        <section aria-labelledby="speaker-title" className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
          <h2 id="speaker-title" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">Speaker</h2>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <StatusPill tone={submissionTone(speaker.status)}>{speaker.label}</StatusPill>
          </div>
          <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap">
            <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
              <Link to={`/me/submissions/${encodeURIComponent(speaker.submission.id)}`}>Manage proposal and slides</Link>
            </Button>
            {event.status === 'completed' &&
            speaker.submission.status === 'approved' &&
            speaker.submission.participation_id ? (
              <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
                <Link
                  to={`/me/participations/${encodeURIComponent(speaker.submission.participation_id)}/certificate`}
                >
                  <Award className="size-ext-16" aria-hidden="true" />
                  View speaker certificate
                </Link>
              </Button>
            ) : null}
          </div>
        </section>
      ) : null}

      {isConfirmedParticipant ? (
        <AttendeeLabChecklistCard
          eventId={event.id}
          eventStatus={event.status}
          scrollOnHash={location.hash === '#lab-checklist'}
        />
      ) : null}

      {canExportIcs || canGiveFeedback ? (
        <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap">
          {canExportIcs ? (
            <Button variant="outline" className="min-h-ext-48 w-full sm:w-auto" loading={downloadingIcs} onClick={() => void downloadIcs()}>
              <Calendar className="size-ext-16" aria-hidden="true" />
              Add to calendar
            </Button>
          ) : null}
          {canGiveFeedback ? (
            <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
              <Link to={`/events/${encodeURIComponent(event.id)}?tab=feedback`}>
                <MessageSquare className="size-ext-16" aria-hidden="true" />
                Rate event
              </Link>
            </Button>
          ) : null}
        </div>
      ) : null}

      <EventVolunteerSection
        eventId={event.id}
        eventStatus={event.status}
        eventStartsAt={event.starts_at}
        locationPathWithSearch={`${location.pathname}${location.search}`}
        isAuthenticated
      />

      <EventPersonalRecapCard eventId={event.id} eventStatus={event.status} />

      {directoryAvailable || directoryConsent?.opted_in ? (
        <section
          aria-labelledby="participation-directory-title"
          className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card"
        >
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
            <h2
              id="participation-directory-title"
              className="ui-m-0 inline-flex items-center gap-2 text-lg font-semibold tracking-heading text-text-strong"
            >
              <Users className="size-ext-16 shrink-0" aria-hidden="true" />
              Attendee directory
            </h2>
            {directoryConsent ? (
              <StatusPill tone={directoryConsent.opted_in ? 'success' : 'done'}>
                {directoryConsent.opted_in ? 'Visible in directory' : 'Not listed'}
              </StatusPill>
            ) : null}
          </div>
          <p className="ui-m-0 text-sm text-text-muted">
            {directoryConsent?.opted_in
              ? 'Other confirmed participants can see your networking card, focus tags, and note.'
              : 'Opt in to share your AWS focus areas and networking note with other confirmed attendees.'}
          </p>
          <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap">
            {directoryAvailable ? (
              <Button asChild variant="outline" className="min-h-ext-48 w-full sm:w-auto">
                <Link to={`/events/${encodeURIComponent(event.id)}/directory`}>
                  Open directory
                </Link>
              </Button>
            ) : null}
            {directoryConsent ? (
              <Button
                variant="secondary"
                className="min-h-ext-48 w-full sm:w-auto"
                onClick={() => setDirectoryModalOpen(true)}
              >
                Manage visibility
              </Button>
            ) : null}
          </div>
        </section>
      ) : null}

      {directoryConsent ? (
        <DirectoryConsentModal
          open={directoryModalOpen}
          onClose={() => setDirectoryModalOpen(false)}
          eventId={event.id}
          eventTitle={event.title}
          consent={directoryConsent}
          suggestions={directorySuggestions}
          onUpdated={(next) => {
            setDirectoryConsent(next);
            setSuccess(
              next.opted_in
                ? 'Your attendee directory visibility settings were updated.'
                : 'Your card was removed from the attendee directory.',
            );
          }}
        />
      ) : null}

      <CancelRegistrationModal
        open={Boolean(cancelTarget) && (!eventStarted || cancelling)}
        eventTitle={cancelTarget?.event.title ?? event.title}
        mode={cancelTarget?.status === 'registered' ? 'registered' : 'pending'}
        applicationWindowClosed={applicationWindowClosed}
        busy={cancelling}
        onClose={() => setCancelTarget(null)}
        onConfirm={() => void confirmCancel()}
      />

      <ConfirmDialog
        open={Boolean(releaseTarget) && (!eventStarted || reconfirmBusy === 'release')}
        title="Release your RSVP seat?"
        description={`Releasing your seat for ${releaseTarget?.event.title ?? event.title} cancels your registration and invalidates your QR ticket so another applicant can attend.`}
        confirmLabel="Release my seat"
        cancelLabel="Keep my seat"
        destructive
        busy={reconfirmBusy === 'release'}
        onConfirm={() => {
          if (releaseTarget) void handleReconfirm(releaseTarget, 'release');
        }}
        onCancel={() => {
          if (reconfirmBusy === null) setReleaseTarget(null);
        }}
      />
    </AccountFrame>
  );
}
