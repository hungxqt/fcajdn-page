import { Link } from "react-router-dom";
import { MailPlus } from "lucide-react";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import type { EventView, NotificationSummaryView } from "../../types/api";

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
    <Card className="ui-flex-col ui-gap-4">
      <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
        Publish notification email progress
      </h2>
      {notifSummary ? (
        <dl className="ui-m-0 grid grid-cols-2 ui-gap-4 lg:grid-cols-4">
          <div className="rounded-md bg-surface-muted p-4">
            <dt className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Outbox status
            </dt>
            <dd className="ui-m-0 ui-mt-2 text-lg font-semibold text-text-strong">
              {notifSummary.outbox_status ?? "Not triggered"}
            </dd>
          </div>
          <div className="rounded-md bg-surface-muted p-4">
            <dt className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Total recipients
            </dt>
            <dd className="ui-m-0 ui-mt-2 text-2xl font-semibold tabular-nums">
              {notifSummary.total}
            </dd>
          </div>
          <div className="rounded-md bg-surface-muted p-4">
            <dt className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Sent
            </dt>
            <dd className="ui-m-0 ui-mt-2 text-2xl font-semibold tabular-nums">
              {notifSummary.sent}
            </dd>
          </div>
          <div className="rounded-md bg-surface-muted p-4">
            <dt className="text-xs font-medium uppercase tracking-wider text-text-muted">
              Failed / Skipped
            </dt>
            <dd className="ui-m-0 ui-mt-2 text-2xl font-semibold tabular-nums">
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
        <Button size="lg" onClick={onOpenManualEmail}>
          <MailPlus size={14} aria-hidden="true" />
          Send email manually
        </Button>
        <Button asChild variant="outline" size="lg">
          <Link to={`/admin/notifications?event_id=${event.id}`}>
            View email log details
          </Link>
        </Button>
      </div>
    </Card>
  );
}
