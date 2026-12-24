import { describe, expect, it } from 'vitest';
import {
  currentBusinessMonth,
  formatUpdatedAt,
  leaderboardSearchParams,
  parseLeaderboardSearch,
  periodKey,
  selectableMonths,
  selectableYears,
} from './leaderboardUrlState';

const NOW = { year: 2026, month: 12 };
const parse = (query: string) => parseLeaderboardSearch(new URLSearchParams(query), NOW);

describe('leaderboard URL state', () => {
  it('defaults to all time, page 1', () => {
    expect(parse('')).toEqual({ period: 'all', year: null, month: null, page: 1 });
    expect(parse('period=nope&page=0')).toEqual({ period: 'all', year: null, month: null, page: 1 });
    expect(parse('page=1001').page).toBe(1);
  });

  it('parses year and month periods and the page', () => {
    expect(parse('period=year&year=2025&page=3')).toEqual({ period: 'year', year: 2025, month: null, page: 3 });
    expect(parse('period=month&year=2026&month=4&page=2')).toEqual({
      period: 'month',
      year: 2026,
      month: 4,
      page: 2,
    });
  });

  it('falls back to the current business year and month for out-of-range values', () => {
    expect(parse('period=year&year=1999')).toMatchObject({ year: 2026 });
    expect(parse('period=year&year=2031')).toMatchObject({ year: 2026 });
    expect(parse('period=month&year=2026&month=13')).toMatchObject({ month: 12 });
    expect(parse('period=month&year=2025&month=0')).toMatchObject({ year: 2025, month: 12 });
    expect(parse('period=year&year=2025&month=3')).toEqual({ period: 'year', year: 2025, month: null, page: 1 });
  });

  it('writes the state with defaults omitted, and round-trips', () => {
    expect(leaderboardSearchParams({ period: 'all', year: null, month: null, page: 1 }).toString()).toBe('');
    expect(leaderboardSearchParams({ period: 'all', year: null, month: null, page: 2 }).toString()).toBe('page=2');
    const state = { period: 'month' as const, year: 2026, month: 2, page: 3 };
    const written = leaderboardSearchParams(state);
    expect(written.toString()).toBe('period=month&year=2026&month=2&page=3');
    expect(parseLeaderboardSearch(written, NOW)).toEqual(state);
  });

  it('keys periods without the page', () => {
    expect(periodKey(parse('period=year&year=2025&page=1'))).toBe(periodKey(parse('period=year&year=2025&page=4')));
    expect(periodKey(parse('period=year&year=2025'))).not.toBe(periodKey(parse('period=year&year=2024')));
  });

  it('offers years from the oldest ledger month and months up to now', () => {
    expect(selectableYears('2024-07', NOW, 2026)).toEqual([2026, 2025, 2024]);
    expect(selectableYears(null, NOW, 2026)).toEqual([2026]);
    expect(selectableYears('2025-01', NOW, 2001)[0]).toBe(2026);
    expect(selectableYears('2025-01', NOW, 2001).at(-1)).toBe(2001);
    expect(selectableMonths(2026, { year: 2026, month: 3 })).toEqual([1, 2, 3]);
    expect(selectableMonths(2025, { year: 2026, month: 3 })).toHaveLength(12);
  });

  it('computes the business month in Asia/Ho_Chi_Minh', () => {
    // 2026-12-31 18:00 UTC is already 2027-01-01 01:00 in Da Nang.
    expect(currentBusinessMonth(new Date('2026-12-31T18:00:00Z'))).toEqual({ year: 2027, month: 1 });
  });

  it('labels the update time with GMT+7 only when the browser is elsewhere', () => {
    const updated = formatUpdatedAt('2026-12-20T09:41:07+07:00');
    expect(updated.text).toContain('09:41');
    const offset = -new Date().getTimezoneOffset();
    expect(updated.zoneLabel).toBe(offset === 420 ? null : 'GMT+7');
  });
});
