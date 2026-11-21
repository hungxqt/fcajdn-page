import type { EventStatus, LocationType, LocationView } from '@/types/api';

export const EVENT_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const dateParts = new Intl.DateTimeFormat('vi-VN', {
  timeZone: EVENT_TIME_ZONE,
  weekday: 'short',
  day: '2-digit',
  month: '2-digit',
  year: 'numeric',
});

const timeParts = new Intl.DateTimeFormat('vi-VN', {
  timeZone: EVENT_TIME_ZONE,
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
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
  const formatted = new Intl.DateTimeFormat('en-CA', {
    timeZone: EVENT_TIME_ZONE,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(date);
  return formatted;
}

export function formatEventDate(value: string): string {
  const valueParts = parts(value);
  if (!valueParts) return 'Ngày chưa xác định';
  return `${valueParts.day}.${valueParts.month}.${valueParts.year}`;
}

export function formatEventDateHeading(value: string): { weekday: string; date: string } {
  const valueParts = parts(value);
  if (!valueParts) return { weekday: 'NGÀY', date: '—' };
  const weekday = valueParts.weekday.replace('.', '').toLocaleUpperCase('vi-VN');
  return { weekday, date: `${valueParts.day}.${valueParts.month}` };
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
  if (location.type === 'online') return 'Trực tuyến';
  const venue = [location.venue_name, location.venue_address].filter(Boolean).join(' — ');
  if (location.type === 'hybrid') return venue ? `Hybrid · ${venue}` : 'Hybrid';
  return venue || 'Trực tiếp';
}

export function locationTypeText(type: LocationType): string {
  if (type === 'online') return 'Trực tuyến';
  if (type === 'hybrid') return 'Hybrid';
  return 'Trực tiếp';
}

export function eventStatusText(status: EventStatus): string {
  if (status === 'cancelled') return 'Đã hủy';
  if (status === 'completed') return 'Đã diễn ra';
  if (status === 'draft') return 'Bản nháp';
  return 'Sắp diễn ra';
}
