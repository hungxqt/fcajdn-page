import { formatEventDateTime } from '../../../lib/format';
import { computeCheckInWindowBounds } from '../../../lib/tickets';
import type { EventSummaryView } from '../../../types/api';

export function describeEventAdmissionAvailability(event: EventSummaryView): {
  hardBlocked: boolean;
  notice: string | null;
} {
  if (event.status === 'draft') {
    return {
      hardBlocked: true,
      notice: 'Sự kiện đang ở trạng thái bản nháp — chưa mở cổng check-in.',
    };
  }
  if (event.status === 'cancelled') {
    return {
      hardBlocked: true,
      notice:
        'Sự kiện đã bị hủy — không thể thực hiện check-in mới.' +
        ' Lịch sử điểm danh vẫn được lưu giữ bên dưới.',
    };
  }
  if (event.status === 'completed') {
    return {
      hardBlocked: true,
      notice:
        'Sự kiện đã kết thúc — cổng check-in đã đóng.' +
        ' Bạn vẫn có thể xem lại lịch sử điểm danh.',
    };
  }

  const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
  const nowMs = Date.now();
  if (opensAtIso && nowMs < new Date(opensAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice:
        `Cổng check-in dự kiến mở lúc ${formatEventDateTime(opensAtIso)}` +
        ' (2 giờ trước khi bắt đầu). Máy chủ đối chiếu theo giờ chuẩn UTC.',
    };
  }
  if (closesAtIso && nowMs >= new Date(closesAtIso).getTime()) {
    return {
      hardBlocked: false,
      notice:
        `Khung giờ check-in đã qua mốc kết thúc (${formatEventDateTime(closesAtIso)}).` +
        ' Máy chủ sẽ từ chối lượt check-in mới.',
    };
  }
  return { hardBlocked: false, notice: null };
}

