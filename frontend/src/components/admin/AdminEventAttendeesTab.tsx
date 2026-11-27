import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { Check, Clock, Download, X } from "lucide-react";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminTableRegion,
} from "./AdminPage";
import { BatchReviewModal } from "./BatchReviewModal";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge } from "../ui/Card";
import { Checkbox } from "../ui/Checkbox";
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
  computeEffectiveRegistrationStatus,
  formatCheckInRosterStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from "../../lib/format";
import { moderationBlockedReasonLabel } from "../../lib/moderationHints";
import type {
  AttendeeListResponse,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  EventView,
  RegistrationStatus,
} from "../../types/api";

const MAX_BATCH_REVIEW = 50;

export function AdminEventAttendeesTab({
  event,
  attendees,
  attendeesLoading,
  attendeeStatus,
  attendeeStaleOnly,
  stalePendingCount,
  attendeeSearchInput,
  attendeeSort,
  csvInclude,
  exportingCsv,
  generalRegisteredCount,
  onSearchInputChange,
  onStatusChange,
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
  attendeeStatus: RegistrationStatus;
  attendeeStaleOnly: boolean;
  stalePendingCount: number;
  attendeeSearchInput: string;
  attendeeSort: "-applied_at" | "applied_at";
  csvInclude: "confirmed" | "all";
  exportingCsv: boolean;
  generalRegisteredCount: number;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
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

  const showSelection = attendeeStatus === "pending" || attendeeStatus === "registered";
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
          label="Search attendees"
          htmlFor="event-attendee-search"
          className="md:col-span-2"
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
        <AdminFilterField label="Status" htmlFor="event-attendee-status">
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
        <AdminFilterField label="Sort by" htmlFor="event-attendee-sort">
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
        <AdminFilterField label="CSV scope" htmlFor="event-attendee-csv">
          <NativeSelect
            id="event-attendee-csv"
            aria-label="CSV export scope"
            value={csvInclude}
            onChange={(e) =>
              onCsvIncludeChange(e.target.value as "confirmed" | "all")
            }
          >
            <option value="confirmed">Confirmed</option>
            <option value="all">All statuses</option>
          </NativeSelect>
        </AdminFilterField>
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 md:col-span-2 xl:col-span-3">
          {showSelection ? (
            <Button
              variant={attendeeStaleOnly ? "primary" : "outline"}
              size="lg"
              aria-pressed={attendeeStaleOnly}
              onClick={() => {
                clearSelection();
                onToggleStaleOnly();
              }}
            >
              <Clock size={14} aria-hidden="true" />
              Pending &gt; 48h{stalePendingCount > 0 ? ` (${stalePendingCount})` : ""}
            </Button>
          ) : null}
          <Button
            variant="outline"
            size="lg"
            loading={exportingCsv}
            onClick={onExportRosterCsv}
          >
            <Download size={14} aria-hidden="true" />
            Export attendees CSV
          </Button>
          <Button asChild variant="secondary" size="lg">
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
            >
              Open review queue
            </Link>
          </Button>
          {attendees?.summary ? (
            <Badge tone="neutral">
              Checked in: {attendees.summary.checked_in ?? 0} /{" "}
              {attendees.summary.registered} approved
            </Badge>
          ) : null}
        </div>
      </AdminFilterBar>

      {batchSuccessMsg ? <Alert tone="success">{batchSuccessMsg}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      {attendeesLoading && !attendees ? (
        <LoadingState label="Loading attendees..." />
      ) : !attendees || attendees.data.length === 0 ? (
        <EmptyState title="No attendees yet." />
      ) : (
        <>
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
                const status = effective(row);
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
                  <AdminMobileCard
                    key={row.id}
                    title={row.attendee.name}
                    subtitle={row.attendee.email ?? "—"}
                    status={
                      <div className="ui-flex ui-flex-wrap ui-gap-1">
                        <Badge tone={registrationStatusBadgeTone(status)}>
                          {registrationStatusLabel(status, row.status)}
                        </Badge>
                        {row.has_checked_in ? <Badge tone="ink">Checked in</Badge> : null}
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
                        : "Not checked in"
                    }
                    details={
                      <div className="ui-flex-col ui-gap-2">
                        {showSelection ? (
                          <label className="ui-flex ui-items-center ui-gap-2 text-sm font-medium text-text-strong">
                            <Checkbox
                              className="ui-touch-target"
                              aria-label={`Select application from ${row.attendee.name}`}
                              checked={isSelected}
                              disabled={!isRowSelectable}
                              onCheckedChange={(checked) =>
                                setRowSelected(row.id, checked === true)
                              }
                            />
                            {blockedBatchLabel ?? "Select for batch review"}
                          </label>
                        ) : null}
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
                      <Button asChild variant="outline" size="lg">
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
            <AdminTableRegion label="Attendee list">
              <Table>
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
                    <TableHead>Name</TableHead>
                    <TableHead>Email</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Check-in</TableHead>
                    <TableHead>Reason for attending</TableHead>
                    <TableHead>Time</TableHead>
                    <TableHead>Actions</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {attendees.data.map((row) => {
                    const status = effective(row);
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
                        <TableCell className="whitespace-normal font-medium">
                          {row.attendee.name}
                        </TableCell>
                        <TableCell className="whitespace-normal">
                          {row.attendee.email ?? "—"}
                        </TableCell>
                        <TableCell>
                          <div className="ui-flex ui-flex-wrap ui-gap-1">
                            <Badge tone={registrationStatusBadgeTone(status)}>
                              {registrationStatusLabel(status, row.status)}
                            </Badge>
                            {row.has_checked_in ? <Badge tone="ink">Checked in</Badge> : null}
                            {row.active_restriction?.status === "active" ? (
                              <Badge tone="destructive">Restricted</Badge>
                            ) : null}
                          </div>
                        </TableCell>
                        <TableCell className="whitespace-normal">
                          {row.checked_in_at
                            ? formatCheckInRosterStatus(
                                row.checked_in_at,
                                row.check_in_method,
                              )
                            : "Not checked in"}
                        </TableCell>
                        <TableCell className="whitespace-normal text-xs text-text-muted">
                          <div>{reason || "Direct registration (earlier version)"}</div>
                          {row.application?.answers?.length ? (
                            <div className="mt-1">
                              <Badge tone="outline">
                                {row.application.answers.length}{' '}
                                {row.application.answers.length === 1 ? 'intake answer' : 'answers'}
                              </Badge>
                            </div>
                          ) : null}
                        </TableCell>
                        <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                          {row.applied_at
                            ? formatEventDateTime(row.applied_at)
                            : "—"}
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