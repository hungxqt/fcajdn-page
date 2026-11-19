import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { AlertTriangle, CheckCircle2 } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { ApiError, apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  eventStatusLabel,
  formatCheckInMethodLabel,
  formatDateRange,
  formatEventDateTime,
} from '../../lib/format';
import type {
  AdminUserDetailView,
  UserAttendanceListResponse,
  UserAttendanceOutcomeFilter,
} from '../../types/api';

export function UserParticipationSummary({
  detail,
}: {
  detail: AdminUserDetailView;
}) {
  return (
    <Card>
      <h2 className="section-title">Hoạt động tham gia sự kiện</h2>
      <div className="grid-3">
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Đăng ký tham dự</div>
          <div className="stat-value">{detail.registration_count}</div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Đơn chờ duyệt</div>
          <div className="stat-value">{detail.pending_application_count ?? 0}</div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Đề xuất diễn giả</div>
          <div className="stat-value">{detail.speaker_submission_count ?? 0}</div>
        </div>
      </div>
    </Card>
  );
}

export function UserAttendanceHistoryCard({
  userId,
  detail,
}: {
  userId: string;
  detail: AdminUserDetailView;
}) {
  const [attendanceOutcome, setAttendanceOutcome] =
    useState<UserAttendanceOutcomeFilter>('all');
  const [attendancePage, setAttendancePage] = useState(1);
  const [attendanceList, setAttendanceList] = useState<UserAttendanceListResponse | null>(null);
  const [attendanceLoading, setAttendanceLoading] = useState(false);
  const [attendanceError, setAttendanceError] = useState<string | null>(null);
  const attendanceReqSeqRef = useRef(0);

  const loadAttendance = useCallback(
    async (signal?: AbortSignal) => {
      if (!userId) return;
      const reqId = ++attendanceReqSeqRef.current;
      setAttendanceLoading(true);
      setAttendanceError(null);
      try {
        const res = await apiFetch<UserAttendanceListResponse>(
          `/api/v1/admin/users/${encodeURIComponent(userId)}/attendance`,
          {
            query: {
              outcome: attendanceOutcome,
              page: attendancePage,
              page_size: 20,
            },
            signal,
          },
        );
        if (signal?.aborted || reqId !== attendanceReqSeqRef.current) return;
        setAttendanceList(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted || reqId !== attendanceReqSeqRef.current) return;
        if (err instanceof ApiError && err.status === 404) {
          setAttendanceList({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          });
          return;
        }
        setAttendanceError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === attendanceReqSeqRef.current) {
          setAttendanceLoading(false);
        }
      }
    },
    [userId, attendanceOutcome, attendancePage],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadAttendance(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadAttendance]);

  return (
    <Card>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">Lịch sử điểm danh &amp; Mức độ tham dự</h2>
          <p className="text-xs text-subtle m-0">
            Chỉ tính các sự kiện đã hoàn tất có tổ chức quét vé check-in và người dùng giữ suất đã
            duyệt mà không hủy trước hạn.
          </p>
        </div>
        {detail.attendance_summary?.last_checked_in_at ? (
          <span className="text-xs text-muted tabular-nums">
            Check-in gần nhất:{' '}
            {formatEventDateTime(detail.attendance_summary.last_checked_in_at)}
          </span>
        ) : null}
      </div>

      <div className="grid-3 mt-4">
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Đã check-in (Người tham dự)</div>
          <div className="stat-value">
            {detail.attendance_summary?.checked_in_attendee_count ?? 0}
          </div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Đã check-in (Diễn giả)</div>
          <div className="stat-value">
            {detail.attendance_summary?.checked_in_speaker_count ?? 0}
          </div>
        </div>
        <div className="stat-card stat-card-compact">
          <div className="stat-label">Vắng mặt không hủy (No-show)</div>
          <div className="stat-value">
            {detail.attendance_summary?.no_show_count ?? 0} /{' '}
            {detail.attendance_summary?.tracked_completed_registered_count ?? 0}
          </div>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 mt-5 mb-3">
        <select
          aria-label="Lọc kết quả điểm danh"
          className="select select-inline"
          value={attendanceOutcome}
          onChange={(e) => {
            setAttendanceOutcome(e.target.value as UserAttendanceOutcomeFilter);
            setAttendancePage(1);
          }}
        >
          <option value="all">Tất cả</option>
          <option value="checked_in">Đã check-in</option>
          <option value="no_show">Vắng mặt (No-show)</option>
        </select>

        {attendanceList ? (
          <span className="text-xs text-muted tabular-nums">
            {attendanceList.meta.total_items} bản ghi
          </span>
        ) : null}
      </div>

      {attendanceError ? (
        <Alert
          tone="destructive"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadAttendance()}>
              Thử lại
            </Button>
          }
        >
          {attendanceError}
        </Alert>
      ) : attendanceLoading && !attendanceList ? (
        <LoadingState label="Đang tải lịch sử điểm danh..." />
      ) : !attendanceList || attendanceList.data.length === 0 ? (
        <EmptyState
          title="Chưa có lịch sử điểm danh trong mục này"
          description="Các lượt check-in hoặc vắng mặt thuộc sự kiện đã vận hành quét vé sẽ hiển thị tại đây."
        />
      ) : (
        <div className="flex flex-col gap-4">
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Sự kiện</th>
                  <th>Vai trò</th>
                  <th>Kết quả</th>
                  <th>Thời gian check-in</th>
                </tr>
              </thead>
              <tbody>
                {attendanceList.data.map((row) => {
                  const methodLabel = formatCheckInMethodLabel(row.check_in_method);
                  return (
                    <tr key={row.participation_id}>
                      <td>
                        <Link
                          to={`/admin/events/${row.event.id}`}
                          className="font-medium link-underline"
                        >
                          {row.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          {formatDateRange(row.event.starts_at, row.event.ends_at)} ·{' '}
                          {eventStatusLabel(row.event.status)}
                        </div>
                      </td>
                      <td>
                        {row.participation_type === 'speaker' ? 'Diễn giả' : 'Người tham dự'}
                      </td>
                      <td>
                        {row.outcome === 'checked_in' ? (
                          <Badge tone="ink">
                            <CheckCircle2 size={12} aria-hidden="true" />
                            <span>Đã check-in</span>
                          </Badge>
                        ) : (
                          <Badge tone="outline" className="badge-warning">
                            <AlertTriangle size={12} aria-hidden="true" />
                            <span>Vắng mặt (No-show)</span>
                          </Badge>
                        )}
                      </td>
                      <td className="text-xs text-muted tabular-nums">
                        {row.checked_in_at
                          ? `${formatEventDateTime(row.checked_in_at)}${
                              methodLabel ? ` · ${methodLabel}` : ''
                            }`
                          : '—'}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={attendanceList.meta} onPageChange={setAttendancePage} />
        </div>
      )}
    </Card>
  );
}
