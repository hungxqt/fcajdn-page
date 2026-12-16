import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw, WifiOff } from 'lucide-react';
import { EventTicket } from '../../components/tickets/EventTicket';
import { Button } from '../../components/ui/Button';
import { LiveStatusBadge } from '../../components/ui/LiveStatusBadge';
import { useAuth } from '../../context/AuthContext';
import { useParticipationTicket } from '../../hooks/useParticipationTicket';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventTime } from '../../lib/eventFormat';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventView, LocationView, TicketView } from '../../types/api';
import { AccountFrame } from '../../components/me/AccountFrame';

/**
 * Location of the ticket's event, read from the event detail the app already has. The ticket API carries
 * no venue; a failure only hides the venue actions. Read once per event, not on every ticket refresh.
 */
function useEventLocation(eventId: string | null): LocationView | null {
  const [loaded, setLoaded] = useState<{ eventId: string; location: LocationView } | null>(null);
  useEffect(() => {
    if (!eventId) return undefined;
    const controller = new AbortController();
    apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`, { signal: controller.signal })
      .then((event) => {
        if (!controller.signal.aborted) setLoaded({ eventId, location: event.location });
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [eventId]);
  return loaded && loaded.eventId === eventId ? loaded.location : null;
}

function ticketErrorMessage(err: unknown): string {
  if (err instanceof ApiError && err.status === 404) {
    return 'This ticket could not be found, or you do not have permission to view it.';
  }
  return getFriendlyErrorMessage(err);
}

/**
 * Standalone ticket page (old `/me/participations/{id}/ticket` URL, speaker tickets). The legacy route
 * passes the ticket it already read (`initialTicket`) or the failure of that read (`initialError`), so the
 * page does not request the same ticket a second time.
 */
export function MyTicketPage({
  initialTicket = null,
  initialError,
}: {
  initialTicket?: TicketView | null;
  initialError?: unknown;
} = {}) {
  const { participationId } = useParams<{ participationId: string }>();
  const { user } = useAuth();
  const userId = user?.id ?? null;

  const ticket = useParticipationTicket(participationId && userId ? participationId : null, {
    initialTicket,
    initialError,
    ownerKey: userId,
    refreshOnFocus: true,
  });
  const { state, revalidating, refreshFailed, loadedAt } = ticket;
  const eventId = state.status === 'ready' ? state.ticket.event.id : null;
  const venueLocation = useEventLocation(eventId);
  useDocumentTitle(
    state.status === 'ready' ? `Event ticket: ${state.ticket.event.title}` : null,
    { fallbackTitle: 'Event ticket' },
  );

  // Guard against rendering stale ticket across user changes before effect flushes.
  if (!userId) {
    return null;
  }

  const activeTicket = state.status === 'ready' ? state.ticket : null;

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <Link to="/me" className="ui-flex min-h-7 ui-items-center text-sm font-medium text-text-default outline-none hover:underline focus-visible:shadow-focus">
          ← Back to My events
        </Link>
        {activeTicket ? (
          <div className="ui-flex ui-items-center ui-gap-2">
            <LiveStatusBadge module="realtime.attendee_registration" showWhenPaused={false} />
            <Button
              variant="secondary"
              size="sm"
              loading={revalidating}
              onClick={() => void ticket.reload(true)}
            >
              <RefreshCw className="size-ext-16" aria-hidden="true" />
              <span>Refresh status</span>
            </Button>
          </div>
        ) : null}
      </div>

      {refreshFailed ? (
        <div
          role="status"
          className="ui-flex ui-items-start ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-4 text-sm text-text-default"
          data-slot="ticket-offline"
        >
          <WifiOff className="mt-0.5 size-ext-16 shrink-0" aria-hidden="true" />
          <span>
            You appear to be offline, so the ticket status could not be updated. This QR code is still the one
            loaded{loadedAt ? ` at ${formatEventTime(new Date(loadedAt).toISOString())}` : ''}. You can still show it
            at the entrance.
          </span>
        </div>
      ) : null}

      {state.status === 'loading' || state.status === 'idle' ? (
        <div className="h-55 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" role="status" aria-label="Loading ticket" />
      ) : state.status === 'not_issued' ? (
        <div className="ui-flex-col [gap:var(--spacing-5)] rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <div className="ui-flex ui-gap-3 rounded-md bg-surface-muted p-4 text-text-muted" role="status">
            <Info className="size-6 shrink-0" aria-hidden="true" />
            <div><h1 className="m-0 text-lg font-semibold text-text-strong">Ticket not issued</h1><p className="ui-m-0 ui-mt-2 text-sm">Tickets and QR codes are issued only after the organizers approve a registration or speaker proposal.</p></div>
          </div>
          <Link to="/me" className="ui-flex min-h-ext-48 w-fit ui-items-center rounded-lg border border-solid border-action-primary bg-action-primary px-7 py-2 text-sm font-medium text-text-inverse no-underline outline-none focus-visible:shadow-focus">View my application status</Link>
        </div>
      ) : state.status === 'error' ? (
        <div className="ui-flex-col [gap:var(--spacing-5)] rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 text-status-error-text" role="alert">
            <AlertCircle className="size-6 shrink-0" aria-hidden="true" />
            <div><h1 className="m-0 text-lg font-semibold">Could not open ticket</h1><p className="ui-m-0 ui-mt-2 text-sm">{ticketErrorMessage(state.error)}</p></div>
          </div>
          <div className="ui-flex ui-flex-wrap ui-gap-3">
            <Button variant="outline" onClick={() => void ticket.reload(false)}>Try again</Button>
            <Button asChild><Link to="/me">Back to My events</Link></Button>
          </div>
        </div>
      ) : activeTicket ? (
        <EventTicket ticket={activeTicket} location={venueLocation} />
      ) : null}
    </AccountFrame>
  );
}
