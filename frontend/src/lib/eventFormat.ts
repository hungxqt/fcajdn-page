import type { EventStatus, LocationType, LocationView } from '@/types/api';

export const EVENT_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const dateParts = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  weekday: 'short',
  day: '2-digit',
  month: '2-digit',
  year: 'numeric',
});

const timeParts = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h12',
});

function validDate(value: string): Date | null {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

function parts(value: string): Record<string, string> | null {
  const date = validDate(value);
  if (!date) return null;
  return Object.fromEntries(dateParts.formatToParts(date).map(({ type, value: part }) => [type, part]));
}

export function eventDateKey(value: string): string {
  const date = validDate(value);
  if (!date) return value;
  return new Intl.DateTimeFormat('en-CA', {
    timeZone: EVENT_TIME_ZONE,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(date);
}

export function formatEventDate(value: string): string {
  const valueParts = parts(value);
  if (!valueParts) return 'Date unavailable';
  return `${valueParts.month}/${valueParts.day}/${valueParts.year}`;
}

const cardDateParts = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  weekday: 'long',
  day: 'numeric',
  month: 'short',
  year: 'numeric',
});

/** Date parts for a prominent card date block, e.g. { weekday: 'Friday', monthDay: 'Nov 27', year: '2026' }. */
export function formatEventCardDate(value: string): { weekday: string; monthDay: string; year: string } {
  const date = validDate(value);
  if (!date) return { weekday: '', monthDay: 'Date unavailable', year: '' };
  const p = Object.fromEntries(cardDateParts.formatToParts(date).map(({ type, value: part }) => [type, part]));
  return { weekday: p.weekday ?? '', monthDay: `${p.month} ${p.day}`, year: p.year ?? '' };
}

export function formatEventDateHeading(value: string): { weekday: string; date: string } {
  const valueParts = parts(value);
  if (!valueParts) return { weekday: 'DAY', date: '—' };
  const weekday = valueParts.weekday.replace('.', '').toLocaleUpperCase('en-US');
  return { weekday, date: `${valueParts.month}/${valueParts.day}` };
}

export function formatEventTime(value: string): string {
  const date = validDate(value);
  return date ? timeParts.format(date) : '—';
}

export function formatEventTimeRange(startsAt: string, endsAt: string): string {
  const startDate = validDate(startsAt);
  const endDate = validDate(endsAt);
  if (!startDate || !endDate) return '—';
  const start = formatEventTime(startsAt);
  const end = formatEventTime(endsAt);
  return eventDateKey(startsAt) === eventDateKey(endsAt)
    ? `${start}–${end}`
    : `${formatEventDate(startsAt)} ${start} – ${formatEventDate(endsAt)} ${end}`;
}

export function formatEventDateTime(value: string): string {
  return `${formatEventDate(value)}, ${formatEventTime(value)} GMT+7`;
}

/**
 * `Jan 11, 2027, 12:00 PM` in Vietnam time. The month is spelled out so day/month and
 * month/day readers read the same date; `—` when the value is missing or invalid.
 */
export function formatReadableDateTime(value: string | null | undefined): string {
  if (!value) return '—';
  const date = formatEventCardDate(value);
  if (!date.year) return '—';
  return `${date.monthDay}, ${date.year}, ${formatEventTime(value)}`;
}

/** `Dec 12, 2026, 09:00 AM – 12:00 PM` for one day, or two full date-times, in Vietnam time. */
export function formatReadableDateRange(startsAt: string, endsAt: string): string {
  const start = formatEventCardDate(startsAt);
  const end = formatEventCardDate(endsAt);
  if (!start.year || !end.year) return '—';
  return eventDateKey(startsAt) === eventDateKey(endsAt)
    ? `${start.monthDay}, ${start.year}, ${formatEventTime(startsAt)} – ${formatEventTime(endsAt)}`
    : `${formatReadableDateTime(startsAt)} – ${formatReadableDateTime(endsAt)}`;
}

// ---- Event page formatting ----------------------------------------------------------------
// Vietnam time like every other event date, with the month spelled out so readers who write dates
// day-first and month-first read the same date. The zone offset is read from the zone.

const longDateParts = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  weekday: 'long',
  month: 'long',
  day: 'numeric',
  year: 'numeric',
});

const clockTime = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  hour: 'numeric',
  minute: '2-digit',
});

const zoneOffsetName = new Intl.DateTimeFormat('en-US', {
  timeZone: EVENT_TIME_ZONE,
  timeZoneName: 'shortOffset',
});

function longParts(value: string): Record<string, string> | null {
  const date = validDate(value);
  if (!date) return null;
  return Object.fromEntries(longDateParts.formatToParts(date).map(({ type, value: part }) => [type, part]));
}

/** `GMT+7`, or an empty string when the browser cannot name the offset. */
function zoneOffset(date: Date): string {
  return zoneOffsetName.formatToParts(date).find((part) => part.type === 'timeZoneName')?.value ?? '';
}

/** `9:00 AM`. ICU puts a narrow no-break space before the day period; a plain space keeps copy uniform. */
export function formatClockTime(value: string): string {
  const date = validDate(value);
  return date ? clockTime.format(date).replace(/[\u202f\u00a0]/g, ' ') : '—';
}

/** `December 10, 2027 at 5:00 PM`. */
export function formatDateAtTime(value: string): string {
  const p = longParts(value);
  if (!p) return 'Date unavailable';
  return `${p.month} ${p.day}, ${p.year} at ${formatClockTime(value)}`;
}

export interface EventScheduleText {
  /** `Saturday, December 11, 2027`, or the first and last day of a multi-day event. */
  date: string;
  /** `9:00 AM – 5:00 PM (GMT+7)`; a multi-day event reads `Starts 9:00 AM · Ends 5:00 PM (GMT+7)`. */
  time: string;
}

/** Date and time lines for the event page. */
export function formatEventSchedule(startsAt: string, endsAt: string): EventScheduleText {
  const startDate = validDate(startsAt);
  const start = longParts(startsAt);
  const end = longParts(endsAt);
  if (!startDate || !start || !end) return { date: 'Date unavailable', time: '—' };

  const offset = zoneOffset(startDate);
  const from = formatClockTime(startsAt);
  const to = `${formatClockTime(endsAt)}${offset ? ` (${offset})` : ''}`;
  if (start.year === end.year && start.month === end.month && start.day === end.day) {
    return {
      date: `${start.weekday}, ${start.month} ${start.day}, ${start.year}`,
      time: `${from} – ${to}`,
    };
  }
  const firstDay = start.year === end.year
    ? `${start.weekday}, ${start.month} ${start.day}`
    : `${start.weekday}, ${start.month} ${start.day}, ${start.year}`;
  return {
    date: `${firstDay} – ${end.weekday}, ${end.month} ${end.day}, ${end.year}`,
    time: `Starts ${from} · Ends ${to}`,
  };
}

export function formatEventLocation(location: LocationView): string {
  if (location.type === 'online') return 'Online';
  const venue = [location.venue_name, location.venue_address].filter(Boolean).join(' — ');
  if (location.type === 'hybrid') return venue ? `Hybrid · ${venue}` : 'Hybrid';
  return venue || 'In person';
}

export function locationTypeText(type: LocationType): string {
  if (type === 'online') return 'Online';
  if (type === 'hybrid') return 'Hybrid';
  return 'In person';
}

export function eventStatusText(status: EventStatus): string {
  if (status === 'cancelled') return 'Canceled';
  if (status === 'completed') return 'Completed';
  if (status === 'draft') return 'Draft';
  return 'Upcoming';
}
