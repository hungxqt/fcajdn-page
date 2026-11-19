import { Link } from 'react-router-dom';
import { MailPlus } from 'lucide-react';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import type { EventView, NotificationSummaryView } from '../../types/api';

export function AdminEventNotificationsTab({
  event,
  notifSummary,
  onOpenManualEmail,
}: {
  event: EventView;
  notifSummary: NotificationSummaryView | null;
  onOpenManualEmail: () => void;
}) {
  return (
    <Card>
      <h2 className="section-title">Tiến độ gửi thông báo email công bố</h2>
      {notifSummary ? (
        <div className="grid-4 mt-3">
          <div className="stat-card">
            <div className="stat-label">Trạng thái Outbox</div>
            <div className="stat-value stat-value-sm">
              {notifSummary.outbox_status ?? 'Chưa kích hoạt'}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Tổng người nhận</div>
            <div className="stat-value">{notifSummary.total}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Đã gửi</div>
            <div className="stat-value">{notifSummary.sent}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Thất bại / Bỏ qua</div>
            <div className="stat-value">
              {notifSummary.failed} / {notifSummary.skipped}
            </div>
          </div>
        </div>
      ) : (
        <p className="text-muted m-0">
          Chưa có thống kê gửi email (sự kiện ở trạng thái bản nháp).
        </p>
      )}
      <div className="mt-4 flex flex-wrap items-center gap-2">
        <Button size="sm" onClick={onOpenManualEmail}>
          <MailPlus size={14} aria-hidden="true" />
          Gửi email thủ công
        </Button>
        <Link to={`/admin/notifications?event_id=${event.id}`} className="btn btn-outline btn-sm">
          Xem chi tiết nhật ký gửi email
        </Link>
      </div>
    </Card>
  );
}
