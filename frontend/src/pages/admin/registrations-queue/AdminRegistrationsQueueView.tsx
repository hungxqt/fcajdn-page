import { Alert } from '../../../components/ui/Alert';
import { QueueDialogs } from './QueueDialogs';
import { QueueFilters } from './QueueFilters';
import { QueueTable } from './QueueTable';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function AdminRegistrationsQueueView({ model }: { model: AdminRegistrationsQueueModel }) {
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
      {model.actionSuccess ? <Alert tone="success">{model.actionSuccess}</Alert> : null}
      {model.actionError ? <Alert tone="destructive">{model.actionError}</Alert> : null}
      <QueueFilters model={model} />
      <QueueTable model={model} />
      <QueueDialogs model={model} />
    </div>
  );
}
