import { Check, X } from 'lucide-react';
import { BatchReviewModal } from '../../../components/admin/BatchReviewModal';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { LiveStatusBadge } from '../../../components/ui/LiveStatusBadge';
import { Modal } from '../../../components/ui/Modal';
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
    canBatchApprove,
    canBatchReject,
    batchDecision,
    setBatchDecision,
    clearSelection,
    handleBatchSuccess,
    load,
    selectedEvent,
  } = model;

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="page-header">
        <div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h1 className="page-title">Attendee review queue</h1>
            <LiveStatusBadge module="realtime.review_queue" showWhenPaused={false} />
          </div>
          <p className="page-subtitle">
            Review applications and choose who attends.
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
          pending review for over 48 hours — prioritize reviewing or batch processing them.
        </Alert>
      ) : null}

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <QueueFilters model={model} />
      {selectedEvent ? (
        <div className="flex min-w-0 items-baseline gap-2">
          <h2 className="truncate text-base font-semibold" title={selectedEvent.title}>{selectedEvent.title}</h2>
          <span className="shrink-0 text-sm text-text-muted tabular-nums">
            {selectedEvent.registered_count}/{selectedEvent.capacity} seats
          </span>
        </div>
      ) : null}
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
            {model.status === 'pending' || model.status === 'all' ? (
              <Button
                size="sm"
                variant="primary"
                disabled={!canBatchApprove}
                onClick={() => setBatchDecision('approve')}
              >
                <Check size={14} aria-hidden="true" />
                Approve selected ({effectiveSelectedIds.length})
              </Button>
            ) : null}
            <Button
              size="sm"
              variant="destructive"
              disabled={!canBatchReject}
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

      <BatchReviewModal
        open={Boolean(batchDecision && singleEventSummary)}
        decision={batchDecision ?? 'approve'}
        eventId={singleEventSummary?.id ?? ''}
        eventTitle={singleEventSummary?.title ?? ''}
        registrationIds={effectiveSelectedIds}
        capacity={singleEventSummary?.capacity}
        generalRegisteredCount={singleEventSummary?.registered_count}
        onClose={() => setBatchDecision(null)}
        onSuccess={(res) => void handleBatchSuccess(res)}
        onConflictRefresh={() => void load()}
      />

      <Modal
        open={Boolean(model.overLimitItem)}
        title="Approve above the capacity target?"
        onClose={() => { if (model.approvingId === null) model.setOverLimitItem(null); }}
        footer={<>
          <Button variant="secondary" disabled={model.approvingId !== null} onClick={() => model.setOverLimitItem(null)}>Cancel</Button>
          <Button loading={model.approvingId !== null} onClick={() => { if (model.overLimitItem) void model.handleQuickApprove(model.overLimitItem, true); }}>Confirm approval</Button>
        </>}
      >
        {model.overLimitItem ? <p className="ui-m-0">Approving <strong>{model.overLimitItem.applicant.name}</strong> for "{model.overLimitItem.event.title}" exceeds the event target or venue limit. Capacity is advisory; confirm only if the organizers accept the over-capacity warning.</p> : null}
      </Modal>
    </div>
  );
}
