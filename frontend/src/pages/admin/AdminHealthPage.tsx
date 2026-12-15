import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CheckCircle2, RotateCw } from "lucide-react";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge, Card } from "../../components/ui/Card";
import { LoadingState } from "../../components/ui/Feedback";
import { LiveStatusBadge } from "../../components/ui/LiveStatusBadge";
import { useEventStream } from "../../hooks/useEventStream";
import { getAdminOpsHealth } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import { useDocumentTitle } from "../../lib/useDocumentTitle";
import type { AdminOpsHealthView } from "../../types/api";

interface BreachMeta {
  title: string;
  description: string | ((data: AdminOpsHealthView) => string);
  linkTo: string;
  linkLabel: string;
}

const BREACH_METADATA: Record<string, BreachMeta> = {
  outbox_failed_gt_0: {
    title: "Outbox has failed records",
    description:
      "One or more outbox events could not be delivered to the email queue.",
    linkTo: "/admin/notifications",
    linkLabel: "Check email monitoring",
  },
  outbox_oldest_unfinished_age_gt_threshold: {
    title: "Outbox processing is unusually slow",
    description:
      "Some outbox events have not finished within the wait threshold.",
    linkTo: "/admin/notifications",
    linkLabel: "View email log",
  },
  outbox_expired_leases_5m_gt_0: {
    title: "Outbox worker lease expired",
    description:
      "The outbox worker may have stopped partway through in the last 5 minutes.",
    linkTo: "/admin/notifications",
    linkLabel: "View email monitoring",
  },
  email_failed_1h_gt_5pct: {
    title: "Email failure rate is above 5% (1h)",
    description:
      "Check the SMTP configuration and the failed email list to resend.",
    linkTo: "/admin/notifications?status=failed",
    linkLabel: "View failed emails",
  },
  email_pending_stale_1h_gt_0: {
    title: "Emails have been pending for over 1 hour",
    description:
      "The email queue has records stuck in pending for more than 1 hour.",
    linkTo: "/admin/notifications?status=pending",
    linkLabel: "View pending emails",
  },
  email_expired_leases_5m_gt_0: {
    title: "Email sending worker lease expired",
    description:
      "An email sending task with an expired lease was found in the last 5 minutes.",
    linkTo: "/admin/notifications?status=sending",
    linkLabel: "View emails being sent",
  },
  queue_backlog_5m_gt_0: {
    title: "Background queue backlog over 5 minutes",
    description:
      "Background tasks in pg_loco_queue have been waiting more than 5 minutes.",
    linkTo: "/admin/notifications",
    linkLabel: "Check queue",
  },
  queue_failed_1h_gt_0: {
    title: "Background queue has failed tasks (1h)",
    description: "Background jobs failed in the past hour.",
    linkTo: "/admin/notifications?status=failed",
    linkLabel: "Check failed emails",
  },
  queue_table_missing: {
    title: "Queue table pg_loco_queue is missing",
    description: "The background queue table could not be found or read.",
    linkTo: "/admin/events",
    linkLabel: "Back to events",
  },
  registration_counter_drift_gt_0: {
    title: "Attendee counter mismatch (registered_count)",
    description:
      "registered_count on the event does not match the number of confirmed records.",
    linkTo: "/admin/events",
    linkLabel: "Check event",
  },
  approved_speaker_count_drift_gt_0: {
    title: "Speaker counter mismatch (approved_speaker_count)",
    description:
      "approved_speaker_count on the event does not match the number of approved speakers.",
    linkTo: "/admin/review",
    linkLabel: "Check speakers",
  },
  published_without_outbox_gt_0: {
    title: "Published event missing notification outbox",
    description: ({ invariants }) => {
      const count = invariants.published_without_outbox;
      return `${count} outbox ${count === 1 ? "record" : "records"} missing for recently published events.`;
    },
    linkTo: "/admin/events",
    linkLabel: "Open events list",
  },
  attendee_without_application_gt_0: {
    title: "Attendee missing registration application record",
    description:
      "An attendance record is missing its attendee_applications row.",
    linkTo: "/admin/registrations",
    linkLabel: "Open attendee queue",
  },
  attendee_decision_mismatch_gt_0: {
    title: "Attendance status does not match approval decision",
    description: ({ invariants }) => {
      const count = invariants.attendee_decision_mismatch;
      return `${count} ${count === 1 ? "record" : "records"} with mismatched status.`;
    },
    linkTo: "/admin/registrations",
    linkLabel: "View registrations",
  },
  attendee_self_review_gt_0: {
    title: "Self-approved attendance application detected",
    description: "A record has a reviewer who is the same as the applicant.",
    linkTo: "/admin/audit-logs",
    linkLabel: "View audit log",
  },
  active_participation_duplicates_gt_0: {
    title: "Duplicate active participation",
    description:
      "A user has more than one active participation record for the same event.",
    linkTo: "/admin/registrations",
    linkLabel: "Check registrations",
  },
  submission_files_stale_pending_gt_0: {
    title: "Overdue pending slide file not cleaned up",
    description:
      "A slide file in pending status is past the upload deadline plus grace period.",
    linkTo: "/admin/review",
    linkLabel: "Check proposals",
  },
  submission_files_unpurged_24h_gt_0: {
    title: "Revoked slide file not removed from storage (>24h)",
    description:
      "A slide file expired or deleted over 24 hours ago has not been physically removed from S3.",
    linkTo: "/admin/review",
    linkLabel: "Check proposals",
  },
  avatars_stale_pending_gt_0: {
    title: "Overdue pending profile photo not cleaned up",
    description:
      "A pending profile photo upload session has not been marked as expired.",
    linkTo: "/admin/users",
    linkLabel: "Manage users",
  },
  avatars_retired_unpurged_24h_gt_0: {
    title: "Old profile photo not removed from storage (>24h)",
    description:
      "A profile photo that was replaced over 24 hours ago has not been removed from S3.",
    linkTo: "/admin/users",
    linkLabel: "Manage users",
  },
  event_banners_stale_pending_gt_0: {
    title: "Overdue pending event cover image not cleaned up",
    description: "A pending event cover image upload session has not been cleaned up.",
    linkTo: "/admin/events",
    linkLabel: "Manage events",
  },
  event_banners_retired_unpurged_24h_gt_0: {
    title: "Old event cover image not removed from storage (>24h)",
    description:
      "An event cover image that was replaced or removed over 24 hours ago has not been removed from S3.",
    linkTo: "/admin/events",
    linkLabel: "Manage events",
  },
  sponsor_logos_stale_pending_gt_0: {
    title: "Overdue pending sponsor logo upload not cleaned up",
    description: "A pending sponsor logo upload session has not been cleaned up.",
    linkTo: "/admin/sponsors",
    linkLabel: "Manage sponsors",
  },
  sponsor_logos_retired_unpurged_24h_gt_0: {
    title: "Old sponsor logo not removed from storage (>24h)",
    description:
      "A sponsor logo that was replaced or removed over 24 hours ago has not been removed from S3.",
    linkTo: "/admin/sponsors",
    linkLabel: "Manage sponsors",
  },
  chatops_expired_leases_gt_0: {
    title: "Stale ChatOps delivery lease detected",
    description:
      "One or more outbound ChatOps webhook deliveries stayed in delivering state past their lease expiry (>5 min).",
    linkTo: "/admin/chatops?tab=deliveries",
    linkLabel: "Inspect ChatOps deliveries",
  },
  chatops_auto_disabled_endpoints_gt_0: {
    title: "ChatOps webhook endpoint auto-disabled",
    description:
      "At least one ChatOps endpoint exceeded consecutive failure limits and was paused by the circuit breaker.",
    linkTo: "/admin/chatops",
    linkLabel: "Manage ChatOps webhooks",
  },
};

function describeBreach(code: string): BreachMeta {
  if (BREACH_METADATA[code]) {
    return BREACH_METADATA[code];
  }
  return {
    title: `Alert threshold: ${code}`,
    description:
      "An operational metric exceeded the allowed threshold. Check the system logs.",
    linkTo: "/admin/notifications",
    linkLabel: "Check details",
  };
}

function formatAgeSeconds(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "0 sec";
  if (secs < 60) return `${Math.round(secs)} sec`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins} min`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hours} hr ${remMins} min` : `${hours} hr`;
}

export function AdminHealthPage() {
  useDocumentTitle("System health");
  const [data, setData] = useState<AdminOpsHealthView | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const activeControllerRef = useRef<AbortController | null>(null);
  const dataRef = useRef(data);
  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  const loadHealth = useCallback(
    async (externalSignal?: AbortSignal, isManualRefresh = false, silent = false) => {
      activeControllerRef.current?.abort();
      const controller = new AbortController();
      activeControllerRef.current = controller;

      const onExternalAbort = () => controller.abort();
      externalSignal?.addEventListener("abort", onExternalAbort, {
        once: true,
      });

      const reqId = ++reqSeqRef.current;
      const skipSpinner = silent && dataRef.current !== null;

      try {
        await Promise.resolve();
        if (controller.signal.aborted || reqId !== reqSeqRef.current) return;

        if (!skipSpinner) {
          if (isManualRefresh) {
            setRefreshing(true);
          } else {
            setLoading(true);
          }
          setErrorMsg(null);
        }

        const res = await getAdminOpsHealth(controller.signal);
        if (controller.signal.aborted || reqId !== reqSeqRef.current) {
          return;
        }
        setData(res);
        setErrorMsg(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (controller.signal.aborted || reqId !== reqSeqRef.current) {
          return;
        }
        if (!skipSpinner) setErrorMsg(getFriendlyErrorMessage(err));
      } finally {
        externalSignal?.removeEventListener("abort", onExternalAbort);
        if (!controller.signal.aborted && reqId === reqSeqRef.current && !skipSpinner) {
          setLoading(false);
          setRefreshing(false);
        }
        if (activeControllerRef.current === controller) {
          activeControllerRef.current = null;
        }
      }
    },
    [],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadHealth(controller.signal, false);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadHealth]);

  useEventStream({
    module: "realtime.admin_dashboard",
    topics: ["admin:health"],
    onEvent: () => void loadHealth(undefined, false, true),
    onResync: () => void loadHealth(undefined, false, true),
  });

  if (loading && !data) {
    return <LoadingState label="Checking system status..." />;
  }

  if (!data) {
    return (
      <div className="ui-flex-col ui-gap-6 min-w-0">
        <div className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
          <div>
            <h1 className="ui-m-0 text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
              System status
            </h1>
            <p className="ui-m-0 ui-mt-2 max-w-3xl text-base text-text-muted">
              Monitor queues, email outbox, storage cleanup, and data integrity in
              real time.
            </p>
          </div>
          <Button
            variant="outline"
            size="lg"
            onClick={() => void loadHealth(undefined, true)}
          >
            <RotateCw size={14} aria-hidden="true" />
            Refresh
          </Button>
        </div>
        <Alert
          tone="destructive"
          title="Could not load system status"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadHealth(undefined, true)}
            >
              Try again
            </Button>
          }
        >
          {errorMsg ?? "Could not connect to the server."}
        </Alert>
      </div>
    );
  }

  const hardInvariants: Array<{ key: string; label: string; value: number }> = [
    {
      key: "registration_counter_drift",
      label: "registered_count counter in sync",
      value: data.invariants.registration_counter_drift,
    },
    {
      key: "approved_speaker_count_drift",
      label: "approved_speaker_count counter in sync",
      value: data.invariants.approved_speaker_count_drift,
    },
    {
      key: "published_without_outbox",
      label: "Published events have a matching outbox event",
      value: data.invariants.published_without_outbox,
    },
    {
      key: "attendee_without_application",
      label: "Attendees have an attendee_applications record",
      value: data.invariants.attendee_without_application,
    },
    {
      key: "attendee_decision_mismatch",
      label: "Attendance status matches approval decision",
      value: data.invariants.attendee_decision_mismatch,
    },
    {
      key: "attendee_self_review",
      label: "No self-approved attendance applications",
      value: data.invariants.attendee_self_review,
    },
    {
      key: "active_participation_duplicates",
      label: "One active participation per event",
      value: data.invariants.active_participation_duplicates,
    },
  ];

  return (
    <div className="ui-flex-col ui-gap-6 min-w-0">
      <div className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
        <div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h1 className="ui-m-0 text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
              System status
            </h1>
            <LiveStatusBadge module="realtime.admin_dashboard" showWhenPaused={false} />
          </div>
          <p className="ui-m-0 ui-mt-2 max-w-3xl text-base text-text-muted tabular-nums">
            Last checked:{" "}
            <strong>{formatEventDateTime(data.generated_at)}</strong>
          </p>
        </div>
        <Button
          variant="outline"
          size="lg"
          loading={refreshing}
          disabled={refreshing}
          onClick={() => void loadHealth(undefined, true)}
        >
          <RotateCw size={14} aria-hidden="true" />
          Refresh
        </Button>
      </div>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      <Alert
        tone={data.healthy ? "success" : "destructive"}
        title={
          data.healthy
            ? "System is operating normally"
            : `System is degraded (${data.breaches.length} alert ${data.breaches.length === 1 ? "threshold" : "thresholds"})`
        }
      >
        {data.healthy
          ? "All queue, email delivery, storage cleanup, and data integrity thresholds are within limits."
          : "Some metrics exceed their thresholds and need an admin to check and resolve them."}
      </Alert>

      {data.breaches.length > 0 ? (
        <div className="ui-flex-col ui-gap-3">
          {data.breaches.map((breachCode) => {
            const meta = describeBreach(breachCode);
            const description =
              typeof meta.description === "function"
                ? meta.description(data)
                : meta.description;
            return (
              <Alert
                key={breachCode}
                tone="destructive"
                title={meta.title}
                action={
                  <Button asChild variant="outline" size="sm">
                    <Link to={meta.linkTo}>{meta.linkLabel}</Link>
                  </Button>
                }
              >
                <div>{description}</div>
                <div className="ui-mt-2 font-mono text-xs">
                  Alert code: {breachCode}
                </div>
              </Alert>
            );
          })}
        </div>
      ) : null}

      <div className="grid grid-cols-1 ui-gap-6 xl:grid-cols-2">
        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Event outbox
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Pending</span>
              <strong>{data.outbox.pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Processing</span>
              <strong>{data.outbox.processing}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Failed</span>
              <strong
                className={
                  data.outbox.failed > 0 ? "text-status-error-text" : undefined
                }
              >
                {data.outbox.failed}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Oldest unfinished record</span>
              <strong>
                {formatAgeSeconds(data.outbox.oldest_unfinished_age_secs)}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Lease expired (5 min)</span>
              <strong>{data.outbox.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Email delivery
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Pending</span>
              <strong>{data.email_notifications.pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Sending</span>
              <strong>{data.email_notifications.sending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Sent (past hour)</span>
              <strong>{data.email_notifications.sent_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Failed (past hour)</span>
              <strong
                className={
                  data.email_notifications.failed_1h > 0
                    ? "text-status-error-text"
                    : undefined
                }
              >
                {data.email_notifications.failed_1h}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Pending over 1 hour</span>
              <strong>{data.email_notifications.pending_stale_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Lease expired (5 min)</span>
              <strong>{data.email_notifications.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Background queue
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Queued</span>
              <strong>{data.queue.queued}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Backlog over 5 minutes</span>
              <strong
                className={
                  data.queue.backlog_5m > 0
                    ? "text-status-error-text"
                    : undefined
                }
              >
                {data.queue.backlog_5m}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Failed (past hour)</span>
              <strong>{data.queue.failed_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Total failed</span>
              <strong>{data.queue.failed_total}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Queue table status</span>
              <strong>
                {data.queue.table_missing ? "Table missing" : "Ready"}
              </strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Pending review &amp; S3 storage
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Attendee applications pending review
              </span>
              <strong>{data.invariants.pending_application_count}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Longest-waiting application</span>
              <strong>
                {formatAgeSeconds(data.invariants.pending_oldest_age_secs)}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Overdue pending slides</span>
              <strong>
                {data.storage_cleanup.submission_files_stale_pending}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Slides not removed from S3 (1h / 24h)
              </span>
              <strong>
                {data.storage_cleanup.submission_files_unpurged_1h} /{" "}
                {data.storage_cleanup.submission_files_unpurged_24h}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Overdue pending profile photos</span>
              <strong>{data.storage_cleanup.avatars_stale_pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Old profile photos not removed from S3 (1h / 24h)
              </span>
              <strong>
                {data.storage_cleanup.avatars_retired_unpurged_1h} /{" "}
                {data.storage_cleanup.avatars_retired_unpurged_24h}
              </strong>
            </div>
            {data.storage_cleanup.event_banners_stale_pending !== undefined ||
            data.storage_cleanup.event_banners_retired_unpurged_24h !==
              undefined ? (
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
                <span className="text-text-muted">
                  Banners pending / not removed (24h)
                </span>
                <strong>
                  {data.storage_cleanup.event_banners_stale_pending ?? 0} /{" "}
                  {data.storage_cleanup.event_banners_retired_unpurged_24h ?? 0}
                </strong>
              </div>
            ) : null}
            {data.storage_cleanup.sponsor_logos_stale_pending !== undefined ||
            data.storage_cleanup.sponsor_logos_retired_unpurged_24h !==
              undefined ? (
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
                <span className="text-text-muted">
                  Sponsor logos pending / not removed (24h)
                </span>
                <strong>
                  {data.storage_cleanup.sponsor_logos_stale_pending ?? 0} /{" "}
                  {data.storage_cleanup.sponsor_logos_retired_unpurged_24h ?? 0}
                </strong>
              </div>
            ) : null}
          </div>
        </Card>
      </div>

      <Card>
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Data integrity checks (invariants)
        </h2>
        <div className="ui-flex-col ui-gap-3 tabular-nums">
          {hardInvariants.map((item) => (
            <div
              key={item.key}
              className="ui-flex ui-items-center ui-justify-between ui-gap-4 rounded-md bg-surface-muted px-4 py-3"
            >
              <span className="text-sm font-medium text-text-default">
                {item.label}
              </span>
              {item.value === 0 ? (
                <Badge tone="outline">
                  <CheckCircle2 size={12} aria-hidden="true" />
                  OK
                </Badge>
              ) : (
                <Badge tone="destructive">
                  <AlertTriangle size={12} aria-hidden="true" />
                  Mismatch: {item.value}
                </Badge>
              )}
            </div>
          ))}
        </div>
      </Card>

      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 ui-mb-4">
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            ChatOps webhooks
          </h2>
          <Button asChild size="sm" variant="outline">
            <Link to="/admin/chatops">Manage ChatOps</Link>
          </Button>
        </div>
        <div className="ui-flex-col ui-gap-3 tabular-nums">
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
            <span className="text-text-muted">Pending deliveries</span>
            <strong>{data.chatops.pending}</strong>
          </div>
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
            <span className="text-text-muted">Failed (past hour)</span>
            <strong
              className={
                data.chatops.failed_1h > 0 ? "text-status-error-text" : undefined
              }
            >
              {data.chatops.failed_1h}
            </strong>
          </div>
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
            <span className="text-text-muted">Expired leases (5 min)</span>
            <strong
              className={
                data.chatops.expired_leases_5m > 0
                  ? "text-status-error-text"
                  : undefined
              }
            >
              {data.chatops.expired_leases_5m}
            </strong>
          </div>
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-x-0 border-t-0 border-b border-solid border-border-hairline pb-2 last:border-b-0 last:pb-0">
            <span className="text-text-muted">Auto-disabled endpoints</span>
            <strong
              className={
                data.chatops.auto_disabled_endpoints > 0
                  ? "text-status-error-text"
                  : undefined
              }
            >
              {data.chatops.auto_disabled_endpoints}
            </strong>
          </div>
        </div>
      </Card>
    </div>
  );
}
