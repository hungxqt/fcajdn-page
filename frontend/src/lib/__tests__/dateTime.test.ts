import { describe, expect, it } from 'vitest';
import { formatDateRange, formatEventDateTime, toDatetimeLocalValue, toIsoUtcOrNull } from '../format';

const TECHNICAL_ZONE_LABEL = /Asia\/|\(GMT|\(UTC|UTC|GMT|ICT|\+07/;

describe('English date and time presentation in the configured time zone', () => {
  it('renders a UTC instant in Ho Chi Minh City time using en-US style', () => {
    const text = formatEventDateTime('2026-12-20T02:00:00Z');
    expect(text).toBe('12/20/2026, 09:00 AM');
    expect(text).not.toMatch(TECHNICAL_ZONE_LABEL);
    expect(formatDateRange('2026-12-20T02:00:00Z', '2026-12-20T04:00:00Z'))
      .toBe('12/20/2026, 09:00 AM – 11:00 AM');
  });

  it('renders the same instant identically for every equivalent API offset', () => {
    for (const iso of [
      '2026-12-20T02:00:00Z',
      '2026-12-20T09:00:00+07:00',
      '2026-12-20T11:00:00+09:00',
      '2026-12-19T18:00:00-08:00',
    ]) {
      expect(formatEventDateTime(iso)).toBe('12/20/2026, 09:00 AM');
    }
  });

  it('converts before comparing calendar days across month and year boundaries', () => {
    expect(formatEventDateTime('2026-12-31T16:59:00Z')).toBe('12/31/2026, 11:59 PM');
    expect(formatEventDateTime('2026-12-31T17:00:00Z')).toBe('01/01/2027, 12:00 AM');
    expect(formatEventDateTime('2026-02-28T17:30:00Z')).toBe('03/01/2026, 12:30 AM');
    expect(formatDateRange('2026-12-31T16:30:00Z', '2026-12-31T17:30:00Z'))
      .toBe('12/31/2026, 11:30 PM – 01/01/2027, 12:30 AM');
    expect(formatDateRange('2026-12-20T23:30:00Z', '2026-12-21T00:30:00Z'))
      .toBe('12/21/2026, 06:30 AM – 07:30 AM');
    expect(formatEventDateTime('2026-12-20T17:00:00Z')).toBe('12/21/2026, 12:00 AM');
  });

  it('shows a placeholder for missing or unparseable values', () => {
    expect(formatEventDateTime(null)).toBe('—');
    expect(formatEventDateTime(undefined)).toBe('—');
    expect(formatEventDateTime('')).toBe('—');
    expect(formatEventDateTime('bad')).toBe('—');
    expect(formatDateRange('bad', '2026-12-20T04:00:00Z')).toBe('—');
  });
});

describe('explicit timezone editor conversion', () => {
  it.each(['Asia/Ho_Chi_Minh', 'UTC', 'Asia/Tokyo', 'Asia/Singapore', 'America/Los_Angeles', 'Europe/Paris'])(
    'round trips seconds and milliseconds in %s without using the host timezone', (zone) => {
      const iso = '2026-12-31T17:15:23.456Z';
      expect(toIsoUtcOrNull(toDatetimeLocalValue(iso, zone), zone)).toBe(iso);
    },
  );

  it('defaults the editor to Ho Chi Minh City wall time', () => {
    expect(toDatetimeLocalValue('2026-12-20T02:00:00Z')).toBe('2026-12-20T09:00');
    expect(toDatetimeLocalValue('2026-12-31T17:00:00Z')).toBe('2027-01-01T00:00');
  });

  it('interprets newly entered wall time in the chosen timezone', () => {
    expect(toIsoUtcOrNull('2026-12-20T09:00')).toBe('2026-12-20T02:00:00.000Z');
    expect(toIsoUtcOrNull('2027-01-01T00:00')).toBe('2026-12-31T17:00:00.000Z');
    expect(toIsoUtcOrNull('2026-12-20T09:00', 'Asia/Tokyo')).toBe('2026-12-20T00:00:00.000Z');
    expect(toIsoUtcOrNull('2026-02-30T09:00')).toBeNull();
    expect(toIsoUtcOrNull('2026-12-20T09:00', 'bad/zone')).toBeNull();
    expect(toIsoUtcOrNull('')).toBeNull();
  });

  it('rejects new DST gaps and overlaps but preserves an existing overlap instant', () => {
    const zone = 'America/Los_Angeles';
    expect(toIsoUtcOrNull('2026-03-08T02:30', zone)).toBeNull();
    expect(toIsoUtcOrNull('2026-11-01T01:30', zone)).toBeNull();
    for (const original of ['2026-11-01T08:30:00Z', '2026-11-01T09:30:00Z']) {
      expect(toIsoUtcOrNull(toDatetimeLocalValue(original, zone), zone, original)).toBe(original);
    }
  });
});
