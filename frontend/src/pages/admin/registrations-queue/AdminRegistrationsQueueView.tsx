import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Modal } from '../../../components/ui/Modal';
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
