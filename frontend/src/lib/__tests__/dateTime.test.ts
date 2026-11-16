import { describe, expect, it } from 'vitest';
import { formatDateRange, formatEventDateTime, toDatetimeLocalValue, toIsoUtcOrNull } from '../format';

const TECHNICAL_ZONE_LABEL = /Asia\/|\(GMT|\(UTC|UTC|GMT|ICT|\+07/;

describe('Vietnamese date/time presentation (design 8.17)', () => {
  it('renders a UTC instant in Vietnam time as dd/MM/yyyy, HH:mm with no zone suffix', () => {
    const text = formatEventDateTime('2026-12-20T02:00:00Z');
    expect(text).toBe('20/12/2026, 09:00');
    expect(text).not.toMatch(TECHNICAL_ZONE_LABEL);
    expect(formatDateRange('2026-12-20T02:00:00Z', '2026-12-20T04:00:00Z')).toBe('20/12/2026, 09:00 – 11:00');
  });

  it('renders the same instant identically whatever offset the API string carries', () => {
    for (const iso of ['2026-12-20T02:00:00Z', '2026-12-20T09:00:00+07:00', '2026-12-20T11:00:00+09:00', '2026-12-19T18:00:00-08:00']) {
      expect(formatEventDateTime(iso)).toBe('20/12/2026, 09:00');
    }
  });

  it('converts before comparing calendar days near midnight and across month/year rollover', () => {
    expect(formatEventDateTime('2026-12-31T16:59:00Z')).toBe('31/12/2026, 23:59');
    expect(formatEventDateTime('2026-12-31T17:00:00Z')).toBe('01/01/2027, 00:00');
    expect(formatEventDateTime('2026-02-28T17:30:00Z')).toBe('01/03/2026, 00:30');
    // Same UTC day, different Vietnam days.
    expect(formatDateRange('2026-12-31T16:30:00Z', '2026-12-31T17:30:00Z'))
      .toBe('31/12/2026, 23:30 – 01/01/2027, 00:30');
    // Different UTC days, same Vietnam day.
    expect(formatDateRange('2026-12-20T23:30:00Z', '2026-12-21T00:30:00Z')).toBe('21/12/2026, 06:30 – 07:30');
    // Midnight renders as 00:00, never 24:00.
    expect(formatEventDateTime('2026-12-20T17:00:00Z')).toBe('21/12/2026, 00:00');
  });

  it('shows a placeholder for missing or unparseable values instead of raw strings', () => {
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

  it('defaults the editor to Vietnam wall time', () => {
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

  it('rejects new DST gaps/overlaps, but preserves an existing overlap instant', () => {
    const zone = 'America/Los_Angeles';
    expect(toIsoUtcOrNull('2026-03-08T02:30', zone)).toBeNull();
    expect(toIsoUtcOrNull('2026-11-01T01:30', zone)).toBeNull();
    for (const original of ['2026-11-01T08:30:00Z', '2026-11-01T09:30:00Z']) {
      expect(toIsoUtcOrNull(toDatetimeLocalValue(original, zone), zone, original)).toBe(original);
    }
  });
});
