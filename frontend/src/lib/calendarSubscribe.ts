export type CalendarReminderMinutes = 15 | 30 | 60 | 1440 | null;

export const CALENDAR_REMINDER_OPTIONS: ReadonlyArray<{
  value: '' | '15' | '30' | '60' | '1440';
  label: string;
}> = [
  { value: '', label: 'None (no alarm)' },
  { value: '15', label: '15 minutes before' },
  { value: '30', label: '30 minutes before' },
  { value: '60', label: '1 hour before' },
  { value: '1440', label: '1 day before' },
];

export function parseReminderMinutes(raw: string): CalendarReminderMinutes {
  if (raw === '15') return 15;
  if (raw === '30') return 30;
  if (raw === '60') return 60;
  if (raw === '1440') return 1440;
  return null;
}

export function toAbsoluteCalendarUrl(feedUrl: string, origin?: string): string {
  const trimmed = feedUrl.trim();
  if (/^(https?|webcal):\/\//i.test(trimmed)) {
    return trimmed;
  }
  const resolvedOrigin =
    origin ?? (typeof window !== 'undefined' && window.location?.origin ? window.location.origin : '');
  if (!resolvedOrigin) {
    return trimmed;
  }
  const cleanOrigin = resolvedOrigin.replace(/\/+$/, '');
  const cleanPath = trimmed.startsWith('/') ? trimmed : `/${trimmed}`;
  return `${cleanOrigin}${cleanPath}`;
}

export function toWebcalUrl(feedUrl: string, origin?: string): string {
  const absolute = toAbsoluteCalendarUrl(feedUrl, origin);
  return absolute.replace(/^https?:\/\//i, 'webcal://');
}

export function applyFeedAlarmParam(feedUrl: string, alarm: CalendarReminderMinutes): string {
  const isRelative = !/^(https?|webcal):\/\//i.test(feedUrl.trim());
  const base = toAbsoluteCalendarUrl(feedUrl, 'https://placeholder.local');
  const parsed = new URL(base);
  if (alarm !== null) {
    parsed.searchParams.set('alarm', String(alarm));
  } else {
    parsed.searchParams.delete('alarm');
  }
  if (isRelative) {
    return `${parsed.pathname}${parsed.search}`;
  }
  return parsed.toString();
}

export function buildGoogleCalendarSubscribeUrl(feedUrl: string, origin?: string): string {
  const webcal = toWebcalUrl(feedUrl, origin);
  return `https://calendar.google.com/calendar/r?cid=${encodeURIComponent(webcal)}`;
}

export function buildOutlookWebSubscribeUrl(
  feedUrl: string,
  calendarName = 'FCAJ Da Nang Events',
  origin?: string,
): string {
  const webcal = toWebcalUrl(feedUrl, origin);
  const url = new URL('https://outlook.live.com/calendar/0/addfromweb');
  url.searchParams.set('url', webcal);
  url.searchParams.set('name', calendarName);
  return url.toString();
}
