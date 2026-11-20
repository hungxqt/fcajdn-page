import { Link } from 'react-router-dom';
import { Calendar, MessageSquare, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import {
  computeEffectiveRegistrationStatus,
  EXTRA_SLOT_PENDING_NOTICE,
  formatDateRange,
  formatEventDateTime,
  PROMOTION_NOTICE,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  WAITLIST_NOTICE,
} from '../../lib/format';
import type {
  ListResponse,
  MyRegistrationApplicationView,
  RegistrationView,
} from '../../types/api';

export type RegistrationFilterStatus =
  | 'all'
  | 'waitlisted'
  | 'pending'
  | 'registered'
  | 'rejected'
  | 'cancelled';

export type RegistrationTimeFilter = 'upcoming' | 'past' | 'all';

export type RegistrationSortOption =
  | '-applied_at'
  | 'applied_at'
  | 'event_starts_at'
  | '-event_starts_at';

export function RegistrationsTab({
  regs,
  regsLoading,
  regsError,
  regSuccess,
  regStatus,
  regTime,
  regSort,
  hasRegFilter,
  nowMs,
  downloadingIcsRowIds,
  onStatusChange,
  onTimeChange,
  onSortChange,
  onResetFilters,
  onPageChange,
  onRequestCancel,
  onDownloadRowIcs,
}: {
  regs: ListResponse<RegistrationView> | null;
  regsLoading: boolean;
  regsError: string | null;
  regSuccess: string | null;
  regStatus: RegistrationFilterStatus;
  regTime: RegistrationTimeFilter;
  regSort: RegistrationSortOption;
  hasRegFilter: boolean;
  nowMs: number;
  downloadingIcsRowIds: Set<string>;
  onStatusChange: (status: RegistrationFilterStatus) => void;
  onTimeChange: (time: RegistrationTimeFilter) => void;
  onSortChange: (sort: RegistrationSortOption) => void;
  onResetFilters: () => void;
  onPageChange: (page: number) => void;
  onRequestCancel: (reg: RegistrationView) => void;
  onDownloadRowIcs: (rowId: string, eventId: string) => void;
}) {
  return (
    <div className="flex flex-col gap-4">
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <select
            aria-label="Lọc trạng thái đăng ký"
            className="select select-inline"
            value={regStatus}
            onChange={(e) => onStatusChange(e.target.value as RegistrationFilterStatus)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="waitlisted">Danh sách chờ</option>
            <option value="pending">Chờ duyệt</option>
            <option value="registered">Đã được duyệt</option>
            <option value="rejected">Bị từ chối</option>
            <option value="cancelled">Đã hủy</option>
          </select>

          <select
            aria-label="Lọc thời gian sự kiện"
            className="select select-inline"
            value={regTime}
            onChange={(e) => onTimeChange(e.target.value as RegistrationTimeFilter)}
          >
            <option value="all">Tất cả thời gian</option>
            <option value="upcoming">Sắp diễn ra</option>
            <option value="past">Đã qua</option>
          </select>

          <select
            aria-label="Sắp xếp đăng ký"
            className="select select-inline"
            value={regSort}
            onChange={(e) => onSortChange(e.target.value as RegistrationSortOption)}
          >
            <option value="-applied_at">Mới nộp nhất trước</option>
            <option value="applied_at">Nộp sớm nhất trước</option>
            <option value="event_starts_at">Sự kiện gần nhất</option>
            <option value="-event_starts_at">Sự kiện xa nhất</option>
          </select>
        </div>
      </Card>

      {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}
      {regSuccess ? <Alert tone="success">{regSuccess}</Alert> : null}

      {regsLoading && !regs ? (
        <LoadingState label="Đang tải danh sách đăng ký..." />
      ) : !regs || regs.data.length === 0 ? (
        hasRegFilter ? (
          <EmptyState
            title="Không có đơn đăng ký phù hợp bộ lọc"
            description="Thử thay đổi bộ lọc trạng thái hoặc khoảng thời gian sự kiện."
            action={
              <Button variant="outline" onClick={onResetFilters}>
                Xóa bộ lọc
              </Button>
            }
          />
        ) : (
          <EmptyState
            title="Bạn chưa có đơn đăng ký tham dự nào"
            description="Tìm sự kiện bạn quan tâm và nộp đơn tham dự ngay."
            action={
              <Link to="/events" className="btn btn-primary">
                Xem danh sách sự kiện
              </Link>
            }
          />
        )
      ) : (
        <>
          <div className="flex flex-col gap-3">
            {regs.data.map((reg) => {
              const effective = computeEffectiveRegistrationStatus(
                reg.status,
                reg.event.status,
                reg.event.starts_at,
                reg.effective_status,
                nowMs,
              );
              const canWithdrawPending =
                reg.status === 'pending' &&
                effective === 'pending' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const canLeaveWaitlist =
                reg.status === 'waitlisted' &&
                effective === 'waitlisted' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const fromFallback = reg.application?.source_type === 'speaker_fallback';
              const promoted = Boolean(reg.application?.promoted_at);
              const hasTargetedExtraPending = Boolean(
                (reg as RegistrationView & { has_targeted_extra_slot?: boolean })
                  .has_targeted_extra_slot ||
                  (
                    reg.application as
                      | (MyRegistrationApplicationView & { promotion_mode?: string | null })
                      | null
                  )?.promotion_mode === 'targeted_extra',
              );
              const canCancelConfirmed =
                reg.status === 'registered' &&
                effective === 'registered' &&
                reg.event.status === 'published' &&
                (!reg.can_cancel_until ||
                  new Date(reg.can_cancel_until).getTime() > nowMs);
              const eventStartsMs = new Date(reg.event.starts_at).getTime();
              const canReapply =
                (reg.status === 'rejected' || reg.status === 'cancelled') &&
                reg.event.status === 'published' &&
                (!Number.isFinite(eventStartsMs) || eventStartsMs > nowMs);
              const canViewTicket =
                reg.status === 'registered' ||
                (reg.status === 'cancelled' && Boolean(reg.registered_at));
              const canExportRowIcs =
                reg.status === 'registered' &&
                (reg.event.status === 'published' ||
                  reg.event.status === 'completed' ||
                  reg.event.status === 'cancelled');
              const eventEndsMs = new Date(reg.event.ends_at).getTime();
              const canGiveFeedback =
                reg.status === 'registered' &&
                (reg.event.status === 'published' || reg.event.status === 'completed') &&
                Number.isFinite(eventEndsMs) &&
                nowMs >= eventEndsMs &&
                nowMs < eventEndsMs + 30 * 24 * 60 * 60 * 1000;
              const appliedAt = reg.applied_at ?? reg.registered_at;

              return (
                <Card key={reg.id} compact>
                  <div className="flex items-start justify-between gap-4 flex-wrap">
                    <div className="participation-item-main">
                      <div className="flex items-center gap-2 flex-wrap">
                        <Badge tone={registrationStatusBadgeTone(effective)}>
                          {registrationStatusLabel(effective, reg.status)}
                          {effective === 'waitlisted' && reg.waitlist_position
                            ? ` · vị trí #${reg.waitlist_position}`
                            : ''}
                        </Badge>
                        {reg.status === 'registered' && effective !== 'registered' ? (
                          <Badge tone="ink">Đã xác nhận tham dự</Badge>
                        ) : null}
                        {effective === 'pending' && hasTargetedExtraPending ? (
                          <Badge tone="outline">Chờ duyệt suất bổ sung</Badge>
                        ) : null}
                        {fromFallback ? (
                          <Badge tone="outline">Dự phòng từ đơn trình bày</Badge>
                        ) : null}
                        {appliedAt ? (
                          <span className="text-xs text-subtle tabular-nums">
                            Nộp đơn lúc {formatEventDateTime(appliedAt)}
                          </span>
                        ) : null}
                        {reg.registered_at && reg.application ? (
                          <span className="text-xs text-subtle tabular-nums">
                            · Xác nhận lúc {formatEventDateTime(reg.registered_at)}
                          </span>
                        ) : null}
                      </div>
                      <Link
                        to={`/events/${reg.event.id}`}
                        className="participation-item-title"
                      >
                        {reg.event.title}
                      </Link>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        {formatDateRange(reg.event.starts_at, reg.event.ends_at)}
                      </div>

                      {effective === 'waitlisted' ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {WAITLIST_NOTICE}
                        </div>
                      ) : effective === 'waitlist_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã bắt đầu khi bạn vẫn đang trong danh sách chờ.
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã kết thúc khi bạn vẫn đang trong danh sách chờ.
                        </div>
                      ) : reg.status === 'waitlisted' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã bị hủy — danh sách chờ không còn hiệu lực.
                        </div>
                      ) : effective === 'pending' && hasTargetedExtraPending ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          {EXTRA_SLOT_PENDING_NOTICE}
                        </div>
                      ) : effective === 'pending' && promoted ? (
                        <div className="mt-2 text-xs text-subtle" role="note">
                          Bạn đã được chuyển từ danh sách chờ sang chờ duyệt. {PROMOTION_NOTICE}
                        </div>
                      ) : effective === 'pending' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Đơn đã nộp và đang chờ Ban tổ chức xét duyệt — suất tham dự chưa được giữ
                          và chưa phải vé tham dự chính thức.
                        </div>
                      ) : effective === 'application_expired' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã bắt đầu khi đơn vẫn đang chờ duyệt — không thể phê duyệt hoặc
                          rút đơn.
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_completed' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã kết thúc khi đơn vẫn đang chờ duyệt.
                        </div>
                      ) : reg.status === 'pending' && effective === 'event_cancelled' ? (
                        <div className="mt-2 text-xs text-subtle">
                          Sự kiện đã bị hủy — đơn đang chờ duyệt không còn hiệu lực xét duyệt.
                        </div>
                      ) : null}

                      {reg.application?.reason ? (
                        <div className="mt-2 text-xs note-box">
                          <strong>Lý do tham gia:</strong> {reg.application.reason}
                        </div>
                      ) : null}

                      {reg.application?.review_note ? (
                        <div
                          className={`mt-2 text-xs ${
                            reg.status === 'rejected' ? 'note-box-destructive' : 'note-box'
                          }`}
                        >
                          <strong>Phản hồi xét duyệt:</strong> {reg.application.review_note}
                        </div>
                      ) : null}
                    </div>

                    <div className="flex items-center gap-2 flex-wrap">
                      {canViewTicket ? (
                        <Link
                          to={`/me/participations/${encodeURIComponent(reg.id)}/ticket`}
                          className={
                            effective === 'registered'
                              ? 'btn btn-primary btn-sm'
                              : 'btn btn-outline btn-sm'
                          }
                        >
                          <Ticket size={14} aria-hidden="true" />
                          Xem vé
                        </Link>
                      ) : null}
                      {canExportRowIcs ? (
                        <Button
                          variant="outline"
                          size="sm"
                          loading={downloadingIcsRowIds.has(reg.id)}
                          onClick={() => onDownloadRowIcs(reg.id, reg.event.id)}
                        >
                          <Calendar size={14} aria-hidden="true" />
                          Tải lịch (.ics)
                        </Button>
                      ) : null}
                      {canGiveFeedback ? (
                        <Link
                          to={`/events/${encodeURIComponent(reg.event.id)}?tab=feedback`}
                          className="btn btn-outline btn-sm"
                        >
                          <MessageSquare size={14} aria-hidden="true" />
                          Đánh giá sự kiện
                        </Link>
                      ) : null}
                      <Link to={`/events/${reg.event.id}`} className="btn btn-secondary btn-sm">
                        Xem sự kiện
                      </Link>
                      {canWithdrawPending ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Rút đơn
                        </Button>
                      ) : null}
                      {canLeaveWaitlist ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Rời danh sách chờ
                        </Button>
                      ) : null}
                      {canCancelConfirmed ? (
                        <Button
                          variant="destructive-outline"
                          size="sm"
                          onClick={() => onRequestCancel(reg)}
                        >
                          Hủy đăng ký
                        </Button>
                      ) : null}
                      {canReapply ? (
                        <Link to={`/events/${reg.event.id}`} className="btn btn-outline btn-sm">
                          Nộp đơn lại
                        </Link>
                      ) : null}
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
          <Pagination meta={regs.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}
