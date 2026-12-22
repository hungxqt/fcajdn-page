import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  advanceSessionCsrfEpoch,
  bootstrapAuth,
  clearCsrfToken,
  ensureCsrfToken,
  getCachedCsrfToken,
  invalidateCsrfEpoch,
} from '../csrf';
import { ApiError } from '../apiError';

describe('single-flight auth bootstrap & CSRF generation control', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  it('deduplicates concurrent bootstrapAuth calls and lets ensureCsrfToken share the active flight', async () => {
    let resolveBoot!: (res: Response) => void;
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(
      () =>
        new Promise<Response>((resolve) => {
          resolveBoot = resolve;
        }),
    );

    const p1 = bootstrapAuth();
    const p2 = bootstrapAuth();
    const csrfPromise = ensureCsrfToken();

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe('/api/v1/auth/bootstrap');

    resolveBoot(
      new Response(
        JSON.stringify({
          authenticated: false,
          user: null,
          csrf_token: 'p.single-flight-1',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    );

    const [b1, b2, token] = await Promise.all([p1, p2, csrfPromise]);
    expect(b1.csrf_token).toBe('p.single-flight-1');
    expect(b2.csrf_token).toBe('p.single-flight-1');
    expect(token).toBe('p.single-flight-1');
    expect(getCachedCsrfToken()).toBe('p.single-flight-1');
    expect(localStorage.length).toBe(0);
    expect(sessionStorage.length).toBe(0);
  });

  it('decouples caller AbortSignal so StrictMode unmount abort does not cancel shared work for other waiters', async () => {
    let resolveBoot!: (res: Response) => void;
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(
      () =>
        new Promise<Response>((resolve) => {
          resolveBoot = resolve;
        }),
    );

    const c1 = new AbortController();
    const c2 = new AbortController();

    const waiter1 = bootstrapAuth({ signal: c1.signal });
    const waiter2 = bootstrapAuth({ signal: c2.signal });

    c1.abort();
    await expect(waiter1).rejects.toMatchObject({ name: 'AbortError' });
    expect(fetchMock).toHaveBeenCalledTimes(1);

    resolveBoot(
      new Response(
        JSON.stringify({
          authenticated: false,
          user: null,
          csrf_token: 'p.survived-abort',
        }),
        { status: 200 },
      ),
    );

    const settled = await waiter2;
    expect(settled.csrf_token).toBe('p.survived-abort');
    expect(getCachedCsrfToken()).toBe('p.survived-abort');
  });

  it('prevents stale pre-auth responses from overwriting a newer session-bound CSRF epoch', async () => {
    let resolveOldCsrf!: (res: Response) => void;
    vi.spyOn(globalThis, 'fetch').mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveOldCsrf = resolve;
        }),
    );

    const oldBootstrap = bootstrapAuth();
    // Login completes before the stale bootstrap finishes.
    advanceSessionCsrfEpoch('a.new-session-token');
    expect(getCachedCsrfToken()).toBe('a.new-session-token');

    resolveOldCsrf(
      new Response(
        JSON.stringify({
          authenticated: false,
          user: null,
          csrf_token: 'p.stale-guest-token',
        }),
        { status: 200 },
      ),
    );

    await oldBootstrap;
    expect(getCachedCsrfToken()).toBe('a.new-session-token');

    invalidateCsrfEpoch();
    expect(getCachedCsrfToken()).toBeNull();
  });

  it('retries transient 502/503 responses up to maxAttempts=3 with X-Auth-Attempt headers and never retries 401', async () => {
    const seenAttempts: Array<string | null> = [];
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockImplementationOnce(async (_url, init) => {
        seenAttempts.push(new Headers(init?.headers).get('X-Auth-Attempt'));
        return new Response(JSON.stringify({ error: 'service_unavailable' }), { status: 503 });
      })
      .mockImplementationOnce(async (_url, init) => {
        seenAttempts.push(new Headers(init?.headers).get('X-Auth-Attempt'));
        return new Response(JSON.stringify({ error: 'bad_gateway' }), { status: 502 });
      })
      .mockImplementationOnce(async (_url, init) => {
        seenAttempts.push(new Headers(init?.headers).get('X-Auth-Attempt'));
        return new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.recovered-third-try',
          }),
          { status: 200 },
        );
      });

    const boot = await bootstrapAuth({
      retryOptions: {
        maxAttempts: 3,
        initialBackoffMs: 1,
        backoffMultiplier: 2,
        jitterMaxMs: 0,
        overallDeadlineMs: 5_000,
      },
    });

    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(seenAttempts).toEqual([null, '2', '3']);
    expect(boot.csrf_token).toBe('p.recovered-third-try');

    // Non-transient error must not retry.
    fetchMock.mockRestore();
    const permanentFetch = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ error: 'forbidden', description: 'Denied' }), { status: 403 }),
    );
    await expect(
      bootstrapAuth({
        forceRefresh: true,
        retryOptions: { maxAttempts: 3, initialBackoffMs: 1, jitterMaxMs: 0 },
      }),
    ).rejects.toMatchObject({ status: 403 });
    expect(permanentFetch).toHaveBeenCalledTimes(1);
  });

  it('fails fast with structured 429 error when Retry-After exceeds the overall retry deadline', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          error: 'rate_limited',
          description: 'Slow down',
          errors: { retry_after_seconds: 12 },
        }),
        {
          status: 429,
          headers: { 'Retry-After': '12' },
        },
      ),
    );

    let thrown: unknown;
    try {
      await bootstrapAuth({
        retryOptions: {
          maxAttempts: 3,
          initialBackoffMs: 1,
          jitterMaxMs: 0,
          overallDeadlineMs: 1_000,
        },
      });
    } catch (err) {
      thrown = err;
    }

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(thrown).toBeInstanceOf(ApiError);
    expect((thrown as ApiError).status).toBe(429);
    expect((thrown as ApiError).retryAfterSeconds).toBe(12);
  });

  it('supports rolling-deploy fallback to /api/v1/me and /api/v1/auth/csrf when /bootstrap returns 404', async () => {
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response('Not Found', { status: 404 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ csrf_token: 'p.legacy-csrf' }), { status: 200 }));

    const result = await bootstrapAuth({
      retryOptions: { initialBackoffMs: 1, jitterMaxMs: 0 },
    });

    expect(result.authenticated).toBe(false);
    expect(result.fromLegacyFallback).toBe(true);
    expect(result.csrf_token).toBe('p.legacy-csrf');
    expect(fetchMock.mock.calls.map((c) => c[0])).toEqual([
      '/api/v1/auth/bootstrap',
      '/api/v1/me',
      '/api/v1/auth/csrf',
    ]);
  });

  it('parses the multi_account block and session_expires_in, and drops malformed values', async () => {
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            authenticated: true,
            user: { id: 'u-1' },
            csrf_token: 'a.boot',
            multi_account: { enabled: true, account_count: 3, out_of_sync: false },
            session_expires_in: 86_000,
          }),
          { status: 200 },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.boot',
            multi_account: { enabled: 'yes', account_count: -1 },
            session_expires_in: 50,
          }),
          { status: 200 },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.boot-2',
            multi_account: { enabled: false, account_count: 1.5, out_of_sync: 'x' },
          }),
          { status: 200 },
        ),
      );

    const signedIn = await bootstrapAuth();
    expect(signedIn.multi_account).toEqual({ enabled: true, account_count: 3, out_of_sync: false });
    expect(signedIn.session_expires_in).toBe(86_000);

    const malformed = await bootstrapAuth({ forceRefresh: true });
    expect(malformed.multi_account).toBeUndefined();
    // Only authenticated answers carry the session lifetime.
    expect(malformed.session_expires_in).toBeUndefined();

    const partial = await bootstrapAuth({ forceRefresh: true });
    expect(partial.multi_account).toEqual({ enabled: false });
    expect(fetchMock).toHaveBeenCalledTimes(3);
    for (const [, init] of fetchMock.mock.calls) {
      expect(new Headers(init?.headers).get('X-Account-Context')).toBeNull();
    }
  });
});
