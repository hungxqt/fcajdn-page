import { EventPersonName, EventMobileRow } from "../../pages/admin/event-detail/EventListRow";
import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { Check, Clock, Download, X } from "lucide-react";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import {
  AdminFilterField,
  AdminTableRegion,
} from "./AdminPage";
import { pendingAttendeeQueue } from "./eventReviewLinks";
import { BatchReviewModal } from "./BatchReviewModal";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge } from "../ui/Card";
import { Checkbox } from "../ui/Checkbox";
import { EmptyState, LoadingState } from "../ui/Feedback";
import { Input } from "../ui/Input";
import { NativeSelect } from "../ui/NativeSelect";
import { PaginatedList } from "../ui/PaginatedList";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../ui/shadcn/table";
import {
  computeEffectiveRegistrationStatus,
  DEFAULT_DISPLAY_TIME_ZONE,
  formatCheckInMethodLabel,
  formatCheckInRosterStatus,
  formatEventDateTime,
  reconfirmationBadgeTone,
  reconfirmationStatusLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from "../../lib/format";
import { moderationBlockedReasonLabel } from "../../lib/moderationHints";
import type {
  AttendeeListResponse,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  EventView,
  ReconfirmationStatus,
  RegistrationStatus,
} from "../../types/api";

const MAX_BATCH_REVIEW = 50;
const shortRosterDateTime = new Intl.DateTimeFormat("en-US", {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  month: "2-digit",
  day: "2-digit",
  hour: "numeric",
  minute: "2-digit",
  hourCycle: "h12",
});

const shortAppliedDate = new Intl.DateTimeFormat("en-US", {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  month: "short",
  day: "numeric",
});

function formatShortRosterDateTime(value?: string | null): string | null {
  const timestamp = value ? Date.parse(value) : NaN;
  return Number.isFinite(timestamp) ? shortRosterDateTime.format(timestamp) : null;
}

export function AdminEventAttendeesTab({
  event,
  attendees,
  attendeesLoading,
  attendeesError,
  onRetryAttendees,
  attendeeStatus,
  reconfirmationStatus = "",
  attendeeStaleOnly,
  stalePendingCount,
  attendeeSearchInput,
  attendeeSort,
  csvInclude,
  exportingCsv,
  generalRegisteredCount,
  onSearchInputChange,
  onStatusChange,
  onReconfirmationStatusChange,
  onToggleStaleOnly,
  onSortChange,
  onCsvIncludeChange,
  onExportRosterCsv,
  onPageChange,
  onBatchRefresh,
}: {
  event: EventView;
  attendees: AttendeeListResponse | null;
  attendeesLoading: boolean;
  attendeesError?: string | null;
  onRetryAttendees?: () => void;
  attendeeStatus: RegistrationStatus;
  reconfirmationStatus?: ReconfirmationStatus | "";
  attendeeStaleOnly: boolean;
  stalePendingCount: number;
  attendeeSearchInput: string;
  attendeeSort: "-applied_at" | "applied_at";
  csvInclude: "confirmed" | "all";
  exportingCsv: boolean;
  generalRegisteredCount: number;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
  onReconfirmationStatusChange?: (status: ReconfirmationStatus | "") => void;
  onToggleStaleOnly: () => void;
  onSortChange: (sort: "-applied_at" | "applied_at") => void;
  onCsvIncludeChange: (include: "confirmed" | "all") => void;
  onExportRosterCsv: () => void;
  onPageChange: (page: number) => void;
  onBatchRefresh: () => Promise<void>;
}) {
  const mobile = useAdminMobileLayout();
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDecision, setBatchDecision] = useState<BatchReviewDecision | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);
  const [batchSuccessMsg, setBatchSuccessMsg] = useState<string | null>(null);

  const canReviewAttendees = event.status === "published";
  const approvedEmpty = attendeeStatus === "registered" && attendees?.summary?.registered === 0;
  const filtersActive = Boolean(attendeeSearchInput.trim() || reconfirmationStatus || attendeeStaleOnly);
  const pendingCount = attendees?.summary?.pending;
  const emptyTitle = approvedEmpty
    ? "No approved attendees yet"
    : filtersActive || (attendeeStatus === "registered" && (attendees?.summary?.registered ?? 0) > 0)
      ? "No attendees match these filters"
      : attendeeStatus === "pending" ? "No attendee applications pending review" : "No attendees with this status";
  const showSelection = canReviewAttendees &&
    (attendeeStatus === "pending" || attendeeStatus === "registered");
  const selectableRows = useMemo(
    () =>
      showSelection
        ? (attendees?.data ?? []).filter((row) =>
            attendeeStatus === "registered"
              ? row.status === "registered" && Boolean(row.review?.can_reject)
              : row.status === "pending" &&
                row.review?.approve_blocked_reason !== "own_application",
          )
        : [],
    [attendees?.data, attendeeStatus, showSelection],
  );
  const selectableById = useMemo(
    () => new Map(selectableRows.map((row) => [row.id, row])),
    [selectableRows],
  );
  const effectiveSelectedIds = useMemo(
    () => (showSelection ? selectedIds.filter((id) => selectableById.has(id)) : []),
    [selectedIds, selectableById, showSelection],
  );
  const [prevAttendees, setPrevAttendees] = useState(attendees);
  if (attendees !== prevAttendees) {
    setPrevAttendees(attendees);
    if (selectedIds.length > 0) {
      const prunedCount = selectedIds.length - effectiveSelectedIds.length;
      if (prunedCount > 0) {
        setSelectedIds(effectiveSelectedIds);
        if (batchDecision === null) {
          setSelectionNotice(
            prunedCount === 1
              ? "1 selected application is no longer eligible and was removed from your selection."
              : `${prunedCount} selected applications are no longer eligible and were removed from your selection.`,
          );
        }
      }
    }
  }
  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((row) => effectiveSelectedIds.includes(row.id));

  const clearSelection = () => {
    setSelectedIds([]);
    setSelectionNotice(null);
  };

  const setRowSelected = (id: string, checked: boolean) => {
    setSelectionNotice(null);
    setSelectedIds((prev) => {
      const filtered = prev.filter((item) => selectableById.has(item));
      if (!checked) {
        return filtered.filter((item) => item !== id);
      }
      if (filtered.includes(id)) return filtered;
      if (filtered.length >= MAX_BATCH_REVIEW) {
        setSelectionNotice(
          `Batch review accepts at most ${MAX_BATCH_REVIEW} applications at a time.`,
        );
        return filtered;
      }
      return [...filtered, id];
    });
  };

  const handleSelectAll = (checked: boolean) => {
    setSelectionNotice(null);
    if (!checked) {
      setSelectedIds([]);
      return;
    }
    const next = selectableRows.slice(0, MAX_BATCH_REVIEW).map((row) => row.id);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(
        `Selected the first ${MAX_BATCH_REVIEW} applications (batch limit is ${MAX_BATCH_REVIEW}).`,
      );
    }
    setSelectedIds(next);
  };

  const handleBatchSuccess = async (res: BatchReviewRegistrationsView) => {
    setBatchDecision(null);
    clearSelection();
    if (res.decision === "approve") {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} already approved)`
          : "";
      setBatchSuccessMsg(
        `Batch approved ${res.approved_count}/${res.processed_count} applications${alreadyNote}.`,
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} already rejected)`
          : "";
      setBatchSuccessMsg(
        `Batch rejected ${res.rejected_count}/${res.processed_count} applications${alreadyNote}.`,
      );
    }
    await onBatchRefresh();
  };

  const personStatus = (row: AttendeeListResponse["data"][number]) => {
    const status = computeEffectiveRegistrationStatus(
      row.status,
      event.status,
      event.starts_at,
      row.effective_status,
    );
    return status === "event_completed" ? row.status : status;
  };
  const personStatusLabel = (status: string, rawStatus: RegistrationStatus) =>
    event.status === "completed" && status === "pending"
      ? "Not reviewed"
      : registrationStatusLabel(status, rawStatus);

  return (
    <div className="ui-flex-col ui-gap-2">
      <section
        aria-label="Filters"
        data-slot="attendee-filters"
        className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-4"
      >
        <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <AdminFilterField
            label="Search attendees"
            htmlFor="event-attendee-search"
            className="gap-1"
          >
            <Input
              id="event-attendee-search"
              aria-label="Search attendees by name or email"
              type="search"
              placeholder="Name or email"
              value={attendeeSearchInput}
              onChange={(e) => {
                clearSelection();
                onSearchInputChange(e.target.value);
              }}
            />
          </AdminFilterField>
          <AdminFilterField label="Status" htmlFor="event-attendee-status" className="gap-1">
            <NativeSelect
              id="event-attendee-status"
              value={attendeeStatus}
              onChange={(e) => {
                clearSelection();
                onStatusChange(e.target.value as RegistrationStatus);
              }}
            >
              <option value="pending">
                Pending review
                {attendees?.summary ? ` (${attendees.summary.pending})` : ""}
              </option>
              <option value="registered">
                Approved
                {attendees?.summary ? ` (${attendees.summary.registered})` : ""}
              </option>
              <option value="rejected">
                Rejected
                {attendees?.summary ? ` (${attendees.summary.rejected})` : ""}
              </option>
              <option value="revoked">
                Revoked
                {attendees?.summary ? ` (${attendees.summary.revoked ?? 0})` : ""}
              </option>
              <option value="cancelled">
                Canceled
                {attendees?.summary ? ` (${attendees.summary.cancelled})` : ""}
              </option>
            </NativeSelect>
          </AdminFilterField>
          <AdminFilterField label="Reconfirmation" htmlFor="event-attendee-reconfirmation" className="gap-1">
            <NativeSelect
              id="event-attendee-reconfirmation"
              value={reconfirmationStatus}
              onChange={(e) => {
                clearSelection();
                onReconfirmationStatusChange?.(e.target.value as ReconfirmationStatus | "");
              }}
            >
              <option value="">All</option>
              <option value="confirmed">
                Confirmed
                {attendees?.summary?.reconfirmation_counts ? ` (${attendees.summary.reconfirmation_counts.confirmed})` : ""}
              </option>
              <option value="pending">
                Awaiting response
                {attendees?.summary?.reconfirmation_counts ? ` (${attendees.summary.reconfirmation_counts.pending})` : ""}
              </option>
              <option value="released">
                Released
                {attendees?.summary?.reconfirmation_counts ? ` (${attendees.summary.reconfirmation_counts.released})` : ""}
              </option>
              <option value="auto_released">
                Auto-released
                {attendees?.summary?.reconfirmation_counts ? ` (${attendees.summary.reconfirmation_counts.auto_released})` : ""}
              </option>
              <option value="not_requested">
                Not requested
                {attendees?.summary?.reconfirmation_counts ? ` (${attendees.summary.reconfirmation_counts.not_requested})` : ""}
              </option>
            </NativeSelect>
          </AdminFilterField>
          <AdminFilterField label="Sort by" htmlFor="event-attendee-sort" className="gap-1">
            <NativeSelect
              id="event-attendee-sort"
              value={attendeeSort}
              onChange={(e) => {
                clearSelection();
                onSortChange(e.target.value as "-applied_at" | "applied_at");
              }}
            >
              <option value="-applied_at">Newest first</option>
              <option value="applied_at">Oldest first</option>
            </NativeSelect>
          </AdminFilterField>
        </div>

        {canReviewAttendees && (attendeeStatus === "pending" || stalePendingCount > 0) ? (
          <Button
            className="self-start"
            variant={attendeeStaleOnly ? "primary" : "outline"}
            aria-pressed={attendeeStaleOnly}
            onClick={() => {
              clearSelection();
              onToggleStaleOnly();
            }}
          >
            <Clock className="size-ext-16" aria-hidden="true" />
            Pending &gt; 48h
          </Button>
        ) : null}
      </section>

      <section aria-labelledby="event-roster-export-title" className="ui-flex ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-base p-4">
        <h2 id="event-roster-export-title" className="m-0 text-sm font-semibold">Export roster</h2>
        <p id="event-roster-export-help" className="m-0 text-sm text-text-muted">
          The CSV covers event roles, including speakers when present. Table filters, RSVP reconfirmation, and pagination do not affect the export. Confirmed means registered or approved.
        </p>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2">
          <AdminFilterField label="CSV scope" htmlFor="event-attendee-csv" className="min-w-36 gap-1">
            <NativeSelect
              id="event-attendee-csv"
              aria-label="CSV export scope"
              value={csvInclude}
              onChange={(e) => onCsvIncludeChange(e.target.value as "confirmed" | "all")}
            >
              <option value="confirmed">Confirmed</option>
              <option value="all">All statuses</option>
            </NativeSelect>
          </AdminFilterField>
          <Button variant="outline" aria-describedby="event-roster-export-help" loading={exportingCsv} onClick={onExportRosterCsv}>
            <Download className="size-ext-16" aria-hidden="true" />
            {csvInclude === "confirmed" ? "Export confirmed roster CSV" : "Export all statuses CSV"}
          </Button>
        </div>
      </section>

      {attendees?.summary ? (
        <div className="ui-flex ui-flex-wrap ui-items-center gap-x-4 gap-y-1 text-xs text-text-muted tabular-nums">
          <span>
            Checked in: {attendees.summary.checked_in ?? 0} / {attendees.summary.registered} approved
          </span>
          {attendees.summary.reconfirmation_counts &&
          (attendees.summary.reconfirmation_counts.confirmed > 0 ||
            attendees.summary.reconfirmation_counts.pending > 0 ||
            attendees.summary.reconfirmation_counts.released > 0 ||
            attendees.summary.reconfirmation_counts.auto_released > 0) ? (
            <span>
              RSVP reconfirmation: Confirmed {attendees.summary.reconfirmation_counts.confirmed} · Awaiting {attendees.summary.reconfirmation_counts.pending} · Released {attendees.summary.reconfirmation_counts.released + attendees.summary.reconfirmation_counts.auto_released}
            </span>
          ) : null}
        </div>
      ) : null}


      {batchSuccessMsg ? <Alert tone="success">{batchSuccessMsg}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      {attendeesLoading ? (
        <LoadingState label="Loading attendees..." />
      ) : attendeesError ? (
        <Alert tone="destructive" title="Could not load attendees" action={onRetryAttendees ? <Button size="sm" variant="secondary" onClick={onRetryAttendees}>Try again</Button> : undefined}>
          {attendeesError}
        </Alert>
      ) : !attendees ? null : attendees.data.length === 0 ? (
        <EmptyState
          title={emptyTitle}
          action={approvedEmpty && canReviewAttendees && pendingCount != null && pendingCount > 0 ? (
            <Button asChild variant="outline">
              <Link to={pendingAttendeeQueue(event.id)}>Review {pendingCount} {pendingCount === 1 ? "application" : "applications"}</Link>
            </Button>
          ) : undefined}
        />
      ) : (
        <>
          {showSelection && effectiveSelectedIds.length > 0 ? (
            <div
              className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4"
              role="region"
              aria-label="Batch review actions"
            >
              <div className="text-sm text-text-strong">
                Selected <strong className="tabular-nums">{effectiveSelectedIds.length}</strong>{" "}
                {effectiveSelectedIds.length === 1 ? "application" : "applications"}
              </div>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                {attendeeStatus === "pending" ? (
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={() => setBatchDecision("approve")}
                  >
                    <Check size={14} aria-hidden="true" />
                    Approve selected ({effectiveSelectedIds.length})
                  </Button>
                ) : null}
                <Button
                  size="sm"
                  variant="destructive"
                  onClick={() => setBatchDecision("reject")}
                >
                  <X size={14} aria-hidden="true" />
                  Reject selected ({effectiveSelectedIds.length})
                </Button>
                <Button size="sm" variant="secondary" onClick={clearSelection}>
                  Clear selection
                </Button>
              </div>
            </div>
          ) : null}

          <PaginatedList
            meta={attendees.meta}
            onPageChange={(nextPage) => {
              clearSelection();
              onPageChange(nextPage);
            }}
          >
            {mobile ? (
              <div className="ui-flex-col ui-gap-4">
                {showSelection ? (
                  <div className="ui-flex ui-items-center ui-justify-between rounded-md border border-solid border-border-hairline bg-surface-muted px-4 py-3">
                    <label className="ui-flex ui-items-center ui-gap-2 text-sm font-medium text-text-strong">
                      <Checkbox
                        className="ui-touch-target"
                        aria-label="Select all visible applications"
                        checked={allVisibleSelected}
                        disabled={selectableRows.length === 0}
                        onCheckedChange={(checked) => handleSelectAll(checked === true)}
                      />
                      Select all visible ({selectableRows.length})
                    </label>
                  </div>
                ) : null}
                {attendees.data.map((row) => {
                  const status = personStatus(row);
                  const reason = row.application?.reason?.trim();
                  const isOwnApplication =
                    row.review?.approve_blocked_reason === "own_application" ||
                    row.review?.reject_blocked_reason === "own_application";
                  const isRowSelectable = selectableById.has(row.id);
                  const blockedBatchLabel =
                    attendeeStatus === "registered"
                      ? moderationBlockedReasonLabel(
                          row.review?.reject_blocked_reason,
                          "attendee",
                          "reject",
                        )
                      : isOwnApplication
                        ? "Cannot batch-review own application"
                        : null;
                  const isSelected = effectiveSelectedIds.includes(row.id);
                  return (
                    <EventMobileRow
                      key={row.id}
                      title={<EventPersonName id={row.attendee.id} name={row.attendee.name} />}
                      subtitle={<span title={row.attendee.email ?? undefined}>{row.attendee.email ?? "—"}</span>}
                      status={
                        <div className="ui-flex ui-flex-wrap ui-gap-1">
                          <Badge tone={registrationStatusBadgeTone(status)}>
                            {personStatusLabel(status, row.status)}
                          </Badge>
                          {row.reconfirmation_status && row.reconfirmation_status !== "not_requested" ? (
                            <Badge tone={reconfirmationBadgeTone(row.reconfirmation_status)}>
                              {reconfirmationStatusLabel(row.reconfirmation_status)}
                            </Badge>
                          ) : null}
                          {row.active_restriction?.status === "active" ? (
                            <Badge tone="destructive">Restricted</Badge>
                          ) : null}
                        </div>
                      }
                      summary={
                        row.checked_in_at
                          ? formatCheckInRosterStatus(
                              row.checked_in_at,
                              row.check_in_method,
                            )
                          : row.has_checked_in ? "Checked in" : "Not checked in"
                      }
                      selection={showSelection && isRowSelectable ? (
                        <Checkbox
                          className="ui-touch-target"
                          aria-label={`Select application from ${row.attendee.name}`}
                          checked={isSelected}
                          onCheckedChange={(checked) => setRowSelected(row.id, checked === true)}
                        />
                      ) : null}
                      details={
                        <div className="ui-flex-col ui-gap-2">
                          {blockedBatchLabel ? <div>{blockedBatchLabel}</div> : null}
                          <div>
                            {reason || "Direct registration (earlier version)"}
                            {row.application?.answers?.length ? (
                              <div className="mt-1">
                                <Badge tone="outline">
                                  {row.application.answers.length}{' '}
                                  {row.application.answers.length === 1 ? 'intake answer' : 'intake answers'}
                                </Badge>
                              </div>
                            ) : null}
                          </div>
                          <div className="font-mono">
                            {row.applied_at
                              ? `Submitted: ${formatEventDateTime(row.applied_at)}`
                              : "Submitted: —"}
                          </div>
                        </div>
                      }
                      actions={
                        <Button asChild variant="outline" size="sm">
                          <Link to={`/admin/registrations/${row.id}`}>
                            Details
                          </Link>
                        </Button>
                      }
                    />
                  );
                })}
              </div>
            ) : null}
            {!mobile ? (
              <AdminTableRegion label="Attendee list" className="w-full">
                <Table className="table-fixed [&_th]:px-2 [&_td]:px-2 [&_td]:py-1.5">
                  <TableHeader>
                    <TableRow>
                      {showSelection ? (
                        <TableHead className="w-12">
                          <Checkbox
                            className="ui-touch-target"
                            aria-label="Select all visible applications"
                            checked={allVisibleSelected}
                            disabled={selectableRows.length === 0}
                            onCheckedChange={(checked) => handleSelectAll(checked === true)}
                          />
                        </TableHead>
                      ) : null}
                      <TableHead className="w-1/4">Attendee</TableHead>
                      <TableHead className="xl:w-1/6">Status</TableHead>
                      <TableHead className="xl:w-1/5">Check-in</TableHead>
                      <TableHead>Application</TableHead>
                      <TableHead className="w-20 whitespace-nowrap">Applied at</TableHead>
                      <TableHead className="w-24">Actions</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {attendees.data.map((row) => {
                      const status = personStatus(row);
                      const reason = row.application?.reason?.trim();
                      const isOwnApplication =
                        row.review?.approve_blocked_reason === "own_application" ||
                        row.review?.reject_blocked_reason === "own_application";
                      const isRowSelectable = selectableById.has(row.id);
                      const blockedBatchLabel =
                        attendeeStatus === "registered"
                          ? moderationBlockedReasonLabel(
                              row.review?.reject_blocked_reason,
                              "attendee",
                              "reject",
                            )
                          : isOwnApplication
                            ? "You cannot approve or reject your own application"
                            : undefined;
                      const isSelected = effectiveSelectedIds.includes(row.id);
                      const checkInTime = formatShortRosterDateTime(row.checked_in_at);
                      const checkInStatus = row.has_checked_in ? "Checked in" : "Not checked in";
                      const checkInDetail = checkInTime
                        ? formatCheckInRosterStatus(row.checked_in_at, row.check_in_method)
                        : checkInStatus;
                      const checkInMethod = formatCheckInMethodLabel(row.check_in_method);
                      const checkInDisplay = checkInTime && checkInMethod
                        ? `${checkInTime} · ${checkInMethod}`
                        : checkInTime ?? checkInStatus;
                      const appliedAt = Date.parse(row.applied_at);
                      return (
                        <TableRow key={row.id}>
                          {showSelection ? (
                            <TableCell>
                              <Checkbox
                                className="ui-touch-target"
                                aria-label={`Select application from ${row.attendee.name}`}
                                checked={isSelected}
                                disabled={!isRowSelectable}
                                title={blockedBatchLabel ?? undefined}
                                onCheckedChange={(checked) =>
                                  setRowSelected(row.id, checked === true)
                                }
                              />
                            </TableCell>
                          ) : null}
                          <TableCell className="font-medium">
                            <EventPersonName id={row.attendee.id} name={row.attendee.name} />
                            <div className="block truncate text-xs font-normal text-text-muted" title={row.attendee.email ?? undefined}>
                              {row.attendee.email ?? "—"}
                            </div>
                          </TableCell>
                          <TableCell>
                            <div className="flex gap-1 max-xl:flex-wrap">
                              <Badge className="min-w-0 px-2" tone={registrationStatusBadgeTone(status)}>
                                <span className="truncate" title={personStatusLabel(status, row.status)}>
                                  {personStatusLabel(status, row.status)}
                                </span>
                              </Badge>
                              {row.reconfirmation_status && row.reconfirmation_status !== "not_requested" ? (
                                <Badge className="shrink-0 px-2" tone={reconfirmationBadgeTone(row.reconfirmation_status)}>
                                  {reconfirmationStatusLabel(row.reconfirmation_status)}
                                </Badge>
                              ) : null}
                              {row.active_restriction?.status === "active" ? (
                                <Badge className="shrink-0 px-2" tone="destructive">Restricted</Badge>
                              ) : null}
                            </div>
                          </TableCell>
                          <TableCell className="text-xs">
                            <div className="truncate" title={checkInDetail}>{checkInDisplay}</div>
                          </TableCell>
                          <TableCell className="text-xs text-text-muted">
                            <div className="flex min-w-0 items-center gap-1">
                              <span className="truncate" title={reason}>{reason || "Direct registration"}</span>
                              {row.application?.answers?.length ? (
                                <span className="shrink-0 whitespace-nowrap">
                                  {row.application.answers.length} {row.application.answers.length === 1 ? "answer" : "answers"}
                                </span>
                              ) : null}
                            </div>
                          </TableCell>
                          <TableCell className="font-mono text-xs text-text-muted">
                            {Number.isFinite(appliedAt) ? (
                              <time className="whitespace-nowrap" dateTime={row.applied_at} title={formatEventDateTime(row.applied_at)}>
                                {shortAppliedDate.format(appliedAt)}
                              </time>
                            ) : "—"}
                          </TableCell>
                          <TableCell>
                            <Button asChild variant="outline" size="sm">
                              <Link to={`/admin/registrations/${row.id}`}>
                                Details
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
          </PaginatedList>
        </>
      )}

      <BatchReviewModal
        open={batchDecision !== null}
        decision={batchDecision ?? "approve"}
        eventId={event.id}
        eventTitle={event.title}
        registrationIds={effectiveSelectedIds}
        capacity={event.capacity}
        generalRegisteredCount={generalRegisteredCount}
        onClose={() => setBatchDecision(null)}
        onSuccess={(res) => {
          void handleBatchSuccess(res);
        }}
        onConflictRefresh={() => {
          void onBatchRefresh();
        }}
      />
    </div>
  );
}
