import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { FilterX } from "lucide-react";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge } from "../../components/ui/Card";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import { Input } from "../../components/ui/Input";
import { LiveStatusBadge } from "../../components/ui/LiveStatusBadge";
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
import { getAdminAuditLogs } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { useEventStream } from "../../hooks/useEventStream";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  eventStatusLabel,
  formatEventDateTime,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type {
  AdminAuditAction,
  AdminAuditLogView,
  AdminAuditTargetType,
  ListResponse,
} from "../../types/api";

const auditFilterControlClass = "h-control-lg min-w-0 w-full px-3 py-0 md:h-control-md";

const ADMIN_AUDIT_ACTIONS: ReadonlyArray<{
  value: AdminAuditAction;
  label: string;
}> = [
  { value: "user.role_changed", label: "User role changed" },
  { value: "user.suspended", label: "Account suspended" },
  { value: "user.reactivated", label: "Account reactivated" },
  { value: "user.verified_by_admin", label: "Account verified manually" },
  { value: "event.published", label: "Event published" },
  { value: "event.cancelled", label: "Event canceled" },
  { value: "event.draft_deleted", label: "Event draft deleted" },
  { value: "event.deleted", label: "Event removed" },
  { value: "event.staff_assigned", label: "Event staff assigned" },
  { value: "event.staff_revoked", label: "Event staff access revoked" },
  { value: "waitlist.promoted", label: "Waitlisted attendee promoted" },
  { value: "event.finalized", label: "Event finalized" },
  { value: "attendee.manually_added", label: "Attendee added manually" },
  { value: "attendee.rejected", label: "Registration rejected" },
  { value: "attendee.revoked", label: "Attendee registration revoked" },
  { value: "speaker.rejected", label: "Speaker proposal rejected" },
  { value: "speaker.revoked", label: "Speaker proposal revoked" },
  {
    value: "participation_restriction.lifted",
    label: "Self-service restriction lifted",
  },
  { value: "event_series.created", label: "Event series created" },
  { value: "event_series.updated", label: "Event series updated" },
  { value: "topic_request.moderated", label: "Topic request moderated" },
  { value: "topic_request.merged", label: "Topic request merged" },
  { value: "qa.moderated", label: "Q&A moderated" },
  { value: "venue_map.updated", label: "Venue map updated" },
  { value: "check_in.recorded", label: "Check-in recorded" },
  { value: "lucky_draw.prize_created", label: "Lucky draw prize created" },
  { value: "lucky_draw.prize_updated", label: "Lucky draw prize updated" },
  { value: "lucky_draw.prize_archived", label: "Lucky draw prize archived" },
  { value: "lucky_draw.executed", label: "Lucky draw executed" },
  { value: "lucky_draw.winner_claimed", label: "Lucky draw winner claimed" },
  { value: "lucky_draw.winner_forfeited", label: "Lucky draw winner forfeited" },
  {
    value: "policy.email_ownership_updated",
    label: "Email ownership policy updated",
  },
  {
    value: "policy.realtime_feature_flags_updated",
    label: "Realtime feature flags updated",
  },
  { value: "chatops.endpoint_created", label: "ChatOps webhook created" },
  { value: "chatops.endpoint_updated", label: "ChatOps webhook updated" },
  { value: "chatops.endpoint_deleted", label: "ChatOps webhook deleted" },
  { value: "chatops.test_sent", label: "ChatOps test ping sent" },
];

const AUDIT_ACTION_LABELS: Record<string, string> = Object.fromEntries(
  ADMIN_AUDIT_ACTIONS.map((item) => [item.value, item.label]),
);

const AUDIT_TARGET_TYPE_LABELS: Record<string, string> = {
  user: "User",
  event: "Event",
  registration: "Registration",
  speaker_submission: "Speaker proposal",
  policy: "System policy",
  event_series: "Event series",
  topic_request: "Topic request",
  lucky_draw: "Lucky draw",
  chatops_endpoint: "ChatOps webhook",
};

const UUID_REGEX =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function actionLabel(action: string): string {
  return AUDIT_ACTION_LABELS[action] ?? action;
}

function actionBadgeTone(
  action: string,
): "ink" | "neutral" | "outline" | "destructive" {
  switch (action) {
    case "user.suspended":
    case "event.cancelled":
    case "event.draft_deleted":
    case "event.deleted":
    case "attendee.rejected":
    case "attendee.revoked":
    case "speaker.rejected":
    case "speaker.revoked":
    case "event.staff_revoked":
    case "chatops.endpoint_deleted":
      return "destructive";
    case "event.published":
    case "user.verified_by_admin":
    case "user.reactivated":
    case "participation_restriction.lifted":
    case "attendee.manually_added":
    case "event.staff_assigned":
    case "chatops.endpoint_created":
    case "chatops.test_sent":
    case "policy.realtime_feature_flags_updated":
      return "ink";
    default:
      return "neutral";
  }
}

function targetTypeLabel(targetType: string): string {
  return AUDIT_TARGET_TYPE_LABELS[targetType] ?? targetType;
}

function targetHref(type: AdminAuditTargetType, id: string): string | null {
  switch (type) {
    case "user":
      return `/admin/users/${encodeURIComponent(id)}`;
    case "event":
      return `/admin/events/${encodeURIComponent(id)}`;
    case "registration":
      return `/admin/registrations/${encodeURIComponent(id)}`;
    case "speaker_submission":
      return `/admin/submissions/${encodeURIComponent(id)}`;
    case "policy":
      return "/admin/settings";
    case "chatops_endpoint":
      return "/admin/chatops";
    default:
      return null;
  }
}

function profileHref(id: unknown): string | null {
  return typeof id === "string" && UUID_REGEX.test(id) ? targetHref("user", id) : null;
}

type MetadataEntry = { label: string; value: string; href?: string | null };

function formatMetadataEntries(metadata: Record<string, unknown>): MetadataEntry[] {
  const entries: MetadataEntry[] = [];
  for (const [key, val] of Object.entries(metadata)) {
    if (val === undefined || val === null) continue;
    if (key === "event_id" && "event_pid" in metadata) continue;
    if (key === "user_id" && "applicant_user_id" in metadata) continue;
    if (key === "from_role") {
      entries.push({ label: "Previous role", value: String(val) });
    } else if (key === "to_role") {
      entries.push({ label: "New role", value: String(val) });
    } else if (key === "reason") {
      entries.push({ label: "Reason", value: String(val) });
    } else if (key === "title") {
      entries.push({ label: "Title", value: String(val) });
    } else if (key === "previous_status") {
      entries.push({
        label: "Previous status",
        value:
          "new_status" in metadata ? String(val) : eventStatusLabel(String(val)),
      });
    } else if (key === "new_status") {
      entries.push({ label: "New status", value: String(val) });
    } else if (key === "decision") {
      entries.push({ label: "Decision", value: String(val) });
    } else if (key === "ticket_invalidated") {
      entries.push({
        label: "Ticket invalidated",
        value: val ? "Yes" : "No",
      });
    } else if (key === "verification_audit_id") {
      entries.push({ label: "Verification audit ID", value: String(val) });
    } else if (key === "event_pid" || key === "event_id") {
      entries.push({ label: "Event ID", value: String(val) });
    } else if (key === "registration_id") {
      entries.push({ label: "Registration ID", value: String(val) });
    } else if (key === "proposal_id") {
      entries.push({ label: "Proposal ID", value: String(val) });
    } else if (key === "restriction_id") {
      entries.push({ label: "Restriction ID", value: String(val) });
    } else if (key === "applicant_user_id" || key === "user_id") {
      entries.push({ label: "Applicant ID", value: String(val), href: profileHref(val) });
    } else if (key === "target_user_id") {
      entries.push({ label: "User ID", value: String(val), href: profileHref(val) });
    } else if (key === "staff_user_id" || key === "actor_user_id") {
      entries.push({
        label: key === "staff_user_id" ? "Staff user ID" : "Actor ID",
        value: String(val),
        href: profileHref(val),
      });
    } else if (key === "request_id") {
      entries.push({ label: "Request ID", value: String(val) });
    } else if (key === "changes" && Array.isArray(val)) {
      for (const item of val) {
        if (!item || typeof item !== "object") continue;
        const entry = item as {
          key?: unknown;
          old_value?: unknown;
          new_value?: unknown;
        };
        entries.push({
          label: String(entry.key ?? "flag"),
          value: `${entry.old_value ? "On" : "Off"} → ${entry.new_value ? "On" : "Off"}`,
        });
      }
    } else if (key === "changes" && typeof val === "object") {
      const changeMap = val as Record<string, { from?: boolean; to?: boolean }>;
      for (const [settingKey, diff] of Object.entries(changeMap)) {
        const settingName =
          settingKey === "require_email_ownership_for_password_reset"
            ? "Email ownership for password reset"
            : settingKey === "require_email_ownership_for_event_emails"
              ? "Email ownership for event notifications"
              : settingKey;
        entries.push({
          label: settingName,
          value: `${diff?.from ? "On" : "Off"} → ${diff?.to ? "On" : "Off"}`,
        });
      }
    } else {
      entries.push({
        label: key,
        value: typeof val === "object" ? JSON.stringify(val) : String(val),
      });
    }
  }
  return entries;
}

function AuditActor({ row }: { row: AdminAuditLogView }) {
  return (
    <Link
      to={`/admin/users/${encodeURIComponent(row.actor.id)}`}
      className="wrap-anywhere font-medium underline underline-offset-4"
    >
      {row.actor.name}
    </Link>
  );
}

function AuditTarget({ row }: { row: AdminAuditLogView }) {
  const { target, metadata } = row;
  const recordHref = target.exists ? targetHref(target.type, target.id) : null;
  const applicantHref = target.type === "registration" || target.type === "speaker_submission"
    ? profileHref(metadata.applicant_user_id) ?? profileHref(metadata.user_id)
    : null;
  const nameHref = target.exists ? applicantHref ?? recordHref : null;
  return (
    <span className="wrap-anywhere">
      {nameHref ? (
        <Link to={nameHref} className="font-medium underline underline-offset-4">
          {target.display_name}
        </Link>
      ) : (
        <span className="font-medium">{target.display_name}</span>
      )}
      {applicantHref && recordHref ? (
        <Link to={recordHref} className="ml-2 inline-block text-xs underline underline-offset-4">
          {target.type === "registration" ? "Open registration" : "Open proposal"}
        </Link>
      ) : null}
      {!target.exists ? (
        <Badge tone="outline" className="ml-2">
          {row.action === "event.draft_deleted" ? "Draft deleted" : "Removed"}
        </Badge>
      ) : null}
    </span>
  );
}

function AuditDetails({ row }: { row: AdminAuditLogView }) {
  const entries = formatMetadataEntries(row.metadata);
  if (entries.length === 0) return null;
  return (
    <details>
      <summary className="min-h-7 cursor-pointer text-xs font-medium text-text-muted outline-none focus-visible:shadow-focus">
        Details
      </summary>
      <dl className="ui-m-0 space-y-2 pt-1 text-sm">
        {entries.map((entry, index) => (
          <div key={index}>
            <dt className="font-medium">{entry.label}</dt>
            <dd className="ui-m-0 pre-wrap-break">
              {entry.href ? (
                <Link to={entry.href} className="underline underline-offset-4">
                  {entry.value}
                </Link>
              ) : entry.value}
            </dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

export function AdminAuditLogsPage() {
  useDocumentTitle("Admin audit logs");
  const [searchParams, setSearchParams] = useSearchParams();
  const actionParam = searchParams.get("action") || "";
  const targetTypeParam = searchParams.get("target_type") || "";
  const actorIdParam = searchParams.get("actor_id") || "";
  const targetIdParam = searchParams.get("target_id") || "";
  const fromParam = searchParams.get("from") || "";
  const toParam = searchParams.get("to") || "";
  const page = Math.max(1, Number(searchParams.get("page") || "1") || 1);

  const mobile = useAdminMobileLayout();
  const [actorInput, setActorInput] = useState(actorIdParam);
  const [targetInput, setTargetInput] = useState(targetIdParam);
  const [fromInput, setFromInput] = useState(() =>
    fromParam ? toDatetimeLocalValue(fromParam, DEFAULT_DISPLAY_TIME_ZONE) : "",
  );
  const [toInput, setToInput] = useState(() =>
    toParam ? toDatetimeLocalValue(toParam, DEFAULT_DISPLAY_TIME_ZONE) : "",
  );

  const [result, setResult] = useState<ListResponse<AdminAuditLogView> | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [retryKey, setRetryKey] = useState(0);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
  const silentControllerRef = useRef<AbortController | null>(null);

  const fetchAuditPage = useCallback(
    (signal: AbortSignal) =>
      getAdminAuditLogs(
        {
          action: actionParam || undefined,
          target_type: targetTypeParam || undefined,
          actor_id: actorIdParam || undefined,
          target_id: targetIdParam || undefined,
          from: fromParam || undefined,
          to: toParam || undefined,
          page,
          page_size: 25,
        },
        signal,
      ),
    [
      actionParam,
      targetTypeParam,
      actorIdParam,
      targetIdParam,
      fromParam,
      toParam,
      page,
    ],
  );

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const nextActor = actorInput.trim();
      const nextTarget = targetInput.trim();
      const shouldUpdateActor =
        nextActor !== actorIdParam &&
        (nextActor === "" || UUID_REGEX.test(nextActor));
      const shouldUpdateTarget =
        nextTarget !== targetIdParam &&
        (nextTarget === "" || UUID_REGEX.test(nextTarget));
      if (!shouldUpdateActor && !shouldUpdateTarget) return;

      const next = new URLSearchParams(searchParams);
      if (shouldUpdateActor) {
        if (nextActor) next.set("actor_id", nextActor);
        else next.delete("actor_id");
      }
      if (shouldUpdateTarget) {
        if (nextTarget) next.set("target_id", nextTarget);
        else next.delete("target_id");
      }
      next.set("page", "1");
      setSearchParams(next, { replace: true });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [
    actorInput,
    targetInput,
    actorIdParam,
    targetIdParam,
    searchParams,
    setSearchParams,
  ]);

  useEffect(() => {
    const controller = new AbortController();

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return fetchAuditPage(controller.signal);
      })
      .then((res) => {
        if (res && !controller.signal.aborted) {
          setResult(res);
        }
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (!controller.signal.aborted) {
          setErrorMsg(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });

    return () => {
      controller.abort();
      silentControllerRef.current?.abort();
    };
  }, [fetchAuditPage, retryKey]);

  const reloadSilent = useCallback(() => {
    if (!resultRef.current) {
      setRetryKey((value) => value + 1);
      return;
    }
    silentControllerRef.current?.abort();
    const controller = new AbortController();
    silentControllerRef.current = controller;
    void fetchAuditPage(controller.signal)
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
  }, [fetchAuditPage]);

  useEventStream({
    module: "realtime.audit_logs",
    topics: ["admin:audit_logs"],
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

  const handleDateChange = (key: "from" | "to", localValue: string) => {
    if (key === "from") setFromInput(localValue);
    else setToInput(localValue);

    if (!localValue) {
      updateParam(key, "");
      return;
    }
    const iso = toIsoUtcOrNull(localValue, DEFAULT_DISPLAY_TIME_ZONE);
    if (iso) {
      updateParam(key, iso);
    }
  };

  const handleApplyFormSubmit = (e: FormEvent) => {
    e.preventDefault();
    const next = new URLSearchParams(searchParams);
    const cleanActor = actorInput.trim();
    const cleanTarget = targetInput.trim();

    if (cleanActor) next.set("actor_id", cleanActor);
    else next.delete("actor_id");

    if (cleanTarget) next.set("target_id", cleanTarget);
    else next.delete("target_id");

    if (fromInput) {
      const fromIso = toIsoUtcOrNull(fromInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (fromIso) next.set("from", fromIso);
    } else {
      next.delete("from");
    }

    if (toInput) {
      const toIso = toIsoUtcOrNull(toInput, DEFAULT_DISPLAY_TIME_ZONE);
      if (toIso) next.set("to", toIso);
    } else {
      next.delete("to");
    }

    next.set("page", "1");
    setSearchParams(next);
  };

  const handleClearFilters = () => {
    setActorInput("");
    setTargetInput("");
    setFromInput("");
    setToInput("");
    setSearchParams({});
  };

  const hasFilters = Boolean(
    actionParam ||
      targetTypeParam ||
      actorIdParam ||
      targetIdParam ||
      fromParam ||
      toParam,
  );

  const filters = (
    <form onSubmit={handleApplyFormSubmit}>
      <AdminFilterBar gridClassName="md:grid-cols-4 xl:grid-cols-[repeat(4,minmax(0,1fr))_repeat(2,minmax(0,1.35fr))_max-content] [&>*]:self-end">
        <AdminFilterField label="Action" htmlFor="audit-filter-action">
          <NativeSelect
            id="audit-filter-action"
            className={auditFilterControlClass}
            aria-label="Filter by action"
            value={actionParam}
            onChange={(e) => updateParam("action", e.target.value)}
          >
            <option value="">All actions</option>
            {ADMIN_AUDIT_ACTIONS.map((item) => (
              <option key={item.value} value={item.value}>
                {item.label}
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField
          label="Target type"
          htmlFor="audit-filter-target-type"
        >
          <NativeSelect
            id="audit-filter-target-type"
            className={auditFilterControlClass}
            aria-label="Filter by target type"
            value={targetTypeParam}
            onChange={(e) => updateParam("target_type", e.target.value)}
          >
            <option value="">All targets</option>
            <option value="user">User</option>
            <option value="event">Event</option>
            <option value="registration">Registration</option>
            <option value="speaker_submission">Speaker proposal</option>
            <option value="policy">System policy</option>
            <option value="lucky_draw">Lucky draw</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Admin" htmlFor="audit-filter-actor-id">
          <Input
            id="audit-filter-actor-id"
            className={`${auditFilterControlClass} font-mono`}
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="UUID"
            value={actorInput}
            onChange={(e) => setActorInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Target" htmlFor="audit-filter-target-id">
          <Input
            id="audit-filter-target-id"
            className={`${auditFilterControlClass} font-mono`}
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="UUID"
            value={targetInput}
            onChange={(e) => setTargetInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="From" htmlFor="audit-filter-from">
          <Input
            id="audit-filter-from"
            className={auditFilterControlClass}
            type="datetime-local"
            step="any"
            value={fromInput}
            onChange={(e) => handleDateChange("from", e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="To" htmlFor="audit-filter-to">
          <Input
            id="audit-filter-to"
            className={auditFilterControlClass}
            type="datetime-local"
            step="any"
            value={toInput}
            onChange={(e) => handleDateChange("to", e.target.value)}
          />
        </AdminFilterField>
        <Button
          type="submit"
          variant="outline"
          size="lg"
          className="justify-self-start whitespace-nowrap px-4 md:h-control-md"
        >
          Apply filters
        </Button>
        {hasFilters || actorInput || targetInput || fromInput || toInput ? (
          <Button
            type="button"
            variant="secondary"
            size="lg"
            className="justify-self-start whitespace-nowrap px-4 md:h-control-md xl:col-start-7"
            onClick={handleClearFilters}
          >
            <FilterX className="size-3.5" aria-hidden="true" />
            Clear filters
          </Button>
        ) : null}
      </AdminFilterBar>
    </form>
  );

  return (
    <AdminPage>
      <AdminPageHeader
        title="Audit log"
        description="History of admin actions on users, events, and system policy."
        meta={
          <span className="ui-flex ui-flex-wrap ui-items-center gap-2">
            {result && result.meta.total_pages <= 1 ? (
              <span>{result.meta.total_items} records</span>
            ) : null}
            <LiveStatusBadge module="realtime.audit_logs" />
          </span>
        }
      />

      {mobile ? (
        <details>
          <summary className="min-h-control-sm cursor-pointer font-medium outline-none focus-visible:shadow-focus">
            {hasFilters ? "Filters active" : "Filters"}
          </summary>
          <div className="pt-2">{filters}</div>
        </details>
      ) : filters}
      {errorMsg ? (
        <Alert
          tone="destructive"
          title="Could not load. Try again."
          action={
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setRetryKey((value) => value + 1)}
            >
              Try again
            </Button>
          }
        >
          {errorMsg}
        </Alert>
      ) : null}

      {errorMsg && !result ? null : loading && !result ? (
        <LoadingState label="Loading audit log..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="No matching audit log entries"
          description={
            hasFilters
              ? "Try adjusting the action, target, or time range filters."
              : "Key admin changes are recorded here automatically."
          }
          action={
            hasFilters ? (
              <Button variant="outline" onClick={handleClearFilters}>
                Clear filters
              </Button>
            ) : undefined
          }
        />
      ) : (
        <PaginatedList
          meta={result.meta}
          onPageChange={(p) => updateParam("page", String(p))}
        >
          {mobile ? (
            <ul role="list" aria-label="Audit log entries" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
              {result.data.map((row) => (
                <li key={row.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0">
                  <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between gap-x-2">
                    <strong className="text-sm text-text-strong">{actionLabel(row.action)}</strong>
                    <time dateTime={row.created_at} className="text-xs text-text-muted tabular-nums">
                      {formatEventDateTime(row.created_at)}
                    </time>
                  </div>
                  <div className="pt-1 text-sm">
                    <AuditActor row={row} /> → <AuditTarget row={row} />
                  </div>
                  <AuditDetails row={row} />
                </li>
              ))}
            </ul>
          ) : (
            <AdminTableRegion label="Audit log table">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Time</TableHead>
                    <TableHead>Admin</TableHead>
                    <TableHead>Action</TableHead>
                    <TableHead>Target</TableHead>
                    <TableHead>Details</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody className="[&_td]:py-2">
                  {result.data.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell className="tabular-nums text-xs text-muted">
                        <time dateTime={row.created_at}>{formatEventDateTime(row.created_at)}</time>
                      </TableCell>
                      <TableCell><AuditActor row={row} /></TableCell>
                      <TableCell>
                        <Badge tone={actionBadgeTone(row.action)}>{actionLabel(row.action)}</Badge>
                      </TableCell>
                      <TableCell>
                        <div className="text-xs text-text-subtle">{targetTypeLabel(row.target.type)}</div>
                        <AuditTarget row={row} />
                      </TableCell>
                      <TableCell className="cell-max-280"><AuditDetails row={row} /></TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          )}
        </PaginatedList>
      )}
    </AdminPage>
  );
}
