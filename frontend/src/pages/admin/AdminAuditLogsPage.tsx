import { useEffect, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { FilterX } from "lucide-react";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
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
import { getAdminAuditLogs } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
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
  { value: "qa.moderated", label: "Q&A moderated" },
  { value: "venue_map.updated", label: "Venue map updated" },
  { value: "check_in.recorded", label: "Check-in recorded" },
  {
    value: "policy.email_ownership_updated",
    label: "Email ownership policy updated",
  },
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
      return "destructive";
    case "event.published":
    case "user.verified_by_admin":
    case "user.reactivated":
    case "participation_restriction.lifted":
    case "attendee.manually_added":
    case "event.staff_assigned":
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
    default:
      return null;
  }
}

function formatMetadataEntries(
  metadata: Record<string, unknown>,
): Array<{ label: string; value: string }> {
  const entries: Array<{ label: string; value: string }> = [];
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
      entries.push({ label: "Applicant ID", value: String(val) });
    } else if (key === "target_user_id") {
      entries.push({ label: "User ID", value: String(val) });
    } else if (key === "request_id") {
      entries.push({ label: "Request ID", value: String(val) });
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
        return getAdminAuditLogs(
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
          controller.signal,
        );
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

    return () => controller.abort();
  }, [
    actionParam,
    targetTypeParam,
    actorIdParam,
    targetIdParam,
    fromParam,
    toParam,
    page,
    retryKey,
  ]);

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

  return (
    <AdminPage>
      <AdminPageHeader
        title="Audit log"
        description="Immutable history of key admin actions on users, events, and system policy."
        meta={
          result ? (
            <>
              Total:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              records
            </>
          ) : undefined
        }
      />

      <form onSubmit={handleApplyFormSubmit}>
        <AdminFilterBar gridClassName="xl:grid-cols-7">
          <AdminFilterField label="Action" htmlFor="audit-filter-action">
            <NativeSelect
              id="audit-filter-action"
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
            </NativeSelect>
          </AdminFilterField>
          <AdminFilterField
            label="Admin ID (Actor UUID)"
            htmlFor="audit-filter-actor-id"
          >
            <Input
              id="audit-filter-actor-id"
              aria-label="Filter by admin ID"
              className="font-mono"
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="Admin UUID"
              value={actorInput}
              onChange={(e) => setActorInput(e.target.value)}
            />
          </AdminFilterField>
          <AdminFilterField
            label="Target ID (Target UUID)"
            htmlFor="audit-filter-target-id"
          >
            <Input
              id="audit-filter-target-id"
              aria-label="Filter by target ID"
              className="font-mono"
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="Target UUID"
              value={targetInput}
              onChange={(e) => setTargetInput(e.target.value)}
            />
          </AdminFilterField>
          <AdminFilterField label="From" htmlFor="audit-filter-from">
            <Input
              id="audit-filter-from"
              type="datetime-local"
              step="any"
              value={fromInput}
              onChange={(e) => handleDateChange("from", e.target.value)}
            />
          </AdminFilterField>
          <AdminFilterField label="To" htmlFor="audit-filter-to">
            <Input
              id="audit-filter-to"
              type="datetime-local"
              step="any"
              value={toInput}
              onChange={(e) => handleDateChange("to", e.target.value)}
            />
          </AdminFilterField>
          <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 md:col-span-2 xl:col-span-1">
            {hasFilters || actorInput || targetInput || fromInput || toInput ? (
              <Button
                type="button"
                variant="secondary"
                size="lg"
                onClick={handleClearFilters}
              >
                <FilterX size={14} aria-hidden="true" />
                Clear filters
              </Button>
            ) : null}
            <Button type="submit" variant="outline" size="lg">
              Apply filters
            </Button>
          </div>
        </AdminFilterBar>
      </form>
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
        <>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {result.data.map((row) => {
                const entries = formatMetadataEntries(row.metadata);
                return (
                  <AdminMobileCard
                    key={row.id}
                    title={actionLabel(row.action)}
                    subtitle={formatEventDateTime(row.created_at)}
                    status={
                      <Badge tone={actionBadgeTone(row.action)}>
                        {targetTypeLabel(row.target.type)}
                      </Badge>
                    }
                    summary={
                      <span>
                        {row.actor.name} →{" "}
                        <strong>{row.target.display_name}</strong>
                      </span>
                    }
                    details={
                      entries.length > 0 ? (
                        <dl className="ui-m-0 ui-flex-col ui-gap-2">
                          {entries.map((entry, index) => (
                            <div key={`${row.id}-mobile-${index}`}>
                              <dt className="font-medium text-text-default">
                                {entry.label}
                              </dt>
                              <dd className="ui-m-0 break-words">
                                {entry.value}
                              </dd>
                            </div>
                          ))}
                        </dl>
                      ) : (
                        "No additional details."
                      )
                    }
                  />
                );
              })}
            </div>
          ) : null}
          {!mobile ? (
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
                <TableBody>
                  {result.data.map((row) => {
                    const linkTo = row.target.exists
                      ? targetHref(row.target.type, row.target.id)
                      : null;
                    const metaEntries = formatMetadataEntries(row.metadata);
                
                    return (
                      <TableRow key={row.id}>
                        <TableCell className="tabular-nums text-xs text-muted">
                          {formatEventDateTime(row.created_at)}
                        </TableCell>
                        <TableCell>
                          <Link
                            to={`/admin/users/${encodeURIComponent(row.actor.id)}`}
                            className="font-medium underline underline-offset-4"
                          >
                            {row.actor.name}
                          </Link>
                          <div className="text-xs text-subtle font-mono">
                            {row.actor.id.slice(0, 8)}
                          </div>
                        </TableCell>
                        <TableCell>
                          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1">
                            <Badge tone={actionBadgeTone(row.action)}>
                              {actionLabel(row.action)}
                            </Badge>
                          </div>
                        </TableCell>
                        <TableCell>
                          <div className="text-xs text-text-subtle">
                            {targetTypeLabel(row.target.type)}
                          </div>
                          {linkTo ? (
                            <Link
                              to={linkTo}
                              className="font-medium underline underline-offset-4"
                            >
                              {row.target.display_name}
                            </Link>
                          ) : (
                            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                              <span className="font-medium">
                                {row.target.display_name}
                              </span>
                              {!row.target.exists ? (
                                <Badge tone="outline">
                                  {row.action === "event.draft_deleted"
                                    ? "Draft deleted"
                                    : "Removed"}
                                </Badge>
                              ) : null}
                            </div>
                          )}
                        </TableCell>
                        <TableCell className="cell-max-280">
                          {metaEntries.length > 0 ? (
                            <ul className="ui-m-0 ui-flex-col ui-gap-2 list-none p-0">
                              {metaEntries.map((entry, idx) => (
                                <li key={`${row.id}-m-${idx}`}>
                                  <span className="text-text-subtle">
                                    {entry.label}:
                                  </span>{" "}
                                  <span className="pre-wrap-break">
                                    {entry.value}
                                  </span>
                                </li>
                              ))}
                            </ul>
                          ) : (
                            <span className="text-xs text-text-subtle">—</span>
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
            meta={result.meta}
            onPageChange={(p) => updateParam("page", String(p))}
          />
        </>
      )}
    </AdminPage>
  );
}
