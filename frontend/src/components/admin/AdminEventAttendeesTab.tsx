import { Link } from 'react-router-dom';
import { Download, Search } from 'lucide-react';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import {
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  formatCheckInRosterStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type { AttendeeListResponse, EventView, RegistrationStatus } from '../../types/api';

export function AdminEventAttendeesTab({
  event,
  attendees,
  attendeesLoading,
  attendeeStatus,
  attendeeSearchInput,
  attendeeSort,
  csvInclude,
  exportingCsv,
  onSearchInputChange,
  onStatusChange,
  onSortChange,
  onCsvIncludeChange,
  onExportRosterCsv,
  onPageChange,
}: {
  event: EventView;
  attendees: AttendeeListResponse | null;
  attendeesLoading: boolean;
  attendeeStatus: RegistrationStatus;
  attendeeSearchInput: string;
  attendeeSort: '-applied_at' | 'applied_at';
  csvInclude: 'confirmed' | 'all';
  exportingCsv: boolean;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
  onSortChange: (sort: '-applied_at' | 'applied_at') => void;
  onCsvIncludeChange: (include: 'confirmed' | 'all') => void;
  onExportRosterCsv: () => void;
  onPageChange: (page: number) => void;
}) {
  return (
    <div className="flex flex-col gap-4">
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
                onChange={(e) => onSearchInputChange(e.target.value)}
              />
            </div>

            <select
              aria-label="Lọc trạng thái người tham dự"
              className="select select-inline"
              value={attendeeStatus}
              onChange={(e) => onStatusChange(e.target.value as RegistrationStatus)}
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
              onChange={(e) =>
                onSortChange(e.target.value as '-applied_at' | 'applied_at')
              }
            >
              <option value="-applied_at">Mới nhất trước</option>
              <option value="applied_at">Cũ nhất trước</option>
            </select>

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
                  return (
                    <tr key={row.id}>
                      <td className="font-medium">{row.attendee.name}</td>
                      <td>{row.attendee.email}</td>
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
          <Pagination meta={attendees.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}
