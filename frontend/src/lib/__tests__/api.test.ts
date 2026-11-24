import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiFetch, ApiError, setUnauthorizedHandler } from '../api';
import { clearCsrfToken, setCsrfToken } from '../csrf';
import { purgeLegacyAuthStorage } from '../storage';

describe('apiFetch HttpOnly cookie & CSRF handling', () => {
  beforeEach(() => {
    clearCsrfToken();
    purgeLegacyAuthStorage();
    setUnauthorizedHandler(null);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('sends GET requests with credentials: "include", no Authorization header, and no Web Storage tokens', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ ok: true }), { status: 200 }),
    );

    const res = await apiFetch<{ ok: boolean }>('/api/v1/events', {
      query: { page: 2, status: 'published' },
    });

    expect(res.ok).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/v1/events?page=2&status=published');
    expect(init?.credentials).toBe('include');
    const headers = new Headers(init?.headers);
    expect(headers.get('Authorization')).toBeNull();
    expect(headers.get('X-CSRF-Token')).toBeNull();
    expect(window.sessionStorage.getItem('eventhub_access_token')).toBeNull();
    expect(window.localStorage.getItem('eventhub_access_token')).toBeNull();
  });

  it('fetches CSRF token once for mutations and attaches X-CSRF-Token header', async () => {
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ csrf_token: 'p.guest-token-1' }), { status: 200 }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ id: 'reg-1' }), { status: 201 }),
      );

    const res = await apiFetch<{ id: string }>('/api/v1/events/ev-1/registrations', {
      method: 'POST',
      body: { reason: 'Learning Rust' },
    });

    expect(res.id).toBe('reg-1');
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(fetchMock.mock.calls[0][0]).toBe('/api/v1/auth/csrf');
    expect(fetchMock.mock.calls[0][1]?.credentials).toBe('include');

    const [postUrl, postInit] = fetchMock.mock.calls[1];
    expect(postUrl).toBe('/api/v1/events/ev-1/registrations');
    expect(postInit?.credentials).toBe('include');
    expect(new Headers(postInit?.headers).get('X-CSRF-Token')).toBe('p.guest-token-1');
  });

  it('refreshes CSRF token and retries once on 403 csrf_invalid', async () => {
    setCsrfToken('p.stale-token');

    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'csrf_invalid', description: 'Mismatch' }), {
          status: 403,
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ csrf_token: 'a.fresh-token' }), { status: 200 }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ saved: true }), { status: 200 }),
      );

    const res = await apiFetch<{ saved: boolean }>('/api/v1/me', {
      method: 'PATCH',
      body: { name: 'Lan' },
    });

    expect(res.saved).toBe(true);
    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(new Headers(fetchMock.mock.calls[0][1]?.headers).get('X-CSRF-Token')).toBe(
      'p.stale-token',
    );
    expect(fetchMock.mock.calls[1][0]).toBe('/api/v1/auth/csrf');
    expect(new Headers(fetchMock.mock.calls[2][1]?.headers).get('X-CSRF-Token')).toBe(
      'a.fresh-token',
    );
  });

  it('refuses non-API absolute or external URLs so credentials and CSRF tokens never leak', async () => {
    setCsrfToken('a.secret');
    await expect(apiFetch('https://s3.example.com/upload')).rejects.toThrow(
      /Refusing non-API relative URL/,
    );
  });

  it('retries transient 503 responses respecting Retry-After on idempotent requests', async () => {
    setCsrfToken('a.csrf-token');
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'service_unavailable' }), {
          status: 503,
          headers: { 'Retry-After': '0' },
        }),
      )
      .mockResolvedValueOnce(new Response(JSON.stringify({ id: 'sub-1' }), { status: 200 }));

    const res = await apiFetch<{ id: string }>(
      '/api/v1/me/speaker-submissions/sub-1/files/f-1/complete',
      { method: 'POST', retryOnTransient: true, maxAttempts: 3 },
    );

    expect(res.id).toBe('sub-1');
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('clears CSRF state and triggers unauthorized handler on 401', async () => {
    setCsrfToken('a.csrf-token');
    const onUnauth = vi.fn();
    setUnauthorizedHandler(onUnauth);

    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({ error: 'unauthorized', description: 'Session expired' }),
        { status: 401 },
      ),
    );

    await expect(apiFetch('/api/v1/me')).rejects.toBeInstanceOf(ApiError);
    expect(onUnauth).toHaveBeenCalledTimes(1);
    expect(window.sessionStorage.getItem('eventhub_access_token')).toBeNull();
  });
});
