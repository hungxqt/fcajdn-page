import { DEFAULT_DISPLAY_TIME_ZONE } from './format';
import type { EventSummaryView, LocationType } from '../types/api';

export type PublicEventStatus = 'published' | 'completed' | 'cancelled' | 'all';
export type CalendarPeriod = 'all' | 'upcoming' | 'ongoing' | 'past';
export type EventPhase = Exclude<CalendarPeriod, 'all'> | 'cancelled';

export interface CalendarRange {
  from: string;
  to: string;
}

export interface CalendarFilters {
  status: PublicEventStatus;
  locationType: '' | LocationType;
  q: string;
}

export interface CalendarUrlState extends CalendarFilters {
  view: 'cards' | 'calendar';
  month: string; // validated YYYY-MM, years 0001–9999
  period: CalendarPeriod;
}

export type CalendarEventSource = Pick<
  EventSummaryView,
  'id' | 'title' | 'status' | 'starts_at' | 'ends_at'
>;

export interface CalendarEventItem {
  id: string;
  title: string;
  start: string;
  end: string;
  allDay: false;
  url: string;
}

export const MIN_CALENDAR_SEARCH_LENGTH = 2;
export const MAX_CALENDAR_SEARCH_LENGTH = 100;

const PUBLIC_STATUSES = new Set<PublicEventStatus>(['published', 'completed', 'cancelled', 'all']);
const CALENDAR_PERIODS = new Set<CalendarPeriod>(['all', 'upcoming', 'ongoing', 'past']);
const LOCATION_TYPES = new Set<LocationType>(['in_person', 'online', 'hybrid']);
const STRICT_MONTH_RE = /^(\d{4})-(\d{2})$/;
const ISO_DATE_TIME_PREFIX_RE = /^\d{4}-\d{2}-\d{2}[Tt ]\d{2}:\d{2}/;

const vietnamMonthFormatter = new Intl.DateTimeFormat('en-CA', {
  timeZone: DEFAULT_DISPLAY_TIME_ZONE,
  calendar: 'gregory',
  year: 'numeric',
  month: '2-digit',
});

function parseEventInterval(event: CalendarEventSource): { startsMs: number; endsMs: number } {
  if (typeof event.starts_at !== 'string' || typeof event.ends_at !== 'string') {
    throw new Error('Dữ liệu thời gian sự kiện không hợp lệ.');
  }
  const startsRaw = event.starts_at.trim();
  const endsRaw = event.ends_at.trim();
  if (!ISO_DATE_TIME_PREFIX_RE.test(startsRaw) || !ISO_DATE_TIME_PREFIX_RE.test(endsRaw)) {
    throw new Error('Dữ liệu thời gian sự kiện không hợp lệ.');
  }
  const startsMs = Date.parse(startsRaw);
  const endsMs = Date.parse(endsRaw);
  if (!Number.isFinite(startsMs) || !Number.isFinite(endsMs) || endsMs <= startsMs) {
    throw new Error('Dữ liệu thời gian sự kiện không hợp lệ.');
  }
  return { startsMs, endsMs };
}

function parseValidCalendarMonth(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string') return null;
  const match = STRICT_MONTH_RE.exec(raw);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  if (year < 1 || year > 9999 || month < 1 || month > 12) {
    return null;
  }
  return `${match[1]}-${match[2]}`;
}

function parsePublicStatus(
  raw: string | null | undefined,
  fallback: PublicEventStatus,
): PublicEventStatus {
  if (raw && PUBLIC_STATUSES.has(raw as PublicEventStatus)) {
    return raw as PublicEventStatus;
  }
  return fallback;
}

function parseCalendarPeriod(raw: string | null | undefined): CalendarPeriod {
  if (raw && CALENDAR_PERIODS.has(raw as CalendarPeriod)) {
    return raw as CalendarPeriod;
  }
  return 'all';
}

function parseLocationType(raw: string | null | undefined): '' | LocationType {
  if (raw && LOCATION_TYPES.has(raw as LocationType)) {
    return raw as LocationType;
  }
  return '';
}

/** Trim and cap search query text at `MAX_CALENDAR_SEARCH_LENGTH` Unicode code points. */
export function normalizeCalendarSearchQuery(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  return Array.from(trimmed).slice(0, MAX_CALENDAR_SEARCH_LENGTH).join('').trim();
}

/**
 * Classify an event relative to `nowMs` using half-open `[starts_at, ends_at)` intervals,
 * giving `'cancelled'` precedence over temporal phases.
 */
export function getEventPhase(event: CalendarEventSource, nowMs: number): EventPhase {
  if (!Number.isFinite(nowMs)) {
    throw new Error('Thời điểm tham chiếu không hợp lệ.');
  }
  const { startsMs, endsMs } = parseEventInterval(event);
  if (event.status === 'cancelled') {
    return 'cancelled';
  }
  if (nowMs < startsMs) {
    return 'upcoming';
  }
  if (nowMs < endsMs) {
    return 'ongoing';
  }
  return 'past';
}

/** Return whether `event` belongs to `period` at `nowMs` (cancelled matches `'all'` only). */
export function matchesCalendarPeriod(
  event: CalendarEventSource,
  period: CalendarPeriod,
  nowMs: number,
): boolean {
  const phase = getEventPhase(event, nowMs);
  if (period === 'all') {
    return true;
  }
  return phase === period;
}

/** Format `now` as `YYYY-MM` in `DEFAULT_DISPLAY_TIME_ZONE` (`Asia/Ho_Chi_Minh`). */
export function getCalendarMonth(now: Date): string {
  if (!now || typeof now.getTime !== 'function' || !Number.isFinite(now.getTime())) {
    throw new Error('Thời điểm tham chiếu không hợp lệ.');
  }
  const parts = vietnamMonthFormatter.formatToParts(now);
  const year = parts.find((part) => part.type === 'year')?.value;
  const month = parts.find((part) => part.type === 'month')?.value;
  if (!year || !month) {
    throw new Error('Không thể xác định tháng theo múi giờ Việt Nam.');
  }
  return `${year.padStart(4, '0')}-${month.padStart(2, '0')}`;
}

/** Parse and normalize `/events` query parameters into `CalendarUrlState`. */
export function readCalendarUrl(params: URLSearchParams, now: Date): CalendarUrlState {
  const view: CalendarUrlState['view'] = params.get('view') === 'calendar' ? 'calendar' : 'cards';
  const defaultStatus: PublicEventStatus = view === 'calendar' ? 'all' : 'published';
  const status = parsePublicStatus(params.get('status'), defaultStatus);
  const period = status === 'cancelled' ? 'all' : parseCalendarPeriod(params.get('period'));
  const month = parseValidCalendarMonth(params.get('month')) ?? getCalendarMonth(now);
  const locationType = parseLocationType(params.get('location_type'));
  const q = normalizeCalendarSearchQuery(params.get('q') ?? '');

  return {
    view,
    month,
    period,
    status,
    locationType,
    q,
  };
}

/**
 * Return a normalized `URLSearchParams` copy for Cards or Calendar state while preserving
 * unrelated query parameters.
 */
export function writeCalendarUrl(
  baseParams: URLSearchParams,
  state: CalendarUrlState,
  now: Date = new Date(),
): URLSearchParams {
  const next = new URLSearchParams(baseParams);
  const view: CalendarUrlState['view'] = state.view === 'calendar' ? 'calendar' : 'cards';
  const status = parsePublicStatus(state.status, view === 'calendar' ? 'all' : 'published');
  const period = status === 'cancelled' ? 'all' : parseCalendarPeriod(state.period);
  const month = parseValidCalendarMonth(state.month) ?? getCalendarMonth(now);
  const locationType = parseLocationType(state.locationType);
  const q = normalizeCalendarSearchQuery(state.q);

  if (view === 'calendar') {
    next.set('view', 'calendar');
    next.set('month', month);
    next.set('period', period);
    next.delete('page');
  } else {
    next.delete('view');
    if (baseParams.get('view') === 'calendar') {
      next.delete('page');
    }
    if (baseParams.has('month') || baseParams.get('view') === 'calendar') {
      next.set('month', month);
    }
    if (baseParams.has('period') || baseParams.get('view') === 'calendar') {
      next.set('period', period);
    }
  }

  next.set('status', status);

  if (locationType) {
    next.set('location_type', locationType);
  } else {
    next.delete('location_type');
  }

  if (q) {
    next.set('q', q);
  } else {
    next.delete('q');
  }

  return next;
}

/** Adapt a validated event record into a FullCalendar item preserving original ISO instants. */
export function toCalendarEvent(event: CalendarEventSource): CalendarEventItem {
  if (typeof event.id !== 'string' || !event.id.trim()) {
    throw new Error('Sự kiện thiếu mã định danh hợp lệ.');
  }
  parseEventInterval(event);
  return {
    id: event.id,
    title: event.title,
    start: event.starts_at,
    end: event.ends_at,
    allDay: false,
    url: `/events/${encodeURIComponent(event.id)}`,
  };
}
