import { createElement } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, CalendarClock, CircleCheck, CircleX, MapPin } from 'lucide-react';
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

export function EventRowCard({
  event,
  showDate = false,
  headingLevel = 3,
}: {
  event: EventSummaryView;
  showDate?: boolean;
  headingLevel?: 3 | 4;
}) {
  const StatusIcon = event.status === 'cancelled' ? CircleX : event.status === 'completed' ? CircleCheck : CalendarClock;
  return (
    <li className="list-none">
      <Link
        to={`/events/${event.id}`}
        className="group grid min-w-0 grid-cols-1 ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover md:grid-cols-4 md:p-7 motion-reduce:transition-none"
      >
        <div className="min-w-0 md:col-span-3">
          {showDate ? (
            <p className="ui-m-0 ui-mb-2 font-mono text-xs font-medium uppercase tracking-heading text-text-muted tabular-nums md:hidden">
              {formatEventDate(event.starts_at)} · {formatEventTimeRange(event.starts_at, event.ends_at)}
            </p>
          ) : null}
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs font-medium text-text-muted" data-slot="event-tags">
            <span className="ui-flex ui-items-center ui-gap-1 rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-1" data-slot="event-location-type">
              {locationTypeText(event.location.type)}
            </span>
            {event.speaker_application_window.is_open ? (
              <span className="ui-flex ui-items-center rounded-lg border border-dashed border-border-default bg-surface-base px-3 py-1 text-text-default" data-slot="event-cfp-status">
                CFP open
              </span>
            ) : null}
          </div>
          {createElement(
            `h${headingLevel}`,
            {
              className: 'ui-m-0 pt-3 text-balance text-lg font-semibold leading-heading tracking-heading text-text-strong md:text-2xl',
            },
            event.title,
          )}
          <div className="grid ui-gap-2 pt-4 text-sm text-text-muted sm:grid-cols-2">
            <span className="ui-flex ui-items-start ui-gap-2 min-w-0 font-mono tabular-nums" data-slot="event-time">
              <CalendarClock className="size-ext-16 shrink-0" aria-hidden="true" />
              <span>{formatEventTimeRange(event.starts_at, event.ends_at)} GMT+7</span>
            </span>
            <span className="ui-flex ui-items-start ui-gap-2 min-w-0" data-slot="event-location">
              <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
              <span className="min-w-0 break-words">{formatEventLocation(event.location)}</span>
            </span>
          </div>
        </div>
        <div className="grid min-w-0 grid-cols-2 ui-gap-4 border-0 border-t border-solid border-border-hairline pt-4 md:min-w-ext-64 md:grid-cols-1 md:border-t-0 md:border-l md:py-2 md:pl-6">
          <span className="ui-flex ui-items-center ui-gap-2 whitespace-nowrap text-sm font-medium text-text-default md:justify-self-end" data-slot="event-availability">
            <StatusIcon className="size-ext-16 shrink-0" aria-hidden="true" />
            {availabilityText(event)}
          </span>
          <span className="ui-flex ui-items-center ui-gap-1 justify-self-end text-sm font-medium text-text-strong" data-slot="event-detail-link">
            View details <ArrowRight className="size-ext-16 transition-transform duration-instant group-hover:translate-x-1 motion-reduce:transition-none" aria-hidden="true" />
          </span>
          <span className="sr-only">{event.registered_count}/{event.capacity} spots confirmed</span>
        </div>
      </Link>
    </li>
  );
}
