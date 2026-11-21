import { Link } from 'react-router-dom';
import { ArrowRight, CalendarClock, MapPin, Users } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import {
  eventStatusText,
  formatEventDate,
  formatEventLocation,
  formatEventTimeRange,
  locationTypeText,
} from '@/lib/eventFormat';

function availabilityText(event: EventSummaryView): string {
  if (event.status !== 'published') return eventStatusText(event.status);
  if (event.seats_remaining > 0) return `${event.seats_remaining} spots remaining`;
  if (event.registration_window?.waitlist_available) return 'Waitlist open';
  return 'Full';
}

/** Compact vertical event card for the homepage grid (max three per row). */
export function EventGridCard({ event }: { event: EventSummaryView }) {
  return (
    <li className="list-none min-w-0">
      <Link
        to={`/events/${event.id}`}
        className="group ui-flex ui-flex-col ui-gap-4 h-full min-w-0 box-border rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover motion-reduce:transition-none"
        data-slot="event-grid-card"
      >
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs font-medium text-text-muted" data-slot="event-tags">
          <span className="rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-1" data-slot="event-location-type">
            {locationTypeText(event.location.type)}
          </span>
          {event.speaker_application_window.is_open ? (
            <span className="rounded-lg border border-dashed border-border-default bg-surface-base px-3 py-1 text-text-default" data-slot="event-cfp-status">
              CFP open
            </span>
          ) : null}
        </div>
        <h3 className="ui-m-0 text-balance text-lg font-semibold leading-heading tracking-heading text-text-strong">
          {event.title}
        </h3>
        <div className="ui-flex ui-flex-col ui-gap-2 text-sm text-text-muted">
          <span className="ui-flex ui-items-start ui-gap-2 min-w-0 tabular-nums" data-slot="event-time">
            <CalendarClock className="size-ext-16 shrink-0" aria-hidden="true" />
            <span>
              {formatEventDate(event.starts_at)} · {formatEventTimeRange(event.starts_at, event.ends_at)} GMT+7
            </span>
          </span>
          <span className="ui-flex ui-items-start ui-gap-2 min-w-0" data-slot="event-location">
            <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
            <span className="min-w-0 break-words">{formatEventLocation(event.location)}</span>
          </span>
          <span className="ui-flex ui-items-center ui-gap-2" data-slot="event-availability">
            <Users className="size-ext-16 shrink-0" aria-hidden="true" />
            {availabilityText(event)}
          </span>
        </div>
        <span className="ui-flex ui-items-center ui-gap-1 mt-auto pt-2 text-sm font-medium text-text-strong" data-slot="event-detail-link">
          View details <ArrowRight className="size-ext-16 transition-transform duration-instant group-hover:translate-x-1 motion-reduce:transition-none" aria-hidden="true" />
        </span>
      </Link>
    </li>
  );
}
