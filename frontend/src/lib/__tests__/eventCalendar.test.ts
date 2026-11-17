import { describe, expect, it, vi } from 'vitest';
import {
  getCalendarMonth,
  getEventPhase,
  matchesCalendarPeriod,
  readCalendarUrl,
  toCalendarEvent,
  writeCalendarUrl,
  type CalendarEventSource,
} from '../eventCalendar';

const baseEvent: CalendarEventSource = {
  id: 'event-1',
  title: '<img src=x onerror=alert(1)>',
  status: 'published',
  starts_at: '2026-11-30T17:00:00Z',
  ends_at: '2026-11-30T18:00:00Z',
};

describe('getEventPhase & matchesCalendarPeriod', () => {
  it('uses half-open intervals [starts_at, ends_at) for non-cancelled events', () => {
    expect(getEventPhase(baseEvent, Date.parse('2026-11-30T16:59:59Z'))).toBe('upcoming');
    expect(getEventPhase(baseEvent, Date.parse(baseEvent.starts_at))).toBe('ongoing');
    expect(getEventPhase(baseEvent, Date.parse('2026-11-30T17:30:00Z'))).toBe('ongoing');
    expect(getEventPhase(baseEvent, Date.parse(baseEvent.ends_at))).toBe('past');
    expect(getEventPhase(baseEvent, Date.parse('2026-12-01T00:00:00Z'))).toBe('past');
  });

  it('treats published events whose end time has passed as past without mutating the record', () => {
    const pastPublished: CalendarEventSource = {
      ...baseEvent,
      status: 'published',
    };
    const snapshot = { ...pastPublished };
    const nowMs = Date.parse('2026-12-01T00:00:00Z');

    expect(getEventPhase(pastPublished, nowMs)).toBe('past');
    expect(matchesCalendarPeriod(pastPublished, 'past', nowMs)).toBe(true);
    expect(matchesCalendarPeriod(pastPublished, 'upcoming', nowMs)).toBe(false);
    expect(matchesCalendarPeriod(pastPublished, 'ongoing', nowMs)).toBe(false);
    expect(pastPublished).toEqual(snapshot);
  });

  it('gives cancellation precedence over ongoing/upcoming/past intervals', () => {
    const cancelledEvent: CalendarEventSource = {
      ...baseEvent,
      status: 'cancelled',
    };
    const duringMs = Date.parse('2026-11-30T17:30:00Z');
    const beforeMs = Date.parse('2026-11-30T16:00:00Z');
    const afterMs = Date.parse('2026-12-01T00:00:00Z');

    expect(getEventPhase(cancelledEvent, beforeMs)).toBe('cancelled');
    expect(getEventPhase(cancelledEvent, duringMs)).toBe('cancelled');
    expect(getEventPhase(cancelledEvent, afterMs)).toBe('cancelled');

    expect(matchesCalendarPeriod(cancelledEvent, 'all', duringMs)).toBe(true);
    expect(matchesCalendarPeriod(cancelledEvent, 'upcoming', beforeMs)).toBe(false);
    expect(matchesCalendarPeriod(cancelledEvent, 'ongoing', duringMs)).toBe(false);
    expect(matchesCalendarPeriod(cancelledEvent, 'past', afterMs)).toBe(false);
  });

  it('throws a controlled error for non-finite timestamps or ends_at <= starts_at', () => {
    const nowMs = Date.parse('2026-11-30T17:30:00Z');

    expect(() =>
      getEventPhase({ ...baseEvent, starts_at: 'not-a-timestamp' }, nowMs),
    ).toThrow();
    expect(() =>
      getEventPhase({ ...baseEvent, ends_at: '' }, nowMs),
    ).toThrow();
    expect(() =>
      getEventPhase({ ...baseEvent, ends_at: baseEvent.starts_at }, nowMs),
    ).toThrow();
    expect(() =>
      getEventPhase(
        {
          ...baseEvent,
          status: 'cancelled',
          starts_at: '2026-11-30T18:00:00Z',
          ends_at: '2026-11-30T17:00:00Z',
        },
        nowMs,
      ),
    ).toThrow();
    expect(() => getEventPhase(baseEvent, Number.NaN)).toThrow();
    expect(() =>
      matchesCalendarPeriod({ ...baseEvent, ends_at: baseEvent.starts_at }, 'all', nowMs),
    ).toThrow();
  });
});

describe('getCalendarMonth', () => {
  it('uses the Vietnam month across UTC day, month, and year rollovers', () => {
    // 2026-11-30T16:59:59Z is 2026-11-30 23:59:59+07:00
    expect(getCalendarMonth(new Date('2026-11-30T16:59:59Z'))).toBe('2026-11');
    // 2026-11-30T17:00:00Z is 2026-12-01 00:00:00+07:00
    expect(getCalendarMonth(new Date('2026-11-30T17:00:00Z'))).toBe('2026-12');
    // December -> January year rollover
    expect(getCalendarMonth(new Date('2026-12-31T16:59:59Z'))).toBe('2026-12');
    expect(getCalendarMonth(new Date('2026-12-31T17:00:00Z'))).toBe('2027-01');
  });

  it('handles leap-year and non-leap-year February boundaries in Vietnam time', () => {
    expect(getCalendarMonth(new Date('2024-02-28T17:00:00Z'))).toBe('2024-02');
    expect(getCalendarMonth(new Date('2024-02-29T16:59:59Z'))).toBe('2024-02');
    expect(getCalendarMonth(new Date('2024-02-29T17:00:00Z'))).toBe('2024-03');

    expect(getCalendarMonth(new Date('2026-02-28T16:59:59Z'))).toBe('2026-02');
    expect(getCalendarMonth(new Date('2026-02-28T17:00:00Z'))).toBe('2026-03');
  });

  it('is independent of the host local timezone and offset representations', () => {
    // Regardless of host local getMonth() / getUTCMonth(), the same instant in Asia/Ho_Chi_Minh resolves identically.
    const sameInstantVariants = [
      '2026-12-31T17:00:00Z',
      '2027-01-01T00:00:00+07:00',
      '2026-12-31T09:00:00-08:00',
    ];
    for (const iso of sameInstantVariants) {
      expect(getCalendarMonth(new Date(iso))).toBe('2027-01');
    }

    // Even if Date host-local or UTC getters were shifted/invoked, getCalendarMonth relies solely on Intl in Asia/Ho_Chi_Minh.
    const getMonthSpy = vi.spyOn(Date.prototype, 'getMonth').mockReturnValue(0);
    const getFullYearSpy = vi.spyOn(Date.prototype, 'getFullYear').mockReturnValue(1999);
    const getUtcMonthSpy = vi.spyOn(Date.prototype, 'getUTCMonth').mockReturnValue(0);
    try {
      const date = new Date('2026-11-30T17:00:00Z');
      expect(getCalendarMonth(date)).toBe('2026-12');
      expect(getMonthSpy).not.toHaveBeenCalled();
      expect(getFullYearSpy).not.toHaveBeenCalled();
      expect(getUtcMonthSpy).not.toHaveBeenCalled();
    } finally {
      getMonthSpy.mockRestore();
      getFullYearSpy.mockRestore();
      getUtcMonthSpy.mockRestore();
    }
  });
});

describe('readCalendarUrl & writeCalendarUrl', () => {
  const now = new Date('2026-11-30T17:00:00Z'); // 2026-12 in Vietnam

  it('defaults empty params to cards view with published status and current Vietnam month', () => {
    expect(readCalendarUrl(new URLSearchParams(), now)).toEqual({
      view: 'cards',
      month: '2026-12',
      period: 'all',
      status: 'published',
      locationType: '',
      q: '',
    });
  });

  it('defaults calendar mode status to all only when absent or invalid, preserving explicit valid status', () => {
    expect(readCalendarUrl(new URLSearchParams('view=calendar'), now)).toEqual({
      view: 'calendar',
      month: '2026-12',
      period: 'all',
      status: 'all',
      locationType: '',
      q: '',
    });

    expect(
      readCalendarUrl(new URLSearchParams('view=calendar&status=published&month=2026-11'), now),
    ).toMatchObject({
      view: 'calendar',
      status: 'published',
      month: '2026-11',
    });

    expect(readCalendarUrl(new URLSearchParams('status=all'), now)).toMatchObject({
      view: 'cards',
      status: 'all',
    });

    expect(readCalendarUrl(new URLSearchParams('view=calendar&status=draft'), now).status).toBe('all');
    expect(readCalendarUrl(new URLSearchParams('status=draft'), now).status).toBe('published');
  });

  it('parses month strictly and falls back to current Vietnam month on invalid values', () => {
    expect(readCalendarUrl(new URLSearchParams('month=0001-01'), now).month).toBe('0001-01');
    expect(readCalendarUrl(new URLSearchParams('month=9999-12'), now).month).toBe('9999-12');

    for (const invalidMonth of [
      '0000-01',
      '2026-00',
      '2026-13',
      '2026-1',
      '2026-11-01',
      '2026-11abc',
      '2026-11 ',
      ' 2026-11',
      'abcd-ef',
      '',
    ]) {
      expect(readCalendarUrl(new URLSearchParams({ month: invalidMonth }), now).month).toBe(
        '2026-12',
      );
    }
  });

  it('allowlists view, period, location_type, trims q, caps q at 100 chars, and normalizes cancelled+period', () => {
    const longQuery = `  ${'a'.repeat(120)}  `;
    const parsed = readCalendarUrl(
      new URLSearchParams({
        view: 'calendar',
        month: '2026-11',
        period: 'ongoing',
        status: 'cancelled',
        location_type: 'hybrid',
        q: longQuery,
      }),
      now,
    );

    expect(parsed).toEqual({
      view: 'calendar',
      month: '2026-11',
      period: 'all',
      status: 'cancelled',
      locationType: 'hybrid',
      q: 'a'.repeat(100),
    });

    const invalidAllowlists = readCalendarUrl(
      new URLSearchParams({
        view: 'grid',
        period: 'future',
        location_type: 'secret',
        q: ' x ',
      }),
      now,
    );

    expect(invalidAllowlists).toEqual({
      view: 'cards',
      month: '2026-12',
      period: 'all',
      status: 'published',
      locationType: '',
      q: 'x',
    });
  });

  it('writes normalized calendar and cards URLSearchParams while preserving unrelated params', () => {
    const base = new URLSearchParams('utm_source=newsletter&page=3&sort=-starts_at&status=draft');
    const calendarState = readCalendarUrl(new URLSearchParams('view=calendar&month=2026-11'), now);
    const nextCalendar = writeCalendarUrl(base, calendarState, now);

    expect(nextCalendar.get('utm_source')).toBe('newsletter');
    expect(nextCalendar.get('view')).toBe('calendar');
    expect(nextCalendar.get('month')).toBe('2026-11');
    expect(nextCalendar.get('period')).toBe('all');
    expect(nextCalendar.get('status')).toBe('all');
    expect(nextCalendar.has('page')).toBe(false);
    // Original URLSearchParams must not be mutated
    expect(base.get('page')).toBe('3');

    const backToCards = writeCalendarUrl(
      nextCalendar,
      { ...calendarState, view: 'cards', status: 'published' },
      now,
    );
    expect(backToCards.has('view')).toBe(false);
    expect(backToCards.get('month')).toBe('2026-11');
    expect(backToCards.get('period')).toBe('all');
    expect(backToCards.get('status')).toBe('published');
    expect(backToCards.get('utm_source')).toBe('newsletter');

    // Staying in Cards mode from a clean Cards URL does not inject month/period/view params.
    const cardsOnly = writeCalendarUrl(
      new URLSearchParams('utm_source=home&page=2'),
      {
        view: 'cards',
        month: '2026-12',
        period: 'all',
        status: 'all',
        locationType: 'online',
        q: '  rust  ',
      },
      now,
    );
    expect(cardsOnly.has('view')).toBe(false);
    expect(cardsOnly.has('month')).toBe(false);
    expect(cardsOnly.has('period')).toBe(false);
    expect(cardsOnly.get('status')).toBe('all');
    expect(cardsOnly.get('location_type')).toBe('online');
    expect(cardsOnly.get('q')).toBe('rust');
    expect(cardsOnly.get('utm_source')).toBe('home');
    expect(cardsOnly.get('page')).toBe('2');
  });
});

describe('toCalendarEvent', () => {
  it('projects original ISO strings, literal title, allDay=false, and encoded internal URL', () => {
    expect(toCalendarEvent(baseEvent)).toEqual({
      id: baseEvent.id,
      title: baseEvent.title,
      start: baseEvent.starts_at,
      end: baseEvent.ends_at,
      allDay: false,
      url: '/events/event-1',
    });

    const specialIdEvent: CalendarEventSource = {
      ...baseEvent,
      id: 'ev/1?a=2#frag',
      starts_at: '2026-12-01T00:00:00+07:00',
      ends_at: '2026-12-01T02:00:00+07:00',
    };
    expect(toCalendarEvent(specialIdEvent)).toEqual({
      id: 'ev/1?a=2#frag',
      title: baseEvent.title,
      start: '2026-12-01T00:00:00+07:00',
      end: '2026-12-01T02:00:00+07:00',
      allDay: false,
      url: '/events/ev%2F1%3Fa%3D2%23frag',
    });
  });

  it('throws on invalid timestamps, ends_at <= starts_at, or empty id', () => {
    expect(() => toCalendarEvent({ ...baseEvent, starts_at: 'invalid' })).toThrow();
    expect(() => toCalendarEvent({ ...baseEvent, ends_at: baseEvent.starts_at })).toThrow();
    expect(() => toCalendarEvent({ ...baseEvent, id: '   ' })).toThrow();
  });
});
