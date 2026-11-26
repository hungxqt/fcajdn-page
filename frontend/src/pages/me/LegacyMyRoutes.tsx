import { useEffect, useState } from 'react';
import { Navigate, useParams, useSearchParams } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import type { TicketView } from '../../types/api';
import { MyTicketPage } from './MyTicketPage';

/**
 * Old list URLs (`/me/participations`, `/me/registrations`, with `?tab=` and `?event_id=`) now land on
 * My events: the history tab becomes `Past`, a filter by event opens that event, the rest is the list.
 */
export function LegacyParticipationsRedirect() {
  const [params] = useSearchParams();
  const eventId = params.get('event_id');
  if (eventId) return <Navigate replace to={`/me/events/${encodeURIComponent(eventId)}`} />;
  return <Navigate replace to={params.get('tab') === 'history' ? '/me?tab=past' : '/me'} />;
}

type LookupResult =
  | { status: 'attendee'; eventId: string }
  | { status: 'other'; ticket: TicketView | null; error?: unknown };

/** Lookup result tagged with the user and participation it was made for. */
type Lookup = LookupResult & { key: string };

function lookupKey(userId: string, participationId: string): string {
  return `${userId}|${participationId}`;
}

/**
 * Old ticket URL `/me/participations/{id}/ticket`. An attendee ticket now lives in the event view, so
 * the event id is looked up from the ticket and the visitor is redirected there. A speaker ticket (and any
 * lookup failure, which the old page already explained) keeps using the standalone ticket page, which gets
 * the ticket or the failure read here instead of requesting the ticket again.
 *
 * The result is tied to the user and participation it was made for: after moving to another ticket on the
 * same route, the page waits for the new lookup and never mounts the standalone page with the old result.
 */
export function LegacyTicketRedirect() {
  const { participationId } = useParams<{ participationId: string }>();
  const { user } = useAuth();
  const userId = user?.id ?? null;
  const [lookup, setLookup] = useState<Lookup | null>(null);
  const currentKey = participationId && userId ? lookupKey(userId, participationId) : null;

  useEffect(() => {
    if (!participationId || !userId) return undefined;
    const key = lookupKey(userId, participationId);
    const controller = new AbortController();
    apiFetch<TicketView>(`/api/v1/me/participations/${encodeURIComponent(participationId)}/ticket`, {
      signal: controller.signal,
    })
      .then((ticket) => {
        if (controller.signal.aborted) return;
        setLookup(
          ticket.participant.type === 'attendee'
            ? { key, status: 'attendee', eventId: ticket.event.id }
            : { key, status: 'other', ticket },
        );
      })
      .catch((error: unknown) => {
        if (!controller.signal.aborted) setLookup({ key, status: 'other', ticket: null, error });
      });
    return () => controller.abort();
  }, [participationId, userId]);

  const state = lookup && currentKey && lookup.key === currentKey ? lookup : null;

  if (state?.status === 'attendee') {
    return <Navigate replace to={`/me/events/${encodeURIComponent(state.eventId)}#ticket`} />;
  }
  if (state?.status === 'other') {
    // `key` remounts the page per ticket, so its state starts from this lookup and not from the previous ticket.
    return (
      <MyTicketPage
        key={state.key}
        initialTicket={state.ticket}
        initialError={state.ticket ? undefined : state.error}
      />
    );
  }
  return (
    <div className="route-loading-fallback" role="status" aria-live="polite">
      <span className="route-loading-indicator" aria-hidden="true" />
      <span>Opening your ticket…</span>
    </div>
  );
}
