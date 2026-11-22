import { Link } from "react-router-dom";
import { Copy, Edit3, Globe, QrCode, Trash2, XCircle } from "lucide-react";
import { Alert } from "../ui/Alert";
import { buttonVariants, Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatLocationLabel,
} from "../../lib/format";
import type { AttendeeSummaryView, EventView } from "../../types/api";

export function AdminEventHeaderStats({
  event,
  attendeeSummary,
  onOpenClone,
  onOpenPublish,
  onOpenDelete,
  onOpenCancel,
}: {
  event: EventView;
  attendeeSummary?: AttendeeSummaryView;
  onOpenClone: (trigger: HTMLButtonElement) => void;
  onOpenPublish: () => void;
  onOpenDelete: () => void;
  onOpenCancel: () => void;
}) {
  return (
    <Card>
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
        <div>
          <Badge tone={eventStatusBadgeTone(event.status)}>
            {eventStatusLabel(event.status)}
          </Badge>
          <h1 className="ui-m-0 pt-3 break-words text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
            {event.title}
          </h1>
          <div className="ui-mt-2 text-sm text-text-muted tabular-nums">
            {formatDateRange(event.starts_at, event.ends_at)} · {formatLocationLabel(event.location)}
          </div>
          {event.location.online_url ? (
            <div className="pt-1 text-xs text-text-subtle">Online URL: {event.location.online_url}</div>
          ) : null}
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Link
            to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}
            className={buttonVariants({ variant: "secondary", size: "sm" })}
          >
            <QrCode size={14} aria-hidden="true" /> Check-in
          </Link>
          <Button variant="outline" size="sm" onClick={(e) => onOpenClone(e.currentTarget)}>
            <Copy size={14} aria-hidden="true" /> Duplicate event
          </Button>
          {event.status === "draft" || event.status === "published" ? (
            <Link
              to={`/admin/events/${event.id}/edit`}
              className={buttonVariants({ variant: "outline", size: "sm" })}
            >
              <Edit3 size={14} aria-hidden="true" /> Edit
            </Link>
          ) : null}
          {event.status === "draft" ? (
            <>
              <Button size="lg" onClick={onOpenPublish}><Globe size={14} /> Publish</Button>
              <Button variant="destructive-outline" size="sm" onClick={onOpenDelete}>
                <Trash2 size={14} aria-hidden="true" /> Delete draft
              </Button>
            </>
          ) : null}
          {event.status === "published" ? (
            <Button variant="destructive-outline" size="sm" onClick={onOpenCancel}>
              <XCircle size={14} aria-hidden="true" /> Cancel event
            </Button>
          ) : null}
        </div>
      </div>

      <div className="ui-mt-6 grid grid-cols-2 ui-gap-4 lg:grid-cols-4">
        {[
          ["Pending applications", attendeeSummary?.pending ?? event.pending_application_count ?? 0],
          ["Confirmed attendees", `${event.registered_count ?? 0} / ${event.capacity} target`],
          ["Approved speakers", `${event.approved_speaker_count}${event.max_speakers ? ` / ${event.max_speakers}` : ""}`],
          ["Speaker applications", event.speaker_application_window.enabled ? event.speaker_application_window.is_open ? "Open" : "Closed" : "Off"],
        ].map(([label, value]) => (
          <div key={label} className="ui-flex-col ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-muted p-5">
            <div className="text-xs font-medium uppercase tracking-wider text-text-muted">{label}</div>
            <div className="whitespace-nowrap text-2xl font-semibold text-text-strong tabular-nums">{value}</div>
          </div>
        ))}
      </div>
      {event.registered_count !== null && event.registered_count > event.capacity ? (
        <Alert tone="warning" className="ui-mt-4">
          Confirmed attendance is above the target capacity. Capacity is advisory; review the attendee list and venue limit before confirming additional applications.
        </Alert>
      ) : null}
    </Card>
  );
}
