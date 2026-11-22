import { useEffect, useRef, useState } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router-dom";
import { Copy, Plus, Trash2 } from "lucide-react";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { CloneEventModal } from "../../components/admin/CloneEventModal";
import { RemoveEventModal } from "../../components/admin/RemoveEventModal";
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
import { apiFetch, deleteAdminEvent } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
} from "../../lib/format";
import { hasMinSearchTermLength } from "../../lib/search";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type {
  AdminEventSummaryView,
  EventStatus,
  ListResponse,
} from "../../types/api";

export function AdminEventsPage() {
  useDocumentTitle("Manage events");
  const location = useLocation();
  const navigate = useNavigate();
  const routeNotice =
    (location.state as { notice?: string } | null)?.notice ?? null;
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
  const [noticeMsg, setNoticeMsg] = useState<string | null>(routeNotice);
  const [refreshKey, setRefreshKey] = useState(0);
  const [cloneTarget, setCloneTarget] = useState<AdminEventSummaryView | null>(
    null,
  );
  const [removeTarget, setRemoveTarget] = useState<AdminEventSummaryView | null>(
    null,
  );
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const cloneTriggerRef = useRef<HTMLButtonElement | null>(null);

  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    setSearchInput(qParam);
  }

  useEffect(() => {
    if (routeNotice) {
      navigate(location.pathname + location.search, {
        replace: true,
        state: null,
      });
    }
  }, [routeNotice, location.pathname, location.search, navigate]);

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
  }, [status, sort, page, qParam, refreshKey]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== "page") next.set("page", "1");
    setSearchParams(next);
  };

  const handleConfirmRemove = async () => {
    if (!removeTarget || removing) return;
    setRemoving(true);
    setRemoveError(null);
    const removedTitle = removeTarget.title;
    try {
      await deleteAdminEvent(removeTarget.id);
      setRemoveTarget(null);
      setNoticeMsg(`Removed "${removedTitle}".`);
      if (result && result.data.length <= 1 && page > 1) {
        updateParam("page", String(page - 1));
      } else {
        setRefreshKey((k) => k + 1);
      }
    } catch (err) {
      setRemoveError(getFriendlyErrorMessage(err));
    } finally {
      setRemoving(false);
    }
  };

  const mobile = useAdminMobileLayout();

  const renderActions = (ev: AdminEventSummaryView, mobile = false) => (
    <>
      <Button asChild variant="secondary" size={mobile ? "lg" : "sm"}>
        <Link to={`/admin/events/${ev.id}`}>
          {mobile ? "Open event page" : "Details"}
        </Link>
      </Button>
      {ev.status === "draft" || ev.status === "published" ? (
        <Button asChild variant="outline" size={mobile ? "lg" : "sm"}>
          <Link to={`/admin/events/${ev.id}/edit`}>Edit</Link>
        </Button>
      ) : null}
      <Button
        variant="outline"
        size={mobile ? "lg" : "sm"}
        aria-label={`Duplicate ${ev.title}`}
        onClick={(event) => {
          cloneTriggerRef.current = event.currentTarget;
          setCloneTarget(ev);
        }}
      >
        <Copy size={13} aria-hidden="true" />
        Duplicate
      </Button>
      <Button
        variant="destructive-outline"
        size={mobile ? "lg" : "sm"}
        aria-label={`Remove ${ev.title}`}
        onClick={() => {
          setRemoveError(null);
          setRemoveTarget(ev);
        }}
      >
        <Trash2 size={13} aria-hidden="true" />
        Remove
      </Button>
    </>
  );

  return (
    <AdminPage>
      <AdminPageHeader
        title="Manage events"
        description="Create, edit, publish, cancel, and remove events, and configure speakers."
        meta={
          result ? (
            <>
              Total:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              events
            </>
          ) : undefined
        }
        actions={
          <Button asChild size="lg">
            <Link to="/admin/events/new">
              <Plus size={15} aria-hidden="true" />
              Create event
            </Link>
          </Button>
        }
      />

      <AdminFilterBar>
        <AdminFilterField
          label="Search"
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
            placeholder="Title, location, speaker, or topic"
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Status" htmlFor="admin-events-status">
          <NativeSelect
            id="admin-events-status"
            value={status}
            onChange={(e) => updateParam("status", e.target.value)}
          >
            <option value="all">All statuses</option>
            <option value="draft">Draft</option>
            <option value="published">Published</option>
            <option value="completed">Completed</option>
            <option value="cancelled">Canceled</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Sort by" htmlFor="admin-events-sort">
          <NativeSelect
            id="admin-events-sort"
            value={sort}
            onChange={(e) => updateParam("sort", e.target.value)}
          >
            <option value="-starts_at">Start date, newest first</option>
            <option value="starts_at">Start date, oldest first</option>
            <option value="-published_at">Recently published</option>
          </NativeSelect>
        </AdminFilterField>
      </AdminFilterBar>

      {noticeMsg ? <Alert tone="success">{noticeMsg}</Alert> : null}

      {errorMsg ? (
        <Alert tone="destructive" title="Could not load. Try again.">
          {errorMsg}
        </Alert>
      ) : null}

      {loading && !result ? (
        <LoadingState label="Loading events..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="No events yet."
          description="Create the first draft or adjust the current filters."
          action={
            <Button asChild>
              <Link to="/admin/events/new">Create event</Link>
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
                        Attendees:{" "}
                        <strong>
                          {generalReg} / {ev.capacity}
                        </strong>
                      </span>
                    }
                    details={
                      <dl className="ui-m-0 ui-flex-col ui-gap-2">
                        <div>
                          <dt className="font-medium text-text-default">
                            Speakers
                          </dt>
                          <dd className="ui-m-0">
                            {ev.speaker_application_window.enabled
                              ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ""}`
                              : "Off"}
                          </dd>
                        </div>
                        <div>
                          <dt className="font-medium text-text-default">
                            Queue
                          </dt>
                          <dd className="ui-m-0">
                            {ev.pending_application_count ?? 0} pending review ·{" "}
                            {ev.waitlisted_count ?? 0} waitlisted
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
            <AdminTableRegion label="Event list">
              <Table className="min-w-full">
                <TableHeader>
                  <TableRow>
                    <TableHead>Event</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Time</TableHead>
                    <TableHead>Attendees</TableHead>
                    <TableHead>Speakers</TableHead>
                    <TableHead>Actions</TableHead>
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
                              +{extraReg} extra
                            </div>
                          ) : null}
                          {activeAllocExtra > 0 ? (
                            <div className="pt-1">
                              <Badge tone="outline">
                                {activeAllocExtra} extra slots pending review
                              </Badge>
                            </div>
                          ) : null}
                          {ev.venue_capacity_limit ? (
                            <div className="pt-1 text-xs text-text-subtle">
                              Venue limit: {ev.venue_capacity_limit}
                            </div>
                          ) : null}
                          {(ev.pending_application_count ?? 0) > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              {ev.pending_application_count} pending review
                            </div>
                          ) : null}
                          {(ev.waitlisted_count ?? 0) > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              {ev.waitlisted_count} waitlisted
                            </div>
                          ) : null}
                          {stalledCount > 0 ? (
                            <div className="pt-1">
                              <Badge tone="destructive">
                                {stalledCount} expired applications
                              </Badge>
                            </div>
                          ) : null}
                        </TableCell>
                        <TableCell className="tabular-nums">
                          {ev.speaker_application_window.enabled
                            ? `${ev.approved_speaker_count}${ev.max_speakers ? ` / ${ev.max_speakers}` : ""}`
                            : "Off"}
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

      <RemoveEventModal
        open={Boolean(removeTarget)}
        event={removeTarget}
        busy={removing}
        error={removeError}
        onClose={() => {
          if (!removing) {
            setRemoveTarget(null);
            setRemoveError(null);
          }
        }}
        onConfirm={() => void handleConfirmRemove()}
      />
    </AdminPage>
  );
}
