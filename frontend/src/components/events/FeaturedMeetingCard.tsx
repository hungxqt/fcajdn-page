import { useState } from 'react';
import { Link } from 'react-router-dom';
import { ArrowRight, CalendarDays, Clock, MapPin, Users } from 'lucide-react';
import type { EventSummaryView, EventViewerView } from '@/types/api';
import { seatState, seatToneClass } from '@/lib/seatState';
import { featuredAction } from '@/lib/featuredAction';
import { formatEventCardDate, formatEventTime, locationTypeText } from '@/lib/eventFormat';
import { formatToneClass, venueText } from '@/lib/eventPhase';
import { isSafeSameOriginApiUrl } from '@/lib/avatarCache';
import { Button } from '@/components/ui/Button';

const FALLBACK_COVER = '/media/featured-event.png';

/** The event's own cover image (UX-06); the default artwork only when there is none or it fails. */
function FeaturedCover({ event }: { event: EventSummaryView }) {
  const bannerUrl = event.banner?.url && isSafeSameOriginApiUrl(event.banner.url) ? event.banner.url : null;
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const src = bannerUrl && failedUrl !== bannerUrl ? bannerUrl : FALLBACK_COVER;
  return (
    <img
      className="featured-meeting-fallback"
      src={src}
      alt=""
      aria-hidden="true"
      decoding="async"
      data-cover={src === FALLBACK_COVER ? 'fallback' : 'event'}
      onError={() => { if (src === bannerUrl) setFailedUrl(bannerUrl); }}
    />
  );
}

/** Compact card for the next meeting: cover image, title first, then date, time and place, seats and one action. */
export function FeaturedMeetingCard({ event, viewer }: { event: EventSummaryView; viewer?: EventViewerView | null }) {
  const date = formatEventCardDate(event.starts_at);
  const seats = seatState(event);
  const action = featuredAction(event, viewer);

  return (
    <article
      aria-labelledby="featured-meeting-title"
      className="grid grid-cols-1 overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-base shadow-card md:grid-cols-2"
      data-slot="featured-meeting"
    >
      <div className="theme-stage relative bg-surface-inverse" data-slot="featured-meeting-media">
        <FeaturedCover key={event.banner?.url ?? 'fallback'} event={event} />
      </div>

      <div className="ui-flex ui-flex-col ui-justify-center ui-gap-5 p-6 md:p-7">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2" data-slot="featured-meeting-meta">
          <span className="text-xs font-semibold uppercase tracking-heading text-text-muted">Next event</span>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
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

        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-4 min-w-0" data-slot="event-date-block">
          <span className="ui-flex ui-items-center ui-gap-2 text-lg font-semibold tabular-nums text-text-strong">
            <CalendarDays className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
            {date.weekday ? `${date.weekday}, ` : ''}
            {date.monthDay}
            {date.year ? `, ${date.year}` : ''}
          </span>
          <span className="event-time-range ui-flex ui-items-center ui-gap-2 font-mono text-xs font-semibold tabular-nums" data-slot="event-time">
            <Clock className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
            <span><span className="sr-only">Starts </span>{formatEventTime(event.starts_at)}</span>
            <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
            <span><span className="sr-only">Ends </span>{formatEventTime(event.ends_at)}</span>
          </span>
          {event.location.type !== 'online' ? (
            <span className="ui-flex basis-full ui-items-start ui-gap-2 min-w-0 text-sm font-medium text-text-strong" data-slot="event-location">
              <MapPin className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
              <span className="min-w-0 break-words">{venueText(event.location)}</span>
            </span>
          ) : null}
        </div>

        <Button asChild size="lg" className="w-full">
          <Link to={`/events/${event.id}`}>
            <span className="text-text-inverse" data-slot="button-label">{action.label}</span>
          </Link>
        </Button>
      </div>
    </article>
  );
}
