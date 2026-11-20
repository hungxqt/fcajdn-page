import { Link } from 'react-router-dom';
import { Alert } from '../../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Pagination } from '../../../components/ui/Pagination';
import {
  computeEffectiveRegistrationStatus, formatEventDateTime, formatPendingAge,
  registrationStatusBadgeTone, registrationStatusLabel,
} from '../../../lib/format';
import type { WaitlistController } from './useWaitlistPage';

export function WaitlistResults({ controller: c }: { controller: WaitlistController; }) {
  const {
    selectedItems,
    selectedEventId,
    setSelectedMap,
    openGrantModal,
    grantSubmitting,
    success,
    actionError,
    loadError,
    load,
    loading,
    result,
    canSelectAllCurrentPage,
    selectableCurrentPageRows,
    allSelectableChecked,
    toggleSelectAllOnPage,
    nowMs,
    isRowExpired,
    isRowSelectableForExtraSlot,
    selectedMap,
    toggleSelectRow,
    user,
    busyId,
    promote,
    openDialog,
    dialog,
    setParam,
  } = c;
  return (
    <>
      {selectedItems.length > 0 ? (
        <div className="batch-selection-bar" role="region" aria-label="Thao tác cấp suất bổ sung hàng loạt">
          <div className="text-sm">
            Đã chọn <strong>{selectedItems.length}</strong> ứng viên thuộc sự kiện{' '}
            <strong>{selectedItems[0].event_title}</strong>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setSelectedMap(new Map())}
              disabled={grantSubmitting}
            >
              Bỏ chọn
            </Button>
            <Button
              size="sm"
              onClick={() => openGrantModal(selectedItems)}
              disabled={busyId !== null || grantSubmitting}
            >
              Cấp suất bổ sung ({selectedItems.length})
            </Button>
          </div>
        </div>
      ) : null}

      <div role="status" aria-live="polite">
        {success ? <Alert tone="success">{success}</Alert> : null}
      </div>
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {loadError ? (
        <Alert tone="destructive">
          {loadError}{' '}
          <Button variant="secondary" size="sm" onClick={() => void load()}>
            Thử lại
          </Button>
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách chờ..." />
      ) : result && result.data.length === 0 ? (
        <EmptyState title="Không có ai trong danh sách chờ" description="Thử thay đổi bộ lọc." />
      ) : result ? (
        <div className="flex flex-col gap-3" aria-busy={loading}>
          {canSelectAllCurrentPage ? (
            <div className="flex items-center gap-2 text-xs text-muted">
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={allSelectableChecked}
                  onChange={toggleSelectAllOnPage}
                />
                <span>
                  Chọn tất cả ứng viên hợp lệ trên trang ({selectableCurrentPageRows.length})
                </span>
              </label>
            </div>
          ) : null}

          {result.data.map((item) => {
            const own = user?.id === item.user.id;
            const effectiveStatus = computeEffectiveRegistrationStatus(
              item.status,
              item.event_status,
              item.event_starts_at,
              item.effective_status,
              nowMs,
            );
            const expired = isRowExpired(item);
            const checked = selectedMap.has(item.id);
            const differentSelectedEvent =
              Boolean(selectedEventId) && selectedEventId !== item.event_id;
            const canSelectRow =
              isRowSelectableForExtraSlot(item) && (!differentSelectedEvent || checked);
            const canGrantSingle = isRowSelectableForExtraSlot(item) && busyId === null;
            const waitAgeSeconds = !expired
              ? Math.max(0, Math.floor((nowMs - new Date(item.waitlisted_at).getTime()) / 1000))
              : null;
            const waitAgeLabel = formatPendingAge(waitAgeSeconds);
            const stalledCount = expired ? 0 : (item.stalled_pending_count ?? 0);

            const expiredRowExplanation =
              effectiveStatus === 'event_completed'
                ? 'Sự kiện đã kết thúc — không thể chuyển duyệt hoặc cấp suất bổ sung.'
                : effectiveStatus === 'event_cancelled'
                  ? 'Sự kiện đã hủy — danh sách chờ không còn hiệu lực.'
                  : expired
                    ? 'Sự kiện đã bắt đầu — danh sách chờ đã hết hạn (vẫn có thể Từ chối để đóng hồ sơ).'
                    : null;

            return (
              <Card key={item.id} compact>
                <div className="flex items-start justify-between gap-4 flex-wrap">
                  <div className="flex items-start gap-3 participation-item-main">
                    <input
                      type="checkbox"
                      className="row-checkbox mt-1"
                      aria-label={`Chọn cấp suất bổ sung cho ${item.user.name}`}
                      checked={checked}
                      disabled={!canSelectRow}
                      title={
                        differentSelectedEvent
                          ? 'Chỉ có thể chọn nhiều ứng viên thuộc cùng một sự kiện'
                          : expiredRowExplanation ?? undefined
                      }
                      onChange={() => toggleSelectRow(item)}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="pill-balance-row">
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status)}
                        </Badge>
                        {item.fifo_position && !expired ? (
                          <Badge tone="outline">Vị trí #{item.fifo_position}</Badge>
                        ) : null}
                        <Badge tone="outline">
                          {item.source_type === 'speaker_fallback'
                            ? 'Dự phòng từ đơn trình bày'
                            : 'Đăng ký trực tiếp'}
                        </Badge>
                        {!expired && item.is_eligible_for_auto_promote ? (
                          <Badge tone="neutral">Đủ điều kiện tự động chuyển</Badge>
                        ) : null}
                        {item.user.status !== 'active' ? (
                          <Badge tone="destructive">
                            {item.user.status === 'deactivated'
                              ? 'Tài khoản đã đóng'
                              : 'Tài khoản bị khóa'}
                          </Badge>
                        ) : null}
                        {stalledCount > 0 ? (
                          <Badge tone="destructive">{stalledCount} đơn quá hạn</Badge>
                        ) : null}
                      </div>
                      <div className="mt-2 font-semibold">
                        {item.user.name} ·{' '}
                        <span className="text-sm text-muted">{item.user.email}</span>
                      </div>
                      <div className="mt-1">
                        <ApplicantAttendanceBadge
                          applicantId={item.user.id}
                          attendance={item.applicant_attendance}
                        />
                      </div>
                      <div className="text-sm text-muted mt-1 tabular-nums">
                        <Link to={`/admin/events/${item.event_id}`} className="link-underline">
                          {item.event_title}
                        </Link>{' '}
                        · {formatEventDateTime(item.event_starts_at)} · còn {item.seats_remaining}/
                        {item.event_capacity} chỗ · {item.active_pending_count} đơn chờ duyệt
                        {item.open_general_review_slots !== undefined
                          ? ` · ${item.open_general_review_slots} slot xem xét trống`
                          : ''}
                        {(item.allocated_extra_count ?? 0) > 0
                          ? ` · ${item.allocated_extra_count} suất bổ sung đang mở`
                          : ''}
                      </div>
                      <div className="text-xs text-subtle mt-1 tabular-nums">
                        Vào danh sách chờ lúc {formatEventDateTime(item.waitlisted_at)}
                        {waitAgeLabel ? ` · Đã chờ ${waitAgeLabel}` : ''}
                      </div>
                      <div className="mt-2 text-xs pre-line">
                        <strong>Lý do tham gia:</strong> {item.reason}
                      </div>
                      {expiredRowExplanation ? (
                        <div className="mt-2 text-xs text-subtle">{expiredRowExplanation}</div>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex flex-col items-end gap-2">
                    {own ? (
                      <span className="text-xs text-subtle">
                        Bạn không thể tự xử lý mục của chính mình.
                      </span>
                    ) : null}
                    <div className="flex items-center gap-2 flex-wrap">
                      <Button
                        size="sm"
                        onClick={() => void promote(item)}
                        disabled={!item.can_promote_fifo || expired || own || busyId !== null}
                        loading={busyId === item.id && !dialog}
                      >
                        Chuyển sang chờ duyệt
                      </Button>
                      {item.can_promote_with_override &&
                        !item.can_promote_fifo &&
                        !expired &&
                        !own ? (
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={busyId !== null}
                          onClick={() => openDialog({ kind: 'override', item })}
                        >
                          Ưu tiên ngoại lệ
                        </Button>
                      ) : null}
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={!canGrantSingle}
                        onClick={() => openGrantModal([item])}
                      >
                        Cấp suất bổ sung
                      </Button>
                      <Button
                        size="sm"
                        variant="destructive-outline"
                        disabled={own || item.event_status !== 'published' || busyId !== null}
                        onClick={() => openDialog({ kind: 'reject', item })}
                      >
                        Từ chối
                      </Button>
                    </div>
                  </div>
                </div>
              </Card>
            );
          })}
          <Pagination meta={result.meta} onPageChange={(p) => setParam('page', String(p))} />
        </div>
      ) : null}
    </>
  );
}
