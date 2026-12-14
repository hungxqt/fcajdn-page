import { CalendarDays, QrCode, Ticket } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import { StatusPill } from '../ui/StatusPill';
import { formatEventCardDate, formatEventTimeRange } from '../../lib/eventFormat';
import { ATTENDEE_TONE_KEY, attendeeKind, attendeeLabel, type MyEvent } from '../../lib/myEvents';
import { registrationTone, submissionTone } from '../../lib/statusTone';
import { useEventStarted } from '../../lib/useEventStarted';

/**
 * One event of "My events". The title link is stretched over the whole card, so the card is
 * one big link to the event view; the secondary links sit above it and stay separate targets.
 */
export function EventParticipationCard({
  entry,
  past,
  today = false,
}: {
  entry: MyEvent;
  past: boolean;
  /** Pinned event of today with an approved ticket: "Today" chip and a large button to the QR. */
  today?: boolean;
}) {
  const { event, attendee, speaker } = entry;
  const eventStarted = useEventStarted(
    event.status === 'published' && attendee?.kind === 'pending' ? event.starts_at : undefined,
  );
  const attendeeStatus = attendee ? attendeeKind(attendee.registration, eventStarted) : null;
  const date = formatEventCardDate(event.starts_at);
  const dateLabel = [date.weekday, [date.monthDay, date.year].filter(Boolean).join(', ')].filter(Boolean).join(', ');
  const titleId = `my-event-${event.id}`;
  const eventPath = `/me/events/${encodeURIComponent(event.id)}`;
  const showTicket = attendeeStatus === 'registered' && !past && !today;

  return (
    <li className="list-none">
      <article
        aria-labelledby={titleId}
        data-slot="my-event-card"
        data-phase={past ? 'past' : 'upcoming'}
        data-today={today ? 'true' : undefined}
        className="relative box-border ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base px-5 py-4 shadow-card transition-shadow duration-instant hover:shadow-ring focus-within:shadow-focus motion-reduce:transition-none"
      >
        {today || attendeeStatus || speaker || entry.convertedToSpeaker ? (
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            {today ? <StatusPill tone="info">Today</StatusPill> : null}
            {attendeeStatus ? (
              <StatusPill tone={registrationTone(ATTENDEE_TONE_KEY[attendeeStatus])}>{attendeeLabel(attendeeStatus)}</StatusPill>
            ) : null}
            {attendeeStatus === 'registered' &&
            attendee?.registration.reconfirmation_status === 'pending' &&
            attendee.registration.can_reconfirm ? (
              <StatusPill tone="warning">Confirm attendance</StatusPill>
            ) : attendeeStatus === 'registered' &&
              attendee?.registration.reconfirmation_status === 'confirmed' ? (
              <StatusPill tone="success">Seat confirmed</StatusPill>
            ) : null}
            {speaker ? <StatusPill tone={submissionTone(speaker.status)}>{speaker.label}</StatusPill> : null}
            {!speaker && entry.convertedToSpeaker ? <StatusPill tone="info">Speaker</StatusPill> : null}
          </div>
        ) : null}

        <h3 className="ui-m-0 text-lg font-semibold leading-heading tracking-heading">
          <Link
            id={titleId}
            to={eventPath}
            className={`break-words no-underline outline-none after:absolute after:inset-0 after:rounded-md after:content-[''] hover:underline focus-visible:after:shadow-focus ${past ? 'text-text-muted' : 'text-text-strong'}`}
          >
            {event.title}
          </Link>
        </h3>

        <div className="flex flex-col gap-1 font-mono text-sm tabular-nums text-text-subtle">
          <span className="flex items-center gap-2" data-slot="event-date">
            <CalendarDays className="size-ext-16 shrink-0" aria-hidden="true" />
            {dateLabel}
          </span>
          <span className="flex items-center gap-2 pl-6" data-slot="event-time">
            <span className="sr-only">Time </span>
            <span>{formatEventTimeRange(event.starts_at, event.ends_at)}</span>
            <span className="text-xs">GMT+7</span>
          </span>
        </div>

        {today ? (
          <div className="relative z-10">
            <Button asChild size="lg" className="min-h-ext-48 w-full sm:w-auto">
              <Link to={`${eventPath}#ticket`}>
                <QrCode className="size-ext-16" aria-hidden="true" />
                Open QR ticket<span className="sr-only"> for {event.title}</span>
              </Link>
            </Button>
          </div>
        ) : null}

        {showTicket || speaker ? (
          <div className="relative z-10 ui-flex ui-flex-wrap ui-items-center ui-gap-x-4 ui-gap-y-1">
            {showTicket ? (
              <Link
                to={`${eventPath}#ticket`}
                className="ui-flex min-h-ext-48 ui-items-center ui-gap-2 text-sm font-medium text-text-strong underline-offset-2 outline-none hover:underline focus-visible:shadow-focus"
              >
                <Ticket className="size-ext-16" aria-hidden="true" />
                Show ticket<span className="sr-only"> for {event.title}</span>
              </Link>
            ) : null}
            {speaker ? (
              <Link
                to={`/me/submissions/${encodeURIComponent(speaker.submission.id)}`}
                className="ui-flex min-h-ext-48 ui-items-center text-sm font-medium text-text-strong underline underline-offset-2 outline-none focus-visible:shadow-focus"
              >
                Manage proposal and slides<span className="sr-only"> for {event.title}</span>
              </Link>
            ) : null}
          </div>
        ) : null}
      </article>
    </li>
  );
}
