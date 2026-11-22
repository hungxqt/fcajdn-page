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
