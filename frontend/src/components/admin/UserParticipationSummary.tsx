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
        Event participation
      </h2>
      <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-3">
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Registrations
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.registration_count}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Pending applications
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.pending_application_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Speaker proposals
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

      <div className="ui-mt-4 grid grid-cols-1 ui-gap-4 sm:grid-cols-3">
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Checked in (attendee)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.checked_in_attendee_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            Checked in (speaker)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.checked_in_speaker_count ?? 0}
          </div>
        </div>
        <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
          <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
            No-shows (not canceled)
          </div>
          <div className="text-2xl font-semibold text-text-strong tabular-nums">
            {detail.attendance_summary?.no_show_count ?? 0} /{" "}
            {detail.attendance_summary?.tracked_completed_registered_count ?? 0}
          </div>
        </div>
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

        {attendanceList ? (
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
                          ? "Checked in"
                          : "No-show"}
                      </Badge>
                    }
                    summary={
                      row.participation_type === "speaker"
                        ? "Speaker"
                        : "Attendee"
                    }
                    details={
                      row.checked_in_at
                        ? `${formatEventDateTime(row.checked_in_at)}${methodLabel ? ` · ${methodLabel}` : ""}`
                        : "No check-in time recorded."
                    }
                  />
                );
              })}
            </div>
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
          <Pagination
            meta={attendanceList.meta}
            onPageChange={setAttendancePage}
          />
        </div>
      )}
    </Card>
  );
}
