import type { ReactNode } from 'react';
import { ArrowRight, CalendarDays, MapPin } from 'lucide-react';
import { Card } from '../ui/Card';
import { formatEventDateTime } from '../../lib/format';
import { eventDateKey, formatEventCardDate, formatEventTime, locationTypeText } from '../../lib/eventFormat';
import { formatToneClass, isPastEvent, pastToneClass } from '../../lib/eventPhase';
import type { EventView } from '../../types/api';

/** "Friday, Dec 11, 2026" in Vietnam time. */
function formatLongDate(value: string): string {
  const date = formatEventCardDate(value);
  return [date.weekday, [date.monthDay, date.year].filter(Boolean).join(', ')].filter(Boolean).join(', ');
}

function canViewOnlineUrl(event: EventView): boolean {
  const participations = [event.viewer?.attendee_participation, event.viewer?.speaker_participation, event.viewer?.participation].filter(Boolean);
  return Boolean(
    event.viewer?.can_manage ||
    participations.some((participation) => (participation?.type === 'attendee' && participation.status === 'registered') || (participation?.type === 'speaker' && participation.status === 'approved')),
  );
}

function eventLocationLabelForViewer(event: EventView): string {
  const { location } = event;
  const canViewOnline = canViewOnlineUrl(event);
  if (location.type === 'online') {
    return canViewOnline && location.online_url ? 'Online' : 'Online — link available after approval';
  }
  return [location.venue_name, location.venue_address].filter(Boolean).join(' · ') || 'Location to be announced';
}

interface EventActionCardProps {
  event: EventView;
  children: ReactNode;
}

export function EventActionCard({ event, children }: EventActionCardProps) {
  const multiDay = eventDateKey(event.starts_at) !== eventDateKey(event.ends_at);
  return (
    <Card className="ui-flex ui-flex-col ui-gap-6 p-6" data-slot="event-action-card">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <h2 className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          Join event
        </h2>
        <span
          className={`rounded-lg border border-solid px-3 py-1 text-xs font-medium ${isPastEvent(event) ? pastToneClass : formatToneClass[event.location.type]}`}
          data-slot="event-location-type"
          data-format={event.location.type}
        >
          {locationTypeText(event.location.type)}
        </span>
      </div>

      <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-4 text-sm">
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-gap-3">
          <CalendarDays className="ui-mt-2 size-ext-16" aria-hidden="true" />
          <div>
            <dt className="font-medium text-text-strong">Date</dt>
            <dd className="ui-m-0 text-text-strong">
              {formatLongDate(event.starts_at)}
              {multiDay ? <> – {formatLongDate(event.ends_at)}</> : null}
            </dd>
          </div>
        </div>
        <div className={`event-time-range ${isPastEvent(event) ? 'event-time-well-past' : ''}`} data-slot="event-time">
          <dt className="sr-only">Time</dt>
          <dd className="ui-m-0 ui-flex ui-flex-col ui-gap-2">
            <span className="font-mono text-xs uppercase tracking-heading">Time · GMT+7</span>
            <span className="ui-flex ui-items-center ui-justify-between ui-gap-3">
              <span className="ui-flex ui-flex-col ui-gap-1">
                <span className="text-xs text-text-muted">Starts</span>
                <span className="font-mono text-lg font-semibold tabular-nums">{formatEventTime(event.starts_at)}</span>
              </span>
              <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
              <span className="ui-flex ui-flex-col ui-gap-1 text-right">
                <span className="text-xs text-text-muted">Ends</span>
                <span className="font-mono text-lg font-semibold tabular-nums">{formatEventTime(event.ends_at)}</span>
              </span>
            </span>
          </dd>
        </div>
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-gap-3">
          <MapPin className="ui-mt-2 size-ext-16" aria-hidden="true" />
          <div>
            <dt className="font-medium text-text-strong">Location</dt>
            <dd className="ui-m-0 break-words text-text-muted">{eventLocationLabelForViewer(event)}</dd>
            {event.location.online_url && canViewOnlineUrl(event) ? (
              <a
                className="ui-mt-2 ui-flex min-h-8 ui-items-center rounded-sm font-medium underline underline-offset-4 focus-visible:shadow-focus"
                href={event.location.online_url}
                target="_blank"
                rel="noreferrer"
              >
                Online event link
              </a>
            ) : null}
          </div>
        </div>
      </dl>

      {(event.registration_opens_at || event.registration_closes_at) ? (
        <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-2 border-t border-border-hairline pt-4 text-sm">
          {event.registration_opens_at ? <div className="ui-flex ui-justify-between ui-gap-3"><dt className="text-text-muted">Registration opens</dt><dd className="ui-m-0 font-mono tabular-nums">{formatEventDateTime(event.registration_opens_at)}</dd></div> : null}
          {event.registration_closes_at ? <div className="ui-flex ui-justify-between ui-gap-3"><dt className="text-text-muted">Registration deadline</dt><dd className="ui-m-0 font-mono tabular-nums">{formatEventDateTime(event.registration_closes_at)}</dd></div> : null}
          <div className="ui-flex ui-justify-between ui-gap-3"><dt className="text-text-muted">Target capacity</dt><dd className="ui-m-0 font-mono tabular-nums">{event.capacity}</dd></div>
        </dl>
      ) : null}
      <div className="ui-flex ui-flex-col ui-gap-3 border-t border-border-hairline pt-6">{children}</div>
    </Card>
  );
}
