import { Link } from 'react-router-dom';
import { ArrowRight, MapPin, Users } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import { seatState, seatToneClass } from '@/lib/seatState';
import { formatEventCardDate, formatEventTime, locationTypeText } from '@/lib/eventFormat';
import { formatToneClass, isPastEvent, pastToneClass, venueText } from '@/lib/eventPhase';

/** Homepage event card, same language as the /events cards: date block, format tag top right, time well, venue, seats. */
export function EventGridCard({ event }: { event: EventSummaryView }) {
  const date = formatEventCardDate(event.starts_at);
  const past = isPastEvent(event);
  const seats = past ? { text: 'Ended', tone: 'neutral' as const } : seatState(event);

  return (
    <li className="list-none min-w-0">
      <Link
        to={`/events/${event.id}`}
        data-phase={past ? 'past' : 'upcoming'}
        className="group ui-flex ui-flex-col ui-gap-4 h-full min-w-0 box-border rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover md:p-6 motion-reduce:transition-none"
        data-slot="event-grid-card"
      >
        <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
          <div
            className="event-date-heading ui-flex ui-flex-col ui-gap-1 pt-2"
            data-phase={past ? 'past' : 'upcoming'}
            data-format={event.location.type}
            data-slot="event-date-block"
          >
            <span className="event-date-weekday font-mono text-xs font-semibold uppercase tracking-heading">
              {date.weekday}{date.year ? ` · ${date.year}` : ''}
            </span>
            <span className="text-3xl font-semibold leading-heading tracking-heading tabular-nums">{date.monthDay}</span>
          </div>
          <span
            className={`shrink-0 rounded-lg border border-solid px-3 py-1 text-xs font-medium ${past ? pastToneClass : formatToneClass[event.location.type]}`}
            data-slot="event-location-type"
            data-format={event.location.type}
          >
            {locationTypeText(event.location.type)}
          </span>
        </div>

        <span
          className={`event-time-range registration-time ui-flex ui-items-center ui-gap-2 self-start font-mono text-sm font-semibold tabular-nums ${past ? 'event-time-well-past' : ''}`}
          data-slot="event-time"
        >
          <span><span className="sr-only">Starts </span>{formatEventTime(event.starts_at)}</span>
          <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
          <span><span className="sr-only">Ends </span>{formatEventTime(event.ends_at)}</span>
          <span className="text-xs font-normal text-text-muted">GMT+7</span>
        </span>

        <h3 className={`ui-m-0 text-balance text-xl font-semibold leading-heading tracking-heading md:text-2xl ${past ? 'text-text-muted' : 'text-text-strong'}`}>
          {event.title}
        </h3>

        <span className={`ui-flex ui-items-start ui-gap-2 min-w-0 text-sm font-medium ${past ? 'text-text-muted' : 'text-text-strong'}`} data-slot="event-location">
          <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
          <span className="min-w-0 break-words">{venueText(event.location)}</span>
        </span>

        <div className="ui-flex ui-items-center ui-justify-between ui-gap-3 mt-auto">
          <span
            className={`ui-flex ui-items-center ui-gap-1 rounded-lg border border-solid px-3 py-1 text-sm font-semibold ${seatToneClass[seats.tone]}`}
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
