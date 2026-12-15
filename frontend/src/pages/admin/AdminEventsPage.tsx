import { useCallback, useEffect, useRef, useState } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router-dom";
import { Copy, Pencil, Plus, Trash2 } from "lucide-react";
import { useEventStream } from "../../hooks/useEventStream";
import {
  AdminFilterBar,
  AdminFilterField,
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
import { PaginatedList } from "../../components/ui/PaginatedList";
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

function EventTitleLink({ event }: { event: AdminEventSummaryView }) {
  return (
    <Link
      to={`/admin/events/${event.id}`}
      title={event.title}
      className="line-clamp-2 wrap-anywhere rounded-xs font-semibold underline underline-offset-4 outline-hidden focus-visible:shadow-focus"
    >
      {event.title}
    </Link>
  );
}

function speakerCount(event: AdminEventSummaryView) {
  const { approved_speaker_count: approved, max_speakers: limit } = event;
  return limit === null ? String(approved) : `${approved} / ${limit}`;
}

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
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
  const silentControllerRef = useRef<AbortController | null>(null);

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
    return () => {
      controller.abort();
      silentControllerRef.current?.abort();
    };
  }, [status, sort, page, qParam, refreshKey]);

  const reloadSilent = useCallback(() => {
    if (!resultRef.current) {
      setRefreshKey((k) => k + 1);
      return;
    }
    silentControllerRef.current?.abort();
    const controller = new AbortController();
    silentControllerRef.current = controller;
    apiFetch<ListResponse<AdminEventSummaryView>>("/api/v1/admin/events", {
      query: {
        status: status === "all" ? undefined : status,
        sort,
        q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
        page,
        page_size: 20,
      },
      signal: controller.signal,
    })
      .then((res) => {
        if (!controller.signal.aborted) {
          setResult(res);
          setErrorMsg(null);
        }
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === "AbortError") return;
      })
      .finally(() => {
        if (silentControllerRef.current === controller) {
          silentControllerRef.current = null;
        }
      });
  }, [page, qParam, sort, status]);

  useEventStream({
    module: "realtime.admin_dashboard",
    topics: ["admin:events"],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  useEventStream({
    module: "realtime.public_events",
    topics: ["public:events"],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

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

  const renderActions = (ev: AdminEventSummaryView, compact = false) => (
    <>
      {!compact ? (
        <Button asChild variant="secondary" size="sm">
          <Link to={`/admin/events/${ev.id}`}>Details</Link>
        </Button>
      ) : null}
      {ev.status === "draft" || ev.status === "published" ? (
        <Button asChild variant="secondary" size="sm" className="w-control-sm px-0">
          <Link
            to={`/admin/events/${ev.id}/edit`}
            aria-label={`Edit ${ev.title}`}
            title="Edit"
          >
            <Pencil className="size-4" aria-hidden="true" />
          </Link>
        </Button>
      ) : null}
      <Button
        variant="secondary"
        size="sm"
        className="w-control-sm px-0"
        aria-label={`Duplicate ${ev.title}`}
        title="Duplicate"
        onClick={(event) => {
          cloneTriggerRef.current = event.currentTarget;
          setCloneTarget(ev);
        }}
      >
        <Copy className="size-4" aria-hidden="true" />
      </Button>
      <Button
        variant="secondary"
        size="sm"
        className="w-control-sm px-0"
        aria-label={`Remove ${ev.title}`}
        title="Remove"
        onClick={() => {
          setRemoveError(null);
          setRemoveTarget(ev);
        }}
      >
        <Trash2 className="size-4" aria-hidden="true" />
      </Button>
    </>
  );

  return (
    <AdminPage>
      <AdminPageHeader
        title="Manage events"
        description="Create, edit, publish, cancel, and remove events, and configure speakers."
        meta={
          result && result.meta.total_pages <= 1 ? (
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
          <div className="ui-flex ui-items-center ui-gap-2 flex-wrap">
            <Button asChild variant="outline" size="lg">
              <Link to="/admin/events/prep-templates">Prep templates</Link>
            </Button>
            <Button asChild size="lg">
              <Link to="/admin/events/new">
                <Plus className="size-4" aria-hidden="true" />
                Create event
              </Link>
            </Button>
          </div>
        }
      />

      <AdminFilterBar gridClassName="grid-cols-2">
        <AdminFilterField
          label="Search"
          htmlFor="admin-events-search"
          className="col-span-2"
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
        <PaginatedList
          meta={result.meta}
          onPageChange={(p) => updateParam("page", String(p))}
        >
          {mobile ? (
            <ul role="list" aria-label="Events" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
              {result.data.map((ev) => (
                <li key={ev.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0">
                  <div className="ui-flex min-w-0 ui-items-start ui-gap-2">
                    <div className="min-w-0 flex-1">
                      <EventTitleLink event={ev} />
                    </div>
                    <Badge tone={eventStatusBadgeTone(ev.status)}>{eventStatusLabel(ev.status)}</Badge>
                  </div>
                  <div className="pt-1 text-xs text-text-muted tabular-nums">
                    {formatDateRange(ev.starts_at, ev.ends_at)} · Attendees: {ev.registered_count ?? 0} / {ev.capacity}
                  </div>
                  <details>
                    <summary className="min-h-7 cursor-pointer text-xs font-medium outline-none focus-visible:shadow-focus">
                      Details and actions
                    </summary>
                    <div className="ui-flex-col ui-gap-2 text-xs text-text-muted">
                      <div>
                        Speakers: {speakerCount(ev)} · {ev.pending_application_count ?? 0} pending review
                      </div>
                      <div className="ui-flex ui-flex-wrap ui-gap-2">{renderActions(ev, true)}</div>
                    </div>
                  </details>
                </li>
              ))}
            </ul>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Event list">
              <Table className="table-auto [&_td]:py-2">
                <TableHeader>
                  <TableRow>
                    <TableHead className="w-full">Event</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Time</TableHead>
                    <TableHead>Attendees</TableHead>
                    <TableHead>Speakers</TableHead>
                    <TableHead>Actions</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {result.data.map((ev) => {
                    const registered = ev.registered_count ?? 0;
                    return (
                      <TableRow key={ev.id}>
                        <TableCell>
                          <EventTitleLink event={ev} />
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
                            {registered} / {ev.capacity}
                          </strong>
                          {registered > ev.capacity ? (
                            <div className="pt-1 text-xs text-text-subtle">
                              Target exceeded · room limit {ev.venue_capacity_limit}
                            </div>
                          ) : null}
                          {(ev.pending_application_count ?? 0) > 0 ? (
                            <div className="pt-1 text-xs text-text-muted">
                              {ev.pending_application_count} pending review
                            </div>
                          ) : null}
                        </TableCell>
                        <TableCell className="whitespace-nowrap tabular-nums">
                          {speakerCount(ev)}
                        </TableCell>
                        <TableCell>
                          <div className="ui-flex ui-items-center ui-gap-1 whitespace-nowrap">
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
        </PaginatedList>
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
