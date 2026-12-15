import { useCallback, useEffect, useRef, useState } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { Link, useSearchParams } from "react-router-dom";
import { MailPlus, RotateCw } from "lucide-react";
import { useEventStream } from "../../hooks/useEventStream";
import { ManualEmailModal } from "../../components/admin/ManualEmailModal";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { Alert } from "../../components/ui/Alert";
import { AdminEmailSuppressionsPanel } from "../../components/ui/AdminEmailSuppressionsPanel";
import { Button } from "../../components/ui/Button";
import { Badge } from "../../components/ui/Card";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import { NativeSelect } from "../../components/ui/NativeSelect";
import { PaginatedList } from "../../components/ui/PaginatedList";
import { Toggle } from "../../components/ui/Toggle";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/shadcn/table";
import { apiFetch, resendAdminEmailNotification } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  ADMIN_EMAIL_LOG_TYPES,
  emailNotificationTypeLabel,
  emailSkippedReasonLabel,
  formatEventDateTime,
} from "../../lib/format";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type { AdminEmailView, ListResponse } from "../../types/api";

function EmailStatus({ row }: { row: AdminEmailView }) {
  return (
    <Badge
      tone={
        row.status === "sent"
          ? "ink"
          : row.status === "failed"
            ? "destructive"
            : "neutral"
      }
    >
      {row.status}
    </Badge>
  );
}

function emailOutcome(row: AdminEmailView) {
  if (row.skipped_reason) return emailSkippedReasonLabel(row.skipped_reason) ?? row.skipped_reason;
  if (row.last_error_code) return `${row.last_error_code}: ${row.last_error ?? "Error"}`;
  return row.last_error ?? "No error.";
}

/** Compact mobile row: recipient + status, type + attempts, then an inline disclosure and Resend. */
function EmailMobileCard({
  row,
  retrying,
  onRetry,
}: {
  row: AdminEmailView;
  retrying: boolean;
  onRetry?: () => void;
}) {
  return (
    <article className="min-w-0 rounded-md border border-solid border-border-hairline bg-surface-base px-4 py-3 shadow-card">
      <div className="ui-flex ui-items-center ui-justify-between ui-gap-2 min-w-0">
        <h2
          className="ui-m-0 min-w-0 truncate text-sm font-semibold text-text-strong"
          title={row.recipient_email}
        >
          {row.recipient_email}
        </h2>
        <div className="shrink-0">
          <EmailStatus row={row} />
        </div>
      </div>
      <p className="ui-m-0 min-w-0 truncate text-xs text-text-muted tabular-nums">
        {emailNotificationTypeLabel(row.notification_type)} · Attempts: {row.attempts}
      </p>
      <div className="ui-flex ui-items-start ui-justify-between ui-gap-2 min-w-0">
        <details className="min-w-0 flex-1 text-xs text-text-muted">
          <summary className="ui-flex ui-items-center min-h-11 cursor-pointer rounded-sm font-medium text-text-default underline underline-offset-4 outline-none focus-visible:shadow-focus">
            More details
          </summary>
          <div className="ui-flex-col ui-gap-1 pb-1">
            {row.event ? (
              <div>
                Event:{" "}
                <Link
                  to={`/admin/events/${encodeURIComponent(row.event.id)}`}
                  title={row.event.title}
                  className="wrap-anywhere underline underline-offset-4"
                >
                  {row.event.title}
                </Link>
              </div>
            ) : null}
            <div className="wrap-anywhere">{emailOutcome(row)}</div>
            <div className="font-mono">
              {formatEventDateTime(row.sent_at ?? row.failed_at ?? row.created_at)}
            </div>
          </div>
        </details>
        {onRetry ? (
          <Button
            size="sm"
            variant="outline"
            className="min-h-11 shrink-0"
            loading={retrying}
            onClick={onRetry}
          >
            <RotateCw size={13} aria-hidden="true" />
            Resend
          </Button>
        ) : null}
      </div>
    </article>
  );
}

export function AdminNotificationsPage() {
  useDocumentTitle("Email notifications");
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get("status") || "all";
  const notificationType = searchParams.get("notification_type") || "";
  const eventIdFilter = searchParams.get("event_id") || "";
  const activeView = searchParams.get("view") === "suppressions" ? "suppressions" : "emails";
  const [activeSuppressionCount, setActiveSuppressionCount] = useState<number | null>(null);
  const page = Math.max(1, Number(searchParams.get("page") || "1") || 1);
  const [result, setResult] = useState<ListResponse<AdminEmailView> | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [retryingId, setRetryingId] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);
  const [manualModalOpen, setManualModalOpen] = useState(false);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);

  const loadEmails = useCallback(async (silent = false) => {
    await Promise.resolve();
    const skipSpinner = silent && resultRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setErrorMsg(null);
    }
    try {
      setResult(
        await apiFetch<ListResponse<AdminEmailView>>(
          "/api/v1/admin/email-notifications",
          {
            query: {
              status,
              notification_type: notificationType || undefined,
              event_id: eventIdFilter || undefined,
              sort: "-created_at",
              page,
              page_size: 20,
            },
          },
        ),
      );
      setErrorMsg(null);
    } catch (err) {
      if (!skipSpinner) setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      if (!skipSpinner) setLoading(false);
    }
  }, [status, notificationType, eventIdFilter, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEmails();
    });
    return () => {
      active = false;
    };
  }, [loadEmails]);

  useEventStream({
    module: "realtime.announcements",
    topics: ["admin:notifications"],
    enabled: activeView === "emails",
    onEvent: () => void loadEmails(true),
    onResync: () => void loadEmails(true),
  });

  const handleRetry = async (id: string) => {
    setRetryingId(id);
    setErrorMsg(null);
    setActionMsg(null);
    try {
      await resendAdminEmailNotification(id);
      setActionMsg("Email queued for resend.");
      await loadEmails();
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRetryingId(null);
    }
  };
  const updateParam = (key: string, val: string) => {
    const next = new URLSearchParams(searchParams);
    if (val) next.set(key, val);
    else next.delete(key);
    if (key !== "page") next.set("page", "1");
    setSearchParams(next);
  };
  const matchedFilteredEvent = eventIdFilter
    ? (result?.data.find((row) => row.event?.id === eventIdFilter)?.event ??
      null)
    : null;
  const mobile = useAdminMobileLayout();
  const canRetry = (row: AdminEmailView) =>
    row.status === "failed" ||
    row.status === "sent" ||
    row.status === "skipped";

  return (
    <AdminPage>
      <AdminPageHeader
        title="Email delivery monitoring"
        description="Track delivery status, send emails manually, requeue finished emails, and review bounce/complaint suppressions."
        meta={
          activeView === "emails" && result ? (
            <>
              Total:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              email
            </>
          ) : activeView === "suppressions" && activeSuppressionCount !== null ? (
            <>
              Active suppressions:{" "}
              <strong className="text-text-strong tabular-nums">
                {activeSuppressionCount}
              </strong>
            </>
          ) : undefined
        }
        actions={
          <Button size="lg" onClick={() => setManualModalOpen(true)}>
            <MailPlus size={14} aria-hidden="true" />
            Send email manually
          </Button>
        }
      />

      <div className="ui-flex ui-gap-1 w-max rounded-lg bg-surface-muted p-1" role="tablist" aria-label="Notification monitoring views">
        <Toggle
          role="tab"
          variant="tab"
          selected={activeView === "emails"}
          aria-selected={activeView === "emails"}
          onClick={() => updateParam("view", "")}
        >
          Email delivery log
        </Toggle>
        <Toggle
          role="tab"
          variant="tab"
          selected={activeView === "suppressions"}
          aria-selected={activeView === "suppressions"}
          onClick={() => updateParam("view", "suppressions")}
        >
          Suppressed addresses
          {activeSuppressionCount !== null ? ` (${activeSuppressionCount})` : ""}
        </Toggle>
      </div>

      {activeView === "suppressions" ? (
        <AdminEmailSuppressionsPanel onSummaryChange={setActiveSuppressionCount} />
      ) : (
        <>
      <AdminFilterBar>
        <AdminFilterField label="Status" htmlFor="notification-status">
          <NativeSelect
            id="notification-status"
            aria-label="Filter by email status"
            value={status}
            onChange={(e) => updateParam("status", e.target.value)}
          >
            <option value="all">All statuses</option>
            <option value="failed">Failed</option>
            <option value="pending">Pending</option>
            <option value="sending">Sending</option>
            <option value="sent">Sent</option>
            <option value="skipped">Skipped</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Notification type" htmlFor="notification-type">
          <NativeSelect
            id="notification-type"
            aria-label="Filter by notification type"
            value={notificationType}
            onChange={(e) => updateParam("notification_type", e.target.value)}
          >
            <option value="">All email types</option>
            {ADMIN_EMAIL_LOG_TYPES.map((type) => (
              <option key={type} value={type}>
                {emailNotificationTypeLabel(type)}
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>
        {eventIdFilter ? (
          <div className="ui-flex ui-items-end">
            <Button
              variant="secondary"
              size="lg"
              onClick={() => updateParam("event_id", "")}
            >
              Clear event filter ({eventIdFilter.slice(0, 8)}…)
            </Button>
          </div>
        ) : null}
      </AdminFilterBar>
      {errorMsg ? (
        <Alert
          tone="destructive"
          title="Could not load. Try again."
          action={
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void loadEmails()}
            >
              Try again
            </Button>
          }
        >
          {errorMsg}
        </Alert>
      ) : null}
      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
      {errorMsg && !result ? null : loading && !result ? (
        <LoadingState label="Loading email log..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="No emails yet."
          description="No records match the current filters."
        />
      ) : (
        <PaginatedList
          meta={result.meta}
          onPageChange={(p) => updateParam("page", String(p))}
        >
          {mobile ? (
            <div className="ui-flex-col ui-gap-2">
              {result.data.map((row) => (
                <EmailMobileCard
                  key={row.id}
                  row={row}
                  retrying={retryingId === row.id}
                  onRetry={canRetry(row) ? () => void handleRetry(row.id) : undefined}
                />
              ))}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Email log">
              <Table className="[&_td]:px-3 [&_td]:py-2 [&_th]:px-3">
                <TableHeader>
                  <TableRow>
                    <TableHead>Recipient</TableHead>
                    <TableHead>Type</TableHead>
                    <TableHead className="w-1/4 min-w-40 max-w-64">Event</TableHead>
                    <TableHead>Status</TableHead>
                    <TableHead>Attempts</TableHead>
                    <TableHead>Error / skip reason</TableHead>
                    <TableHead>Time</TableHead>
                    <TableHead>Actions</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {result.data.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell className="whitespace-normal font-medium">
                        {row.recipient_email}
                      </TableCell>
                      <TableCell
                        className="whitespace-normal"
                        title={row.notification_type}
                      >
                        {emailNotificationTypeLabel(row.notification_type)}
                      </TableCell>
                      <TableCell className="whitespace-normal text-xs">
                        {row.event ? (
                          <Link
                            to={`/admin/events/${encodeURIComponent(row.event.id)}`}
                            title={row.event.title}
                            className="line-clamp-2 max-w-64 wrap-anywhere font-medium underline underline-offset-4"
                          >
                            {row.event.title}
                          </Link>
                        ) : (
                          <span className="text-text-muted">—</span>
                        )}
                      </TableCell>
                      <TableCell>
                        <EmailStatus row={row} />
                      </TableCell>
                      <TableCell className="tabular-nums">
                        {row.attempts}
                      </TableCell>
                      <TableCell className="whitespace-normal text-xs">
                        {row.skipped_reason || row.last_error_code || row.last_error ? (
                          <div className="ui-flex ui-flex-col ui-gap-1">
                            {row.skipped_reason ? (
                              <Badge tone="neutral">
                                {emailSkippedReasonLabel(row.skipped_reason) ??
                                  row.skipped_reason}
                              </Badge>
                            ) : null}
                            {row.last_error_code ? (
                              <Badge tone="outline" className="font-mono">
                                {row.last_error_code}
                              </Badge>
                            ) : null}
                            {row.last_error ? (
                              <span className="text-status-error-text">{row.last_error}</span>
                            ) : null}
                          </div>
                        ) : (
                          "—"
                        )}
                      </TableCell>
                      <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                        {formatEventDateTime(row.sent_at ?? row.failed_at ?? row.created_at)}
                      </TableCell>
                      <TableCell>
                        {canRetry(row) ? (
                          <Button
                            variant="outline"
                            size="sm"
                            loading={retryingId === row.id}
                            onClick={() => void handleRetry(row.id)}
                          >
                            <RotateCw size={13} aria-hidden="true" />
                            Resend
                          </Button>
                        ) : (
                          "—"
                        )}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
        </PaginatedList>
      )}
        </>
      )}
      <ManualEmailModal
        open={manualModalOpen}
        onClose={() => setManualModalOpen(false)}
        onDispatched={() => void loadEmails()}
        initialEvent={
          matchedFilteredEvent
            ? { id: matchedFilteredEvent.id, title: matchedFilteredEvent.title }
            : null
        }
      />
    </AdminPage>
  );
}
