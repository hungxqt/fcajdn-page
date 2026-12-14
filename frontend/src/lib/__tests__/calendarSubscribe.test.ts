import { describe, expect, it } from 'vitest';
import {
  applyFeedAlarmParam,
  buildGoogleCalendarSubscribeUrl,
  buildOutlookWebSubscribeUrl,
  parseReminderMinutes,
  toAbsoluteCalendarUrl,
  toWebcalUrl,
} from '../calendarSubscribe';

describe('calendarSubscribe URL helpers', () => {
  it('normalizes relative and http/https URLs to absolute and webcal://', () => {
    expect(toAbsoluteCalendarUrl('/api/v1/events/feed.ics', 'https://fcaj.example.test')).toBe(
      'https://fcaj.example.test/api/v1/events/feed.ics',
    );
    expect(toWebcalUrl('https://fcaj.example.test/api/v1/events/feed.ics')).toBe(
      'webcal://fcaj.example.test/api/v1/events/feed.ics',
    );
    expect(toWebcalUrl('http://localhost:5150/api/v1/calendar/me/abc.ics')).toBe(
      'webcal://localhost:5150/api/v1/calendar/me/abc.ics',
    );
    expect(toWebcalUrl('/api/v1/events/feed.ics?series=rust', 'https://fcaj.example.test')).toBe(
      'webcal://fcaj.example.test/api/v1/events/feed.ics?series=rust',
    );
  });

  it('builds Google Calendar and Outlook Web subscribe links from webcal URLs', () => {
    const feed = 'https://fcaj.example.test/api/v1/events/feed.ics?series=cloud';
    const google = buildGoogleCalendarSubscribeUrl(feed);
    expect(google).toBe(
      `https://calendar.google.com/calendar/r?cid=${encodeURIComponent('webcal://fcaj.example.test/api/v1/events/feed.ics?series=cloud')}`,
    );

    const outlook = buildOutlookWebSubscribeUrl(feed, 'FCAJ Cloud');
    const parsed = new URL(outlook);
    expect(parsed.origin).toBe('https://outlook.live.com');
    expect(parsed.pathname).toBe('/calendar/0/addfromweb');
    expect(parsed.searchParams.get('url')).toBe('webcal://fcaj.example.test/api/v1/events/feed.ics?series=cloud');
    expect(parsed.searchParams.get('name')).toBe('FCAJ Cloud');
  });

  it('applies or clears alarm query parameter and parses supported reminder options', () => {
    expect(applyFeedAlarmParam('/api/v1/events/feed.ics?series=rust', 30)).toBe(
      '/api/v1/events/feed.ics?series=rust&alarm=30',
    );
    expect(applyFeedAlarmParam('https://fcaj.example.test/api/v1/events/feed.ics?alarm=15', null)).toBe(
      'https://fcaj.example.test/api/v1/events/feed.ics',
    );
    expect(parseReminderMinutes('15')).toBe(15);
    expect(parseReminderMinutes('30')).toBe(30);
    expect(parseReminderMinutes('60')).toBe(60);
    expect(parseReminderMinutes('1440')).toBe(1440);
    expect(parseReminderMinutes('99')).toBeNull();
    expect(parseReminderMinutes('')).toBeNull();
  });
});
