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
  event: EventView;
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
      ? "Sự kiện đã kết thúc — không thể điều chỉnh sức chứa."
      : event.status === "cancelled"
        ? "Sự kiện đã hủy — không thể điều chỉnh sức chứa."
        : isCapacityWriteLocked
          ? "Sự kiện đã bắt đầu — không thể điều chỉnh sức chứa thường."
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
                URL trực tuyến: {event.location.online_url}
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
              Nhân bản sự kiện
            </Button>
            {event.status === "draft" || event.status === "published" ? (
              <Link
                to={`/admin/events/${event.id}/edit`}
                className={buttonVariants({ variant: "outline", size: "sm" })}
              >
                <Edit3 size={14} />
                Chỉnh sửa
              </Link>
            ) : null}
            {event.status === "draft" ? (
              <>
                <Button size="lg" onClick={onOpenPublish}>
                  <Globe size={14} />
                  Công bố
                </Button>
                <Button
                  variant="destructive-outline"
                  size="sm"
                  onClick={onOpenDelete}
                >
                  <Trash2 size={14} />
                  Xóa nháp
                </Button>
              </>
            ) : null}
            {event.status === "published" ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={onOpenCancel}
              >
                <XCircle size={14} />
                Hủy sự kiện
              </Button>
            ) : null}
          </div>
        </div>

        <div className="ui-mt-6 grid grid-cols-2 ui-gap-4 lg:grid-cols-4">
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Đơn chờ duyệt
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {attendeeSummary?.pending ?? event.pending_application_count ?? 0}
            </div>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="inline-block pt-1 text-xs underline underline-offset-4"
            >
              Mở hàng chờ duyệt
            </Link>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Đã xác nhận
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.registered_count} / {event.capacity}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Chỗ còn lại
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.seats_remaining}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Diễn giả đã duyệt
            </div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">
              {event.approved_speaker_count}
              {event.max_speakers ? ` / ${event.max_speakers}` : ""}
            </div>
          </div>
          <div className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5 last:col-span-2 lg:last:col-span-1">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Cổng diễn giả
            </div>
            <div className="text-lg font-semibold text-text-strong tabular-nums">
              {event.speaker_application_window.enabled
                ? event.speaker_application_window.is_open
                  ? "Đang mở"
                  : "Đã đóng"
                : "Tắt"}
            </div>
          </div>
        </div>
      </Card>

      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4 ui-mb-4">
          <div>
            <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
              Quản lý sức chứa &amp; Suất bổ sung đích danh
            </h2>
            <p className="text-xs text-subtle m-0">
              Sức chứa thường (công khai) và suất bổ sung đích danh được hạch
              toán độc lập trên hai sổ cái riêng biệt.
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
              Điều chỉnh sức chứa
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
                    Sức chứa thường (Công khai)
                  </h3>
                  {capacityBreakdown.stalled_pending_count > 0 ? (
                    <Badge tone="destructive">
                      {capacityBreakdown.stalled_pending_count} đơn quá hạn
                    </Badge>
                  ) : null}
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Sức chứa gốc (Base capacity)
                  </span>
                  <strong>{capacityBreakdown.base_capacity}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Trần sức chứa địa điểm
                  </span>
                  <strong>
                    {capacityBreakdown.venue_capacity_limit !== null
                      ? capacityBreakdown.venue_capacity_limit
                      : `Hệ thống (${capacityBreakdown.effective_venue_limit})`}
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Đã xác nhận ghế thường
                  </span>
                  <strong>
                    {capacityBreakdown.general_registered_count} /{" "}
                    {capacityBreakdown.base_capacity} ghế thường
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">Chỗ thường còn trống</span>
                  <strong>{capacityBreakdown.general_seats_remaining}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Đơn chờ duyệt chung hợp lệ
                  </span>
                  <span>
                    <strong>
                      {capacityBreakdown.eligible_general_pending_count}
                    </strong>{" "}
                    (còn {capacityBreakdown.open_general_review_slots} slot xem
                    xét trống)
                  </span>
                </div>
                {capacityBreakdown.over_staged_general_pending_count > 0 ? (
                  <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                    <span className="text-destructive">
                      Đơn chờ duyệt vượt chỗ trống hiện tại
                    </span>
                    <strong className="text-destructive">
                      {capacityBreakdown.over_staged_general_pending_count}
                    </strong>
                  </div>
                ) : null}
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Ứng viên danh sách chờ hợp lệ
                  </span>
                  <span>
                    <strong>{capacityBreakdown.eligible_waitlist_count}</strong>{" "}
                    <Link
                      to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                      className="ui-flex min-h-7 ui-items-center text-xs underline underline-offset-4"
                    >
                      (Xem danh sách chờ)
                    </Link>
                  </span>
                </div>
                {!capacityBreakdown.is_expired && oldestPendingAgeLabel ? (
                  <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                    <span className="text-text-muted">
                      Tuổi đơn chờ lâu nhất (ngưỡng{" "}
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
                    Suất bổ sung đích danh &amp; Tổng hợp
                  </h3>
                  {capacityBreakdown.is_expired ? (
                    <Badge tone="outline">Đã khóa phân bổ mới</Badge>
                  ) : null}
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Đang mở chờ duyệt (Active allocated)
                  </span>
                  <strong>
                    {capacityBreakdown.active_allocated_extra_count}
                  </strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Đã xác nhận / tiêu thụ (Consumed)
                  </span>
                  <strong>{capacityBreakdown.consumed_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Hết hạn chưa sử dụng (Expired)
                  </span>
                  <strong>{capacityBreakdown.expired_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Đã thu hồi / giải phóng (Released)
                  </span>
                  <strong>{capacityBreakdown.released_extra_count}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Tổng sức chứa hiệu lực (Effective capacity)
                  </span>
                  <strong>{capacityBreakdown.effective_capacity}</strong>
                </div>
                <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                  <span className="text-text-muted">
                    Tổng người tham dự đã xác nhận
                  </span>
                  <strong>{capacityBreakdown.total_registered_count}</strong>
                </div>
              </div>
            </div>

            {capacityBreakdown.is_expired &&
            capacityBreakdown.expired_extra_count > 0 ? (
              <Alert tone="info">
                Các phân bổ suất bổ sung chưa duyệt (
                {capacityBreakdown.expired_extra_count}) nằm ở mục{" "}
                <strong>Hết hạn chưa sử dụng</strong> và không cộng vào tổng sức
                chứa hiệu lực.
              </Alert>
            ) : null}

            {capacityBreakdown.recent_audits.length > 0 ? (
              <div>
                <h3 className="card-subtitle">
                  Nhật ký điều chỉnh sức chứa gần đây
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
                          · Sức chứa: <strong>{audit.previous_capacity}</strong>{" "}
                          → <strong>{audit.new_capacity}</strong>
                          {audit.previous_venue_limit !==
                          audit.new_venue_limit ? (
                            <>
                              {" "}
                              · Trần địa điểm:{" "}
                              <strong>
                                {audit.previous_venue_limit ?? "Không giới hạn"}
                              </strong>{" "}
                              →{" "}
                              <strong>
                                {audit.new_venue_limit ?? "Không giới hạn"}
                              </strong>
                            </>
                          ) : null}
                          {audit.auto_promoted_count > 0
                            ? ` · Tự động chuyển ${audit.auto_promoted_count} đơn chờ`
                            : ""}
                        </span>
                        <span className="text-text-subtle">
                          {formatEventDateTime(audit.created_at)}
                        </span>
                      </div>
                      <div className="text-secondary pre-wrap-break">
                        Lý do: {audit.reason}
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
            Danh sách phân bổ suất bổ sung đích danh
          </h3>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <NativeSelect
              aria-label="Lọc trạng thái suất bổ sung"
              value={extraSlotFilter}
              onChange={(e) =>
                onExtraSlotFilterChange(e.target.value as ExtraSlotStatusFilter)
              }
            >
              <option value="all">Tất cả</option>
              <option value="active">Đang hiệu lực</option>
              <option value="consumed">Đã tiêu thụ</option>
              <option value="expired">Đã hết hạn</option>
              <option value="revoked">Đã thu hồi</option>
              <option value="released_rejected">Đã giải phóng (từ chối)</option>
              <option value="released_withdrawn">
                Đã giải phóng (rút đơn)
              </option>
              <option value="released_cancelled">
                Đã giải phóng (hủy đăng ký)
              </option>
              <option value="voided_event_cancelled">
                Vô hiệu (sự kiện hủy)
              </option>
            </NativeSelect>
            {event.status === "published" && !isCapacityWriteLocked ? (
              <Link
                to={`/admin/waitlist?event_id=${encodeURIComponent(event.id)}`}
                className={buttonVariants({ variant: "secondary", size: "sm" })}
              >
                Cấp suất từ danh sách chờ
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
          <LoadingState label="Đang tải danh sách phân bổ suất bổ sung..." />
        ) : !extraSlots || extraSlots.data.length === 0 ? (
          <p className="ui-m-0 text-sm text-text-muted">
            Chưa có phân bổ suất bổ sung đích danh nào trong mục này.
          </p>
        ) : (
          <div className="ui-flex-col ui-gap-4">
            {mobile ? (
              <div className="ui-flex-col ui-gap-4">
                {extraSlots.data.map((alloc) => {
                  const key =
                    alloc.id || alloc.allocation_id || alloc.registration_id;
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
                          Đơn:{" "}
                          {registrationStatusLabel(
                            alloc.participation_status,
                            alloc.participation_status,
                          )}
                        </span>
                      }
                      details={
                        <div className="ui-flex-col ui-gap-2">
                          <div>
                            <strong>Cấp bởi:</strong> {alloc.granted_by.name}
                          </div>
                          <div>
                            <strong>Lý do:</strong> {alloc.grant_reason}
                          </div>
                          {alloc.original_fifo_position ? (
                            <div>
                              Vị trí chờ gốc: #{alloc.original_fifo_position}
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
                              Xem hồ sơ đơn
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
                              Thu hồi suất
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
              <AdminTableRegion label="Bảng phân bổ suất bổ sung đích danh">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Ứng viên</TableHead>
                      <TableHead>Trạng thái suất</TableHead>
                      <TableHead>Trạng thái đơn</TableHead>
                      <TableHead>Thông tin cấp & Kiểm toán</TableHead>
                      <TableHead>Thao tác</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {extraSlots.data.map((alloc) => {
                      const key =
                        alloc.id ||
                        alloc.allocation_id ||
                        alloc.registration_id;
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
                              Xem hồ sơ đơn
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
                              <strong>Cấp bởi:</strong> {alloc.granted_by.name}{" "}
                              ({formatEventDateTime(alloc.created_at)})
                            </div>
                            <div className="pt-1">
                              <strong>Lý do cấp:</strong> {alloc.grant_reason}
                            </div>
                            {alloc.original_fifo_position ? (
                              <div className="pt-1">
                                Vị trí chờ gốc: #{alloc.original_fifo_position}
                              </div>
                            ) : null}
                            {alloc.fifo_override &&
                            alloc.fifo_override_reason ? (
                              <div className="pt-1">
                                <strong>Lý do bỏ qua FIFO:</strong>{" "}
                                {alloc.fifo_override_reason}
                              </div>
                            ) : null}
                            {alloc.revoked_by && alloc.revoked_reason ? (
                              <div className="pt-1 text-status-error-text">
                                <strong>
                                  Thu hồi bởi {alloc.revoked_by.name}:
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
                                Thu hồi suất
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
        title="Điều chỉnh sức chứa thường"
        onClose={() => !adjustSubmitting && onCloseAdjustModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseAdjustModal}
              disabled={adjustSubmitting}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="adjust-capacity-form"
              loading={adjustSubmitting}
            >
              Lưu điều chỉnh sức chứa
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
            Tăng sức chứa thường trên sự kiện đang mở sẽ tự động chuyển tối đa
            số ứng viên danh sách chờ tương ứng sang chờ duyệt (vẫn cần Admin
            phê duyệt cuối cùng). Mọi suất bổ sung đích danh giữ nguyên độc lập.
          </Alert>
          <TextInput
            id="adjust-base-capacity"
            type="number"
            min={1}
            max={100000}
            label="Sức chứa thường mới (Base capacity)"
            required
            value={adjustCapacityInput}
            onChange={(e) => onAdjustCapacityInputChange(e.target.value)}
            error={adjustFieldErrors.capacity || undefined}
            hint={
              capacityBreakdown
                ? `Đã xác nhận ghế thường hiện tại: ${capacityBreakdown.general_registered_count}.`
                : undefined
            }
          />
          <TextInput
            id="adjust-venue-limit"
            type="number"
            min={1}
            max={100000}
            label="Trần sức chứa địa điểm (tùy chọn)"
            placeholder="Để trống nếu không đặt trần riêng"
            value={adjustVenueLimitInput}
            onChange={(e) => onAdjustVenueLimitInputChange(e.target.value)}
            error={adjustFieldErrors.venue_capacity_limit || undefined}
            hint="Giới hạn vật lý cho tổng sức chứa thường và suất bổ sung đích danh."
          />
          <TextareaField
            id="adjust-capacity-reason"
            label="Lý do điều chỉnh sức chứa"
            required
            rows={3}
            placeholder="VD: Mở thêm 20 ghế khu vực cánh trái hội trường A..."
            value={adjustReasonInput}
            onChange={(e) => onAdjustReasonInputChange(e.target.value)}
            error={adjustFieldErrors.reason || undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự để lưu vào nhật ký kiểm toán."
          />
        </form>
      </Modal>

      <Modal
        open={revokeTarget !== null}
        title="Thu hồi suất bổ sung đích danh"
        onClose={() => !revoking && onCloseRevokeModal()}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={onCloseRevokeModal}
              disabled={revoking}
            >
              Hủy
            </Button>
            <Button
              type="submit"
              form="revoke-extra-slot-form"
              variant="destructive"
              loading={revoking}
            >
              Xác nhận thu hồi suất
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
            Thu hồi suất bổ sung của{" "}
            <strong>{revokeTarget?.beneficiary.name}</strong> sẽ đưa đơn về hàng
            chờ xét duyệt chung theo mốc nộp gốc mà không giải phóng thêm chỗ
            công khai.
          </Alert>
          <TextareaField
            id="revoke-extra-slot-reason"
            label="Lý do thu hồi suất bổ sung"
            required
            rows={3}
            placeholder="Nhập lý do thu hồi (1 đến 500 ký tự)..."
            value={revokeReason}
            onChange={(e) => onRevokeReasonChange(e.target.value)}
            error={revokeError ?? undefined}
            hint="Bắt buộc từ 1 đến 500 ký tự."
          />
        </form>
      </Modal>
    </>
  );
}
