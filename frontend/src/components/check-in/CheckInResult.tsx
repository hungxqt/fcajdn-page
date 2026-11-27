import type { Ref } from 'react';
import { AlertCircle, AlertTriangle, CheckCircle2, RotateCcw } from 'lucide-react';
import { Badge } from '../ui/Card';
import { Button } from '../ui/Button';
import { formatEventDateTime } from '../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../lib/tickets';
import type { CheckInCredential, CheckInResponse } from '../../types/api';

export type CheckInSubmissionOutcome =
  | { kind: 'response'; response: CheckInResponse; credential: CheckInCredential }
  | { kind: 'uncertain'; message: string; credential: CheckInCredential }
  | { kind: 'error'; message: string; credential: CheckInCredential };

const RECEIPT_METHOD_LABEL = {
  qr: 'Scanned QR code',
  manual: 'Entered ticket code',
  manual_search: 'Guest search',
};

export function CheckInResult({
  outcome,
  submitting,
  onRetry,
  nextScanAction,
  compact = false,
  express = false,
  focusRef,
}: {
  outcome: CheckInSubmissionOutcome | null;
  submitting: boolean;
  onRetry: (credential: CheckInCredential) => void;
  nextScanAction?: React.ReactNode;
  compact?: boolean;
  express?: boolean;
  focusRef?: Ref<HTMLElement>;
}) {
  if (!outcome) return null;

  if (outcome.kind === 'response') {
    const { response } = outcome;
    const isNew = response.result === 'checked_in';
    const isOfflineQueued = response.check_in.id.startsWith('offline-');
    const time = formatEventDateTime(response.check_in.checked_in_at);
    const sentence = isNew
      ? `${response.participant.name} checked in at ${time}`
      : `${response.participant.name} was already checked in at ${time}`;

    if (compact) {
      return (
        <aside
          ref={focusRef}
          tabIndex={-1}
          className={`fixed inset-x-ext-16 bottom-4 z-40 rounded-md border border-solid p-4 shadow-overlay sm:inset-x-auto sm:right-7 sm:max-w-modal ${isNew ? 'border-status-success-border bg-status-success-surface' : 'border-status-warning-border bg-status-warning-surface'}`}
          role="status"
          aria-live="polite"
        >
          <div className="ui-flex ui-items-center ui-gap-3 ui-text-sm text-text-strong">
            {isNew ? <CheckCircle2 className="size-6 shrink-0" aria-hidden="true" /> : <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />}
            <strong>{sentence}</strong>
            {isOfflineQueued ? <Badge tone="outline">Queued offline</Badge> : null}
          </div>
        </aside>
      );
    }

    return (
      <section
        ref={focusRef}
        tabIndex={-1}
        className={`ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid bg-surface-base p-6 shadow-card ${isNew ? 'border-border-focus' : 'border-border-default bg-surface-muted'}`}
        role="status"
        aria-live="polite"
      >
        <div className="ui-flex ui-items-start ui-gap-3">
          {isNew ? <CheckCircle2 className="size-6 shrink-0" aria-hidden="true" /> : <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />}
          <div className="min-w-0 ui-flex-1">
            <h3 className="ui-m-0 text-lg ui-font-semibold text-text-strong">
              {isNew ? 'Check-in successful' : 'Checked in'}
            </h3>
            <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-default">{sentence}</p>
            <div className="ui-mt-2 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <span className="ui-font-semibold text-text-strong">{response.participant.name}</span>
              <Badge tone="ink">{participationRoleLabel(response.participant.type)}</Badge>
              {isOfflineQueued ? <Badge tone="outline">Queued offline · pending sync</Badge> : null}
            </div>
          </div>
        </div>
        <dl className="ui-m-0 grid gap-x-4 gap-y-2 ui-text-sm text-text-muted sm:grid-cols-2">
          <div><dt className="ui-font-medium text-text-default">Ticket code</dt><dd className="ui-m-0 font-mono tabular-nums text-text-strong">{formatTicketId(response.ticket_id)}</dd></div>
          <div><dt className="ui-font-medium text-text-default">Method</dt><dd className="ui-m-0">{RECEIPT_METHOD_LABEL[response.check_in.method]} · {response.check_in.checked_in_by.name}</dd></div>
        </dl>
        <p className="ui-m-0 ui-text-sm text-text-muted">Match the name and role with the person at the entrance.</p>
        {nextScanAction ? <div className="ui-flex ui-flex-wrap ui-gap-3">{nextScanAction}</div> : null}
      </section>
    );
  }

  if (outcome.kind === 'uncertain') {
    return (
      <section ref={focusRef} tabIndex={-1} className={`ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid p-6 ${express ? 'border-status-error-ring bg-status-error-surface text-status-error-text' : 'border-border-focus bg-surface-muted'}`} role="alert">
        <div className="ui-flex ui-items-start ui-gap-3">
          <AlertTriangle className="size-6 shrink-0" aria-hidden="true" />
          <div className="min-w-0 ui-flex-1">
            <h3 className="ui-m-0 text-lg ui-font-semibold text-text-strong">{outcome.message}</h3>
            <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-muted">The connection was interrupted before a response arrived. Resubmitting the same ticket code does not create a duplicate record.</p>
          </div>
        </div>
        <div className="ui-flex ui-flex-wrap ui-gap-3">
          <Button size="lg" loading={submitting} onClick={() => onRetry(outcome.credential)}>
            <RotateCcw className="size-ext-16" aria-hidden="true" />
            <span>Retry with the same ticket code</span>
          </Button>
          {nextScanAction}
        </div>
      </section>
    );
  }

  return (
    <section ref={focusRef} tabIndex={-1} className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-6 text-status-error-text" role="alert">
      <div className="ui-flex ui-items-start ui-gap-3">
        <AlertCircle className="size-6 shrink-0" aria-hidden="true" />
        <div className="min-w-0 ui-flex-1">
          <h3 className="ui-m-0 text-lg ui-font-semibold">Check-in failed</h3>
          <p className="ui-m-0 ui-mt-2 ui-text-sm">{outcome.message}</p>
        </div>
      </div>
      {nextScanAction ? <div className="ui-flex ui-flex-wrap ui-gap-3">{nextScanAction}</div> : null}
    </section>
  );
}
