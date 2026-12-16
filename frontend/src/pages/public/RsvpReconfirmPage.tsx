import { useCallback, useEffect, useRef, useState } from 'react';
import { CalendarDays, MapPin } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { LoadingState } from '../../components/ui/Feedback';
import { StatusPill } from '../../components/ui/StatusPill';
import {
  inspectRsvpReconfirmation,
  respondRsvpReconfirmation,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  formatDateRange,
  formatEventDateTime,
  locationTypeLabel,
  reconfirmationStatusLabel,
  reconfirmationStatusTone,
} from '../../lib/format';
import { removeQueryParamFromAddressBar } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  RsvpReconfirmationAction,
  RsvpReconfirmationInspectView,
  RsvpReconfirmationResponseView,
} from '../../types/api';

function formatInspectLocation(inspect: RsvpReconfirmationInspectView): string {
  const kind = locationTypeLabel(inspect.location_type);
  return inspect.venue_name ? `${kind} · ${inspect.venue_name}` : kind;
}

export function RsvpReconfirmPage() {
  useDocumentTitle('RSVP reconfirmation');
  const [searchParams] = useSearchParams();
  // Capture token & optional UX intent once; strip token from URL immediately (BUG-12).
  const [token] = useState(() => searchParams.get('token')?.trim() ?? '');
  const [intent] = useState<'confirm' | 'release' | null>(() => {
    const raw = searchParams.get('intent')?.trim().toLowerCase();
    return raw === 'confirm' || raw === 'release' ? raw : null;
  });

  const [loading, setLoading] = useState(() => Boolean(token));
  const [inspect, setInspect] = useState<RsvpReconfirmationInspectView | null>(null);
  const [loadError, setLoadError] = useState<string | null>(() =>
    token ? null : 'This reconfirmation link is missing its verification code.',
  );
  const [busyAction, setBusyAction] = useState<RsvpReconfirmationAction | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [result, setResult] = useState<RsvpReconfirmationResponseView | null>(null);
  const [releaseConfirmOpen, setReleaseConfirmOpen] = useState(false);
  const inspectRef = useRef(inspect);
  useEffect(() => {
    inspectRef.current = inspect;
  }, [inspect]);

  const loadInspection = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!token) return;
      const skipSpinner = silent && inspectRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadError(null);
      }
      try {
        const res = await inspectRsvpReconfirmation(token, signal);
        if (!signal?.aborted) {
          setInspect(res);
          setLoadError(null);
        }
      } catch (err) {
        if (!signal?.aborted && !(err instanceof DOMException && err.name === 'AbortError') && !skipSpinner) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) setLoading(false);
      }
    },
    [token],
  );

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:registrations'],
    enabled: Boolean(token && !result),
    onEvent: () => void loadInspection(undefined, true),
    onResync: () => void loadInspection(undefined, true),
  });

  useEffect(() => {
    if (!token) return;
    removeQueryParamFromAddressBar('token');
    const controller = new AbortController();
    inspectRsvpReconfirmation(token, controller.signal)
      .then((res) => {
        if (!controller.signal.aborted) {
          setInspect(res);
          setLoadError(null);
        }
      })
      .catch((err) => {
        if (
          !controller.signal.aborted &&
          !(err instanceof DOMException && err.name === 'AbortError')
        ) {
          setLoadError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [token]);

  const submitAction = async (action: RsvpReconfirmationAction) => {
    if (!token || busyAction) return;
    setBusyAction(action);
    setActionError(null);
    try {
      const response = await respondRsvpReconfirmation(token, action);
      setReleaseConfirmOpen(false);
      setResult(response);
      await loadInspection();
    } catch (err) {
      setReleaseConfirmOpen(false);
      setActionError(getFriendlyErrorMessage(err));
      await loadInspection();
    } finally {
      setBusyAction(null);
    }
  };

  const statusValue = result?.reconfirmation_status ?? inspect?.reconfirmation_status ?? null;
  const isConfirmed = statusValue === 'confirmed';
  const isReleased = statusValue === 'released' || statusValue === 'auto_released';
  const canConfirm = Boolean(inspect?.can_confirm) && !isReleased;
  const canRelease = Boolean(inspect?.can_release) && !isReleased;

  return (
    <div className="mx-auto max-w-xl py-8">
      <Card>
        <div className="ui-flex ui-flex-col ui-gap-4">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
            <h1 className="page-title m-0 text-2xl!">Confirm your attendance</h1>
            {statusValue ? (
              <StatusPill tone={reconfirmationStatusTone(statusValue)}>
                {reconfirmationStatusLabel(statusValue)}
              </StatusPill>
            ) : null}
          </div>

          {loading && !inspect ? (
            <LoadingState label="Checking your reservation..." />
          ) : null}

          {loadError ? (
            <Alert tone="destructive" title="Link unavailable">
              <p className="ui-m-0">{loadError}</p>
            </Alert>
          ) : null}

          {inspect ? (
            <div className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
              <h2 className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong wrap-anywhere">
                {inspect.event_title}
              </h2>
              <div className="ui-flex ui-flex-col ui-gap-1.5 text-sm text-text-muted">
                <div className="ui-flex ui-items-center ui-gap-2 tabular-nums">
                  <CalendarDays className="size-ext-16 shrink-0" aria-hidden="true" />
                  <span>{formatDateRange(inspect.starts_at, inspect.ends_at)} (GMT+7)</span>
                </div>
                <div className="ui-flex ui-items-center ui-gap-2">
                  <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
                  <span>{formatInspectLocation(inspect)}</span>
                </div>
              </div>
            </div>
          ) : null}

          {actionError ? (
            <Alert tone="destructive">
              <p className="ui-m-0">{actionError}</p>
            </Alert>
          ) : null}

          <div role="status" aria-live="polite" className="ui-flex ui-flex-col ui-gap-3">
            {result ? (
              <Alert
                tone={isConfirmed ? 'success' : 'info'}
                title={isConfirmed ? 'Attendance confirmed' : 'Seat released'}
              >
                <p className="ui-m-0">
                  {isConfirmed
                    ? result.already_applied
                      ? `Your seat for ${result.event_title} was already confirmed. Your QR ticket remains valid.`
                      : `Thanks for confirming! Your seat and QR ticket for ${result.event_title} remain active.`
                    : result.already_applied
                      ? `Your seat for ${result.event_title} was already released.`
                      : `Your registration for ${result.event_title} has been released and your ticket invalidated so organizers can offer the spot to someone else.`}
                </p>
              </Alert>
            ) : null}

            {!result && inspect && isConfirmed ? (
              <Alert tone="success" title="Already confirmed">
                <p className="ui-m-0">
                  Your seat is confirmed. If your plans change before the event starts, you can still release your spot below.
                </p>
              </Alert>
            ) : null}

            {!result && inspect && isReleased ? (
              <Alert tone="info" title={statusValue === 'auto_released' ? 'Seat auto-released' : 'Seat released'}>
                <p className="ui-m-0">
                  This seat has already been released and cannot be reconfirmed with this link.
                </p>
              </Alert>
            ) : null}
          </div>

          {inspect && !isReleased && inspect.has_checked_in ? (
            <Alert tone="info">
              <p className="ui-m-0">
                Your attendance has already been checked in at the event, so this registration can no longer be released.
              </p>
            </Alert>
          ) : null}

          {inspect && statusValue === 'pending' ? (
            inspect.auto_release_enabled && inspect.auto_release_deadline_at ? (
              <Alert tone="warning" title="Response deadline">
                <p className="ui-m-0">
                  Please confirm by{' '}
                  <strong className="font-semibold text-text-strong">
                    {formatEventDateTime(inspect.auto_release_deadline_at)} (GMT+7)
                  </strong>
                  . Unconfirmed spots are automatically released after that cutoff so pending applicants can attend.
                </p>
              </Alert>
            ) : (
              <Alert tone="info">
                <p className="ui-m-0">
                  Letting the organizers know whether you can make it helps keep attendance accurate. Your seat will remain active unless you choose to release it.
                </p>
              </Alert>
            )
          ) : null}

          {inspect && intent === 'release' && canRelease && !result ? (
            <Alert tone="info">
              <p className="ui-m-0">
                To prevent accidental email-scanner cancellations, click <strong>Release my seat</strong> below to confirm releasing your spot.
              </p>
            </Alert>
          ) : null}

          {inspect && (canConfirm || canRelease) ? (
            <div className="ui-flex ui-flex-col ui-gap-3 sm:flex-row sm:flex-wrap">
              {canConfirm ? (
                <Button
                  type="button"
                  size="lg"
                  className="min-h-ext-48 flex-1"
                  loading={busyAction === 'confirm'}
                  disabled={busyAction !== null}
                  onClick={() => void submitAction('confirm')}
                >
                  {isConfirmed ? 'Keep my seat confirmed' : 'Confirm my seat'}
                </Button>
              ) : null}
              {canRelease ? (
                <Button
                  type="button"
                  size="lg"
                  variant={intent === 'release' ? 'destructive' : 'destructive-outline'}
                  className="min-h-ext-48 flex-1"
                  loading={busyAction === 'release'}
                  disabled={busyAction !== null}
                  onClick={() => setReleaseConfirmOpen(true)}
                >
                  Release my seat
                </Button>
              ) : null}
            </div>
          ) : null}

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 border-t border-solid border-border-hairline pt-4">
            {inspect ? (
              <Button asChild variant="outline">
                <Link to={`/me/events/${encodeURIComponent(inspect.event_id)}`}>
                  View my event
                </Link>
              </Button>
            ) : null}
            <Button asChild variant="secondary">
              <Link to={inspect ? `/events/${encodeURIComponent(inspect.event_id)}` : '/events'}>
                {inspect ? 'Event details' : 'Browse events'}
              </Link>
            </Button>
          </div>
        </div>
      </Card>

      <ConfirmDialog
        open={releaseConfirmOpen}
        title="Release your RSVP seat?"
        description={
          inspect
            ? `Releasing your seat for ${inspect.event_title} cancels your registration and invalidates your QR ticket so another applicant can attend.`
            : 'Releasing your seat cancels your registration and invalidates your QR ticket.'
        }
        confirmLabel="Release my seat"
        cancelLabel="Keep my seat"
        destructive
        busy={busyAction === 'release'}
        onConfirm={() => void submitAction('release')}
        onCancel={() => {
          if (busyAction === null) setReleaseConfirmOpen(false);
        }}
      />
    </div>
  );
}
