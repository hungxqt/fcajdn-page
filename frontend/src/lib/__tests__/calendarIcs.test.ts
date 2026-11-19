import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, setUnauthorizedHandler } from '../api';
import { downloadEventIcs } from '../calendarIcs';
import { clearSession, loadSession, saveSession } from '../storage';

describe('downloadEventIcs (Feature 3 API-76)', () => {
  beforeEach(() => {
    clearSession();
    setUnauthorizedHandler(null);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('attaches Authorization Bearer when authenticated, validates text/calendar, triggers <a download="event-<id>.ics">, and revokes Blob URL', async () => {
    saveSession('bearer-jwt-123', 3600);

    const createObjectUrlSpy = vi
      .spyOn(URL, 'createObjectURL')
      .mockReturnValue('blob:http://localhost/ics-1');
    const revokeObjectUrlSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);

    let clickedHref = '';
    let clickedDownload = '';
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(function (this: HTMLAnchorElement) {
        clickedHref = this.href;
        clickedDownload = this.download;
      });

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n', {
        status: 200,
        headers: { 'Content-Type': 'text/calendar; charset=utf-8' },
      }),
    );

    await downloadEventIcs('ev-99');

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/v1/events/ev-99/calendar.ics');
    expect((init?.headers as Record<string, string>).Authorization).toBe('Bearer bearer-jwt-123');

    expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(clickedHref).toBe('blob:http://localhost/ics-1');
    expect(clickedDownload).toBe('event-ev-99.ics');
    expect(revokeObjectUrlSpy).toHaveBeenCalledWith('blob:http://localhost/ics-1');
  });

  it('omits Authorization header when downloading as a guest', async () => {
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:http://localhost/guest-ics');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n', {
        status: 200,
        headers: { 'Content-Type': 'text/calendar' },
      }),
    );

    await downloadEventIcs('ev-guest');

    const [, init] = fetchMock.mock.calls[0];
    expect((init?.headers as Record<string, string>).Authorization).toBeUndefined();
  });

  it('clears session and invokes unauthorizedHandler on 401 when token was sent, and parses JSON ErrorDetailBody on errors', async () => {
    saveSession('expired-token', 3600);
    const onUnauthorized = vi.fn();
    setUnauthorizedHandler(onUnauthorized);

    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'unauthorized', description: 'Token revoked' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(downloadEventIcs('ev-1')).rejects.toMatchObject({
      status: 401,
      code: 'unauthorized',
    });
    expect(loadSession()).toBeNull();
    expect(onUnauthorized).toHaveBeenCalledTimes(1);

    // 404 JSON error
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'event_not_found', description: 'Draft event' }), {
        status: 404,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(downloadEventIcs('ev-draft')).rejects.toMatchObject({
      status: 404,
      code: 'event_not_found',
    });
  });

  it('rejects unexpected non-calendar Content-Type on 200 responses', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('<html>fallback</html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html; charset=utf-8' },
      }),
    );

    await expect(downloadEventIcs('ev-html')).rejects.toBeInstanceOf(ApiError);
  });
});
