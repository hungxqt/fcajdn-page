import { createElement } from 'react';
import { Link } from 'react-router-dom';
import { ArrowDown, ArrowRight, MapPin, Users } from 'lucide-react';
import type { EventSummaryView, RecommendedEventItemView } from '@/types/api';
import {
  eventStatusText,
  formatEventDate,
  formatEventTime,
  locationTypeText,
} from '@/lib/eventFormat';
import { formatToneClass, isPastEvent, pastToneClass, venueText } from '@/lib/eventPhase';
import { seatState, seatToneClass } from '@/lib/seatState';
import { RecommendationReasonChips } from './RecommendationReasonChips';

export function EventRowCard({
  event,
  showDate = false,
  headingLevel = 3,
  deferred = false,
  discovery = false,
  recommendationReasons,
}: {
  event: EventSummaryView;
  showDate?: boolean;
  headingLevel?: 3 | 4;
  deferred?: boolean;
  discovery?: boolean;
  recommendationReasons?: RecommendedEventItemView['reasons'];
}) {
  const past = isPastEvent(event);
  const seats = past
    ? { text: event.status === 'cancelled' ? eventStatusText('cancelled') : 'Ended', tone: 'neutral' as const }
    : seatState(event);

  return (
    <li className={deferred ? 'list-none wave5-deferred-card' : 'list-none'}>
      <Link
        to={`/events/${event.id}`}
        data-phase={past ? 'past' : 'upcoming'}
        className="group grid min-w-0 grid-cols-1 ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 text-text-default shadow-card transition-colors duration-instant hover:bg-surface-muted focus-visible:outline-hidden focus-visible:shadow-focus active:bg-surface-hover md:grid-cols-4 md:p-7 motion-reduce:transition-none"
      >
        <div className="grid grid-cols-1 ui-gap-4 min-w-0 md:col-span-3 lg:grid-cols-12">
        <div className="ui-flex ui-flex-col ui-gap-3 min-w-0 lg:col-span-8">
          {showDate ? (
            <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted tabular-nums md:hidden">
              {formatEventDate(event.starts_at)}
            </p>
          ) : null}
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs font-medium" data-slot="event-tags">
            <span
              className={`rounded-lg border border-solid px-3 py-1 ${past ? pastToneClass : formatToneClass[event.location.type]}`}
              data-slot="event-location-type"
              data-format={event.location.type}
            >
              {locationTypeText(event.location.type)}
            </span>
            {event.speaker_application_window.is_open && !past ? (
              <span className="rounded-lg border border-dashed border-border-default bg-surface-base px-3 py-1 text-text-default" data-slot="event-cfp-status">
                {discovery ? 'Accepting talk proposals' : 'CFP open'}
              </span>
            ) : null}
          </div>
          {createElement(
            `h${headingLevel}`,
            {
              className: `ui-m-0 text-balance text-lg font-semibold leading-heading tracking-heading md:text-2xl ${past ? 'text-text-muted' : 'text-text-strong'}`,
            },
            event.title,
          )}
          <span
            className={`ui-flex ui-items-start ui-gap-2 min-w-0 text-base font-medium ${past ? 'text-text-muted' : 'text-text-strong'}`}
            data-slot="event-location"
          >
            <MapPin className="size-ext-16 shrink-0 pt-1" aria-hidden="true" />
            <span className="min-w-0 break-words">{venueText(event.location)}</span>
          </span>
          {recommendationReasons?.length ? <RecommendationReasonChips reasons={recommendationReasons} /> : null}
        </div>
        <div className="ui-flex min-w-0 self-center lg:col-span-4 lg:justify-end">
            <div className={`event-time-well ${past ? 'event-time-well-past' : ''}`} data-slot="event-time">
              <span className="event-time-zone font-mono text-xs uppercase tracking-heading">GMT+7</span>
              <span className="font-mono text-base font-semibold tabular-nums">
                <span className="sr-only">Starts </span>{formatEventTime(event.starts_at)}
              </span>
              <ArrowDown className="event-time-sep size-ext-16" aria-hidden="true" />
              <span className="font-mono text-base font-semibold tabular-nums">
                <span className="sr-only">Ends </span>{formatEventTime(event.ends_at)}
              </span>
            </div>
        </div>
        </div>

        <div className="ui-flex ui-flex-col ui-gap-2 min-w-0 border-0 border-t border-solid border-border-hairline pt-4 md:justify-center md:border-t-0 md:border-l md:pt-0 md:pl-6">
          <span
            className={`ui-flex ui-items-center ui-gap-2 self-start rounded-lg border border-solid px-3 py-1 text-sm font-semibold ${seatToneClass[seats.tone]}`}
            data-slot="event-availability"
            data-tone={seats.tone}
          >
            <Users className="size-ext-16 shrink-0" aria-hidden="true" />
            {discovery && !past && event.status === 'published' && event.registration_window?.is_open
              ? 'Attendee applications open' : seats.text}
          </span>
          <span className="ui-flex ui-items-center ui-gap-1 text-sm font-medium text-text-strong" data-slot="event-detail-link">
            View details <ArrowRight className="size-ext-16 transition-transform duration-instant group-hover:translate-x-1 motion-reduce:transition-none" aria-hidden="true" />
          </span>
          <span className="sr-only">{event.registered_count}/{event.capacity} spots confirmed</span>
        </div>
      </Link>
    </li>
  );
}
