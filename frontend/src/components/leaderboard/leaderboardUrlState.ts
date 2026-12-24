import type { LeaderboardPeriodKind } from '../../lib/contributionsApi';

/** Session key holding the last leaderboard URL, for the contribution page's back link. */
export const LEADERBOARD_LAST_URL_KEY = 'fcaj:leaderboard:last';

export const BUSINESS_TIME_ZONE = 'Asia/Ho_Chi_Minh';

const MIN_YEAR = 2000;
const MAX_PAGE = 1000;

export interface BusinessMonth {
  year: number;
  month: number;
}

export interface LeaderboardUrlState {
  period: LeaderboardPeriodKind;
  /** Null for `all`. */
  year: number | null;
  /** Set only for `month`. */
  month: number | null;
  page: number;
}

/** The current business month (`Asia/Ho_Chi_Minh`), the same calendar the API ranks by. */
export function currentBusinessMonth(now: Date = new Date()): BusinessMonth {
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: BUSINESS_TIME_ZONE,
    year: 'numeric',
    month: '2-digit',
  }).formatToParts(now);
  const year = Number(parts.find((p) => p.type === 'year')?.value);
  const month = Number(parts.find((p) => p.type === 'month')?.value);
  return { year, month };
}

function parseInteger(raw: string | null): number | null {
  if (raw === null || !/^\d{1,4}$/.test(raw.trim())) return null;
  return Number(raw.trim());
}

/**
 * Reads `?period=&year=&month=&page=`. Unknown or out-of-range values fall back to the
 * defaults (all time, the current business year and month, page 1), so the request is always
 * one the API accepts.
 */
export function parseLeaderboardSearch(
  params: URLSearchParams,
  current: BusinessMonth,
): LeaderboardUrlState {
  const rawPeriod = params.get('period');
  const period: LeaderboardPeriodKind =
    rawPeriod === 'year' || rawPeriod === 'month' ? rawPeriod : 'all';
  const rawPage = parseInteger(params.get('page'));
  const page = rawPage !== null && rawPage >= 1 && rawPage <= MAX_PAGE ? rawPage : 1;

  if (period === 'all') {
    return { period, year: null, month: null, page };
  }

  const rawYear = parseInteger(params.get('year'));
  const year =
    rawYear !== null && rawYear >= MIN_YEAR && rawYear <= current.year ? rawYear : current.year;
  if (period === 'year') {
    return { period, year, month: null, page };
  }

  const lastMonth = year === current.year ? current.month : 12;
  const rawMonth = parseInteger(params.get('month'));
  const month = rawMonth !== null && rawMonth >= 1 && rawMonth <= lastMonth ? rawMonth : lastMonth;
  return { period, year, month, page };
}

/** Writes the state with defaults omitted (`period=all`, `page=1`). */
export function leaderboardSearchParams(state: LeaderboardUrlState): URLSearchParams {
  const params = new URLSearchParams();
  if (state.period !== 'all') {
    params.set('period', state.period);
    if (state.year !== null) params.set('year', String(state.year));
    if (state.period === 'month' && state.month !== null) params.set('month', String(state.month));
  }
  if (state.page > 1) params.set('page', String(state.page));
  return params;
}

/** Identifies a period; `as_of` is kept only while this stays the same. */
export function periodKey(state: Pick<LeaderboardUrlState, 'period' | 'year' | 'month'>): string {
  return `${state.period}:${state.year ?? ''}:${state.month ?? ''}`;
}

/** Years offered by the period selector, newest first, from the oldest ledger month. */
export function selectableYears(
  earliestPeriod: string | null | undefined,
  current: BusinessMonth,
  selectedYear: number | null,
): number[] {
  const earliestYear = earliestPeriod ? Number(earliestPeriod.slice(0, 4)) : current.year;
  let first = Number.isInteger(earliestYear) && earliestYear >= MIN_YEAR ? earliestYear : current.year;
  if (first > current.year) first = current.year;
  if (selectedYear !== null && selectedYear >= MIN_YEAR && selectedYear < first) first = selectedYear;
  const years: number[] = [];
  for (let y = current.year; y >= first; y -= 1) years.push(y);
  return years;
}

/** Months offered for `year`: every month up to the current one in the current year. */
export function selectableMonths(year: number, current: BusinessMonth): number[] {
  const last = year === current.year ? current.month : 12;
  return Array.from({ length: last }, (_, index) => index + 1);
}

const MONTH_NAME = new Intl.DateTimeFormat('en-US', { month: 'long', timeZone: 'UTC' });

export function monthName(month: number): string {
  return MONTH_NAME.format(new Date(Date.UTC(2000, month - 1, 1)));
}

/** Reads the last leaderboard URL; anything that isn't a leaderboard path falls back. */
export function readLastLeaderboardUrl(): string {
  try {
    const stored = window.sessionStorage.getItem(LEADERBOARD_LAST_URL_KEY);
    if (stored && /^\/leaderboard(?:\?[^#]*)?$/.test(stored)) return stored;
  } catch {
    // Restricted storage: use the default.
  }
  return '/leaderboard';
}

export function writeLastLeaderboardUrl(url: string): void {
  try {
    window.sessionStorage.setItem(LEADERBOARD_LAST_URL_KEY, url);
  } catch {
    // Restricted storage: the back link falls back to /leaderboard.
  }
}

/** "20 Dec 2026, 09:41" in business time, plus " GMT+7" when the browser is in another zone. */
export function formatUpdatedAt(iso: string, now: Date = new Date()): { text: string; zoneLabel: string | null } {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return { text: iso, zoneLabel: null };
  const text = new Intl.DateTimeFormat('en-GB', {
    timeZone: BUSINESS_TIME_ZONE,
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(date);
  // Asia/Ho_Chi_Minh is UTC+7 all year (no DST).
  const browserIsBusinessZone = -now.getTimezoneOffset() === 7 * 60;
  return { text, zoneLabel: browserIsBusinessZone ? null : 'GMT+7' };
}
