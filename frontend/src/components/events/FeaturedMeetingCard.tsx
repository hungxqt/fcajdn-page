import { Link } from 'react-router-dom';
import { ArrowRight, MapPin, Users } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import { seatState, seatToneClass } from '@/lib/seatState';
import { formatEventCardDate, formatEventTime, locationTypeText } from '@/lib/eventFormat';
import { formatToneClass, venueText } from '@/lib/eventPhase';
import { Button } from '@/components/ui/Button';
import { EventBannerImage } from './EventBannerImage';

/** Compact card for the next meeting: cover image, date and time first, title, place, seats and one action. */
export function FeaturedMeetingCard({ event }: { event: EventSummaryView }) {
  const date = formatEventCardDate(event.starts_at);
  const seats = seatState(event);
  const canRegister = event.status === 'published' && seats.tone !== 'error';

  return (
    <article
      aria-labelledby="featured-meeting-title"
      className="grid grid-cols-1 overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base shadow-card md:grid-cols-2"
      data-slot="featured-meeting"
    >
      <div className="relative bg-surface-inverse" data-slot="featured-meeting-media">
        {event.banner ? (
          <EventBannerImage banner={event.banner} eventTitle={event.title} eventStatus={event.status} decorative className="h-full" />
        ) : (
          <img className="featured-meeting-fallback" src="/media/hero-poster.jpg" alt="" aria-hidden="true" loading="lazy" decoding="async" />
        )}
      </div>

      <div className="ui-flex ui-flex-col ui-justify-center ui-gap-4 p-6 md:p-7">
        <div className="grid grid-cols-1 ui-gap-3 sm:grid-cols-2">
          <div className="ui-flex ui-flex-col ui-gap-1 min-w-0" data-slot="event-date-block">
            <span className="text-xs font-medium uppercase tracking-heading text-text-muted">
              Next event{date.weekday ? ` · ${date.weekday}` : ''}
            </span>
            <span className="text-3xl font-semibold leading-heading tracking-heading text-text-strong tabular-nums">
              {date.monthDay}{date.year ? `, ${date.year}` : ''}
            </span>
            <span className="event-time-range registration-time ui-flex ui-items-center ui-gap-2 self-start font-mono text-sm font-semibold tabular-nums" data-slot="event-time">
              <span><span className="sr-only">Starts </span>{formatEventTime(event.starts_at)}</span>
              <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
              <span><span className="sr-only">Ends </span>{formatEventTime(event.ends_at)}</span>
              <span className="text-xs font-normal text-text-muted">GMT+7</span>
            </span>
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-start ui-gap-2 min-w-0 content-start sm:justify-end" data-slot="featured-meeting-meta">
            <span
              className={`rounded-lg border border-solid px-3 py-1 text-sm font-medium ${formatToneClass[event.location.type]}`}
              data-slot="event-location-type"
              data-format={event.location.type}
            >
              {locationTypeText(event.location.type)}
            </span>
            <span
              className={`ui-flex ui-items-center ui-gap-1 rounded-lg border border-solid px-3 py-1 text-sm font-medium ${seatToneClass[seats.tone]}`}
              data-slot="event-availability"
              data-tone={seats.tone}
            >
              <Users className="size-ext-16 shrink-0" aria-hidden="true" />
              {seats.text}
            </span>
          </div>
        </div>

        <h3 id="featured-meeting-title" className="ui-m-0 text-balance text-2xl font-semibold leading-heading tracking-heading text-text-strong">
          {event.title}
        </h3>

        {event.location.type !== 'online' ? (
          <span className="ui-flex ui-items-start ui-gap-2 min-w-0 text-sm font-medium text-text-strong" data-slot="event-location">
            <MapPin className="size-ext-16 shrink-0" aria-hidden="true" />
            <span className="min-w-0 break-words">{venueText(event.location)}</span>
          </span>
        ) : null}

        <Button asChild size="lg" className="w-full">
          <Link to={`/events/${event.id}`}>
            <span className="text-text-inverse" data-slot="button-label">{canRegister ? 'Register now' : 'View event'}</span>
          </Link>
        </Button>
      </div>
    </article>
  );
}
