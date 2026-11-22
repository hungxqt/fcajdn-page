import { Alert } from '../../../components/ui/Alert';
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
            Review attendee applications and select participants manually. Pending applications do not hold a seat, and capacity warnings never prevent approval.
          </p>
        </div>
      </div>
      {model.actionSuccess ? <Alert tone="success">{model.actionSuccess}</Alert> : null}
      {model.actionError ? <Alert tone="destructive">{model.actionError}</Alert> : null}
      <QueueFilters model={model} />
      <QueueTable model={model} />
    </div>
  );
}
