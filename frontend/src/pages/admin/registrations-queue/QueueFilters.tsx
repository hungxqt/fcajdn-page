import { AlertTriangle, Search, X } from 'lucide-react';
import { Button } from '../../../components/ui/Button';
import { Card } from '../../../components/ui/Card';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import type { RegistrationStatus } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueFilters({ model }: { model: AdminRegistrationsQueueModel }) {
  const { eventIdParam, status, lifecycle, queueCategory, stalledOnly, sort, searchInput, setSearchInput, result, updateParam, filteredEventTitle } = model;
  return (
    <Card compact>
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-4">
        <label className="ui-flex ui-flex-col ui-gap-2 xl:col-span-2"><span className="text-sm font-medium text-text-strong">Tìm theo tên, email ứng viên hoặc sự kiện</span><span className="relative"><Search className="pointer-events-none absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-muted" aria-hidden="true" /><Input type="search" className="min-h-control-lg pl-10" maxLength={100} autoCorrect="off" autoCapitalize="none" spellCheck={false} placeholder="Tên, email hoặc sự kiện" value={searchInput} onChange={(event) => setSearchInput(event.target.value)} /></span></label>
        <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium text-text-strong">Trạng thái</span><NativeSelect className="min-h-control-lg" value={status} onChange={(event) => { const nextStatus = event.target.value as RegistrationStatus; updateParam({ status: nextStatus, sort: nextStatus === 'pending' ? 'priority' : 'applied_at' }); }}><option value="waitlisted">Danh sách chờ</option><option value="pending">Chờ duyệt</option><option value="registered">Đã được duyệt</option><option value="rejected">Bị từ chối</option><option value="cancelled">Đã hủy</option></NativeSelect></label>
        <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium text-text-strong">Thời điểm</span><NativeSelect className="min-h-control-lg" value={lifecycle} onChange={(event) => updateParam({ lifecycle: event.target.value === 'all' ? null : event.target.value })}><option value="all">Tất cả thời điểm</option><option value="active">Đang mở xử lý</option><option value="expired">Đã qua giờ / Đã đóng</option></NativeSelect></label>
        <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium text-text-strong">Lọc nguồn hàng đợi</span><NativeSelect className="min-h-control-lg" value={queueCategory} onChange={(event) => updateParam({ queue_category: event.target.value === 'all' ? null : event.target.value })}><option value="all">Tất cả nguồn đơn</option><option value="direct_pending">Đăng ký trực tiếp</option><option value="promoted_waitlist">Chuyển từ danh sách chờ</option><option value="targeted_extra">Suất bổ sung riêng</option></NativeSelect></label>
        <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium text-text-strong">Sắp xếp</span><NativeSelect className="min-h-control-lg" value={sort} onChange={(event) => updateParam({ sort: event.target.value })}><option value="priority">Thứ tự ưu tiên FIFO</option><option value="applied_at">Nộp sớm nhất trước</option><option value="-applied_at">Nộp gần nhất trước</option><option value="pending_since">Chờ duyệt lâu nhất trước</option><option value="-pending_since">Chờ duyệt mới nhất trước</option></NativeSelect></label>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 xl:col-span-2"><Button size="lg" variant={stalledOnly ? 'primary' : 'outline'} aria-pressed={stalledOnly} onClick={() => updateParam({ stalled: stalledOnly ? null : 'true' })}><AlertTriangle className="size-ext-16" aria-hidden="true" /> Chỉ đơn quá hạn</Button>{eventIdParam ? <Button size="lg" variant="outline" onClick={() => updateParam({ event_id: null })}><X className="size-ext-16" aria-hidden="true" /> Xóa lọc {filteredEventTitle || 'sự kiện'}</Button> : null}<span className="ml-auto self-center font-mono text-sm text-text-muted tabular-nums">{result ? `${result.meta.total_items} đơn` : ''}</span></div>
      </div>
    </Card>
  );
}
