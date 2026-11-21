import { useEffect, useState } from "react";
import { useRef } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { Link, useSearchParams } from "react-router-dom";
import { Copy, Plus } from "lucide-react";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { CloneEventModal } from "../../components/admin/CloneEventModal";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge } from "../../components/ui/Card";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import { Input } from "../../components/ui/Input";
import { NativeSelect } from "../../components/ui/NativeSelect";
import { Pagination } from "../../components/ui/Pagination";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/shadcn/table";
import { apiFetch } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
} from "../../lib/format";
import { hasMinSearchTermLength } from "../../lib/search";
import type {
  AdminEventSummaryView,
  EventStatus,
  ListResponse,
} from "../../types/api";

export function AdminEventsPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const status =
    (searchParams.get("status") as EventStatus | "all" | null) || "all";
  const sort = searchParams.get("sort") || "-starts_at";
  const page = Math.max(1, Number(searchParams.get("page") || "1") || 1);
  const qParam = searchParams.get("q") || "";

  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  const [result, setResult] =
    useState<ListResponse<AdminEventSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [cloneTarget, setCloneTarget] = useState<AdminEventSummaryView | null>(
    null,
  );
  const cloneTriggerRef = useRef<HTMLButtonElement | null>(null);

  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    setSearchInput(qParam);
  }

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) next.set("q", trimmed);
        else if (trimmed.length === 0) next.delete("q");
        else return;
        next.set("page", "1");
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, qParam, searchParams, setSearchParams]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return apiFetch<ListResponse<AdminEventSummaryView>>(
          "/api/v1/admin/events",
          {
            query: {
              status: status === "all" ? undefined : status,
              sort,
              q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
              page,
              page_size: 20,
            },
            signal: controller.signal,
          },
        );
      })
      .then((res) => {
        if (res && !controller.signal.aborted) setResult(res);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (!controller.signal.aborted)
          setErrorMsg(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [status, sort, page, qParam]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== "page") next.set("page", "1");
    setSearchParams(next);
  };

  const mobile = useAdminMobileLayout();

  const renderActions = (ev: AdminEventSummaryView, mobile = false) => (
    <>
      <Button asChild variant="secondary" size={mobile ? "lg" : "sm"}>
        <Link to={`/admin/events/${ev.id}`}>
          {mobile ? "Mở trang sự kiện" : "Chi tiết"}
        </Link>
      </Button>
      {ev.status === "draft" || ev.status === "published" ? (
        <Button asChild variant="outline" size={mobile ? "lg" : "sm"}>
          <Link to={`/admin/events/${ev.id}/edit`}>Sửa</Link>
        </Button>
      ) : null}
      <Button
        variant="outline"
        size={mobile ? "lg" : "sm"}
        aria-label={`Nhân bản ${ev.title}`}
        onClick={(event) => {
          cloneTriggerRef.current = event.currentTarget;
          setCloneTarget(ev);
        }}
      >
        <Copy size={13} aria-hidden="true" />
        Nhân bản
      </Button>
    </>
  );

  return (
    <AdminPage>
      <AdminPageHeader
        title="Quản lý sự kiện"
        description="Tạo, chỉnh sửa, công bố, hủy sự kiện và cấu hình diễn giả."
        meta={
          result ? (
            <>
              Tổng cộng:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              sự kiện
            </>
          ) : undefined
        }
        actions={
          <Button asChild size="lg">
            <Link to="/admin/events/new">
              <Plus size={15} aria-hidden="true" />
              Tạo sự kiện mới
            </Link>
          </Button>
        }
      />

      <AdminFilterBar>
        <AdminFilterField
          label="Tìm kiếm"
          htmlFor="admin-events-search"
          className="md:col-span-2"
        >
          <Input
            id="admin-events-search"
            type="search"
            maxLength={100}
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="Tiêu đề, địa điểm, diễn giả hoặc chủ đề"
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Trạng thái" htmlFor="admin-events-status">
          <NativeSelect
            id="admin-events-status"
            value={status}
            onChange={(e) => updateParam("status", e.target.value)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="draft">Bản nháp</option>
            <option value="published">Đang mở</option>
            <option value="completed">Đã kết thúc</option>
            <option value="cancelled">Đã hủy</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Sắp xếp" htmlFor="admin-events-sort">
          <NativeSelect
            id="admin-events-sort"
            value={sort}
            onChange={(e) => updateParam("sort", e.target.value)}
          >
            <option value="-starts_at">Mới nhất theo ngày bắt đầu</option>
            <option value="starts_at">Cũ nhất theo ngày bắt đầu</option>
            <option value="-published_at">Mới công bố</option>
          </NativeSelect>
        </AdminFilterField>
      </AdminFilterBar>

      {errorMsg ? (
        <Alert tone="destructive" title="Không tải được. Thử lại.">
          {errorMsg}
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách sự kiện..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Chưa có sự kiện."
          description="Tạo bản nháp đầu tiên hoặc điều chỉnh bộ lọc hiện tại."
          action={
            <Button asChild>
              <Link to="/admin/events/new">Tạo sự kiện mới</Link>
            </Button>
          }
        />
      ) : (
        <>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {result.data.map((ev) => {
                const generalReg =
                  ev.general_registered_count ?? ev.registered_count;
                return (
                  <AdminMobileCard
                    key={ev.id}
                    title={
                      <Link
                        className="underline underline-offset-4"
                        to={`/admin/events/${ev.id}`}
                      >
                        {ev.title}
                      </Link>
                    }
                    subtitle={formatDateRange(ev.starts_at, ev.ends_at)}
                    status={
                      <Badge tone={eventStatusBadgeTone(ev.status)}>
                        {eventStatusLabel(ev.status)}
                      </Badge>
                    }
                    summary={
                      <span className="tabular-nums">
                        Tham dự:{" "}
                        <strong>
                          {generalReg} / {ev.capacity}
                        </strong>
                      </span>
                    }
                    details={
                      <dl className="ui-m-0 ui-flex-col ui-gap-2">
                        <div>
                          <dt className="font-medium text-text-default">
                            Diễn giả
                          </dt>
                          <dd className="ui-m-0">
                            {ev.speaker_application_window.enabled
                              ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ""}`
                              : "Tắt"}
                          </dd>
                        </div>
                        <div>
                          <dt className="font-medium text-text-default">
                            Hàng chờ
                          </dt>
                          <dd className="ui-m-0">
                            {ev.pending_application_count ?? 0} chờ duyệt ·{" "}
                            {ev.waitlisted_count ?? 0} danh sách chờ
                          </dd>
                        </div>
                      </dl>
                    }
                    actions={renderActions(ev, true)}
                  />
                );
              })}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Danh sách sự kiện">
              <Table className="min-w-full">
                <TableHeader>
                  <TableRow>
                    <TableHead>Sự kiện</TableHead>
                    <TableHead>Trạng thái</TableHead>
                    <TableHead>Thời gian</TableHead>
                    <TableHead>Tham dự</TableHead>
                    <TableHead>Diễn giả</TableHead>
                    <TableHead>Thao tác</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {result.data.map((ev) => {
                    const generalReg =
                      ev.general_registered_count ?? ev.registered_count;
                    const extraReg = ev.extra_registered_count ?? 0;
                    const activeAllocExtra =
                      ev.active_allocated_extra_count ?? 0;
                    const stalledCount =
                      ev.status === "completed" || ev.status === "cancelled"
                        ? 0
                        : (ev.stalled_pending_count ?? 0);
                    return (
                      <TableRow key={ev.id}>
                        <TableCell className="max-w-xs whitespace-normal">
                          <Link
                            to={`/admin/events/${ev.id}`}
                            className="ui-flex min-h-7 ui-items-center font-semibold underline underline-offset-4"
                          >
                            {ev.title}
                          </Link>
                        </TableCell>
                        <TableCell>
                          <Badge tone={eventStatusBadgeTone(ev.status)}>
                            {eventStatusLabel(ev.status)}
                          </Badge>
                        </TableCell>
                        <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                          {formatDateRange(ev.starts_at, ev.ends_at)}
                        </TableCell>
                        <TableCell className="whitespace-normal tabular-nums">
                          <strong>
                            {generalReg} / {ev.capacity}
                          </strong>
                          {extraReg > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              +{extraReg} bổ sung
                            </div>
                          ) : null}
                          {activeAllocExtra > 0 ? (
                            <div className="pt-1">
                              <Badge tone="outline">
                                {activeAllocExtra} suất bổ sung chờ duyệt
                              </Badge>
                            </div>
                          ) : null}
                          {ev.venue_capacity_limit ? (
                            <div className="pt-1 text-xs text-text-subtle">
                              Trần địa điểm: {ev.venue_capacity_limit}
                            </div>
                          ) : null}
                          {(ev.pending_application_count ?? 0) > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              {ev.pending_application_count} chờ duyệt
                            </div>
                          ) : null}
                          {(ev.waitlisted_count ?? 0) > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              {ev.waitlisted_count} danh sách chờ
                            </div>
                          ) : null}
                          {stalledCount > 0 ? (
                            <div className="pt-1">
                              <Badge tone="destructive">
                                {stalledCount} đơn quá hạn
                              </Badge>
                            </div>
                          ) : null}
                        </TableCell>
                        <TableCell className="tabular-nums">
                          {ev.speaker_application_window.enabled
                            ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ""}`
                            : "Tắt"}
                        </TableCell>
                        <TableCell>
                          <div className="ui-flex ui-flex-wrap ui-gap-2">
                            {renderActions(ev)}
                          </div>
                        </TableCell>
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
          <Pagination
            meta={result.meta}
            onPageChange={(p) => updateParam("page", String(p))}
          />
        </>
      )}

      <CloneEventModal
        open={Boolean(cloneTarget)}
        source={cloneTarget}
        onClose={() => setCloneTarget(null)}
        returnFocusRef={cloneTriggerRef}
      />
    </AdminPage>
  );
}
