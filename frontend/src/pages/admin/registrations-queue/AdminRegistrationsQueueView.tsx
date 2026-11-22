import { Check, X } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { QueueDialogs } from './QueueDialogs';
import { QueueFilters } from './QueueFilters';
import { QueueTable } from './QueueTable';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function AdminRegistrationsQueueView({ model }: { model: AdminRegistrationsQueueModel }) {
  const {
    stalePendingCount,
    staleFilterActive,
    updateParam,
    actionSuccess,
    actionError,
    selectionNotice,
    showSelection,
    effectiveSelectedIds,
    singleEventSummary,
    mixedEvents,
    selectedEventIds,
    setBatchDecision,
    clearSelection,
  } = model;

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header">
        <div>
          <h1 className="page-title">Attendee review queue</h1>
          <p className="page-subtitle">
            Review the FIFO priority order and application sources, and approve or reject event registration
            applications. Pending applications do not hold a seat until approved.
          </p>
        </div>
      </div>

      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title="Pending approval backlog"
          action={
            !staleFilterActive ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => updateParam({ status: 'pending', stale_hours: '48' })}
              >
                Filter &gt; 48h
              </Button>
            ) : undefined
          }
        >
          There are <strong className="tabular-nums">{stalePendingCount}</strong> applications
          pending review for over 48 hours — prioritize reviewing or batch processing them to
          avoid blocking the waitlist.
        </Alert>
      ) : null}

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <QueueFilters model={model} />
      <QueueTable model={model} />

      {showSelection && effectiveSelectedIds.length > 0 ? (
        <div
          className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4"
          role="region"
          aria-label="Batch review actions"
        >
          <div className="text-sm text-text-strong">
            Selected <strong className="tabular-nums">{effectiveSelectedIds.length}</strong>{' '}
            {effectiveSelectedIds.length === 1 ? 'application' : 'applications'}
            {singleEventSummary ? (
              <span className="text-text-muted">
                {' '}
                · Event: <strong className="text-text-strong">{singleEventSummary.title}</strong>
              </span>
            ) : null}
            {mixedEvents ? (
              <span className="text-status-error-text">
                {' '}
                · Selected applications belong to {selectedEventIds.length} different events — select
                applications from a single event to process in batch.
              </span>
            ) : null}
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <Button
              size="sm"
              variant="primary"
              disabled={mixedEvents || !singleEventSummary}
              onClick={() => setBatchDecision('approve')}
            >
              <Check size={14} aria-hidden="true" />
              Approve selected ({effectiveSelectedIds.length})
            </Button>
            <Button
              size="sm"
              variant="destructive"
              disabled={mixedEvents || !singleEventSummary}
              onClick={() => setBatchDecision('reject')}
            >
              <X size={14} aria-hidden="true" />
              Reject selected ({effectiveSelectedIds.length})
            </Button>
            <Button size="sm" variant="secondary" onClick={clearSelection}>
              Clear selection
            </Button>
          </div>
        </div>
      ) : null}

      <QueueDialogs model={model} />
    </div>
  );
}