import { describe, expect, it } from 'vitest';
import { formatClockTime, formatDateAtTime, formatEventSchedule } from '../eventFormat';

describe('event page date and time', () => {
  it('spells the month out and shows Vietnam time with its offset', () => {
    expect(formatClockTime('2027-12-11T02:00:00Z')).toBe('9:00 AM');
    expect(formatDateAtTime('2027-12-10T10:00:00Z')).toBe('December 10, 2027 at 5:00 PM');
    expect(formatEventSchedule('2027-12-11T02:00:00Z', '2027-12-11T10:00:00Z')).toEqual({
      date: 'Saturday, December 11, 2027',
      time: '9:00 AM – 5:00 PM (GMT+7)',
    });
  });

  it('uses the Vietnam calendar day, not the UTC one', () => {
    // 18:00 UTC on December 10 is already December 11 in Vietnam.
    expect(formatEventSchedule('2027-12-10T18:00:00Z', '2027-12-10T20:00:00Z')).toEqual({
      date: 'Saturday, December 11, 2027',
      time: '1:00 AM – 3:00 AM (GMT+7)',
    });
  });

  it('states start and end for a multi-day event', () => {
    expect(formatEventSchedule('2027-12-11T02:00:00Z', '2027-12-12T10:00:00Z')).toEqual({
      date: 'Saturday, December 11 – Sunday, December 12, 2027',
      time: 'Starts 9:00 AM · Ends 5:00 PM (GMT+7)',
    });
    expect(formatEventSchedule('2027-12-31T02:00:00Z', '2028-01-01T10:00:00Z').date).toBe(
      'Friday, December 31, 2027 – Saturday, January 1, 2028',
    );
  });

  it('reports unusable dates instead of guessing', () => {
    expect(formatEventSchedule('not a date', '2027-12-11T10:00:00Z')).toEqual({ date: 'Date unavailable', time: '—' });
    expect(formatDateAtTime('')).toBe('Date unavailable');
    expect(formatClockTime('nope')).toBe('—');
  });
});
