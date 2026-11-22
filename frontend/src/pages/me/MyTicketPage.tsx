import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw } from 'lucide-react';
import { EventTicket } from '../../components/tickets/EventTicket';
import { Button } from '../../components/ui/Button';
import { useAuth } from '../../context/AuthContext';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { TicketView } from '../../types/api';
import { AccountFrame } from '../../components/me/AccountFrame';

type TicketLoadState =
  | { status: 'loading' }
  | { status: 'ready'; ticket: TicketView; ownerId: string }
  | { status: 'not_issued' }
  | { status: 'error'; message: string };

export function MyTicketPage() {
  const { participationId } = useParams<{ participationId: string }>();
  const { user } = useAuth();
  const userId = user?.id ?? null;

  const [state, setState] = useState<TicketLoadState>({ status: 'loading' });
  useDocumentTitle(
    state.status === 'ready' ? `Event ticket: ${state.ticket.event.title}` : null,
    { fallbackTitle: 'Event ticket' },
  );
  const [revalidating, setRevalidating] = useState(false);
  const activeAbortRef = useRef<AbortController | null>(null);
  const reqSeqRef = useRef(0);

  const cancelInFlight = useCallback(() => {
    reqSeqRef.current += 1;
    activeAbortRef.current?.abort();
    activeAbortRef.current = null;
  }, []);

  const fetchTicket = useCallback(
    async (background = false) => {
      if (!participationId || !userId) {
        cancelInFlight();
        setState({ status: 'loading' });
        setRevalidating(false);
        return;
      }

      activeAbortRef.current?.abort();
      const controller = new AbortController();
      activeAbortRef.current = controller;
      const seq = ++reqSeqRef.current;

      if (background) {
        setRevalidating(true);
      } else {
        setState({ status: 'loading' });
      }

      try {
        const ticket = await apiFetch<TicketView>(
          `/api/v1/me/participations/${encodeURIComponent(participationId)}/ticket`,
          { signal: controller.signal },
        );
        if (controller.signal.aborted || seq !== reqSeqRef.current) {
          return;
        }
        setState({ status: 'ready', ticket, ownerId: userId });
      } catch (err) {
        if (
          (err instanceof DOMException && err.name === 'AbortError') ||
          controller.signal.aborted ||
          seq !== reqSeqRef.current
        ) {
          return;
        }
        if (err instanceof ApiError && err.code === 'ticket_not_issued') {
          setState({ status: 'not_issued' });
          return;
        }
        if (err instanceof ApiError && err.status === 404) {
          setState({
            status: 'error',
            message: 'This ticket could not be found, or you do not have permission to view it.',
          });
          return;
        }
        setState({
          status: 'error',
          message: getFriendlyErrorMessage(err),
        });
      } finally {
        if (activeAbortRef.current === controller) {
          activeAbortRef.current = null;
        }
        if (seq === reqSeqRef.current) {
          setRevalidating(false);
        }
      }
    },
    [cancelInFlight, participationId, userId],
  );

  // Clear ticket state immediately on logout or account switch, and load fresh ticket for active user.
  useEffect(() => {
    if (!userId || !participationId) {
      cancelInFlight();
      Promise.resolve().then(() => {
        setState({ status: 'loading' });
        setRevalidating(false);
      });
      return;
    }

    let active = true;
    Promise.resolve().then(() => {
      if (active) {
        setState((prev) =>
          prev.status === 'ready' && prev.ownerId !== userId ? { status: 'loading' } : prev,
        );
        void fetchTicket(false);
      }
    });

    return () => {
      active = false;
      cancelInFlight();
    };
  }, [cancelInFlight, fetchTicket, participationId, userId]);

  // Revalidate live eligibility/check-in state on window focus and visibility restoration.
  useEffect(() => {
    if (!userId || !participationId) return undefined;

    const handleFocus = () => {
      void fetchTicket(true);
    };

    const handleVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        void fetchTicket(true);
      }
    };

    window.addEventListener('focus', handleFocus);
    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => {
      window.removeEventListener('focus', handleFocus);
      document.removeEventListener('visibilitychange', handleVisibilityChange);
    };
  }, [fetchTicket, participationId, userId]);

  // Guard against rendering stale ticket across user changes before effect flushes.
  if (!userId) {
    return null;
  }

  const activeTicket =
    state.status === 'ready' && state.ownerId === userId ? state.ticket : null;

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <Link to="/me" className="ui-flex min-h-7 ui-items-center text-sm font-medium text-text-default outline-none hover:underline focus-visible:shadow-focus">
          ← Back to my tickets
        </Link>
        {activeTicket ? (
          <Button
            variant="secondary"
            size="sm"
            loading={revalidating}
            onClick={() => void fetchTicket(true)}
          >
            <RefreshCw className="size-ext-16" aria-hidden="true" />
            <span>Refresh status</span>
          </Button>
        ) : null}
      </div>

      {state.status === 'loading' && !activeTicket ? (
        <div className="h-55 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" role="status" aria-label="Loading ticket" />
      ) : state.status === 'not_issued' ? (
        <div className="ui-flex-col [gap:var(--spacing-5)] rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <div className="ui-flex ui-gap-3 rounded-md bg-surface-muted p-4 text-text-muted" role="status">
            <Info className="size-6 shrink-0" aria-hidden="true" />
            <div><h1 className="m-0 text-lg font-semibold text-text-strong">Ticket not issued</h1><p className="ui-m-0 ui-mt-2 text-sm">Tickets and QR codes are issued only after the organizers approve a registration or speaker proposal.</p></div>
          </div>
          <Link to="/me/participations" className="ui-flex min-h-ext-48 w-fit ui-items-center rounded-lg border border-solid border-action-primary bg-action-primary px-7 py-2 text-sm font-medium text-text-inverse no-underline outline-none focus-visible:shadow-focus">View my application status</Link>
        </div>
      ) : state.status === 'error' ? (
        <div className="ui-flex-col [gap:var(--spacing-5)] rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 text-status-error-text" role="alert">
            <AlertCircle className="size-6 shrink-0" aria-hidden="true" />
            <div><h1 className="m-0 text-lg font-semibold">Could not open ticket</h1><p className="ui-m-0 ui-mt-2 text-sm">{state.message}</p></div>
          </div>
          <div className="ui-flex ui-flex-wrap ui-gap-3">
            <Button variant="outline" onClick={() => void fetchTicket(false)}>Try again</Button>
            <Button asChild><Link to="/me">Back to my tickets</Link></Button>
          </div>
        </div>
      ) : activeTicket ? (
        <EventTicket ticket={activeTicket} />
      ) : null}
    </AccountFrame>
  );
}
