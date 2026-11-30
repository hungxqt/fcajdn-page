import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CheckCircle2 } from "lucide-react";
import { AdminTableRegion } from "./AdminPage";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { NativeSelect } from "../ui/NativeSelect";
import { Badge, Card } from "../ui/Card";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { PaginatedList } from "../ui/PaginatedList";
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
    <Card compact>
      <h2 className="ui-m-0 ui-mb-2 text-lg font-semibold leading-heading text-text-strong">
        Event participation
      </h2>
      <dl className="ui-m-0 ui-flex ui-flex-wrap gap-x-5 gap-y-2 text-sm">
        <div className="ui-flex ui-items-baseline ui-gap-1">
          <dt className="text-text-muted">Registrations</dt>
          <dd className="ui-m-0 font-semibold tabular-nums">{detail.registration_count}</dd>
        </div>
        <div className="ui-flex ui-items-baseline ui-gap-1">
          <dt className="text-text-muted">Pending applications</dt>
          <dd className="ui-m-0 font-semibold tabular-nums">{detail.pending_application_count ?? 0}</dd>
        </div>
        <div className="ui-flex ui-items-baseline ui-gap-1">
          <dt className="text-text-muted">Speaker proposals</dt>
          <dd className="ui-m-0 font-semibold tabular-nums">{detail.speaker_submission_count ?? 0}</dd>
        </div>
      </dl>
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
    <Card compact>
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
        <div>
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Check-in history &amp; attendance
          </h2>
          <p className="ui-m-0 ui-mt-2 text-xs text-text-subtle">
            Counts only completed events that ran ticket check-in and where the user
            held an approved seat and did not cancel before the deadline.
          </p>
        </div>
        {detail.attendance_summary?.last_checked_in_at ? (
          <span className="text-xs text-text-muted tabular-nums">
            Latest check-in:{" "}
            {formatEventDateTime(detail.attendance_summary.last_checked_in_at)}
          </span>
        ) : null}
      </div>

      <div className="pt-3">
        <dl className="ui-m-0 ui-flex ui-flex-wrap gap-x-5 gap-y-2 text-sm" aria-label="Attendance totals">
          <div className="ui-flex ui-items-baseline ui-gap-1">
            <dt className="text-text-muted">Checked in (attendee)</dt>
            <dd className="ui-m-0 font-semibold tabular-nums">{detail.attendance_summary?.checked_in_attendee_count ?? 0}</dd>
          </div>
          <div className="ui-flex ui-items-baseline ui-gap-1">
            <dt className="text-text-muted">Checked in (speaker)</dt>
            <dd className="ui-m-0 font-semibold tabular-nums">{detail.attendance_summary?.checked_in_speaker_count ?? 0}</dd>
          </div>
          <div className="ui-flex ui-items-baseline ui-gap-1">
            <dt className="text-text-muted">No-shows (not canceled)</dt>
            <dd className="ui-m-0 font-semibold tabular-nums">{detail.attendance_summary?.no_show_count ?? 0} /{" "}
              {detail.attendance_summary?.tracked_completed_registered_count ?? 0}</dd>
          </div>
        </dl>
      </div>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 py-4">
        <NativeSelect
          aria-label="Filter attendance results"
          value={attendanceOutcome}
          onChange={(e) => {
            setAttendanceOutcome(e.target.value as UserAttendanceOutcomeFilter);
            setAttendancePage(1);
          }}
        >
          <option value="all">All</option>
          <option value="checked_in">Checked in</option>
          <option value="no_show">No-show</option>
        </NativeSelect>

        {attendanceList && attendanceList.meta.total_pages <= 1 ? (
          <span className="text-xs text-text-muted tabular-nums">
            {attendanceList.meta.total_items} records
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
              Try again
            </Button>
          }
        >
          {attendanceError}
        </Alert>
      ) : attendanceLoading && !attendanceList ? (
        <LoadingState label="Loading check-in history..." />
      ) : !attendanceList || attendanceList.data.length === 0 ? (
        <EmptyState
          title="No check-in history in this section yet"
          description="Check-ins or no-shows from events that used ticket scanning appear here."
        />
      ) : (
        <div className="ui-flex-col ui-gap-4">
          <PaginatedList
            meta={attendanceList.meta}
            onPageChange={setAttendancePage}
          >
            {mobile ? (
              <ul role="list" aria-label="Check-in history" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline p-0">
                {attendanceList.data.map((row) => {
                  const methodLabel = formatCheckInMethodLabel(row.check_in_method);
                  return (
                    <li key={row.participation_id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0">
                      <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
                        <Link className="wrap-anywhere font-medium underline underline-offset-4" to={`/admin/events/${encodeURIComponent(row.event.id)}`}>
                          {row.event.title}
                        </Link>
                        <Badge tone={row.outcome === "checked_in" ? "ink" : "outline"}>
                          {row.outcome === "checked_in" ? "Checked in" : "No-show"}
                        </Badge>
                      </div>
                      <div className="pt-1 text-xs text-text-muted">
                        {formatDateRange(row.event.starts_at, row.event.ends_at)} ·{" "}
                        {row.participation_type === "speaker" ? "Speaker" : "Attendee"}
                      </div>
                      {row.checked_in_at ? (
                        <time className="pt-1 text-xs text-text-muted" dateTime={row.checked_in_at}>
                          {formatEventDateTime(row.checked_in_at)}{methodLabel ? ` · ${methodLabel}` : ""}
                        </time>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            ) : null}
            {!mobile ? (
              <AdminTableRegion label="Check-in history">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Event</TableHead>
                      <TableHead>Role</TableHead>
                      <TableHead>Result</TableHead>
                      <TableHead>Check-in time</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody className="[&_td]:py-2">
                    {attendanceList.data.map((row) => {
                      const methodLabel = formatCheckInMethodLabel(
                        row.check_in_method,
                      );
                      return (
                        <TableRow key={row.participation_id}>
                          <TableCell className="whitespace-normal">
                            <Link
                              to={`/admin/events/${encodeURIComponent(row.event.id)}`}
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
                              ? "Speaker"
                              : "Attendee"}
                          </TableCell>
                          <TableCell>
                            {row.outcome === "checked_in" ? (
                              <Badge tone="ink">
                                <CheckCircle2 size={12} aria-hidden="true" />
                                Checked in
                              </Badge>
                            ) : (
                              <Badge tone="outline">
                                <AlertTriangle size={12} aria-hidden="true" />
                                No-show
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
          </PaginatedList>
        </div>
      )}
    </Card>
  );
}
