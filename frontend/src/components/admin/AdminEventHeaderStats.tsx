import { type FormEvent } from "react";
import { Link } from "react-router-dom";
import {
  Copy,
  Edit3,
  Globe,
  QrCode,
  Sliders,
  Trash2,
  XCircle,
} from "lucide-react";
import { AdminMobileCard, AdminTableRegion } from "./AdminPage";
import { useAdminMobileLayout } from "./useAdminMobileLayout";
import { Alert } from "../ui/Alert";
import { buttonVariants, Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import { LoadingState } from "../ui/Feedback";
import { TextInput, TextareaField } from "../ui/FormFields";
import { Modal } from "../ui/Modal";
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
  capacityAuditSourceLabel,
  eventStatusBadgeTone,
  eventStatusLabel,
  extraSlotStatusBadgeTone,
  extraSlotStatusLabel,
  formatDateRange,
  formatEventDateTime,
  formatLocationLabel,
  formatPendingAge,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from "../../lib/format";
import type {
  AdminEventCapacityView,
  AdminEventView,
  AttendeeSummaryView,
  EventView,
  ExtraSlotAllocationView,
  ExtraSlotStatusFilter,
  ListResponse,
  UserView,
} from "../../types/api";

export function AdminEventHeaderStats({
  event,
  attendeeSummary,
  user,
  nowMs,
  capacityBreakdown,
  capacityError,
  extraSlots,
  extraSlotsLoading,
  extraSlotsError,
  extraSlotFilter,
  adjustOpen,
  adjustCapacityInput,
  adjustVenueLimitInput,
  adjustReasonInput,
  adjustFieldErrors,
  adjustFormError,
  adjustSubmitting,
  revokeTarget,
  revokeReason,
  revokeError,
  revoking,
  onOpenClone,
  onOpenPublish,
  onOpenDelete,
  onOpenCancel,
  onOpenAdjustModal,
  onCloseAdjustModal,
  onAdjustCapacityInputChange,
  onAdjustVenueLimitInputChange,
  onAdjustReasonInputChange,
  onSubmitAdjustCapacity,
  onExtraSlotFilterChange,
  onExtraSlotsPageChange,
  onOpenRevokeModal,
  onCloseRevokeModal,
  onRevokeReasonChange,
  onSubmitRevoke,
}: {
  event: EventView | AdminEventView;
  attendeeSummary?: AttendeeSummaryView;
  user: UserView | null;
  nowMs: number;
  capacityBreakdown: AdminEventCapacityView | null;
  capacityError: string | null;
  extraSlots: ListResponse<ExtraSlotAllocationView> | null;
  extraSlotsLoading: boolean;
  extraSlotsError: string | null;
  extraSlotFilter: ExtraSlotStatusFilter;
  adjustOpen: boolean;
  adjustCapacityInput: string;
  adjustVenueLimitInput: string;
  adjustReasonInput: string;
  adjustFieldErrors: Record<string, string>;
  adjustFormError: string | null;
  adjustSubmitting: boolean;
  revokeTarget: ExtraSlotAllocationView | null;
  revokeReason: string;
  revokeError: string | null;
  revoking: boolean;
  onOpenClone: (trigger: HTMLButtonElement) => void;
  onOpenPublish: () => void;
  onOpenDelete: () => void;
  onOpenCancel: () => void;
  onOpenAdjustModal: () => void;
  onCloseAdjustModal: () => void;
  onAdjustCapacityInputChange: (val: string) => void;
  onAdjustVenueLimitInputChange: (val: string) => void;
  onAdjustReasonInputChange: (val: string) => void;
  onSubmitAdjustCapacity: (e: FormEvent) => void;
  onExtraSlotFilterChange: (filter: ExtraSlotStatusFilter) => void;
  onExtraSlotsPageChange: (page: number) => void;
  onOpenRevokeModal: (alloc: ExtraSlotAllocationView) => void;
  onCloseRevokeModal: () => void;
  onRevokeReasonChange: (val: string) => void;
  onSubmitRevoke: (e: FormEvent) => void;
}) {
  const mobile = useAdminMobileLayout();
  const eventStartedByClock = new Date(event.starts_at).getTime() <= nowMs;
  const isCapacityWriteLocked =
    event.status === "completed" ||
    event.status === "cancelled" ||
    (capacityBreakdown
      ? capacityBreakdown.is_expired
      : event.status === "published" && eventStartedByClock);

  const capacityLockReason =
    event.status === "completed"
      ? "Event has ended. Capacity cannot be adjusted."
      : event.status === "cancelled"
        ? "Event was canceled. Capacity cannot be adjusted."
        : isCapacityWriteLocked
          ? "Event has started. General capacity cannot be adjusted."
          : null;

  const oldestPendingAgeLabel = formatPendingAge(
    capacityBreakdown?.oldest_pending_age_seconds ?? null,
  );

  return (
    <>
      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div>
            <Badge tone={eventStatusBadgeTone(event.status)}>
              {eventStatusLabel(event.status)}
            </Badge>
            <h1 className="ui-m-0 pt-3 break-words text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
              {event.title}
            </h1>
            <div className="ui-mt-2 text-sm text-text-muted tabular-nums">
              {formatDateRange(event.starts_at, event.ends_at)} ·{" "}
              {formatLocationLabel(event.location)}
            </div>
            {event.location.online_url ? (
              <div className="pt-1 text-xs text-text-subtle">
                Online URL: {event.location.online_url}
              </div>
            ) : null}
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <Link
              to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}
              className={buttonVariants({ variant: "secondary", size: "sm" })}
            >
              <QrCode size={14} aria-hidden="true" />
              Check-in
            </Link>
            <Button
              variant="outline"
              size="sm"
              onClick={(event) => onOpenClone(event.currentTarget)}
            >
              <Copy size={14} aria-hidden="true" />
              Duplicate event
            </Button>
            {event.status === "draft" || event.status === "published" ? (
              <Link
                to={`/admin/events/${event.id}/edit`}
                className={buttonVariants({ variant: "outline", size: "sm" })}
              >
                <Edit3 size={14} />
                Edit
              </Link>
            ) : null}
            {event.status === "draft" ? (
              <Button size="lg" onClick={onOpenPublish}>
                <Globe size={14} aria-hidden="true" />
                Publish
              </Button>
            ) : null}
            {event.status === "published" ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={onOpenCancel}
              >
                <XCircle size={14} aria-hidden="true" />
                Cancel event
              </Button>
            ) : null}
            <Button
              variant="destructive-outline"
              size="sm"
              onClick={onOpenDelete}
            >
              <Trash2 size={14} aria-hidden="true" />
              Remove event
            </Button>
          </div>
        </div>

        <div className="ui-mt-6 grid grid-cols-2 ui-gap-4 lg:grid-cols-4">
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Pending applications
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {attendeeSummary?.pending ??
                ("pending_application_count" in event
                  ? event.pending_application_count
                  : 0)}
            </div>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="inline-block pt-1 text-xs underline underline-offset-4"
            >
              Open review queue
            </Link>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Waitlist
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {attendeeSummary?.waitlisted ??
                ("waitlisted_count" in event ? event.waitlisted_count : 0)}
            </div>
            <Link
              to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
              className="inline-block pt-1 text-xs underline underline-offset-4"
            >
              Manage waitlist
            </Link>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Confirmed
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.registered_count} / {event.capacity}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Seats left
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.seats_remaining}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Approved speakers
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.approved_speaker_count}
              {event.max_speakers ? ` / ${event.max_speakers}` : ""}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Speaker submissions
            </div>
            <div className="text-lg font-semibold text-text-strong tabular-nums">
              {event.speaker_application_window.enabled
                ? event.speaker_application_window.is_open
                  ? "Open"
                  : "Closed"
                : "Off"}
            </div>
          </div>
        </div>
      </Card>

      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4 ui-mb-4">
          <div>
            <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
              Manage capacity &amp; targeted extra slots
            </h2>
            <p className="text-xs text-subtle m-0">
              General capacity (public) and targeted extra slots are tracked
              independently in two separate ledgers.
            </p>
          </div>
          <div className="ui-flex-col ui-items-end ui-gap-1">
            <Button
              size="sm"
              variant="outline"
              disabled={isCapacityWriteLocked}
              onClick={onOpenAdjustModal}
            >
              <Sliders size={14} aria-hidden="true" />
              Adjust capacity
            </Button>
            {capacityLockReason ? (
              <span className="text-xs text-text-subtle">
                {capacityLockReason}
              </span>
            ) : null}
          </div>
        </div>

        {capacityError ? (
          <Alert tone="destructive" className="pb-3">
            {capacityError}
          </Alert>
        ) : null}

        {capacityBreakdown ? (
          <div className="ui-flex-col ui-gap-4">
            <div className="grid grid-cols-1 ui-gap-6 xl:grid-cols-2">
              <div className="ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 tabular-nums">
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                  <h3 className="card-subtitle-inline">
                    General capacity (public)
                  </h3>
                  {capacityBreakdown.stalled_pending_count > 0 ? (
                    <Badge tone="destructive">
                      {capacityBreakdown.stalled_pending_count} expired applications
                    </Badge>
                  ) : null}
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Base capacity
                  </span>
                  <strong>{capacityBreakdown.base_capacity}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Venue capacity limit
                  </span>
                  <strong>
                    {capacityBreakdown.venue_capacity_limit !== null
                      ? capacityBreakdown.venue_capacity_limit
                      : `System (${capacityBreakdown.effective_venue_limit})`}
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Confirmed general seats
                  </span>
                  <strong>
                    {capacityBreakdown.general_registered_count} /{" "}
                    {capacityBreakdown.base_capacity} general seats
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">General seats left</span>
                  <strong>{capacityBreakdown.general_seats_remaining}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Eligible general applications pending review
                  </span>
                  <span>
                    <strong>
                      {capacityBreakdown.eligible_general_pending_count}
                    </strong>{" "}
                    ({capacityBreakdown.open_general_review_slots} open review
                    slots)
                  </span>
                </div>
                {capacityBreakdown.over_staged_general_pending_count > 0 ? (
                  <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                    <span className="text-destructive">
                      Pending applications beyond open slots
                    </span>
                    <strong className="text-destructive">
                      {capacityBreakdown.over_staged_general_pending_count}
                    </strong>
                  </div>
                ) : null}
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Eligible waitlisted applicants
                  </span>
                  <span>
                    <strong>{capacityBreakdown.eligible_waitlist_count}</strong>{" "}
                    <Link
                      to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                      className="ui-flex min-h-7 ui-items-center text-xs underline underline-offset-4"
                    >
                      (View waitlist)
                    </Link>
                  </span>
                </div>
                {!capacityBreakdown.is_expired && oldestPendingAgeLabel ? (
                  <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                    <span className="text-text-muted">
                      Longest-waiting application age (threshold{" "}
                      {capacityBreakdown.pending_review_threshold_hours}
                      h)
                    </span>
                    <strong>{oldestPendingAgeLabel}</strong>
                  </div>
                ) : null}
              </div>

              <div className="ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 tabular-nums">
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
                  <h3 className="card-subtitle-inline">
                    Targeted extra slots &amp; summary
                  </h3>
                  {capacityBreakdown.is_expired ? (
                    <Badge tone="outline">New allocations locked</Badge>
                  ) : null}
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Open for review (Active allocated)
                  </span>
                  <strong>
                    {capacityBreakdown.active_allocated_extra_count}
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Confirmed / used (Consumed)
                  </span>
                  <strong>{capacityBreakdown.consumed_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Expired unused (Expired)
                  </span>
                  <strong>{capacityBreakdown.expired_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Revoked / released (Released)
                  </span>
                  <strong>{capacityBreakdown.released_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Total effective capacity
                  </span>
                  <strong>{capacityBreakdown.effective_capacity}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Total confirmed attendees
                  </span>
                  <strong>{capacityBreakdown.total_registered_count}</strong>
                </div>
              </div>
            </div>

            {capacityBreakdown.is_expired &&
            capacityBreakdown.expired_extra_count > 0 ? (
              <Alert tone="info">
                Extra slot allocations that were never approved (
                {capacityBreakdown.expired_extra_count}) are under{" "}
                <strong>Expired unused</strong> and do not count toward total
                effective capacity.
              </Alert>
            ) : null}

            {capacityBreakdown.recent_audits.length > 0 ? (
              <div>
                <h3 className="card-subtitle">
                  Recent capacity adjustment log
                </h3>
                <ul className="ui-flex-col ui-gap-3">
                  {capacityBreakdown.recent_audits.map((audit) => (
                    <li
                      key={audit.id}
                      className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 tabular-nums"
                    >
                      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                        <span>
                          <strong>{audit.actor.name}</strong> ·{" "}
                          <Badge tone="outline">
                            {capacityAuditSourceLabel(audit.source_endpoint)}
                          </Badge>{" "}
                          · Capacity: <strong>{audit.previous_capacity}</strong>{" "}
                          → <strong>{audit.new_capacity}</strong>
                          {audit.previous_venue_limit !==
                          audit.new_venue_limit ? (
                            <>
                              {" "}
                              · Venue limit:{" "}
                              <strong>
                                {audit.previous_venue_limit ?? "No limit"}
                              </strong>{" "}
                              →{" "}
                              <strong>
                                {audit.new_venue_limit ?? "No limit"}
                              </strong>
                            </>
                          ) : null}
                          {audit.auto_promoted_count > 0
                            ? ` · Auto-moved ${audit.auto_promoted_count} applications to review`
                            : ""}
                        </span>
                        <span className="text-text-subtle">
                          {formatEventDateTime(audit.created_at)}
                        </span>
                      </div>
                      <div className="text-secondary pre-wrap-break">
                        Reason: {audit.reason}
                      </div>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}
          </div>
        ) : null}

        <hr className="m-0 border-0 border-t border-solid border-border-hairline" />

        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 pb-3">
          <h3 className="card-subtitle-inline">
            Targeted extra slot allocations
          </h3>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <NativeSelect
              aria-label="Filter by extra slot status"
              value={extraSlotFilter}
              onChange={(e) =>
                onExtraSlotFilterChange(e.target.value as ExtraSlotStatusFilter)
              }
            >
              <option value="all">All</option>
              <option value="active">Active</option>
              <option value="consumed">Used</option>
              <option value="expired">Expired</option>
              <option value="revoked">Revoked</option>
              <option value="released_rejected">Released (rejected)</option>
              <option value="released_withdrawn">
                Released (withdrawn)
              </option>
              <option value="released_cancelled">
                Released (registration canceled)
              </option>
              <option value="voided_event_cancelled">
                Voided (event canceled)
              </option>
            </NativeSelect>
            {event.status === "published" && !isCapacityWriteLocked ? (
              <Link
                to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                className={buttonVariants({ variant: "secondary", size: "sm" })}
              >
                Allocate from waitlist
              </Link>
            ) : null}
          </div>
        </div>

        {extraSlotsError ? (
          <Alert tone="destructive" className="pb-3">
            {extraSlotsError}
          </Alert>
        ) : null}

        {extraSlotsLoading && !extraSlots ? (
          <LoadingState label="Loading extra slot allocations..." />
        ) : !extraSlots || extraSlots.data.length === 0 ? (
          <p className="ui-m-0 text-sm text-text-muted">
            No targeted extra slot allocations in this section yet.
          </p>
        ) : (
          <div className="ui-flex-col ui-gap-4">
            {mobile ? (
              <div className="ui-flex-col ui-gap-4">
                {extraSlots.data.map((alloc) => {
                  const key = alloc.id || alloc.registration_id;
                  const isSelf = Boolean(
                    user && alloc.beneficiary.id === user.id,
                  );
                  const canRevoke =
                    alloc.effective_status === "allocated" &&
                    event.status === "published" &&
                    !isCapacityWriteLocked &&
                    !isSelf;
                  return (
                    <AdminMobileCard
                      key={key}
                      title={alloc.beneficiary.name}
                      subtitle={alloc.beneficiary.email}
                      status={
                        <Badge
                          tone={extraSlotStatusBadgeTone(
                            alloc.effective_status,
                          )}
                        >
                          {extraSlotStatusLabel(alloc.effective_status)}
                        </Badge>
                      }
                      summary={
                        <span>
                          Application:{" "}
                          {registrationStatusLabel(
                            alloc.participation_status,
                            alloc.participation_status,
                          )}
                        </span>
                      }
                      details={
                        <div className="ui-flex-col ui-gap-2">
                          <div>
                            <strong>Allocated by:</strong> {alloc.granted_by.name}
                          </div>
                          <div>
                            <strong>Reason:</strong> {alloc.grant_reason}
                          </div>
                          {alloc.original_fifo_position ? (
                            <div>
                              Original waitlist position: #{alloc.original_fifo_position}
                            </div>
                          ) : null}
                        </div>
                      }
                      actions={
                        <>
                          <Button asChild variant="outline" size="lg">
                            <Link
                              to={`/admin/registrations/${encodeURIComponent(alloc.registration_id)}`}
                            >
                              View application
                            </Link>
                          </Button>
                          {alloc.status === "allocated" ||
                          alloc.effective_status === "allocated" ? (
                            <Button
                              size="lg"
                              variant="destructive-outline"
                              disabled={!canRevoke}
                              onClick={() => onOpenRevokeModal(alloc)}
                            >
                              Revoke slot
                            </Button>
                          ) : null}
                        </>
                      }
                    />
                  );
                })}
              </div>
            ) : null}
            {!mobile ? (
              <AdminTableRegion label="Targeted extra slot allocations table">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Applicant</TableHead>
                      <TableHead>Slot status</TableHead>
                      <TableHead>Application status</TableHead>
                      <TableHead>Allocation &amp; audit info</TableHead>
                      <TableHead>Actions</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {extraSlots.data.map((alloc) => {
                      const key = alloc.id || alloc.registration_id;
                      const isSelf = Boolean(
                        user && alloc.beneficiary.id === user.id,
                      );
                      const canRevoke =
                        alloc.effective_status === "allocated" &&
                        event.status === "published" &&
                        !isCapacityWriteLocked &&
                        !isSelf;
                      return (
                        <TableRow key={key}>
                          <TableCell className="whitespace-normal">
                            <div className="font-medium">
                              {alloc.beneficiary.name}
                            </div>
                            <div className="text-xs text-text-muted">
                              {alloc.beneficiary.email}
                            </div>
                            <Link
                              to={`/admin/registrations/${encodeURIComponent(alloc.registration_id)}`}
                              className="text-xs underline underline-offset-4"
                            >
                              View application
                            </Link>
                          </TableCell>
                          <TableCell>
                            <Badge
                              tone={extraSlotStatusBadgeTone(
                                alloc.effective_status,
                              )}
                            >
                              {extraSlotStatusLabel(alloc.effective_status)}
                            </Badge>
                          </TableCell>
                          <TableCell>
                            <Badge
                              tone={registrationStatusBadgeTone(
                                alloc.participation_status,
                              )}
                            >
                              {registrationStatusLabel(
                                alloc.participation_status,
                                alloc.participation_status,
                              )}
                            </Badge>
                          </TableCell>
                          <TableCell className="whitespace-normal text-xs text-text-muted">
                            <div>
                              <strong>Allocated by:</strong> {alloc.granted_by.name}{" "}
                              ({formatEventDateTime(alloc.created_at)})
                            </div>
                            <div className="pt-1">
                              <strong>Allocation reason:</strong> {alloc.grant_reason}
                            </div>
                            {alloc.original_fifo_position ? (
                              <div className="pt-1">
                                Original waitlist position: #{alloc.original_fifo_position}
                              </div>
                            ) : null}
                            {alloc.fifo_override &&
                            alloc.fifo_override_reason ? (
                              <div className="pt-1">
                                <strong>FIFO skip reason:</strong>{" "}
                                {alloc.fifo_override_reason}
                              </div>
                            ) : null}
                            {alloc.revoked_by && alloc.revoked_reason ? (
                              <div className="pt-1 text-status-error-text">
                                <strong>
                                  Revoked by {alloc.revoked_by.name}:
                                </strong>{" "}
                                {alloc.revoked_reason}
                              </div>
                            ) : null}
                          </TableCell>
                          <TableCell>
                            {alloc.status === "allocated" ||
                            alloc.effective_status === "allocated" ? (
                              <Button
                                size="sm"
                                variant="destructive-outline"
                                disabled={!canRevoke}
                                onClick={() => onOpenRevokeModal(alloc)}
                              >
                                Revoke slot
                              </Button>
                            ) : (
                              "—"
                            )}
                          </TableCell>
                        </TableRow>
                      );
                    })}
                  </TableBody>
                </Table>
              </AdminTableRegion>
            ) : null}
            <Pagination
              meta={extraSlots.meta}
              onPageChange={onExtraSlotsPageChange}
            />
          </div>
        )}
      </Card>

      <Modal
        open={adjustOpen}
        title="Adjust general capacity"
        onClose={() => !adjustSubmitting && onCloseAdjustModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseAdjustModal}
              disabled={adjustSubmitting}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="adjust-capacity-form"
              loading={adjustSubmitting}
            >
              Save capacity adjustment
            </Button>
          </>
        }
      >
        <form
          id="adjust-capacity-form"
          className="form-stack"
          onSubmit={onSubmitAdjustCapacity}
          noValidate
        >
          {adjustFormError ? (
            <Alert tone="destructive">{adjustFormError}</Alert>
          ) : null}
          <Alert tone="info">
            Increasing general capacity on a published event automatically moves up to the same
            number of waitlisted applicants to pending review (an admin still gives final
            approval). All targeted extra slots stay independent.
          </Alert>
          <TextInput
            id="adjust-base-capacity"
            type="number"
            min={1}
            max={100000}
            label="New general capacity (base capacity)"
            required
            value={adjustCapacityInput}
            onChange={(e) => onAdjustCapacityInputChange(e.target.value)}
            error={adjustFieldErrors.capacity || undefined}
            hint={
              capacityBreakdown
                ? `Currently confirmed general seats: ${capacityBreakdown.general_registered_count}.`
                : undefined
            }
          />
          <TextInput
            id="adjust-venue-limit"
            type="number"
            min={1}
            max={100000}
            label="Venue capacity limit (optional)"
            placeholder="Leave blank for no separate limit"
            value={adjustVenueLimitInput}
            onChange={(e) => onAdjustVenueLimitInputChange(e.target.value)}
            error={adjustFieldErrors.venue_capacity_limit || undefined}
            hint="Physical limit for total general capacity plus targeted extra slots."
          />
          <TextareaField
            id="adjust-capacity-reason"
            label="Reason for capacity adjustment"
            required
            rows={3}
            placeholder="e.g. Added 20 seats on the left side of Hall A..."
            value={adjustReasonInput}
            onChange={(e) => onAdjustReasonInputChange(e.target.value)}
            error={adjustFieldErrors.reason || undefined}
            hint="Required, 1 to 500 characters, saved to the audit log."
          />
        </form>
      </Modal>

      <Modal
        open={revokeTarget !== null}
        title="Revoke targeted extra slot"
        onClose={() => !revoking && onCloseRevokeModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseRevokeModal}
              disabled={revoking}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="revoke-extra-slot-form"
              variant="destructive"
              loading={revoking}
            >
              Confirm revoke slot
            </Button>
          </>
        }
      >
        <form
          id="revoke-extra-slot-form"
          className="form-stack"
          onSubmit={onSubmitRevoke}
          noValidate
        >
          <Alert tone="warning">
            Revoking the extra slot for{" "}
            <strong>{revokeTarget?.beneficiary.name}</strong> returns the application to the general review
            queue by its original submission time without freeing more
            public seats.
          </Alert>
          <TextareaField
            id="revoke-extra-slot-reason"
            label="Reason for revoking extra slot"
            required
            rows={3}
            placeholder="Enter the reason for revoking (1 to 500 characters)..."
            value={revokeReason}
            onChange={(e) => onRevokeReasonChange(e.target.value)}
            error={revokeError ?? undefined}
            hint="Required, 1 to 500 characters."
          />
        </form>
      </Modal>
    </>
  );
}
