import { useCallback, useEffect, useRef, useState } from 'react';
import { useEventStream } from './useEventStream';
import { apiFetch, ApiError } from '../lib/api';
import type { TicketView } from '../types/api';

export type ParticipationTicketState =
  | { status: 'idle' }
  | { status: 'loading' }
  | { status: 'ready'; ticket: TicketView }
  | { status: 'not_issued' }
  | { status: 'error'; error: unknown };

/**
 * A refresh failure that says nothing about the ticket itself (no network, timeout, rate limit, server
 * error). The ticket already on screen stays valid, so it is kept instead of being replaced by an error.
 */
export function isTransientTicketError(err: unknown): boolean {
  if (!(err instanceof ApiError)) return true;
  return (
    err.status === 0 ||
    err.code === 'network_error' ||
    err.code === 'request_timeout' ||
    err.status === 408 ||
    err.status === 429 ||
    err.status >= 500
  );
}

interface Options {
  /** Ticket already fetched by the caller; used instead of a first request. */
  initialTicket?: TicketView | null;
  /** Failure of a lookup already made by the caller; shown instead of a first request. */
  initialError?: unknown;
  /** Identity of the signed-in user; a change drops the ticket and loads it again. */
  ownerKey?: string | null;
  /** Also refresh on window focus (desktop window switch), not only when the page becomes visible. */
  refreshOnFocus?: boolean;
  /** Event UUID for subscribing to event detail / check-in updates while viewing ticket. */
  eventId?: string | null;
}

interface Loaded {
  state: ParticipationTicketState;
  ownerKey: string | null;
  participationId: string | null;
}

function initialLoaded(participationId: string | null, options: Options): Loaded {
  const ownerKey = options.ownerKey ?? null;
  if (!participationId) return { state: { status: 'idle' }, ownerKey, participationId };
  if (options.initialTicket) return { state: { status: 'ready', ticket: options.initialTicket }, ownerKey, participationId };
  if (options.initialError !== undefined) {
    const err = options.initialError;
    const state: ParticipationTicketState =
      err instanceof ApiError && err.code === 'ticket_not_issued' ? { status: 'not_issued' } : { status: 'error', error: err };
    return { state, ownerKey, participationId };
  }
  return { state: { status: 'loading' }, ownerKey, participationId };
}

/**
 * Loads the ticket of one participation and refreshes it when the member comes back to the page.
 * A background refresh that fails for a transient reason keeps the last ticket and sets `refreshFailed`.
 */
export function useParticipationTicket(participationId: string | null, options: Options = {}) {
  const ownerKey = options.ownerKey ?? null;
  const refreshOnFocus = options.refreshOnFocus ?? false;
  const [loaded, setLoaded] = useState<Loaded>(() => initialLoaded(participationId, options));
  const [revalidating, setRevalidating] = useState(false);
  const [refreshFailed, setRefreshFailed] = useState(false);
  const [loadedAt, setLoadedAt] = useState<number | null>(() => (options.initialTicket ? Date.now() : null));
  const seqRef = useRef(0);
  const controllerRef = useRef<AbortController | null>(null);
  const inFlightRef = useRef(false);
  // Set when the member leaves the page (hidden or window blur); the first return signal clears it.
  const awayRef = useRef(true);
  // The caller's result answers the first load for this participation and user (also when an effect re-runs).
  const initialKeyRef = useRef<string | null>(
    participationId && (options.initialTicket || options.initialError !== undefined) ? `${participationId}|${ownerKey ?? ''}` : null,
  );

  const load = useCallback(
    async (background: boolean) => {
      if (!participationId) return;
      controllerRef.current?.abort();
      const controller = new AbortController();
      controllerRef.current = controller;
      const seq = ++seqRef.current;
      inFlightRef.current = true;
      if (background) setRevalidating(true);
      else setLoaded({ state: { status: 'loading' }, ownerKey, participationId });
      try {
        const ticket = await apiFetch<TicketView>(
          `/api/v1/me/participations/${encodeURIComponent(participationId)}/ticket`,
          { signal: controller.signal },
        );
        if (seq !== seqRef.current) return;
        setLoaded({ state: { status: 'ready', ticket }, ownerKey, participationId });
        setRefreshFailed(false);
        setLoadedAt(Date.now());
      } catch (err) {
        if (seq !== seqRef.current || (err instanceof DOMException && err.name === 'AbortError')) return;
        if (err instanceof ApiError && err.code === 'ticket_not_issued') {
          setLoaded({ state: { status: 'not_issued' }, ownerKey, participationId });
          setRefreshFailed(false);
          return;
        }
        if (background && isTransientTicketError(err)) {
          // Keep the QR already on screen; only a page without a ticket shows the error.
          setLoaded((prev) =>
            prev.state.status === 'ready' ? prev : { state: { status: 'error', error: err }, ownerKey, participationId },
          );
          setRefreshFailed(true);
          return;
        }
        setLoaded({ state: { status: 'error', error: err }, ownerKey, participationId });
        setRefreshFailed(false);
      } finally {
        if (seq === seqRef.current) {
          inFlightRef.current = false;
          setRevalidating(false);
        }
      }
    },
    [ownerKey, participationId],
  );

  useEffect(() => {
    if (!participationId) {
      seqRef.current += 1;
      controllerRef.current?.abort();
      inFlightRef.current = false;
      void Promise.resolve().then(() => {
        setLoaded({ state: { status: 'idle' }, ownerKey, participationId });
        setRefreshFailed(false);
        setRevalidating(false);
      });
      return undefined;
    }
    let active = true;
    if (initialKeyRef.current !== `${participationId}|${ownerKey ?? ''}`) {
      initialKeyRef.current = null;
      void Promise.resolve().then(() => {
        if (active) void load(false);
      });
    }
    return () => {
      active = false;
      seqRef.current += 1;
      inFlightRef.current = false;
      controllerRef.current?.abort();
    };
  }, [load, ownerKey, participationId]);

  // Coming back (phone unlock, tab or window switch) fires visibilitychange and focus together. One handler
  // serves both and refreshes once per return: a second signal, or one while a refresh runs, is dropped.
  useEffect(() => {
    if (!participationId) return undefined;
    const onLeave = () => {
      awayRef.current = true;
    };
    const onReturn = () => {
      if (document.visibilityState === 'hidden') {
        onLeave();
        return;
      }
      if (!awayRef.current) return;
      awayRef.current = false;
      // A request already running answers this return as well.
      if (inFlightRef.current) return;
      void load(true);
    };
    if (refreshOnFocus) {
      window.addEventListener('focus', onReturn);
      window.addEventListener('blur', onLeave);
    }
    document.addEventListener('visibilitychange', onReturn);
    return () => {
      if (refreshOnFocus) {
        window.removeEventListener('focus', onReturn);
        window.removeEventListener('blur', onLeave);
      }
      document.removeEventListener('visibilitychange', onReturn);
    };
  }, [load, participationId, refreshOnFocus]);

  const resolvedEventId =
    options.eventId ??
    (loaded.state.status === 'ready' ? loaded.state.ticket.event.id : null);

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:tickets', 'me:registrations'],
    enabled: Boolean(participationId),
    onEvent: () => {
      if (!inFlightRef.current) void load(true);
    },
    onResync: () => {
      if (!inFlightRef.current) void load(true);
    },
  });

  useEventStream({
    module: 'realtime.event_details',
    topics: resolvedEventId ? [`event:${resolvedEventId}:detail`] : [],
    enabled: Boolean(participationId && resolvedEventId),
    onEvent: () => {
      if (!inFlightRef.current) void load(true);
    },
    onResync: () => {
      if (!inFlightRef.current) void load(true);
    },
  });

  // A result for another user or another participation is never shown, even before the effects run.
  const current = loaded.ownerKey === ownerKey && loaded.participationId === participationId;
  const state: ParticipationTicketState = current
    ? loaded.state
    : participationId
      ? { status: 'loading' }
      : { status: 'idle' };

  return {
    state,
    revalidating,
    /** The last background refresh failed for a transient reason and the ticket shown is the previous one. */
    refreshFailed: current && refreshFailed && state.status === 'ready',
    /** Time the ticket on screen was loaded. */
    loadedAt,
    reload: load,
  };
}
