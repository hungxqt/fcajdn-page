import { ApiError, notifyUnauthorized } from './api';
import { getAccessToken } from './storage';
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

/**
 * Downloads an RFC 5545 `.ics` file from `GET /api/v1/events/{event_id}/calendar.ics` (`API-76`).
 * Attaches `Authorization: Bearer` when signed in so confirmed attendees/speakers receive
 * authorized details (`online_url`) without leaking tokens in query strings.
 */
export async function downloadEventIcs(eventId: string, signal?: AbortSignal): Promise<void> {
  const url = `/api/v1/events/${encodeURIComponent(eventId)}/calendar.ics`;
  const headers: Record<string, string> = {
    Accept: 'text/calendar, application/json',
  };

  const token = getAccessToken();
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }

  let res: Response;
  try {
    res = await fetch(url, {
      method: 'GET',
      headers,
      signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw err;
    }
    throw new ApiError({
      status: 0,
      code: 'network_error',
      description: 'Không thể kết nối đến máy chủ. Vui lòng kiểm tra mạng và thử lại.',
    });
  }

  if (!res.ok) {
    const requestId = res.headers.get('x-request-id');
    const retryAfterSeconds = parseRetryAfterSeconds(res.headers.get('retry-after'));
    const body = await parseErrorDetail(res);
    const code = body?.error || `http_${res.status}`;
    const description = body?.description || `Yêu cầu thất bại (${res.status})`;

    if (res.status === 401 && token && code !== 'invalid_credentials') {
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
      description: 'Định dạng tệp lịch trả về không hợp lệ.',
    });
  }

  const blob = await res.blob();
  const blobUrl = URL.createObjectURL(blob);
  try {
    const anchor = document.createElement('a');
    anchor.href = blobUrl;
    anchor.download = `event-${eventId}.ics`;
    anchor.className = 'sr-only';
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
  } finally {
    URL.revokeObjectURL(blobUrl);
  }
}
