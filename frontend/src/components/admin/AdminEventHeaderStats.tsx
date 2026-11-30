import { Link } from "react-router-dom";
import { Copy, Edit3, Globe, QrCode, Trash2, XCircle } from "lucide-react";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Badge, Card } from "../ui/Card";
import {
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatLocationLabel,
} from "../../lib/format";
import type { EventView } from "../../types/api";

export function AdminEventHeaderStats({
  event,
  onOpenClone,
  onOpenPublish,
  onOpenDelete,
  onOpenCancel,
}: {
  event: EventView;
  onOpenClone: (trigger: HTMLButtonElement) => void;
  onOpenPublish: () => void;
  onOpenDelete: () => void;
  onOpenCancel: () => void;
}) {
  const schedule = `${formatDateRange(event.starts_at, event.ends_at)} · ${formatLocationLabel(event.location)}`;
  return (
    <Card compact>
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
        <div className="min-w-0 flex-1 basis-64 wrap-anywhere">
          <Badge tone={eventStatusBadgeTone(event.status)}>
            {eventStatusLabel(event.status)}
          </Badge>
          <h1 title={event.title} className="ui-m-0 pt-1 line-clamp-2 text-xl font-semibold leading-heading tracking-heading text-text-strong wrap-anywhere sm:text-2xl">
            {event.title}
          </h1>
          <div className="ui-mt-1 line-clamp-1 text-xs text-text-muted tabular-nums" title={schedule}>
            {schedule}
          </div>
          {event.location.online_url ? (
            <div className="truncate text-xs text-text-muted" title={event.location.online_url}>
              Online URL: {event.location.online_url}
            </div>
          ) : null}
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button asChild variant="outline" size="sm">
            <Link to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}>
              <QrCode size={14} aria-hidden="true" /> Check-in
            </Link>
          </Button>
          <Button variant="outline" size="sm" onClick={(e) => onOpenClone(e.currentTarget)}>
            <Copy size={14} aria-hidden="true" /> Duplicate event
          </Button>
          {event.status === "draft" || event.status === "published" ? (
            <Button asChild variant="outline" size="sm">
              <Link to={`/admin/events/${event.id}/edit`}>
                <Edit3 size={14} aria-hidden="true" /> Edit
              </Link>
            </Button>
          ) : null}
          {event.status === "draft" ? (
            <Button size="sm" onClick={onOpenPublish}><Globe size={14} aria-hidden="true" /> Publish</Button>
          ) : null}
          {event.status === "published" ? (
            <Button variant="destructive-outline" size="sm" onClick={onOpenCancel}>
              <XCircle size={14} aria-hidden="true" /> Cancel event
            </Button>
          ) : null}
          <Button variant="destructive-outline" size="sm" onClick={onOpenDelete}>
            <Trash2 size={14} aria-hidden="true" /> Remove event
          </Button>
        </div>
      </div>

      <dl className="ui-mt-2 ui-flex ui-flex-wrap gap-x-4 gap-y-1 text-xs text-text-muted tabular-nums">
        <div className="ui-flex ui-items-center ui-gap-1">
          <dt>Confirmed attendees</dt>
          <dd className="ui-m-0">
            <strong className="text-text-strong">{event.registered_count ?? 0} / {event.capacity}</strong>
            <span className="sr-only"> target</span>
          </dd>
        </div>
        <div className="ui-flex ui-items-center ui-gap-1">
          <dt>Approved speakers</dt>
          <dd className="ui-m-0 font-semibold text-text-strong">
            {event.approved_speaker_count}{event.max_speakers ? ` / ${event.max_speakers}` : ""}
          </dd>
        </div>
        <div className="ui-flex ui-items-center ui-gap-1">
          <dt>Speaker applications</dt>
          <dd className="ui-m-0 font-semibold text-text-strong">
            {event.status === "published" &&
            event.speaker_application_window.enabled &&
            event.speaker_application_window.is_open ? "Open" : "Closed"}
          </dd>
        </div>
      </dl>
      {event.registered_count !== null && event.registered_count > event.capacity ? (
        <Alert tone="warning" className="ui-mt-2">
          Confirmed attendance is above the target capacity.
        </Alert>
      ) : null}
    </Card>
  );
}
