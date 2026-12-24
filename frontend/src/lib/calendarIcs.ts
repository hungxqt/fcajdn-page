import { AccountContextBlockedError } from './requestIdentity';
import { ApiError, fetchWithAccountContext, notifyUnauthorized } from './api';
import type { ErrorDetailBody } from '../types/api';

async function parseErrorDetail(res: Response): Promise<ErrorDetailBody | null> {
  const text = await res.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as ErrorDetailBody;
  } catch {
    return { description: text };
  }
}

function parseRetryAfterSeconds(header: string | null): number | null {
  if (!header) return null;
  const secs = Number(header);
  if (Number.isFinite(secs) && secs >= 0) return secs;
  const targetMs = Date.parse(header);
  if (Number.isFinite(targetMs)) {
    return Math.max(0, Math.ceil((targetMs - Date.now()) / 1000));
  }
  return null;
}

async function downloadIcsFromUrl(
  url: string,
  fallbackFilename: string,
  signal?: AbortSignal,
): Promise<void> {
  const headers: Record<string, string> = {
    Accept: 'text/calendar, application/json',
  };

  let res: Response;
  try {
    // Sends the tab's identity (`X-Account-Context`) like every other API call site.
    res = await fetchWithAccountContext(url, { credentials: 'include', headers }, signal);
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    if (err instanceof AccountContextBlockedError) {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description: 'Could not connect to the server. Check your connection and try again.',
    });
  }

  if (!res.ok) {
    const requestId = res.headers.get('x-request-id');
    const retryAfterSeconds = parseRetryAfterSeconds(res.headers.get('retry-after'));
    const body = await parseErrorDetail(res);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || 'The request failed.';

    if (res.status === 401 && code !== 'invalid_credentials') {
      notifyUnauthorized();
    }

    throw new ApiError({
      status: res.status,
      code,
      description,
      errors: body?.errors,
      requestId,
      retryAfterSeconds,
    });
  }

  const contentType = (res.headers.get('content-type') || '').toLowerCase();
  if (!contentType.startsWith('text/calendar')) {
    throw new ApiError({
      status: res.status,
      code: 'invalid_response',
      description: 'The calendar file format is invalid.',
    });
  }

  const blob = await res.blob();
  const blobUrl = URL.createObjectURL(blob);
  try {
    const anchor = document.createElement('a');
    anchor.href = blobUrl;
    anchor.download = fallbackFilename;
    anchor.className = 'sr-only';
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
  } finally {
    URL.revokeObjectURL(blobUrl);
  }
}

/**
 * Downloads an RFC 5545 `.ics` file from `GET /api/v1/events/{event_id}/calendar.ics` (`API-76`).
 * Uses HttpOnly cookie credentials (`credentials: 'include'`) so confirmed attendees/speakers
 * receive authorized details (`online_url`) without storing or passing bearer tokens in JS.
 */
export async function downloadEventIcs(
  eventId: string,
  signal?: AbortSignal,
  options?: { alarm?: number | null },
): Promise<void> {
  const qs = options?.alarm ? `?alarm=${encodeURIComponent(String(options.alarm))}` : '';
  const url = `/api/v1/events/${encodeURIComponent(eventId)}/calendar.ics${qs}`;
  await downloadIcsFromUrl(url, `event-${eventId}.ics`, signal);
}

/**
 * Downloads an RFC 5545 `.ics` file for a single scheduled approved talk session (`P4-F07-T05`).
 */
export async function downloadSessionIcs(
  eventId: string,
  submissionId: string,
  signal?: AbortSignal,
  options?: { alarm?: number | null },
): Promise<void> {
  const qs = options?.alarm ? `?alarm=${encodeURIComponent(String(options.alarm))}` : '';
  const url = `/api/v1/events/${encodeURIComponent(eventId)}/sessions/${encodeURIComponent(submissionId)}/calendar.ics${qs}`;
  await downloadIcsFromUrl(url, `session-${submissionId}.ics`, signal);
}
