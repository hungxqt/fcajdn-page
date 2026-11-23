import { useCallback, useEffect, useMemo, useState } from 'react';
import { CalendarDays, RefreshCw } from 'lucide-react';
import { Link } from 'react-router-dom';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { ListResponse, RegistrationView, SpeakerSubmissionView, TicketView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { StatusPill } from '../ui/StatusPill';
import { StatusBadge } from '../ui/status-badge';
import { ActiveTicketHero } from '../tickets/ActiveTicketHero';
import { findUpcomingTicketRegistration, UpcomingTicketBanner } from '../tickets/UpcomingTicketBanner';
import { AccountFrame } from './AccountFrame';

/** An approved speaker proposal whose event has not ended is a speaker ticket (revoked, rejected and withdrawn ones are not). */
function isUpcomingSpeakerTicket(sub: SpeakerSubmissionView, now: Date): boolean {
  return sub.status === 'approved' && Boolean(sub.participation_id) && new Date(sub.event.ends_at ?? sub.event.starts_at) > now;
}

/** Shape a speaker ticket like an approved registration so the shared banner/ticket lookups can use it. */
function speakerTicketAsRegistration(sub: SpeakerSubmissionView): RegistrationView {
  return {
    id: sub.participation_id,
    status: 'registered',
    effective_status: 'registered',
    applied_at: sub.submitted_at,
    registered_at: sub.reviewed_at ?? null,
    cancelled_at: null,
    can_cancel_until: null,
    checked_in_at: null,
    closed_reason: null,
    application: null,
    event: {
      id: sub.event.id,
      title: sub.event.title,
      status: sub.event.status,
      starts_at: sub.event.starts_at,
      ends_at: sub.event.ends_at ?? sub.event.starts_at,
    },
  };
}

export function MeOverview() {
  const [registrations, setRegistrations] = useState<RegistrationView[]>([]);
  const [speakerTickets, setSpeakerTickets] = useState<SpeakerSubmissionView[]>([]);
  const [ticket, setTicket] = useState<TicketView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [ticketUnavailable, setTicketUnavailable] = useState(false);
  const now = useMemo(() => new Date(), []);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    setTicketUnavailable(false);
    try {
      const response = await apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
        query: { sort: 'event_starts_at', page: 1, page_size: 100 },
      });
      setRegistrations(response.data);
      const speakerResponse = await apiFetch<ListResponse<SpeakerSubmissionView>>('/api/v1/me/speaker-submissions', {
        query: { status: 'approved', sort: 'event_starts_at', page: 1, page_size: 100 },
      }).catch(() => null);
      const speakers = (speakerResponse?.data ?? []).filter((sub) => isUpcomingSpeakerTicket(sub, now));
      setSpeakerTickets(speakers);
      const active = [
        ...response.data.filter((item) => item.status === 'registered' && new Date(item.event.ends_at) > now),
        ...speakers.map(speakerTicketAsRegistration),
      ]
        .sort((a, b) => new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime())[0];
      if (!active) {
        setTicket(null);
        return;
      }
      try {
        const nextTicket = await apiFetch<TicketView>(
          `/api/v1/me/participations/${encodeURIComponent(active.id)}/ticket`,
        );
        setTicket(nextTicket);
      } catch (ticketError) {
        setTicket(null);
        if (ticketError instanceof ApiError && ticketError.code === 'ticket_not_issued') {
          setTicketUnavailable(true);
        } else {
          throw ticketError;
        }
      }
    } catch (loadError) {
      setError(getFriendlyErrorMessage(loadError));
    } finally {
      setLoading(false);
    }
  }, [now]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const upcoming = registrations
    .filter((item) => new Date(item.event.ends_at) > now && item.status !== 'cancelled' && item.status !== 'rejected')
    .sort((a, b) => new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime());
  const bannerRegistration = findUpcomingTicketRegistration(
    [...registrations, ...speakerTickets.map(speakerTicketAsRegistration)],
    now,
  );

  return (
    <AccountFrame>
      <header>
        <h1 className="m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">My tickets</h1>
      </header>

      {bannerRegistration ? <UpcomingTicketBanner registration={bannerRegistration} now={now} /> : null}

      {loading ? (
        <div className="grid ui-gap-6" role="status" aria-label="Loading tickets">
          <div className="h-ext-64 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
          <div className="h-ext-220 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        </div>
      ) : error ? (
        <Alert tone="destructive" action={<Button variant="outline" size="sm" onClick={() => void load()}><RefreshCw className="size-ext-16" aria-hidden="true" /> Try again</Button>}>
          Could not load your tickets. {error}
        </Alert>
      ) : ticket ? (
        <ActiveTicketHero ticket={ticket} headingLevel="h2" />
      ) : speakerTickets.length > 0 ? null : (
        <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <h2 className="m-0 text-lg font-semibold text-text-strong">No upcoming tickets yet.</h2>
          {ticketUnavailable ? <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">Your application is approved, but your ticket has not been issued. Try again later.</p> : null}
          <Button asChild className="[margin-top:var(--spacing-5)] min-h-ext-48">
            <Link to="/events">Browse events</Link>
          </Button>
        </div>
      )}

      <section aria-labelledby="upcoming-title">
        <div className="ui-mb-4 ui-flex ui-items-center ui-justify-between ui-gap-3">
          <h2 id="upcoming-title" className="m-0 text-lg font-semibold tracking-heading text-text-strong">Upcoming</h2>
          <Link to="/me/participations" className="ui-flex min-h-7 ui-items-center text-sm font-medium text-text-default outline-none hover:underline focus-visible:shadow-focus">View all</Link>
        </div>
        {loading ? null : upcoming.length === 0 && speakerTickets.length === 0 ? (
          <p className="m-0 rounded-md bg-surface-muted p-5 text-sm text-text-muted">No upcoming participations.</p>
        ) : (
          <ul className="m-0 grid list-none ui-gap-3 p-0">
            {speakerTickets.map((sub) => (
              <li key={sub.id} data-slot="speaker-ticket" className="grid ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
                <div className="min-w-0">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"><StatusPill tone="info">Speaker</StatusPill><span className="break-words text-sm text-text-muted">{sub.topic_title}</span></div>
                  <Link to={`/events/${sub.event.id}`} className="ui-flex min-h-7 ui-items-center break-words font-semibold text-text-strong outline-none hover:underline focus-visible:shadow-focus">{sub.event.title}</Link>
                  <div className="ui-mt-2 ui-flex ui-items-center ui-gap-2 font-mono text-sm tabular-nums text-text-subtle"><CalendarDays className="size-ext-16" aria-hidden="true" />{formatEventDateTime(sub.event.starts_at)}</div>
                </div>
                <Button asChild variant="outline" size="sm">
                  <Link to={`/me/participations/${encodeURIComponent(sub.participation_id)}/ticket`}>View ticket</Link>
                </Button>
              </li>
            ))}
            {upcoming.map((registration) => (
              <li key={registration.id} className="grid ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
                <div className="min-w-0">
                  <Link to={`/events/${registration.event.id}`} className="ui-flex min-h-7 ui-items-center break-words font-semibold text-text-strong outline-none hover:underline focus-visible:shadow-focus">{registration.event.title}</Link>
                  <div className="ui-mt-2 ui-flex ui-items-center ui-gap-2 font-mono text-sm tabular-nums text-text-subtle"><CalendarDays className="size-ext-16" aria-hidden="true" />{formatEventDateTime(registration.event.starts_at)}</div>
                </div>
                <StatusBadge status={registration.status} effectiveStatus={registration.effective_status} eventEndsAt={registration.event.ends_at} />
              </li>
            ))}
          </ul>
        )}
      </section>
    </AccountFrame>
  );
}
