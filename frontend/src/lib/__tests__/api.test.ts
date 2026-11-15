import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiFetch, ApiError, setUnauthorizedHandler } from '../api';
import { clearSession, loadSession, saveSession } from '../storage';

describe('apiFetch & sessionStorage token handling', () => {
  beforeEach(() => {
    clearSession();
    setUnauthorizedHandler(null);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('stores only token and expiry in sessionStorage and attaches Bearer on /api/* URLs', async () => {
    saveSession('jwt-abc', 3600);
    expect(loadSession()?.accessToken).toBe('jwt-abc');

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
    expect((init?.headers as Record<string, string>).Authorization).toBe('Bearer jwt-abc');
  });

  it('refuses non-API absolute or external URLs so bearer tokens never leak', async () => {
    saveSession('secret-jwt', 3600);
    await expect(apiFetch('https://s3.example.com/upload')).rejects.toThrow(
      /Refusing non-API relative URL/,
    );
  });

  it('retries transient 503 responses respecting Retry-After on idempotent requests', async () => {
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

  it('clears token and triggers unauthorized handler on 401', async () => {
    saveSession('stale-jwt', 3600);
    const onUnauth = vi.fn();
    setUnauthorizedHandler(onUnauth);

    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({ error: 'unauthorized', description: 'Expired token' }),
        { status: 401 },
      ),
    );

    await expect(apiFetch('/api/v1/me')).rejects.toBeInstanceOf(ApiError);
    expect(loadSession()).toBeNull();
    expect(onUnauth).toHaveBeenCalledTimes(1);
  });
});
