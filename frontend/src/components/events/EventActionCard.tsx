import { useEffect, useRef, useState, type ComponentType, type ReactNode } from 'react';
import { CalendarDays, Check, Clock, Copy, ExternalLink, MapPin, MonitorPlay, Users } from 'lucide-react';
import { Card } from '../ui/Card';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '../ui/shadcn/tooltip';
import { CapacityMeter } from './CapacityMeter';
import { formatDateAtTime, formatEventSchedule, locationTypeText } from '../../lib/eventFormat';
import type { EventTimeline } from '../../lib/eventLifecycle';
import { formatToneClass, pastToneClass } from '../../lib/eventPhase';
import { canViewOnlineUrl } from '../../lib/onlineAccess';
import { mapsSearchUrl, ticketVenue } from '../../lib/ticketVenue';
import type { EventView } from '../../types/api';

/** The card title for each phase: registration first, then access on the day, then a record. */
function eventActionCardTitle(timeline: EventTimeline): string {
  switch (timeline.phase) {
    case 'draft':
    case 'upcoming':
      return 'Event registration';
    case 'live':
      return 'Event access';
    default:
      return 'Event details';
  }
}

function DetailRow({ icon: Icon, term, children }: { icon: ComponentType<{ className?: string }>; term: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-items-start ui-gap-3">
      <Icon className="mt-0-5 size-ext-16 text-text-muted" aria-hidden="true" />
      <div className="min-w-0">
        <dt className="sr-only">{term}</dt>
        <dd className="ui-m-0 ui-flex ui-flex-col ui-gap-1">{children}</dd>
      </div>
    </div>
  );
}

/** `View on map` link and a copy button for the venue of an in-person or hybrid event. */
function VenueActions({ query, venueName }: { query: string; venueName: string }) {
  const [copyState, setCopyState] = useState<'idle' | 'done' | 'error'>('idle');
  const timer = useRef<number | null>(null);
  useEffect(() => () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
  }, []);

  const copyAddress = async () => {
    try {
      await navigator.clipboard.writeText(query);
      setCopyState('done');
      if (timer.current !== null) window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopyState('idle'), 3000);
    } catch {
      setCopyState('error');
    }
  };
  const copyLabel = copyState === 'done' ? 'Address copied' : 'Copy address';

  return (
    <div className="ui-flex ui-flex-col ui-gap-1" data-slot="event-venue-actions">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        <a
          href={mapsSearchUrl(query)}
          target="_blank"
          rel="noopener noreferrer"
          aria-label={`View ${venueName} on map (opens in a new tab)`}
          className="ui-inline-flex ui-touch-target ui-items-center ui-gap-1 rounded-sm text-sm font-medium text-text-strong underline underline-offset-4 hover:text-text-default focus-visible:shadow-focus focus-visible:outline-hidden"
        >
          View on map
          <ExternalLink className="size-ext-16" aria-hidden="true" />
        </a>
        <TooltipProvider>
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                aria-label={copyLabel}
                onClick={() => void copyAddress()}
                className="ui-inline-flex ui-touch-target ui-items-center ui-justify-center rounded-lg border-0 bg-transparent p-0 text-text-muted transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus focus-visible:outline-hidden active:bg-surface-hover motion-reduce:transition-none"
              >
                {copyState === 'done' ? <Check className="size-ext-16" aria-hidden="true" /> : <Copy className="size-ext-16" aria-hidden="true" />}
              </button>
            </TooltipTrigger>
            <TooltipContent>{copyLabel}</TooltipContent>
          </Tooltip>
        </TooltipProvider>
      </div>
      <div role="status" aria-live="polite" className="text-xs text-text-muted empty:hidden">
        {copyState === 'done'
          ? 'Address copied.'
          : copyState === 'error'
            ? 'Could not copy automatically. Select the address and copy it manually.'
            : ''}
      </div>
    </div>
  );
}

/** Registration line for the upcoming phase: when it opens, or when it closes or closed. */
function RegistrationDetails({ timeline }: { timeline: EventTimeline }) {
  const closes = formatDateAtTime(timeline.registrationClosesAt);
  if (timeline.registration === 'not_open' && timeline.registrationOpensAt) {
    return (
      <>
        <span className="font-medium text-text-strong">Registration opens {formatDateAtTime(timeline.registrationOpensAt)}</span>
        <span className="text-text-muted">Registration closes {closes}</span>
      </>
    );
  }
  if (timeline.registration === 'open') {
    return <span className="font-medium text-text-strong">Registration closes {closes}</span>;
  }
  return <span className="text-text-muted">Registration closed {closes}</span>;
}

interface EventActionCardProps {
  event: EventView;
  timeline: EventTimeline;
  /** The participation actions and statuses, separated from the details by a rule. */
  children?: ReactNode;
}

/**
 * Event details in the sidebar: format, date, time and zone, location, spots remaining and the
 * registration deadline, then the actions. Rows that no longer apply drop out.
 */
export function EventActionCard({ event, timeline, children }: EventActionCardProps) {
  const schedule = formatEventSchedule(event.starts_at, event.ends_at);
  const finished = timeline.ended || timeline.phase === 'cancelled';
  const beforeStart = timeline.phase === 'upcoming' || timeline.phase === 'draft';
  // Public viewers see spots only while registration has not closed (the backend sends them under
  // the same rule), so a count never suggests a seat is still on offer. Admins keep their numbers
  // until the start.
  const adminNumbers = typeof event.registered_count === 'number';
  const showSeats = typeof event.seats_remaining === 'number'
    && (adminNumbers ? beforeStart : timeline.phase === 'upcoming' && timeline.registration !== 'closed');
  const { location } = event;
  const venue = ticketVenue(location);
  const usesVenue = location.type !== 'online';
  const usesOnline = location.type !== 'in_person';
  const canViewOnline = canViewOnlineUrl(event);
  const onlineUrl = canViewOnline ? location.online_url : null;
  // During the live window the joining link moves into the actions as the main button.
  const onlineHref = !finished && !timeline.liveWindowOpen ? onlineUrl : null;

  return (
    <Card className="ui-flex ui-flex-col ui-gap-6 p-6" data-slot="event-action-card">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <h2 id="event-action-card-title" className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          {eventActionCardTitle(timeline)}
        </h2>
        <span
          className={`rounded-lg border border-solid px-3 py-1 text-xs font-medium ${finished ? pastToneClass : formatToneClass[location.type]}`}
          data-slot="event-location-type"
          data-format={location.type}
        >
          {locationTypeText(location.type)}
        </span>
      </div>

      <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-4 text-sm">
        <DetailRow icon={CalendarDays} term="Date and time">
          <span className="text-base font-semibold text-text-strong" data-slot="event-date">{schedule.date}</span>
          <span className="tabular-nums text-text-muted" data-slot="event-time">{schedule.time}</span>
        </DetailRow>

        {usesVenue ? (
          <DetailRow icon={MapPin} term="Venue">
            {venue?.name ? <span className="break-words font-medium text-text-strong">{venue.name}</span> : null}
            {venue?.address ? (
              <span className="break-words text-text-muted">{venue.address}</span>
            ) : (
              <span className="text-text-muted">Address unavailable.</span>
            )}
            {venue?.address && !finished ? <VenueActions key={venue.query} query={venue.query} venueName={venue.name || venue.address} /> : null}
          </DetailRow>
        ) : null}

        {usesOnline ? (
          <DetailRow icon={MonitorPlay} term="Online access">
            <span className="font-medium text-text-strong">Online</span>
            {finished ? null : onlineHref ? (
              <a
                href={onlineHref}
                target="_blank"
                rel="noopener noreferrer"
                className="ui-inline-flex ui-touch-target w-fit ui-items-center ui-gap-1 rounded-sm font-medium text-text-strong underline underline-offset-4 hover:text-text-default focus-visible:shadow-focus focus-visible:outline-hidden"
              >
                Online event link
                <ExternalLink className="size-ext-16" aria-hidden="true" />
              </a>
            ) : onlineUrl ? null : (
              <span className="text-text-muted">
                {canViewOnline ? 'Meeting link unavailable.' : 'Meeting link available to approved participants when provided.'}
              </span>
            )}
          </DetailRow>
        ) : null}

        {showSeats ? (
          <DetailRow icon={Users} term="Availability">
            <CapacityMeter event={event} />
          </DetailRow>
        ) : null}

        {timeline.phase === 'upcoming' ? (
          <DetailRow icon={Clock} term="Registration deadline">
            <RegistrationDetails timeline={timeline} />
          </DetailRow>
        ) : null}
      </dl>

      {children ? (
        <div className="ui-flex ui-flex-col ui-gap-3 border-0 border-t border-solid border-border-hairline pt-6" data-slot="event-action-card-actions">
          {children}
        </div>
      ) : null}
    </Card>
  );
}
