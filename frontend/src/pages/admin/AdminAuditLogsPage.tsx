import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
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
import { useSafeAuthUser } from "../../components/admin/useSafeAuthUser";
import { useContributionAccess } from "../../hooks/useContributionAccess";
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
import { ApiError, apiFetch, getAdminAuditLogs } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { useEventStream } from "../../hooks/useEventStream";
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  eventStatusLabel,
  formatEventDateTime,
  toDatetimeLocalValue,
  toIsoUtcOrNull,
} from "../../lib/format";
import { hasMinSearchTermLength } from "../../lib/search";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type {
  AdminAuditAction,
  AdminAuditLogView,
  AdminAuditTargetType,
  AdminUserView,
  ListResponse,
} from "../../types/api";

const auditFilterControlClass = "h-control-lg min-w-0 w-full px-3 py-0 md:h-control-md";

const ADMIN_AUDIT_ACTIONS: ReadonlyArray<{
  value: AdminAuditAction;
  label: string;
  /** Listed only for holders of a contributions.* capability (R3-3). */
  requiresContributions?: boolean;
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
  { value: "check_in.offline_discarded", label: "Offline check-ins discarded" },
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
  {
    value: "policy.multi_account_updated",
    label: "Multi-account setting updated",
  },
  { value: "chatops.endpoint_created", label: "ChatOps webhook created" },
  { value: "chatops.endpoint_updated", label: "ChatOps webhook updated" },
  { value: "chatops.endpoint_deleted", label: "ChatOps webhook deleted" },
  { value: "chatops.test_sent", label: "ChatOps test ping sent" },
  { value: "policy.feature_switch_updated", label: "Feature switch changed" },
  { value: "contribution.recorded", label: "Contribution recorded", requiresContributions: true },
  { value: "contribution.adjusted", label: "Contribution points adjusted", requiresContributions: true },
  { value: "contribution.reversed", label: "Contribution entry reversed", requiresContributions: true },
  { value: "contribution.replaced", label: "Contribution entry replaced", requiresContributions: true },
  { value: "contribution.source_credited", label: "Contribution source credited", requiresContributions: true },
  { value: "contribution.bulk_awarded", label: "Contributions awarded in bulk", requiresContributions: true },
  { value: "contribution_rule.versioned", label: "Contribution rule versioned", requiresContributions: true },
  { value: "contribution.rescored", label: "Contributions re-scored", requiresContributions: true },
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
  contribution_member: "Member contributions",
  contribution_rule: "Contribution rule",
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
    case "check_in.offline_discarded":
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
    case "policy.multi_account_updated":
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
    case "contribution_member":
      return `/admin/contributions?member=${encodeURIComponent(id)}`;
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
    } else if (key === "old_value" && typeof val === "boolean" && typeof metadata.new_value === "boolean") {
      // A single policy switch (`policy.multi_account_updated`).
      entries.push({
        label: "Change",
        value: `${val ? "On" : "Off"} → ${metadata.new_value ? "On" : "Off"}`,
      });
    } else if (key === "new_value" && typeof val === "boolean" && typeof metadata.old_value === "boolean") {
      continue;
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

function AuditActorLookup({ onSelect }: { onSelect: (id: string) => void }) {
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<AdminUserView[] | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const request = useRef<AbortController | null>(null);

  useEffect(() => () => request.current?.abort(), []);

  const search = async (event: FormEvent) => {
    event.preventDefault();
    if (!hasMinSearchTermLength(query.trim())) {
      setError("Enter at least 2 characters to search.");
      return;
    }
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    setError("");
    setMatches(null);
    setLoading(true);
    try {
      const result = await apiFetch<ListResponse<AdminUserView>>("/api/v1/admin/users", {
        query: { q: query.trim(), role: "admin", page: 1, page_size: 10 },
        signal: controller.signal,
      });
      if (!controller.signal.aborted) setMatches(result.data);
    } catch (err) {
      if (controller.signal.aborted) return;
      setError(err instanceof ApiError && err.status === 403
        ? "Name lookup is unavailable. Enter an admin UUID to filter the audit log."
        : getFriendlyErrorMessage(err));
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  };

  return (
    <details className="text-sm">
      <summary className="min-h-control-sm cursor-pointer font-medium focus-visible:shadow-focus">
        Find an admin by name
      </summary>
      <form onSubmit={(event) => void search(event)} className="ui-flex ui-flex-wrap ui-items-end ui-gap-2">
        <AdminFilterField label="Admin name" htmlFor="audit-admin-name" className="min-w-0">
          <Input
            id="audit-admin-name"
            type="search"
            maxLength={100}
            value={query}
            onChange={(event) => {
              request.current?.abort();
              setQuery(event.target.value);
              setMatches(null);
              setError("");
              setLoading(false);
            }}
          />
        </AdminFilterField>
        <Button type="submit" variant="outline" loading={loading}>Find admin</Button>
      </form>
      {error ? <p role="alert">{error}</p> : null}
      {matches?.length === 0 ? <p role="status">No matching admins.</p> : null}
      {matches?.length ? (
        <ul className="ui-m-0 list-none space-y-1 p-0">
          {matches.map((admin) => (
            <li key={admin.id}>
              <Button
                type="button"
                variant="outline"
                className="h-auto min-h-control-sm max-w-full whitespace-normal break-all text-left"
                onClick={() => {
                  onSelect(admin.id);
                  setMatches(null);
                  setQuery("");
                  document.getElementById("audit-filter-actor-id")?.focus();
                }}
              >
                {admin.name} ({admin.email})
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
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
  const user = useSafeAuthUser();
  const contributionAccess = useContributionAccess();
  const actionOptions = ADMIN_AUDIT_ACTIONS.filter(
    (item) => !item.requiresContributions || contributionAccess.hasAny,
  );
  const filterCount = [actionParam, targetTypeParam, actorIdParam, targetIdParam, fromParam, toParam].filter(Boolean).length;
  const filterKey = JSON.stringify([
    actionParam, targetTypeParam, actorIdParam, targetIdParam, fromParam, toParam,
  ]);
  const requestKey = JSON.stringify([filterKey, page]);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const applied = { actor: actorIdParam, target: targetIdParam, from: fromParam, to: toParam };
  const [actorInput, setActorInput] = useState(actorIdParam);
  const [targetInput, setTargetInput] = useState(targetIdParam);
  const [fromInput, setFromInput] = useState(() =>
    fromParam ? toDatetimeLocalValue(fromParam, DEFAULT_DISPLAY_TIME_ZONE) : "",
  );
  const [toInput, setToInput] = useState(() =>
    toParam ? toDatetimeLocalValue(toParam, DEFAULT_DISPLAY_TIME_ZONE) : "",
  );

  const [draftSource, setDraftSource] = useState(applied);
  const [invalidUuid, setInvalidUuid] = useState<"actor" | "target" | null>(null);
  if (
    draftSource.actor !== applied.actor || draftSource.target !== applied.target ||
    draftSource.from !== applied.from || draftSource.to !== applied.to
  ) {
    setDraftSource(applied);
    if (draftSource.actor !== applied.actor) setActorInput(applied.actor);
    if (draftSource.target !== applied.target) setTargetInput(applied.target);
    if (draftSource.from !== applied.from) {
      setFromInput(applied.from ? toDatetimeLocalValue(applied.from, DEFAULT_DISPLAY_TIME_ZONE) : "");
    }
    if (draftSource.to !== applied.to) {
      setToInput(applied.to ? toDatetimeLocalValue(applied.to, DEFAULT_DISPLAY_TIME_ZONE) : "");
    }
    setInvalidUuid(null);
  }

  const [loadedResult, setLoadedResult] = useState<{
    requestKey: string;
    filterKey: string;
    data: ListResponse<AdminAuditLogView>;
  } | null>(null);
  const result = loadedResult?.requestKey === requestKey ? loadedResult.data : null;
  const paginationMeta = result?.meta ?? (
    loadedResult?.filterKey === filterKey ? { ...loadedResult.data.meta, page } : undefined
  );
  const [loading, setLoading] = useState(true);
  const [failure, setFailure] = useState<{ key: string; message: string } | null>(null);
  const errorMsg = failure?.key === requestKey ? failure.message : null;
  const [retryKey, setRetryKey] = useState(0);
  const [streamRevision, setStreamRevision] = useState(0);
  const loadedRequest = useRef<string | null>(null);
  const loadKey = JSON.stringify([requestKey, retryKey]);

  useLayoutEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const silent = loadedRequest.current === loadKey;
    if (!silent) loadedRequest.current = null;

    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      if (!silent) {
        setLoading(true);
        setFailure(null);
      }

      try {
        const data = await getAdminAuditLogs(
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
        );
        if (signal.aborted) return;
        loadedRequest.current = loadKey;
        setLoadedResult({ requestKey, filterKey, data });
        setFailure(null);
      } catch (err) {
        if (!signal.aborted && !silent && !(err instanceof DOMException && err.name === "AbortError")) {
          setFailure({ key: requestKey, message: getFriendlyErrorMessage(err) });
        }
      } finally {
        if (!signal.aborted && !silent) setLoading(false);
      }
    });

    return () => controller.abort();
  }, [actionParam, targetTypeParam, actorIdParam, targetIdParam, fromParam, toParam, page, requestKey, filterKey, loadKey, streamRevision]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: "realtime.audit_logs",
    topics: ["admin:audit_logs"],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
  });

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== "page") next.set("page", "1");
    if (next.toString() !== searchParams.toString()) setSearchParams(next);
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
    const invalid = cleanActor && !UUID_REGEX.test(cleanActor) ? "actor"
      : cleanTarget && !UUID_REGEX.test(cleanTarget) ? "target" : null;
    setInvalidUuid(invalid);
    if (invalid) {
      document.getElementById(`audit-filter-${invalid}-id`)?.focus();
      return;
    }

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
    setInvalidUuid(null);
    setSearchParams({});
  };

  const hasFilters = filterCount > 0;

  const filters = (
    <>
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
              {actionOptions.map((item) => (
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
              {contributionAccess.hasAny ? (
                <>
                  <option value="contribution_member">Member contributions</option>
                  <option value="contribution_rule">Contribution rule</option>
                </>
              ) : null}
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
              aria-invalid={invalidUuid === "actor" || undefined}
              aria-describedby={invalidUuid === "actor" ? "audit-invalid-uuid" : undefined}
              onChange={(e) => {
                setActorInput(e.target.value);
                if (invalidUuid === "actor") setInvalidUuid(null);
              }}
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
              aria-invalid={invalidUuid === "target" || undefined}
              aria-describedby={invalidUuid === "target" ? "audit-invalid-uuid" : undefined}
              onChange={(e) => {
                setTargetInput(e.target.value);
                if (invalidUuid === "target") setInvalidUuid(null);
              }}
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
        {invalidUuid ? (
          <p id="audit-invalid-uuid" role="alert" className="text-sm text-status-error-text">
            Enter a valid {invalidUuid === "actor" ? "admin" : "target"} UUID.
          </p>
        ) : null}
        <p role="status" className="text-sm text-text-muted">{filterCount} {filterCount === 1 ? "filter" : "filters"} applied</p>
      </form>
      {user?.role === "admin" && user.status === "active" ? (
        <AuditActorLookup onSelect={(id) => updateParam("actor_id", id)} />
      ) : null}
    </>
  );

  return (
    <AdminPage>
      <AdminPageHeader
        title="Audit log"
        titleRef={headingRef}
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
            {hasFilters ? `Filters (${filterCount})` : "Filters"}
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
              onClick={() => {
                headingRef.current?.focus({ preventScroll: true });
                setRetryKey((value) => value + 1);
              }}
            >
              Try again
            </Button>
          }
        >
          {errorMsg}
        </Alert>
      ) : null}

      <PaginatedList meta={paginationMeta} onPageChange={(p) => updateParam("page", String(p))}>
        {errorMsg && !result ? null : (loading || filterCount > 0 || loadedResult) && !result ? (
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
        ) : mobile ? (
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
    </AdminPage>
  );
}
