import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { Check, Clock, Download, Search, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { BatchReviewModal } from './BatchReviewModal';
import {
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  formatCheckInRosterStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  AttendeeListResponse,
  AttendeeView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  EventView,
  RegistrationStatus,
} from '../../types/api';

const MAX_BATCH_REVIEW = 50;

export function AdminEventAttendeesTab({
  event,
  attendees,
  attendeesLoading,
  attendeeStatus,
  attendeeStaleOnly = false,
  attendeeSearchInput,
  attendeeSort,
  csvInclude,
  exportingCsv,
  generalRegisteredCount,
  onSearchInputChange,
  onStatusChange,
  onToggleStaleOnly,
  onFilterStalePending,
  onSortChange,
  onCsvIncludeChange,
  onExportRosterCsv,
  onPageChange,
  onBatchRefresh,
}: {
  event: EventView;
  attendees: AttendeeListResponse | null;
  attendeesLoading: boolean;
  attendeeStatus: RegistrationStatus;
  attendeeStaleOnly?: boolean;
  attendeeSearchInput: string;
  attendeeSort: '-applied_at' | 'applied_at';
  csvInclude: 'confirmed' | 'all';
  exportingCsv: boolean;
  generalRegisteredCount?: number;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
  onToggleStaleOnly?: () => void;
  onFilterStalePending?: () => void;
  onSortChange: (sort: '-applied_at' | 'applied_at') => void;
  onCsvIncludeChange: (include: 'confirmed' | 'all') => void;
  onExportRosterCsv: () => void;
  onPageChange: (page: number) => void;
  onBatchRefresh?: () => Promise<void> | void;
}) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDecision, setBatchDecision] = useState<BatchReviewDecision | null>(null);
  const [batchFeedback, setBatchFeedback] = useState<string | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);

  const stalePendingCount = attendees?.summary?.stale_pending_count ?? 0;
  const showSelection = attendeeStatus === 'pending';
  const staleFilterActive = attendeeStatus === 'pending' && attendeeStaleOnly;

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (attendees?.data ?? []).filter(
            (row) =>
              row.status === 'pending' &&
              row.review?.approve_blocked_reason !== 'own_application',
          )
        : [],
    [attendees?.data, showSelection],
  );

  const selectableById = useMemo(
    () => new Map(selectableRows.map((row) => [row.id, row])),
    [selectableRows],
  );

  const effectiveSelectedIds = useMemo(
    () => (showSelection ? selectedIds.filter((id) => selectableById.has(id)) : []),
    [selectedIds, selectableById, showSelection],
  );

  const selectedRows = useMemo(
    () =>
      effectiveSelectedIds
        .map((id) => selectableById.get(id))
        .filter((row): row is AttendeeView => Boolean(row)),
    [effectiveSelectedIds, selectableById],
  );

  const extraSlotSelectedCount = selectedRows.filter(
    (row) => row.capacity_source === 'targeted_extra',
  ).length;
  const generalSelectedCount = selectedRows.length - extraSlotSelectedCount;

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((row) => effectiveSelectedIds.includes(row.id));

  const clearSelection = () => {
    setSelectedIds([]);
    setSelectionNotice(null);
  };

  const toggleRow = (id: string) => {
    if (effectiveSelectedIds.includes(id)) {
      setSelectedIds(effectiveSelectedIds.filter((item) => item !== id));
      setSelectionNotice(null);
      return;
    }
    if (effectiveSelectedIds.length >= MAX_BATCH_REVIEW) {
      setSelectionNotice(`Mỗi lượt xử lý hàng loạt hỗ trợ tối đa ${MAX_BATCH_REVIEW} đơn.`);
      return;
    }
    setSelectedIds([...effectiveSelectedIds, id]);
    setSelectionNotice(null);
  };

  const toggleSelectAllVisible = () => {
    if (allVisibleSelected) {
      setSelectedIds([]);
      setSelectionNotice(null);
      return;
    }
    const nextIds = selectableRows.slice(0, MAX_BATCH_REVIEW).map((row) => row.id);
    setSelectedIds(nextIds);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(`Đã chọn tối đa ${MAX_BATCH_REVIEW} đơn trong một lượt xử lý.`);
    } else {
      setSelectionNotice(null);
    }
  };

  const handleBatchSuccess = async (res: BatchReviewRegistrationsView) => {
    setBatchDecision(null);
    clearSelection();
    if (res.decision === 'approve') {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} đơn đã ở trạng thái đã duyệt)`
          : '';
      setBatchFeedback(
        `Đã duyệt hàng loạt ${res.approved_count}/${res.processed_count} đơn${alreadyNote}.`,
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} đơn đã ở trạng thái từ chối)`
          : '';
      const promotedNote =
        res.waitlist_promoted_count > 0
          ? `; đã tự động đôn ${res.waitlist_promoted_count} người từ danh sách chờ`
          : '';
      setBatchFeedback(
        `Đã từ chối hàng loạt ${res.rejected_count}/${res.processed_count} đơn${alreadyNote}${promotedNote}.`,
      );
    }
    await onBatchRefresh?.();
  };

  return (
    <div className="flex flex-col gap-4">
      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title="Cảnh báo tồn đọng phê duyệt"
          action={
            !staleFilterActive ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  clearSelection();
                  if (onFilterStalePending) {
                    onFilterStalePending();
                  } else {
                    onStatusChange('pending');
                  }
                }}
              >
                Lọc đơn &gt; 48h
              </Button>
            ) : undefined
          }
        >
          Có <strong className="tabular-nums">{stalePendingCount}</strong> đơn chờ duyệt quá 48 giờ
          — nên ưu tiên rà soát hoặc xử lý hàng loạt để tránh nghẽn danh sách chờ.
        </Alert>
      ) : null}

      {batchFeedback ? <Alert tone="success">{batchFeedback}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="search-field-wrap">
              <Search size={15} className="search-field-icon" aria-hidden="true" />
              <input
                type="search"
                aria-label="Tìm người tham dự theo tên hoặc email"
                className="input input-with-search-icon"
                placeholder="Tìm người tham dự theo tên hoặc email..."
                value={attendeeSearchInput}
                onChange={(e) => {
                  clearSelection();
                  onSearchInputChange(e.target.value);
                }}
              />
            </div>

            <select
              aria-label="Lọc trạng thái người tham dự"
              className="select select-inline"
              value={attendeeStatus}
              onChange={(e) => {
                clearSelection();
                onStatusChange(e.target.value as RegistrationStatus);
              }}
            >
              {attendees?.summary?.waitlisted !== undefined ? (
                <option value="waitlisted">
                  Danh sách chờ ({attendees.summary.waitlisted})
                </option>
              ) : null}
              <option value="pending">
                Chờ duyệt
                {attendees?.summary ? ` (${attendees.summary.pending})` : ''}
              </option>
              <option value="registered">
                Đã được duyệt
                {attendees?.summary ? ` (${attendees.summary.registered})` : ''}
              </option>
              <option value="rejected">
                Bị từ chối
                {attendees?.summary ? ` (${attendees.summary.rejected})` : ''}
              </option>
              <option value="cancelled">
                Đã hủy
                {attendees?.summary ? ` (${attendees.summary.cancelled})` : ''}
              </option>
            </select>

            <select
              aria-label="Sắp xếp người tham dự"
              className="select select-inline"
              value={attendeeSort}
              onChange={(e) => {
                clearSelection();
                onSortChange(e.target.value as '-applied_at' | 'applied_at');
              }}
            >
              <option value="-applied_at">Mới nhất trước</option>
              <option value="applied_at">Cũ nhất trước</option>
            </select>

            {onToggleStaleOnly ? (
              <button
                type="button"
                className="filter-chip"
                aria-pressed={staleFilterActive}
                onClick={() => {
                  clearSelection();
                  onToggleStaleOnly();
                }}
              >
                <Clock size={14} aria-hidden="true" />
                <span>
                  Chờ duyệt &gt; 48h{stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
                </span>
              </button>
            ) : null}

            {attendees?.summary ? (
              <Badge tone="neutral" className="tabular-nums">
                Đã check-in: {attendees.summary.checked_in ?? 0} /{' '}
                {attendees.summary.registered} người đã duyệt
              </Badge>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label="Phạm vi xuất danh sách CSV"
              className="select select-inline"
              value={csvInclude}
              onChange={(e) => onCsvIncludeChange(e.target.value as 'confirmed' | 'all')}
            >
              <option value="confirmed">Đã xác nhận</option>
              <option value="all">Tất cả trạng thái</option>
            </select>
            <Button
              variant="outline"
              size="sm"
              loading={exportingCsv}
              onClick={onExportRosterCsv}
            >
              <Download size={14} aria-hidden="true" />
              Xuất CSV khách mời
            </Button>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="btn btn-outline btn-sm"
            >
              Mở hàng chờ duyệt
            </Link>
          </div>
        </div>
      </Card>

      {attendeesLoading && !attendees ? (
        <LoadingState label="Đang tải danh sách người tham dự..." />
      ) : !attendees || attendees.data.length === 0 ? (
        <EmptyState title="Chưa có người tham dự trong mục này" />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  {showSelection ? (
                    <th scope="col" className="table-checkbox-col">
                      <input
                        type="checkbox"
                        className="table-checkbox"
                        aria-label="Chọn tất cả đơn đang hiển thị"
                        checked={allVisibleSelected}
                        disabled={selectableRows.length === 0}
                        onChange={toggleSelectAllVisible}
                      />
                    </th>
                  ) : null}
                  <th scope="col">Họ tên</th>
                  <th scope="col">Email</th>
                  <th scope="col">Trạng thái</th>
                  <th scope="col">Điểm danh</th>
                  <th scope="col">Lý do tham gia</th>
                  <th scope="col">Thời gian</th>
                  <th scope="col">Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {attendees.data.map((row) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    row.status,
                    event.status,
                    event.starts_at,
                    row.effective_status,
                  );
                  const sourceBadge =
                    row.capacity_source === 'targeted_extra'
                      ? capacitySourceLabel(row.capacity_source)
                      : null;
                  const reasonText = row.application?.reason?.trim();
                  const reasonChars = reasonText ? Array.from(reasonText) : [];
                  const previewReason =
                    reasonChars.length > 90
                      ? `${reasonChars.slice(0, 90).join('')}…`
                      : reasonText;
                  const isOwnApplication =
                    row.review?.approve_blocked_reason === 'own_application';
                  const isSelected = effectiveSelectedIds.includes(row.id);

                  return (
                    <tr key={row.id}>
                      {showSelection ? (
                        <td className="table-checkbox-col">
                          <input
                            type="checkbox"
                            className="table-checkbox"
                            aria-label={`Chọn đơn của ${row.attendee.name}`}
                            checked={isSelected}
                            disabled={row.status !== 'pending' || isOwnApplication}
                            title={
                              isOwnApplication
                                ? 'Không thể tự duyệt hoặc tự từ chối đơn của chính mình'
                                : undefined
                            }
                            onChange={() => toggleRow(row.id)}
                          />
                        </td>
                      ) : null}
                      <td className="font-medium">{row.attendee.name}</td>
                      <td>{row.attendee.email ?? '—'}</td>
                      <td>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                            {registrationStatusLabel(effectiveStatus, row.status)}
                          </Badge>
                          {sourceBadge ? <Badge tone="outline">{sourceBadge}</Badge> : null}
                        </div>
                      </td>
                      <td>
                        {row.checked_in_at ? (
                          <Badge tone="ink" className="tabular-nums">
                            {formatCheckInRosterStatus(row.checked_in_at, row.check_in_method)}
                          </Badge>
                        ) : (
                          <span className="text-xs text-muted">Chưa check-in</span>
                        )}
                      </td>
                      <td className="text-xs text-muted cell-max-260">
                        {previewReason || 'Đăng ký trực tiếp (phiên bản trước)'}
                      </td>
                      <td className="tabular-nums text-xs text-muted">
                        {row.applied_at ? (
                          <div>Nộp: {formatEventDateTime(row.applied_at)}</div>
                        ) : null}
                        {row.registered_at ? (
                          <div>Duyệt: {formatEventDateTime(row.registered_at)}</div>
                        ) : (
                          <div>Duyệt: —</div>
                        )}
                      </td>
                      <td>
                        <Link
                          to={`/admin/registrations/${row.id}`}
                          className="btn btn-outline btn-sm"
                        >
                          Chi tiết
                        </Link>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {showSelection && effectiveSelectedIds.length > 0 ? (
            <div className="batch-selection-bar" role="region" aria-label="Thanh tác vụ xử lý hàng loạt">
              <div className="batch-selection-summary">
                <strong>
                  Đã chọn <span className="tabular-nums">{effectiveSelectedIds.length}</span> đơn
                </strong>
                {extraSlotSelectedCount > 0 ? (
                  <span className="text-muted">
                    ({generalSelectedCount} suất chung · {extraSlotSelectedCount} suất bổ sung)
                  </span>
                ) : null}
              </div>
              <div className="batch-selection-actions">
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => setBatchDecision('approve')}
                >
                  <Check size={14} aria-hidden="true" />
                  Duyệt đã chọn ({effectiveSelectedIds.length})
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  onClick={() => setBatchDecision('reject')}
                >
                  <X size={14} aria-hidden="true" />
                  Từ chối đã chọn ({effectiveSelectedIds.length})
                </Button>
                <Button size="sm" variant="secondary" onClick={clearSelection}>
                  Bỏ chọn
                </Button>
              </div>
            </div>
          ) : null}

          <Pagination
            meta={attendees.meta}
            onPageChange={(nextPage) => {
              clearSelection();
              onPageChange(nextPage);
            }}
          />
        </>
      )}

      <BatchReviewModal
        open={batchDecision !== null}
        decision={batchDecision ?? 'approve'}
        eventId={event.id}
        eventTitle={event.title}
        registrationIds={effectiveSelectedIds}
        generalSelectedCount={generalSelectedCount}
        extraSlotSelectedCount={extraSlotSelectedCount}
        capacity={attendees?.summary?.capacity ?? event.capacity}
        generalRegisteredCount={
          generalRegisteredCount ??
          attendees?.summary?.general_registered ??
          event.registered_count
        }
        onClose={() => setBatchDecision(null)}
        onSuccess={(res) => {
          void handleBatchSuccess(res);
        }}
        onConflictRefresh={() => {
          void onBatchRefresh?.();
        }}
      />
    </div>
  );
}
