import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw } from 'lucide-react';
import { EventTicket } from '../../components/tickets/EventTicket';
import { Button } from '../../components/ui/Button';
import { LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { TicketView } from '../../types/api';
import '../../components/tickets/tickets.css';

type TicketLoadState =
  | { status: 'loading' }
  | { status: 'ready'; ticket: TicketView; ownerId: string }
  | { status: 'not_issued' }
  | { status: 'error'; message: string };

export function MyTicketPage() {
  const { participationId } = useParams<{ participationId: string }>();
  const { user } = useAuth();
  const { t } = useI18n();
  const userId = user?.id ?? null;

  const [state, setState] = useState<TicketLoadState>({ status: 'loading' });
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
            message: translate(getCurrentLocale(), 'me.ticketUi.notFoundError'),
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

  const activeTicket =
    userId && state.status === 'ready' && state.ownerId === userId ? state.ticket : null;

  useDocumentTitle(
    activeTicket
      ? t('routes.myTicketWithEvent', { title: activeTicket.event.title })
      : t('routes.myTicketFallback'),
  );

  // Guard against rendering stale ticket across user changes before effect flushes.
  if (!userId) {
    return null;
  }

  return (
    <div className="ticket-page">
      <div className="ticket-page-nav">
        <Link to="/me/participations" className="ticket-back-link">
          {t('me.ticketUi.backLink')}
        </Link>
        {activeTicket ? (
          <Button
            variant="secondary"
            size="sm"
            loading={revalidating}
            onClick={() => void fetchTicket(true)}
          >
            <RefreshCw size={14} aria-hidden="true" />
            <span>{t('me.ticketUi.refreshBtn')}</span>
          </Button>
        ) : null}
      </div>

      {state.status === 'loading' && !activeTicket ? (
        <LoadingState label={t('me.ticketUi.loadingTicket')} />
      ) : state.status === 'not_issued' ? (
        <div className="ticket-state-card">
          <div className="ticket-alert-info" role="status">
            <Info size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">{t('me.ticketUi.notIssuedTitle')}</div>
              <div className="ticket-banner-desc">
                {t('me.ticketUi.notIssuedDesc')}
              </div>
            </div>
          </div>
          <div>
            <Link to="/me/participations" className="btn btn-primary">
              {t('me.ticketUi.viewMyAppsBtn')}
            </Link>
          </div>
        </div>
      ) : state.status === 'error' ? (
        <div className="ticket-state-card">
          <div className="ticket-alert-error" role="alert">
            <AlertCircle size={18} className="ticket-banner-icon" aria-hidden="true" />
            <div className="ticket-banner-content">
              <div className="ticket-banner-title">{t('me.ticketUi.errorTitle')}</div>
              <div className="ticket-banner-desc">{state.message}</div>
            </div>
          </div>
          <div className="ticket-badge-group">
            <Button variant="outline" onClick={() => void fetchTicket(false)}>
              {t('me.ticketUi.retryLoadBtn')}
            </Button>
            <Link to="/me/participations" className="btn btn-primary">
              {t('me.ticketUi.backBtn')}
            </Link>
          </div>
        </div>
      ) : activeTicket ? (
        <EventTicket ticket={activeTicket} />
      ) : null}
    </div>
  );
}
