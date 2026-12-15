import { Link } from "react-router-dom";
import { MailPlus } from "lucide-react";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import type { EventView, NotificationSummaryView } from "../../types/api";

function emailPreparationLabel(status: string | null): string {
  switch (status) {
    case "pending": return "Queued";
    case "processing": return "Preparing recipients";
    case "processed": return "Recipient list ready";
    case "failed": return "Could not prepare recipients";
    case null: return "Not scheduled";
    default: return "Status unavailable";
  }
}

export function AdminEventNotificationsTab({
  event,
  notifSummary,
  onOpenManualEmail,
}: {
  event: EventView;
  notifSummary: NotificationSummaryView | null;
  onOpenManualEmail: () => void;
}) {
  return (
    <Card compact className="ui-flex-col ui-gap-2">
      <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
        Publish notification email progress
      </h2>
      {notifSummary ? (
        <dl className="ui-m-0 flex flex-wrap gap-x-5 gap-y-2">
          <div className="min-w-0">
            <dt className="text-xs font-medium text-text-muted">
              Email preparation
            </dt>
            <dd className="ui-m-0 text-sm font-semibold text-text-strong">
              {emailPreparationLabel(notifSummary.outbox_status)}
            </dd>
          </div>
          <div className="min-w-0">
            <dt className="text-xs font-medium text-text-muted">
              Total recipients
            </dt>
            <dd className="ui-m-0 text-sm font-semibold tabular-nums">
              {notifSummary.total}
            </dd>
          </div>
          <div className="min-w-0">
            <dt className="text-xs font-medium text-text-muted">
              Sent
            </dt>
            <dd className="ui-m-0 text-sm font-semibold tabular-nums">
              {notifSummary.sent}
            </dd>
          </div>
          <div className="min-w-0">
            <dt className="text-xs font-medium text-text-muted">
              Failed / Skipped
            </dt>
            <dd className="ui-m-0 text-sm font-semibold tabular-nums">
              {notifSummary.failed} / {notifSummary.skipped}
            </dd>
          </div>
        </dl>
      ) : (
        <p className="ui-m-0 text-text-muted">
          No email delivery stats yet (event is a draft).
        </p>
      )}
      <div className="ui-flex ui-flex-wrap ui-gap-2">
        <Button asChild size="sm">
          <Link to={`/admin/notifications?event_id=${encodeURIComponent(event.id)}&notification_type=event_published`}>
            View email log details
          </Link>
        </Button>
        <Button size="sm" variant="outline" onClick={onOpenManualEmail}>
          <MailPlus size={14} aria-hidden="true" />
          Send email manually
        </Button>
      </div>
    </Card>
  );
}
