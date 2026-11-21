import { Link } from "react-router-dom";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { Download } from "lucide-react";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminTableRegion,
} from "./AdminPage";
import { Button } from "../ui/Button";
import { Badge } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { Input } from "../ui/Input";
import { NativeSelect } from "../ui/NativeSelect";
import { Pagination } from "../ui/Pagination";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import {
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  formatCheckInRosterStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from "../../lib/format";
import type {
  AttendeeListResponse,
  EventView,
  RegistrationStatus,
} from "../../types/api";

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
  attendeeSort: "-applied_at" | "applied_at";
  csvInclude: "confirmed" | "all";
  exportingCsv: boolean;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
  onSortChange: (sort: "-applied_at" | "applied_at") => void;
  onCsvIncludeChange: (include: "confirmed" | "all") => void;
  onExportRosterCsv: () => void;
  onPageChange: (page: number) => void;
}) {
  const mobile = useAdminMobileLayout();
  const effective = (row: AttendeeListResponse["data"][number]) =>
    computeEffectiveRegistrationStatus(
      row.status,
      event.status,
      event.starts_at,
      row.effective_status,
    );
  return (
    <div className="ui-flex-col ui-gap-4">
      <AdminFilterBar>
        <AdminFilterField
          label="Tìm người tham dự"
          htmlFor="event-attendee-search"
          className="md:col-span-2"
        >
          <Input
            id="event-attendee-search"
            aria-label="Tìm người tham dự theo tên hoặc email"
            type="search"
            placeholder="Tên hoặc email"
            value={attendeeSearchInput}
            onChange={(e) => onSearchInputChange(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Trạng thái" htmlFor="event-attendee-status">
          <NativeSelect
            id="event-attendee-status"
            value={attendeeStatus}
            onChange={(e) =>
              onStatusChange(e.target.value as RegistrationStatus)
            }
          >
            {attendees?.summary?.waitlisted !== undefined ? (
              <option value="waitlisted">
                Danh sách chờ ({attendees.summary.waitlisted})
              </option>
            ) : null}
            <option value="pending">
              Chờ duyệt
              {attendees?.summary ? ` (${attendees.summary.pending})` : ""}
            </option>
            <option value="registered">
              Đã được duyệt
              {attendees?.summary ? ` (${attendees.summary.registered})` : ""}
            </option>
            <option value="rejected">
              Bị từ chối
              {attendees?.summary ? ` (${attendees.summary.rejected})` : ""}
            </option>
            <option value="cancelled">
              Đã hủy
              {attendees?.summary ? ` (${attendees.summary.cancelled})` : ""}
            </option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Sắp xếp" htmlFor="event-attendee-sort">
          <NativeSelect
            id="event-attendee-sort"
            value={attendeeSort}
            onChange={(e) =>
              onSortChange(e.target.value as "-applied_at" | "applied_at")
            }
          >
            <option value="-applied_at">Mới nhất trước</option>
            <option value="applied_at">Cũ nhất trước</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Phạm vi CSV" htmlFor="event-attendee-csv">
          <NativeSelect
            id="event-attendee-csv"
            aria-label="Phạm vi xuất danh sách CSV"
            value={csvInclude}
            onChange={(e) =>
              onCsvIncludeChange(e.target.value as "confirmed" | "all")
            }
          >
            <option value="confirmed">Đã xác nhận</option>
            <option value="all">Tất cả trạng thái</option>
          </NativeSelect>
        </AdminFilterField>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 md:col-span-2 xl:col-span-3">
          <Button
            variant="outline"
            size="lg"
            loading={exportingCsv}
            onClick={onExportRosterCsv}
          >
            <Download size={14} aria-hidden="true" />
            Xuất CSV khách mời
          </Button>
          <Button asChild variant="secondary" size="lg">
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
            >
              Mở hàng chờ duyệt
            </Link>
          </Button>
          {attendees?.summary ? (
            <Badge tone="neutral">
              Đã check-in: {attendees.summary.checked_in ?? 0} /{" "}
              {attendees.summary.registered} người đã duyệt
            </Badge>
          ) : null}
        </div>
      </AdminFilterBar>
      {attendeesLoading && !attendees ? (
        <LoadingState label="Đang tải danh sách người tham dự..." />
      ) : !attendees || attendees.data.length === 0 ? (
        <EmptyState title="Chưa có người tham dự." />
      ) : (
        <>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {attendees.data.map((row) => {
                const status = effective(row);
                const reason = row.application?.reason?.trim();
                return (
                  <AdminMobileCard
                    key={row.id}
                    title={row.attendee.name}
                    subtitle={row.attendee.email}
                    status={
                      <Badge tone={registrationStatusBadgeTone(status)}>
                        {registrationStatusLabel(status, row.status)}
                      </Badge>
                    }
                    summary={
                      row.checked_in_at
                        ? formatCheckInRosterStatus(
                            row.checked_in_at,
                            row.check_in_method,
                          )
                        : "Chưa check-in"
                    }
                    details={
                      <div className="ui-flex-col ui-gap-2">
                        <div>
                          {reason || "Đăng ký trực tiếp (phiên bản trước)"}
                        </div>
                        <div className="font-mono">
                          {row.applied_at
                            ? `Nộp: ${formatEventDateTime(row.applied_at)}`
                            : "Nộp: —"}
                        </div>
                        {row.capacity_source === "targeted_extra" ? (
                          <Badge tone="outline">
                            {capacitySourceLabel(row.capacity_source)}
                          </Badge>
                        ) : null}
                      </div>
                    }
                    actions={
                      <Button asChild variant="outline" size="lg">
                        <Link to={`/admin/registrations/${row.id}`}>
                          Chi tiết
                        </Link>
                      </Button>
                    }
                  />
                );
              })}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Danh sách người tham dự">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Họ tên</TableHead>
                    <TableHead>Email</TableHead>
                    <TableHead>Trạng thái</TableHead>
                    <TableHead>Điểm danh</TableHead>
                    <TableHead>Lý do tham gia</TableHead>
                    <TableHead>Thời gian</TableHead>
                    <TableHead>Thao tác</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {attendees.data.map((row) => {
                    const status = effective(row);
                    const reason = row.application?.reason?.trim();
                    return (
                      <TableRow key={row.id}>
                        <TableCell className="whitespace-normal font-medium">
                          {row.attendee.name}
                        </TableCell>
                        <TableCell className="whitespace-normal">
                          {row.attendee.email}
                        </TableCell>
                        <TableCell>
                          <Badge tone={registrationStatusBadgeTone(status)}>
                            {registrationStatusLabel(status, row.status)}
                          </Badge>
                        </TableCell>
                        <TableCell className="whitespace-normal">
                          {row.checked_in_at
                            ? formatCheckInRosterStatus(
                                row.checked_in_at,
                                row.check_in_method,
                              )
                            : "Chưa check-in"}
                        </TableCell>
                        <TableCell className="whitespace-normal text-xs text-text-muted">
                          {reason || "Đăng ký trực tiếp (phiên bản trước)"}
                        </TableCell>
                        <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                          {row.applied_at
                            ? formatEventDateTime(row.applied_at)
                            : "—"}
                        </TableCell>
                        <TableCell>
                          <Button asChild variant="outline" size="sm">
                            <Link to={`/admin/registrations/${row.id}`}>
                              Chi tiết
                            </Link>
                          </Button>
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
          <Pagination meta={attendees.meta} onPageChange={onPageChange} />
        </>
      )}
    </div>
  );
}
