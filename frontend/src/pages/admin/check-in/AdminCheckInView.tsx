import { EventChooser } from './EventChooser';
import { SelectedEventCheckIn } from './SelectedEventCheckIn';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function AdminCheckInView({ model }: { model: AdminCheckInModel }) {
  return (
    <div className="checkin-page">
      <div className="checkin-header">
        <h1 className="page-title">Check-in sự kiện</h1>
        <p className="page-subtitle">
          Chọn sự kiện, quét mã QR hoặc nhập mã vé để ghi nhận điểm danh cho người tham dự và diễn giả.
        </p>
      </div>
      <EventChooser model={model} />
      <SelectedEventCheckIn model={model} />
    </div>
  );
}
