import { eventDateKey } from '@/lib/eventFormat';

/** '' means all events; otherwise a YYYY-MM month in Vietnam time. */
export const MONTH_PATTERN = /^\d{4}-(0[1-9]|1[0-2])$/;

const MONTHS_AHEAD = 6;
const MONTHS_BACK = 12;
const monthLabel = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });

function monthKey(year: number, monthIndex: number): string {
  const date = new Date(Date.UTC(year, monthIndex, 1));
  return `${date.getUTCFullYear()}-${String(date.getUTCMonth() + 1).padStart(2, '0')}`;
}

/** Month options newest first: 6 months ahead to 12 months back, plus any month the data or selection uses. */
export function monthOptions(selected: string, dates: string[] = []): Array<{ value: string; label: string }> {
  const now = new Date();
  const keys = new Set<string>();
  for (let offset = MONTHS_AHEAD; offset >= -MONTHS_BACK; offset -= 1) keys.add(monthKey(now.getFullYear(), now.getMonth() + offset));
  for (const value of dates) {
    const key = eventDateKey(value).slice(0, 7);
    if (MONTH_PATTERN.test(key)) keys.add(key);
  }
  if (MONTH_PATTERN.test(selected)) keys.add(selected);
  return [...keys]
    .sort((a, b) => b.localeCompare(a))
    .map((key) => {
      const [year, month] = key.split('-').map(Number);
      return { value: key, label: monthLabel.format(new Date(Date.UTC(year, month - 1, 1))) };
    });
}

export function inMonth(startsAt: string, month: string): boolean {
  return !month || eventDateKey(startsAt).startsWith(month);
}

/** Sorts by event start; '-' prefix means newest first. */
export function sortByEventStart<T extends { event: { starts_at: string } }>(items: T[], direction: 'asc' | 'desc'): T[] {
  const sign = direction === 'asc' ? 1 : -1;
  return [...items].sort((a, b) => sign * (new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime()));
}

/**
 * Upcoming first (soonest at the top), then past events (most recent first).
 * An event counts as past once it has ended.
 */
export function compareUpcomingThenPast(
  a: { starts_at: string; ends_at?: string | null },
  b: { starts_at: string; ends_at?: string | null },
  nowMs: number = Date.now(),
): number {
  const aStart = new Date(a.starts_at).getTime();
  const bStart = new Date(b.starts_at).getTime();
  const aPast = new Date(a.ends_at ?? a.starts_at).getTime() < nowMs;
  const bPast = new Date(b.ends_at ?? b.starts_at).getTime() < nowMs;
  if (aPast !== bPast) return aPast ? 1 : -1;
  return aPast ? bStart - aStart : aStart - bStart;
}

export function sortUpcomingThenPast<T extends { event: { starts_at: string; ends_at?: string | null } }>(items: T[], nowMs: number = Date.now()): T[] {
  return [...items].sort((a, b) => compareUpcomingThenPast(a.event, b.event, nowMs));
}
