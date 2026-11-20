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
          <h1 className="page-title">Hàng chờ duyệt tham dự</h1>
          <p className="page-subtitle">
            Xem xét thứ tự ưu tiên FIFO, nguồn gốc hồ sơ và phê duyệt hoặc từ chối đơn đăng ký tham
            dự sự kiện. Đơn chờ duyệt chưa giữ chỗ cho tới khi được phê duyệt.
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
