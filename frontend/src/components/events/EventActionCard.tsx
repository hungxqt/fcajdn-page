import { useEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowRight, CalendarDays, Check, Copy, ExternalLink, MapPin } from 'lucide-react';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { CapacityMeter } from './CapacityMeter';
import { formatEventDateTime } from '../../lib/format';
import { eventDateKey, formatEventCardDate, formatEventTime, locationTypeText } from '../../lib/eventFormat';
import { formatToneClass, isPastEvent, pastToneClass } from '../../lib/eventPhase';
import { mapsSearchUrl, ticketVenue } from '../../lib/ticketVenue';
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

/** Map link and copy button for the venue of an in-person or hybrid event (3.1 · 5). */
function VenueActions({ query }: { query: string }) {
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

  return (
    <div className="ui-mt-2 ui-flex ui-flex-col ui-gap-2" data-slot="event-venue-actions">
      <div className="ui-flex ui-flex-wrap ui-gap-3">
        <Button asChild variant="outline" size="sm" className="min-h-ext-48">
          <a href={mapsSearchUrl(query)} target="_blank" rel="noopener noreferrer">
            <ExternalLink className="size-ext-16" aria-hidden="true" />
            Open in Maps
          </a>
        </Button>
        <Button variant="outline" size="sm" className="min-h-ext-48" onClick={() => void copyAddress()}>
          {copyState === 'done' ? <Check className="size-ext-16" aria-hidden="true" /> : <Copy className="size-ext-16" aria-hidden="true" />}
          {copyState === 'done' ? 'Address copied' : 'Copy address'}
        </Button>
      </div>
      <div role="status" aria-live="polite" className="text-xs text-text-muted empty:hidden">
        {copyState === 'done' ? 'Address copied.' : copyState === 'error' ? 'Could not copy automatically. Select the address and copy it manually.' : ''}
      </div>
    </div>
  );
}

interface EventActionCardProps {
  event: EventView;
  children: ReactNode;
}

export function EventActionCard({ event, children }: EventActionCardProps) {
  const online = event.location.type === 'online';
  const canViewOnline = canViewOnlineUrl(event);
  const onlineUrl = canViewOnline ? event.location.online_url : null;
  const venue = ticketVenue(event.location);
  const venueLabel = [venue?.name, venue?.address].filter(Boolean).join(' · ');
  const isCompleted = event.status === 'completed';
  const multiDay = eventDateKey(event.starts_at) !== eventDateKey(event.ends_at);
  return (
    <Card className="ui-flex ui-flex-col ui-gap-6 p-6" data-slot="event-action-card">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <h2 className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          {isCompleted ? 'Event details' : 'Join event'}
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
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-items-center ui-gap-3">
          <CalendarDays className="size-ext-16 text-text-muted" aria-hidden="true" />
          <div>
            <dt className="sr-only">Date</dt>
            <dd className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
              {formatLongDate(event.starts_at)}
              {multiDay ? <> – {formatLongDate(event.ends_at)}</> : null}
            </dd>
          </div>
        </div>
        <div className={`event-time-range ${isPastEvent(event) ? 'event-time-well-past' : ''}`} data-slot="event-time">
          <dt className="sr-only">Time</dt>
          <dd className="ui-m-0 ui-flex ui-flex-col ui-gap-2">
            <span className="ui-flex ui-items-center ui-justify-between ui-gap-3">
              <span className="ui-flex ui-flex-col ui-gap-1">
                <span className="text-xs text-text-muted">Starts</span>
                <span className="font-mono text-lg font-semibold whitespace-nowrap tabular-nums">{formatEventTime(event.starts_at)}</span>
              </span>
              <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
              <span className="ui-flex ui-flex-col ui-gap-1 text-right">
                <span className="text-xs text-text-muted">Ends</span>
                <span className="font-mono text-lg font-semibold whitespace-nowrap tabular-nums">{formatEventTime(event.ends_at)}</span>
              </span>
            </span>
          </dd>
        </div>
        <div className="grid grid-cols-[var(--spacing-7)_minmax(0,1fr)] ui-items-start ui-gap-3">
          <MapPin className="ui-mt-1 size-ext-16 text-text-muted" aria-hidden="true" />
          <div>
            <dt className="sr-only">Location</dt>
            <dd className="ui-m-0 break-words text-base font-medium text-text-strong">
              {online ? 'Online' : venueLabel || 'Address unavailable.'}
              {!online && venueLabel && !venue?.address ? (
                <span className="ui-mt-1 block text-sm font-normal text-text-muted">Address unavailable.</span>
              ) : null}
              {online && !onlineUrl ? (
                <span className="ui-mt-1 block text-sm font-normal text-text-muted">
                  {canViewOnline ? 'Meeting link unavailable.' : 'Meeting link available to approved participants when provided.'}
                </span>
              ) : null}
              {!isCompleted && venue?.address ? <VenueActions key={venue.query} query={venue.query} /> : null}
              {onlineUrl ? (
                <a
                  className="ui-mt-2 ui-flex min-h-8 ui-items-center rounded-sm font-medium underline underline-offset-4 focus-visible:shadow-focus"
                  href={onlineUrl}
                  target="_blank"
                  rel="noreferrer"
                >
                  Online event link
                </a>
              ) : null}
            </dd>
          </div>
        </div>
      </dl>

      {!isCompleted && (event.registration_opens_at || event.registration_closes_at) ? (
        <div className="event-time-range ui-flex ui-flex-col ui-gap-2" data-slot="registration-window">
          <span className="text-xs font-medium uppercase tracking-heading text-text-muted">Registration</span>
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-3">
            <div className="ui-flex ui-flex-col ui-gap-1 min-w-0">
              <span className="text-xs text-text-muted">Opens</span>
              <span className="font-mono text-sm font-semibold whitespace-nowrap tabular-nums text-text-strong">
                {event.registration_opens_at ? formatEventDateTime(event.registration_opens_at) : 'Now'}
              </span>
            </div>
            <ArrowRight className="size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
            <div className="ui-flex ui-flex-col ui-gap-1 min-w-0 text-right">
              <span className="text-xs text-text-muted">Closes</span>
              <span className="font-mono text-sm font-semibold whitespace-nowrap tabular-nums text-text-strong">
                {event.registration_closes_at ? formatEventDateTime(event.registration_closes_at) : 'At start'}
              </span>
            </div>
          </div>
        </div>
      ) : null}
      {!isCompleted ? (
        event.seats_remaining !== null && event.seats_remaining !== undefined ? (
          <CapacityMeter capacity={event.capacity} seatsRemaining={event.seats_remaining} />
        ) : (
          <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-target">
            <div className="ui-flex ui-items-end ui-justify-between ui-gap-4 text-sm text-text-muted">
              <span>Target capacity</span>
              <strong className="ui-flex ui-items-baseline ui-gap-1 text-status-success-text">
                <span className="font-mono text-2xl font-semibold leading-heading tabular-nums">{event.capacity}</span>
                <span className="text-sm font-medium">spots</span>
              </strong>
            </div>
            <progress className="capacity-meter-bar" aria-label={`Target capacity ${event.capacity} spots`} max={1} value={0} />
          </div>
        )
      ) : null}
      {children ? (
        <div className="ui-flex ui-flex-col ui-gap-3 border-0 border-t border-solid border-border-hairline pt-6">{children}</div>
      ) : null}
    </Card>
  );
}
