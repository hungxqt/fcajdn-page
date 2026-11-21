import { Link } from 'react-router-dom';
import { ArrowRight, Clock, MapPin, Users } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import { seatState, seatToneClass } from '@/lib/seatState';
import {
  formatEventCardDate,
  formatEventLocation,
  formatEventTimeRange,
  locationTypeText,
} from '@/lib/eventFormat';

/** Homepage event card: date and time first, then title, location and seat availability. */
export function EventGridCard({ event }: { event: EventSummaryView }) {
  const date = formatEventCardDate(event.starts_at);
  const seats = seatState(event);
  return (
    <li className="list-none min-w-0">
      <Link
        to={`/events/${event.id}`}
        className="group ui-flex ui-flex-col h-full min-w-0 box-border rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover md:p-6 motion-reduce:transition-none"
        data-slot="event-grid-card"
      >
        <div className="ui-flex ui-flex-col ui-gap-1 pb-4 border-0 border-b border-solid border-border-hairline" data-slot="event-date-block">
          <span className="text-xs font-medium uppercase tracking-heading text-text-muted">
            {date.weekday}{date.year ? ` · ${date.year}` : ''}
          </span>
          <span className="text-3xl font-semibold leading-heading tracking-heading text-text-strong tabular-nums">
            {date.monthDay}
          </span>
          <span className="ui-flex ui-items-center ui-gap-2 text-base font-medium text-text-strong tabular-nums" data-slot="event-time">
            <Clock className="size-ext-16 shrink-0" aria-hidden="true" />
            {formatEventTimeRange(event.starts_at, event.ends_at)} GMT+7
          </span>
        </div>

        <h3 className="ui-m-0 pt-4 text-balance text-xl font-semibold leading-heading tracking-heading text-text-strong md:text-2xl">
          {event.title}
        </h3>

        <div className="ui-flex ui-flex-col ui-gap-2 pt-3 pb-5 text-sm text-text-muted">
          <span className="ui-flex ui-items-start ui-gap-2 min-w-0" data-slot="event-location">
            <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
            <span className="min-w-0 break-words">{formatEventLocation(event.location)}</span>
          </span>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs font-medium" data-slot="event-tags">
            <span className="rounded-lg border border-solid border-border-hairline bg-surface-muted px-3 py-1" data-slot="event-location-type">
              {locationTypeText(event.location.type)}
            </span>
            {event.speaker_application_window.is_open ? (
              <span className="rounded-lg border border-dashed border-border-default bg-surface-base px-3 py-1 text-text-default" data-slot="event-cfp-status">
                CFP open
              </span>
            ) : null}
          </div>
        </div>

        <div className="ui-flex ui-items-center ui-justify-between ui-gap-3 mt-auto">
          <span
            className={`ui-flex ui-items-center ui-gap-1 rounded-lg border border-solid px-3 py-1 text-sm font-medium ${seatToneClass[seats.tone]}`}
            data-slot="event-availability"
            data-tone={seats.tone}
          >
            <Users className="size-ext-16 shrink-0" aria-hidden="true" />
            {seats.text}
          </span>
          <span className="ui-flex ui-items-center ui-gap-1 text-sm font-medium text-text-strong" data-slot="event-detail-link">
            View details <ArrowRight className="size-ext-16 transition-transform duration-instant group-hover:translate-x-1 motion-reduce:transition-none" aria-hidden="true" />
          </span>
        </div>
      </Link>
    </li>
  );
}
