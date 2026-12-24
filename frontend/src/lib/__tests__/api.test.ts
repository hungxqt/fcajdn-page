import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiFetch, ApiError, uploadEventBanner } from '../api';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../csrf';
import { classifyAuthFailure, extractFieldErrors, getFriendlyErrorMessage, getRateLimitRetrySeconds } from '../errors';
import { setTransitionHandler } from '../requestIdentity';
import { purgeLegacyAuthStorage } from '../storage';

describe('apiFetch HttpOnly cookie, CSRF & resilient transport handling', () => {
  beforeEach(() => {
    clearCsrfToken();
    purgeLegacyAuthStorage();
    setTransitionHandler(null);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('refreshes CSRF and resends the same event cover upload only once', async () => {
    setCsrfToken('a.stale-token');
    const rejected = () => new Response(JSON.stringify({ error: 'csrf_invalid' }), { status: 403 });
    const fetchMock = vi.spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(rejected())
      .mockResolvedValueOnce(new Response(JSON.stringify({ csrf_token: 'a.fresh-token' })))
      .mockResolvedValueOnce(rejected());
    await expect(uploadEventBanner({
      eventId: 'event', bannerVersion: '2', attemptId: 'same-attempt',
      file: new File(['image'], 'cover.png', { type: 'image/png' }),
    })).rejects.toMatchObject({ code: 'csrf_invalid' });

    expect(fetchMock).toHaveBeenCalledTimes(3);
    const [first, refresh, second] = fetchMock.mock.calls;
    expect(refresh[0]).toBe('/api/v1/auth/csrf');
    expect(second[0]).toBe(first[0]);
    const headers = new Headers(second[1]?.headers);
    expect(headers.get('X-CSRF-Token')).toBe('a.fresh-token');
    expect(headers.get('If-Match')).toBe('"banner-2"');
    expect(headers.get('Upload-Attempt-ID')).toBe('same-attempt');
    expect((second[1]?.body as FormData).get('file')).toMatchObject({ name: 'cover.png' });
  });

  it.each([
    ['new_password', 'same_as_current', 'The new password must differ from your current password.'],
    ['estimated_duration_minutes', 'out_of_range', 'Enter a talk duration between 5 and 480 minutes.'],
    ['overall_rating', 'range', 'Select a rating from 1 to 5 stars.'],
  ])('describes %s validation with the field-specific message', (field, code, message) => {
    const error = new ApiError({
      status: 422, code: 'validation_failed', description: '',
      errors: { [field]: [{ code, message: '' }] },
    });
    expect(getFriendlyErrorMessage(error)).toBe(message);
    expect(extractFieldErrors(error)[field]).toBe(message);
  });

  it('uses the event cover limit for a 413 response', async () => {
    setCsrfToken('a.upload-token');
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(null, { status: 413 }));
    try {
      await uploadEventBanner({
        eventId: 'event', bannerVersion: '0', attemptId: 'attempt',
        file: new File(['image'], 'cover.png'),
      });
      throw new Error('Expected upload to fail');
    } catch (err) {
      expect(getFriendlyErrorMessage(err)).toBe('The cover image exceeds the 5 MiB size limit.');
    }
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

  it.each([200, 422])('honors caller cancellation during a %s response body', async (status) => {
    const caller = new AbortController();
    const response = new Response(null, { status });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(response);
    let bodyStarted!: () => void;
    const readingBody = new Promise<void>((resolve) => { bodyStarted = resolve; });
    vi.spyOn(response, 'text').mockImplementation(() => {
      const signal = fetchMock.mock.calls[0][1]?.signal;
      bodyStarted();
      if (!signal) throw new Error('Expected a request abort signal');
      return new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(signal.reason), { once: true });
      });
    });

    const pending = apiFetch('/api/v1/events', { signal: caller.signal, retryOnTransient: false });
    const settled = pending.catch((error: unknown) => error);
    await readingBody;
    caller.abort();

    expect(fetchMock.mock.calls[0][1]?.signal?.aborted).toBe(true);
    expect(await settled).toMatchObject({ name: 'AbortError' });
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

  it('refreshes CSRF token and retries at most once on 403 csrf_invalid', async () => {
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

  it('never loops infinitely if repeated 403 csrf_invalid occurs after a refresh', async () => {
    setCsrfToken('p.stale');
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'csrf_invalid' }), { status: 403 }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ csrf_token: 'p.refreshed' }), { status: 200 }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'csrf_invalid', description: 'Still invalid' }), {
          status: 403,
        }),
      );

    await expect(
      apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'A' } }),
    ).rejects.toMatchObject({ code: 'csrf_invalid' });
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it('refuses non-API absolute or external URLs so credentials and CSRF tokens never leak', async () => {
    setCsrfToken('a.secret');
    await expect(apiFetch('https://s3.example.com/upload')).rejects.toThrow(
      /Refusing non-API relative URL/,
    );
  });

  it('retries transient 503 responses respecting Retry-After on explicitly idempotent mutations', async () => {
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

  it('never retries non-idempotent authentication mutations on 503 or network failures', async () => {
    for (const path of [
      '/api/v1/auth/login',
      '/api/v1/auth/login/mfa',
      '/api/v1/auth/register',
      '/api/v1/auth/forgot-password',
      '/api/v1/auth/reset-password',
      '/api/v1/auth/passkeys/login/finish',
    ]) {
      setCsrfToken('p.pre-auth');
      const fetchMock = vi
        .spyOn(globalThis, 'fetch')
        .mockResolvedValue(new Response(JSON.stringify({ error: 'service_unavailable' }), { status: 503 }));

      await expect(
        apiFetch(path, {
          method: 'POST',
          body: {},
          retryOnTransient: true,
          maxAttempts: 3,
          skipAuthRedirect: true,
        }),
      ).rejects.toMatchObject({ status: 503 });

      expect(fetchMock).toHaveBeenCalledTimes(1);
      fetchMock.mockRestore();
    }
  });

  it('preserves pre-auth CSRF token after 401 invalid_credentials on POST /api/v1/auth/login', async () => {
    setCsrfToken('p.guest-csrf');
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'invalid_credentials', description: 'Wrong password' }), {
        status: 401,
      }),
    );

    await expect(
      apiFetch('/api/v1/auth/login', {
        method: 'POST',
        body: { email: 'u@example.com', password: 'wrong' },
        skipAuthRedirect: true,
      }),
    ).rejects.toMatchObject({ code: 'invalid_credentials' });

    expect(getCachedCsrfToken()).toBe('p.guest-csrf');
  });

  it('extracts Retry-After metadata on 429 and classifies network/timeout/rate-limit errors accurately', async () => {
    setCsrfToken('p.guest-csrf');
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          error: 'rate_limited',
          description: 'Too many requests',
          errors: { retry_after_seconds: 9 },
        }),
        { status: 429, headers: { 'Retry-After': '15' } },
      ),
    );

    let thrown: unknown;
    try {
      await apiFetch('/api/v1/auth/login', {
        method: 'POST',
        body: { email: 'a@b.com', password: 'pw' },
        skipAuthRedirect: true,
      });
    } catch (err) {
      thrown = err;
    }

    expect(thrown).toBeInstanceOf(ApiError);
    expect(getRateLimitRetrySeconds(thrown)).toBe(9);
    expect(classifyAuthFailure(thrown)).toBe('rate_limited');
    expect(
      classifyAuthFailure(new ApiError({ status: 0, code: 'network_error', description: 'Offline' })),
    ).toBe('network_unavailable');
    expect(
      classifyAuthFailure(new ApiError({ status: 408, code: 'request_timeout', description: 'Timed out' })),
    ).toBe('timeout');
  });

  it('clears only the CSRF cache and requests an account transition on 401 for non-login requests', async () => {
    setCsrfToken('a.csrf-token');
    // Superseded behavior (PLAN.md D11): the 401 no longer clears local state itself; the
    // transition handler's bootstrap decides what happened (ADR-multi-account 3.9.2).
    const onTransition = vi.fn(async () => 'in_place' as const);
    setTransitionHandler(onTransition);

    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({ error: 'unauthorized', description: 'Session expired' }),
        { status: 401 },
      ),
    );

    await expect(apiFetch('/api/v1/me')).rejects.toBeInstanceOf(ApiError);
    expect(onTransition).toHaveBeenCalledTimes(1);
    expect(onTransition).toHaveBeenCalledWith('unauthorized');
    expect(getCachedCsrfToken()).toBeNull();
    expect(window.sessionStorage.getItem('eventhub_access_token')).toBeNull();
  });
});
