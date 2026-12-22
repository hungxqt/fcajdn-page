import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api';
import { downloadEventIcs, downloadSessionIcs } from '../calendarIcs';
import { clearCsrfToken } from '../csrf';
import { setTransitionHandler } from '../requestIdentity';

describe('downloadEventIcs (Feature 3 API-76)', () => {
  beforeEach(() => {
    clearCsrfToken();
    setTransitionHandler(null);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('sends credentials: "include" without Authorization header, validates text/calendar, triggers <a download="event-<id>.ics">, and revokes Blob URL', async () => {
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
    expect(init?.credentials).toBe('include');
    expect(new Headers(init?.headers).get('Authorization')).toBeNull();

    expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(clickedHref).toBe('blob:http://localhost/ics-1');
    expect(clickedDownload).toBe('event-ev-99.ics');
    expect(revokeObjectUrlSpy).toHaveBeenCalledWith('blob:http://localhost/ics-1');
  });

  it('requests an account transition on 401 and parses JSON ErrorDetailBody on errors', async () => {
    const onUnauthorized = vi.fn(async () => 'in_place' as const);
    setTransitionHandler(onUnauthorized);

    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'unauthorized', description: 'Session revoked' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(downloadEventIcs('ev-1')).rejects.toMatchObject({
      status: 401,
      code: 'unauthorized',
    });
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

  it('downloadSessionIcs requests per-talk endpoint with optional alarm and triggers download', async () => {
    const createObjectUrlSpy = vi
      .spyOn(URL, 'createObjectURL')
      .mockReturnValue('blob:http://localhost/session-ics-1');
    const revokeObjectUrlSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => {});

    let capturedHref = '';
    let capturedDownload = '';
    const origAppend = document.body.appendChild.bind(document.body);
    vi.spyOn(document.body, 'appendChild').mockImplementation((node) => {
      if (node instanceof HTMLAnchorElement) {
        capturedHref = node.href;
        capturedDownload = node.download;
      }
      return origAppend(node);
    });

    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n', {
        status: 200,
        headers: { 'Content-Type': 'text/calendar; charset=utf-8' },
      }),
    );

    await downloadSessionIcs('ev-42', 'sub-77', undefined, { alarm: 30 });

    expect(fetchSpy).toHaveBeenCalledTimes(1);
    const [url, init] = fetchSpy.mock.calls[0];
    expect(url).toBe('/api/v1/events/ev-42/sessions/sub-77/calendar.ics?alarm=30');
    expect(init?.credentials).toBe('include');
    expect(capturedHref).toBe('blob:http://localhost/session-ics-1');
    expect(capturedDownload).toBe('session-sub-77.ics');
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
    expect(revokeObjectUrlSpy).toHaveBeenCalledWith('blob:http://localhost/session-ics-1');
  });
});
