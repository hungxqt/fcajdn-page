import { useEffect, useRef, useState } from 'react';
import { OfflineDiscardDialog } from '@/components/check-in/OfflineDiscardDialog';
import { Button } from '@/components/ui/Button';
import { Modal } from '@/components/ui/Modal';
import { apiFetch } from '@/lib/api';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { formatEventDateTime } from '@/lib/format';
import type { OfflineGuardRequest } from '@/lib/offlineGuardPresenter';
import { getOwnPendingSummary, type OwnPendingSummary } from '@/lib/offlineCheckInStore';
import { syncOwnPendingCheckIns } from '@/lib/offlineSync';

/** Fixed, names no account and no count (ADR-multi-account 3.10.5). */
export const OTHER_ACCOUNTS_KEPT_SENTENCE =
  'Check-ins that other accounts recorded offline on this device are kept for those accounts.';

function useBrowserOnline(): boolean {
  const [online, setOnline] = useState(() => typeof navigator === 'undefined' || navigator.onLine !== false);
  useEffect(() => {
    const update = () => setOnline(navigator.onLine !== false);
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }, []);
  return online;
}

function plural(count: number): string {
  return `${count} ${count === 1 ? 'check-in' : 'check-ins'}`;
}

/**
 * Before a switch or a sign-out: the active account's own pending check-ins, and only those, with
 * the option sets of ADR 3.10.5. Nothing here deletes a record except the owner's discard flow.
 */
export function OfflineCheckInGuardDialog({
  request,
  onResolve,
}: {
  request: OfflineGuardRequest;
  onResolve: (proceed: boolean) => void;
}) {
  const online = useBrowserOnline();
  const [summary, setSummary] = useState<OwnPendingSummary>(request.summary);
  const [phase, setPhase] = useState<'choose' | 'syncing' | 'discarding'>('choose');
  const [discardIndex, setDiscardIndex] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [titles, setTitles] = useState<Record<string, string>>({});
  const mountedRef = useRef(true);
  const syncRef = useRef<HTMLButtonElement | null>(null);
  const keepRef = useRef<HTMLButtonElement | null>(null);
  const isSwitch = request.operation === 'switch';
  const signsOutSeveral = request.operation === 'sign_out_all_accounts';
  const initialEvents = useRef(request.summary.events.map((event) => event.eventId));

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Event titles for the owner's own records (pending records keep no title).
  useEffect(() => {
    if (typeof navigator !== 'undefined' && navigator.onLine === false) return undefined;
    let active = true;
    for (const eventId of initialEvents.current) {
      void apiFetch<{ title?: string }>(`/api/v1/events/${encodeURIComponent(eventId)}`)
        .then((event) => {
          if (active && event?.title) setTitles((prev) => ({ ...prev, [eventId]: event.title as string }));
        })
        .catch(() => undefined);
    }
    return () => {
      active = false;
    };
  }, []);

  const deadline = summary.syncClosesAt ? formatEventDateTime(summary.syncClosesAt) : null;
  const busy = phase === 'syncing';

  const refreshSummary = async (): Promise<OwnPendingSummary> => {
    const next = await getOwnPendingSummary();
    if (mountedRef.current) setSummary(next);
    return next;
  };

  const syncNow = async () => {
    setPhase('syncing');
    setError(null);
    try {
      const run = await syncOwnPendingCheckIns();
      const next = await getOwnPendingSummary();
      if (next.count === 0) {
        onResolve(true);
        return;
      }
      if (!mountedRef.current) return;
      setSummary(next);
      const failure = run.events.find((event) => event.error)?.error;
      setError(
        failure
          ? `${plural(next.count)} could not be synced. ${failure.message}`
          : `${plural(next.count)} are still waiting to sync.`,
      );
    } catch (err) {
      if (mountedRef.current) setError(getFriendlyErrorMessage(err));
    } finally {
      if (mountedRef.current) setPhase((current) => (current === 'syncing' ? 'choose' : current));
    }
  };

  const discardTarget = phase === 'discarding' ? summary.events[discardIndex] : undefined;

  return (
    <>
      <Modal
        open={phase !== 'discarding'}
        size="md"
        title={`${plural(summary.count)} waiting to sync`}
        onClose={() => {
          if (!busy) onResolve(false);
        }}
        initialFocusRef={online ? syncRef : keepRef}
        footer={
          <>
            <Button type="button" variant="secondary" disabled={busy} onClick={() => onResolve(false)}>
              Cancel
            </Button>
            {isSwitch ? null : (
              <Button
                type="button"
                variant="destructive-outline"
                disabled={busy || !online}
                onClick={() => {
                  setError(null);
                  setDiscardIndex(0);
                  setPhase('discarding');
                }}
              >
                Discard and sign out
              </Button>
            )}
            <Button ref={keepRef} type="button" variant="outline" disabled={busy} onClick={() => onResolve(true)}>
              {isSwitch ? 'Switch and keep them' : 'Sign out and keep them'}
            </Button>
            <Button
              ref={syncRef}
              type="button"
              variant="primary"
              loading={busy}
              disabled={!online}
              onClick={() => void syncNow()}
            >
              {isSwitch ? 'Sync now and switch' : 'Sync now and sign out'}
            </Button>
          </>
        }
      >
        <div className="ui-flex ui-flex-col ui-gap-3 text-sm text-text-muted">
          <p className="ui-m-0">
            You recorded {plural(summary.count)} offline on this device that {summary.count === 1 ? 'is' : 'are'} not
            synced yet.
          </p>
          {summary.events.length > 0 ? (
            <ul className="ui-m-0 ui-flex ui-flex-col ui-gap-1 pl-5" aria-label="Check-ins waiting to sync">
              {summary.events.map((event) => (
                <li key={event.eventId}>
                  <span className="text-text-strong">{titles[event.eventId] ?? 'An event'}</span>:{' '}
                  {plural(event.count)}
                  {event.syncClosesAt ? (
                    <>
                      , sync before{' '}
                      <time dateTime={event.syncClosesAt} className="font-mono tabular-nums">
                        {formatEventDateTime(event.syncClosesAt)}
                      </time>
                    </>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : null}
          <p className="ui-m-0">
            {plural(summary.count)} {summary.count === 1 ? 'stays' : 'stay'} on this device. Only you can sync{' '}
            {summary.count === 1 ? 'it' : 'them'}, after you sign in again{deadline ? `, before ${deadline}` : ''}.
          </p>
          {signsOutSeveral ? <p className="ui-m-0">{OTHER_ACCOUNTS_KEPT_SENTENCE}</p> : null}
          {!online ? (
            <p className="ui-m-0 text-text-strong" role="status">
              You are offline. Syncing needs a connection.
            </p>
          ) : null}
          {error ? (
            <p
              className="ui-m-0 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-3 text-status-error-text"
              role="alert"
            >
              {error}
            </p>
          ) : null}
        </div>
      </Modal>
      {discardTarget ? (
        <OfflineDiscardDialog
          open
          eventId={discardTarget.eventId}
          eventTitle={titles[discardTarget.eventId] ?? null}
          skipFirstConfirmation
          onClose={() => {
            setPhase('choose');
            void refreshSummary();
          }}
          onDiscarded={() => {
            void refreshSummary().then((next) => {
              if (next.count === 0) {
                onResolve(true);
                return;
              }
              if (!mountedRef.current) return;
              // The next event with records, if any; otherwise back to the choice.
              const remaining = next.events.findIndex((event) => event.count > 0);
              if (remaining >= 0) {
                setDiscardIndex(remaining);
              } else {
                setPhase('choose');
              }
            });
          }}
        />
      ) : null}
    </>
  );
}
