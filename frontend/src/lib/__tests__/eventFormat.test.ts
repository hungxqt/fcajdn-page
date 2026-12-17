import { describe, expect, it } from 'vitest';
import { formatReadableDateRange, formatReadableDateTime } from '../eventFormat';

describe('formatReadableDateTime', () => {
  it('spells out the month and uses Vietnam time', () => {
    // 05:00 UTC is 12:00 PM in Ho Chi Minh City; 01/11 would read as 1 November to day/month readers.
    expect(formatReadableDateTime('2027-01-11T05:00:00Z')).toMatch(/^Jan 11, 2027, 12:00\sPM$/u);
  });

  it('returns a dash for missing or invalid values', () => {
    expect(formatReadableDateTime(null)).toBe('—');
    expect(formatReadableDateTime(undefined)).toBe('—');
    expect(formatReadableDateTime('not-a-date')).toBe('—');
  });
});

describe('formatReadableDateRange', () => {
  it('names the day once for a same-day event', () => {
    expect(formatReadableDateRange('2026-12-12T02:00:00Z', '2026-12-12T05:00:00Z')).toMatch(
      /^Dec 12, 2026, 09:00\sAM – 12:00\sPM$/u,
    );
  });

  it('spells out both ends of a multi-day event', () => {
    expect(formatReadableDateRange('2026-12-12T02:00:00Z', '2026-12-13T10:00:00Z')).toMatch(
      /^Dec 12, 2026, 09:00\sAM – Dec 13, 2026, 05:00\sPM$/u,
    );
    expect(formatReadableDateRange('not-a-date', '2026-12-13T10:00:00Z')).toBe('—');
  });
});
