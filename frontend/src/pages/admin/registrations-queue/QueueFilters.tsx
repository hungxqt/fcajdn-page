import { AlertTriangle, Search, X } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import type { RegistrationStatus } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueFilters({ model }: { model: AdminRegistrationsQueueModel }) {
  const { eventIdParam, status, lifecycle, queueCategory, stalledOnly, sort, searchInput,
    setSearchInput, result, updateParam, filteredEventTitle } = model;
  return (
<>
      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-3 flex-1">
            <div className="search-field-wrap">
              <Search size={15} className="search-field-icon" aria-hidden="true" />
              <input
                type="search"
                aria-label="Tìm theo tên, email ứng viên hoặc sự kiện"
                className="input input-with-search-icon"
                maxLength={100}
                autoCorrect="off"
                autoCapitalize="none"
                spellCheck={false}
                placeholder="Tìm theo tên, email ứng viên hoặc sự kiện..."
                value={searchInput}
                onChange={(e) => setSearchInput(e.target.value)}
              />
            </div>

            <select
              aria-label="Lọc trạng thái đơn đăng ký"
              className="select select-min-170"
              value={status}
              onChange={(e) => {
                const nextStatus = e.target.value as RegistrationStatus;
                updateParam({
                  status: nextStatus,
                  sort: nextStatus === 'pending' ? 'priority' : 'applied_at',
                });
              }}
            >
              <option value="waitlisted">Danh sách chờ</option>
              <option value="pending">Chờ duyệt</option>
              <option value="registered">Đã được duyệt</option>
              <option value="rejected">Bị từ chối</option>
              <option value="cancelled">Đã hủy</option>
            </select>

            <select
              aria-label="Lọc vòng đời sự kiện"
              className="select select-min-170"
              value={lifecycle}
              onChange={(e) =>
                updateParam({ lifecycle: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">Tất cả thời điểm</option>
              <option value="active">Đang mở xử lý</option>
              <option value="expired">Đã qua giờ / Đã đóng</option>
            </select>

            <select
              aria-label="Lọc nguồn hàng đợi"
              className="select select-min-190"
              value={queueCategory}
              onChange={(e) =>
                updateParam({ queue_category: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">Tất cả nguồn đơn</option>
              <option value="direct_pending">Đăng ký trực tiếp</option>
              <option value="promoted_waitlist">Chuyển từ danh sách chờ</option>
              <option value="targeted_extra">Suất bổ sung riêng</option>
            </select>

            <select
              aria-label="Sắp xếp đơn đăng ký"
              className="select select-min-200"
              value={sort}
              onChange={(e) => updateParam({ sort: e.target.value })}
            >
              <option value="priority">Thứ tự ưu tiên FIFO</option>
              <option value="applied_at">Nộp sớm nhất trước</option>
              <option value="-applied_at">Nộp gần nhất trước</option>
              <option value="pending_since">Chờ duyệt lâu nhất trước</option>
              <option value="-pending_since">Chờ duyệt mới nhất trước</option>
            </select>

            <button
              type="button"
              className="btn btn-outline btn-sm filter-toggle-btn"
              aria-pressed={stalledOnly}
              onClick={() => updateParam({ stalled: stalledOnly ? null : 'true' })}
            >
              <AlertTriangle size={14} aria-hidden="true" />
              <span>Chỉ đơn quá hạn</span>
            </button>

            {eventIdParam ? (
              <div className="flex items-center gap-2">
                <Badge tone="neutral">Sự kiện: {filteredEventTitle || eventIdParam}</Badge>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => updateParam({ event_id: null })}
                >
                  <X size={13} />
                  <span>Xóa lọc sự kiện</span>
                </Button>
              </div>
            ) : null}
          </div>

          <span className="text-xs text-muted tabular-nums">
            {result ? `${result.meta.total_items} đơn` : ''}
          </span>
        </div>
      </Card>
</>
  );
}
