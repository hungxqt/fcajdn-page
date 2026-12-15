import { Link } from "react-router-dom";
import {
  Copy,
  Edit3,
  Globe,
  MonitorSmartphone,
  Printer,
  QrCode,
  Trash2,
  XCircle,
} from "lucide-react";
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
  onOpenBadges,
}: {
  event: EventView;
  onOpenClone: (trigger: HTMLButtonElement) => void;
  onOpenPublish: () => void;
  onOpenDelete: () => void;
  onOpenCancel: () => void;
  onOpenBadges?: () => void;
}) {
  const schedule = `${formatDateRange(event.starts_at, event.ends_at)} · ${formatLocationLabel(event.location)}`;
  const showOnsiteTools = event.status !== "draft" && event.status !== "cancelled";

  return (
    <Card compact>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <Badge tone={eventStatusBadgeTone(event.status)}>
          {eventStatusLabel(event.status)}
        </Badge>

        <div
          role="group"
          aria-label="Event editing and publishing"
          className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"
        >
          {event.status === "draft" ? (
            <Button size="sm" onClick={onOpenPublish}>
              <Globe size={14} aria-hidden="true" /> Publish
            </Button>
          ) : null}
          {event.status === "draft" || event.status === "published" ? (
            <Button asChild variant="outline" size="sm">
              <Link to={`/admin/events/${event.id}/edit`}>
                <Edit3 size={14} aria-hidden="true" /> Edit
              </Link>
            </Button>
          ) : null}
          <Button variant="outline" size="sm" onClick={(e) => onOpenClone(e.currentTarget)}>
            <Copy size={14} aria-hidden="true" /> Duplicate event
          </Button>
        </div>
      </div>

      <div className="ui-mt-2 min-w-0 wrap-anywhere">
        <h1 title={event.title} className="ui-m-0 line-clamp-2 text-xl font-semibold leading-heading tracking-heading text-text-strong wrap-anywhere sm:text-2xl">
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

      <dl className="ui-mt-3 ui-flex ui-flex-wrap gap-x-5 gap-y-1.5 text-xs text-text-muted tabular-nums">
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
        <Alert tone="warning" className="ui-mt-3">
          Confirmed attendance is above the target capacity.
        </Alert>
      ) : null}

      <div className="mt-3 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 border-0 border-t border-solid border-border-hairline pt-3">
        <div
          role="group"
          aria-label="On-site operations"
          className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"
        >
          <span className="mr-1 text-[11px] font-semibold uppercase tracking-wider text-text-muted">
            On-site
          </span>
          <Button asChild variant="outline" size="sm">
            <Link to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}>
              <QrCode size={14} aria-hidden="true" /> Check-in
            </Link>
          </Button>
          {showOnsiteTools ? (
            <>
              <Button asChild variant="outline" size="sm">
                <Link to={`/admin/check-in/kiosk?event=${encodeURIComponent(event.id)}`}>
                  <MonitorSmartphone size={14} aria-hidden="true" /> Kiosk Mode
                </Link>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => onOpenBadges?.()}
              >
                <Printer size={14} aria-hidden="true" /> Print Name Badges
              </Button>
            </>
          ) : null}
        </div>

        <div
          role="group"
          aria-label="Event status actions"
          className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"
        >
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
    </Card>
  );
}
