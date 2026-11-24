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

type LookupState =
  | { status: 'loading' }
  | { status: 'attendee'; eventId: string }
  | { status: 'other' };

/**
 * Old ticket URL `/me/participations/{id}/ticket`. An attendee ticket now lives in the event view, so
 * the event id is looked up from the ticket and the visitor is redirected there. A speaker ticket (and any
 * lookup failure, which the old page already explained) keeps using the standalone ticket page.
 */
export function LegacyTicketRedirect() {
  const { participationId } = useParams<{ participationId: string }>();
  const { user } = useAuth();
  const userId = user?.id ?? null;
  const [state, setState] = useState<LookupState>({ status: 'loading' });

  useEffect(() => {
    if (!participationId || !userId) return undefined;
    const controller = new AbortController();
    apiFetch<TicketView>(`/api/v1/me/participations/${encodeURIComponent(participationId)}/ticket`, {
      signal: controller.signal,
    })
      .then((ticket) => {
        if (controller.signal.aborted) return;
        setState(
          ticket.participant.type === 'attendee'
            ? { status: 'attendee', eventId: ticket.event.id }
            : { status: 'other' },
        );
      })
      .catch(() => {
        if (!controller.signal.aborted) setState({ status: 'other' });
      });
    return () => controller.abort();
  }, [participationId, userId]);

  if (state.status === 'attendee') {
    return <Navigate replace to={`/me/events/${encodeURIComponent(state.eventId)}#ticket`} />;
  }
  if (state.status === 'other') return <MyTicketPage />;
  return (
    <div className="route-loading-fallback" role="status" aria-live="polite">
      <span className="route-loading-indicator" aria-hidden="true" />
      <span>Opening your ticket…</span>
    </div>
  );
}
