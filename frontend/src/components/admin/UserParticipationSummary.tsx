import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CheckCircle2 } from "lucide-react";
import { AdminMobileCard, AdminTableRegion } from "./AdminPage";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { NativeSelect } from "../ui/NativeSelect";
import { Badge, Card } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { Pagination } from "../ui/Pagination";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import { ApiError, apiFetch } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  eventStatusLabel,
  formatCheckInMethodLabel,
  formatDateRange,
  formatEventDateTime,
} from "../../lib/format";
import type {
  AdminUserDetailView,
  UserAttendanceListResponse,
  UserAttendanceOutcomeFilter,
} from "../../types/api";

export function UserParticipationSummary({
  detail,
}: {
  detail: AdminUserDetailView;
}) {
  return (
    <Card>
      <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
        Hoạt động tham gia sự kiện
      </h2>
      <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-3">
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Đăng ký tham dự
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.registration_count}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Đơn chờ duyệt
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.pending_application_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Đề xuất diễn giả
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.speaker_submission_count ?? 0}
          </div>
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
  const mobile = useAdminMobileLayout();
  const [attendanceOutcome, setAttendanceOutcome] =
    useState<UserAttendanceOutcomeFilter>("all");
  const [attendancePage, setAttendancePage] = useState(1);
  const [attendanceList, setAttendanceList] =
    useState<UserAttendanceListResponse | null>(null);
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
        if (err instanceof DOMException && err.name === "AbortError") return;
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
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
        <div>
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Lịch sử điểm danh &amp; Mức độ tham dự
          </h2>
          <p className="ui-m-0 ui-mt-2 text-xs text-text-subtle">
            Chỉ tính các sự kiện đã hoàn tất có tổ chức quét vé check-in và
            người dùng giữ suất đã duyệt mà không hủy trước hạn.
          </p>
        </div>
        {detail.attendance_summary?.last_checked_in_at ? (
          <span className="text-xs text-text-muted tabular-nums">
            Check-in gần nhất:{" "}
            {formatEventDateTime(detail.attendance_summary.last_checked_in_at)}
          </span>
        ) : null}
      </div>

      <div className="ui-mt-4 grid grid-cols-1 ui-gap-4 sm:grid-cols-3">
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Đã check-in (Người tham dự)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.checked_in_attendee_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Đã check-in (Diễn giả)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.checked_in_speaker_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Vắng mặt không hủy (No-show)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.no_show_count ?? 0} /{" "}
            {detail.attendance_summary?.tracked_completed_registered_count ?? 0}
          </div>
        </div>
      </div>

      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 py-4">
        <NativeSelect
          aria-label="Lọc kết quả điểm danh"
          value={attendanceOutcome}
          onChange={(e) => {
            setAttendanceOutcome(e.target.value as UserAttendanceOutcomeFilter);
            setAttendancePage(1);
          }}
        >
          <option value="all">Tất cả</option>
          <option value="checked_in">Đã check-in</option>
          <option value="no_show">Vắng mặt (No-show)</option>
        </NativeSelect>

        {attendanceList ? (
          <span className="text-xs text-text-muted tabular-nums">
            {attendanceList.meta.total_items} bản ghi
          </span>
        ) : null}
      </div>

      {attendanceError ? (
        <Alert
          tone="destructive"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadAttendance()}
            >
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
        <div className="ui-flex-col ui-gap-4">
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {attendanceList.data.map((row) => {
                const methodLabel = formatCheckInMethodLabel(
                  row.check_in_method,
                );
                return (
                  <AdminMobileCard
                    key={row.participation_id}
                    title={
                      <Link
                        className="underline underline-offset-4"
                        to={`/admin/events/${row.event.id}`}
                      >
                        {row.event.title}
                      </Link>
                    }
                    subtitle={formatDateRange(
                      row.event.starts_at,
                      row.event.ends_at,
                    )}
                    status={
                      <Badge
                        tone={row.outcome === "checked_in" ? "ink" : "outline"}
                      >
                        {row.outcome === "checked_in"
                          ? "Đã check-in"
                          : "Vắng mặt"}
                      </Badge>
                    }
                    summary={
                      row.participation_type === "speaker"
                        ? "Diễn giả"
                        : "Người tham dự"
                    }
                    details={
                      row.checked_in_at
                        ? `${formatEventDateTime(row.checked_in_at)}${methodLabel ? ` · ${methodLabel}` : ""}`
                        : "Chưa có thời gian check-in."
                    }
                  />
                );
              })}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Lịch sử điểm danh">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Sự kiện</TableHead>
                    <TableHead>Vai trò</TableHead>
                    <TableHead>Kết quả</TableHead>
                    <TableHead>Thời gian check-in</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {attendanceList.data.map((row) => {
                    const methodLabel = formatCheckInMethodLabel(
                      row.check_in_method,
                    );
                    return (
                      <TableRow key={row.participation_id}>
                        <TableCell className="whitespace-normal">
                          <Link
                            to={`/admin/events/${row.event.id}`}
                            className="font-medium underline underline-offset-4"
                          >
                            {row.event.title}
                          </Link>
                          <div className="pt-1 font-mono text-xs text-text-muted">
                            {formatDateRange(
                              row.event.starts_at,
                              row.event.ends_at,
                            )}{" "}
                            · {eventStatusLabel(row.event.status)}
                          </div>
                        </TableCell>
                        <TableCell>
                          {row.participation_type === "speaker"
                            ? "Diễn giả"
                            : "Người tham dự"}
                        </TableCell>
                        <TableCell>
                          {row.outcome === "checked_in" ? (
                            <Badge tone="ink">
                              <CheckCircle2 size={12} aria-hidden="true" />
                              Đã check-in
                            </Badge>
                          ) : (
                            <Badge tone="outline">
                              <AlertTriangle size={12} aria-hidden="true" />
                              Vắng mặt (No-show)
                            </Badge>
                          )}
                        </TableCell>
                        <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                          {row.checked_in_at
                            ? `${formatEventDateTime(row.checked_in_at)}${methodLabel ? ` · ${methodLabel}` : ""}`
                            : "—"}
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
          <Pagination
            meta={attendanceList.meta}
            onPageChange={setAttendancePage}
          />
        </div>
      )}
    </Card>
  );
}
