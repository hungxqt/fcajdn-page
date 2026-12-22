import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  applyBootstrapIdentity,
  expectAccountIdentity,
  releaseAccountIdentityWaiters,
  resetAccountContextForTests,
} from '../accountContext';
import { apiFetch } from '../api';
import { bootstrapAuth, clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../csrf';
import {
  AccountContextBlockedError,
  abortInFlightGets,
  mayRetryAfterCsrfInvalid,
  registerSessionEndHandler,
  reportAccountContextMismatch,
  requestTransition,
  runSessionEndHandlers,
  setTransitionHandler,
  trackRequest,
  waitForInFlightMutations,
  withAccountContext,
  type AccountTransitionOutcome,
} from '../requestIdentity';

const A = '0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01';
const B = '6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02';

function bootstrapBody(userId: string | null, csrf = userId ? 'a.session' : 'p.guest') {
  return {
    authenticated: Boolean(userId),
    user: userId ? { id: userId, name: `User ${userId.slice(0, 4)}`, role: 'user', status: 'active' } : null,
    csrf_token: csrf,
    multi_account: { enabled: false },
  };
}

function urlOf(input: RequestInfo | URL): string {
  return typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
}

function headerOf(init: RequestInit | undefined, name: string): string | null {
  return new Headers(init?.headers).get(name);
}

beforeEach(() => {
  clearCsrfToken();
  setTransitionHandler(null);
});

afterEach(() => {
  vi.restoreAllMocks();
  setTransitionHandler(null);
  clearCsrfToken();
});

describe('withAccountContext', () => {
  it('sends no header before the first bootstrap and the identity afterwards', async () => {
    expectAccountIdentity();
    const read = withAccountContext({ Accept: 'application/json' }, { method: 'GET' });
    expect(read).not.toBeInstanceOf(Promise);
    expect(read).toMatchObject({ preBootstrap: true, sentContext: null });
    expect((read as { headers: Record<string, string> }).headers['X-Account-Context']).toBeUndefined();

    const write = withAccountContext({}, { method: 'POST' });
    expect(write).toBeInstanceOf(Promise);
    let resolved = false;
    void (write as Promise<unknown>).then(() => {
      resolved = true;
    });
    await Promise.resolve();
    expect(resolved).toBe(false);

    applyBootstrapIdentity(A);
    await expect(write).resolves.toMatchObject({
      headers: { 'X-Account-Context': A },
      sentContext: A,
      preBootstrap: false,
    });
    expect(withAccountContext({}, { method: 'GET' })).toMatchObject({
      headers: { 'X-Account-Context': A },
    });
  });

  it('signed-out tabs send anonymous; ids that are not canonical UUIDs are never sent', () => {
    applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT);
    expect(withAccountContext({}, { method: 'GET' })).toMatchObject({
      headers: { 'X-Account-Context': 'anonymous' },
    });
    applyBootstrapIdentity('legacy-id');
    const request = withAccountContext({}, { method: 'GET' });
    expect(request).toMatchObject({ sentContext: 'legacy-id' });
    expect((request as { headers: Record<string, string> }).headers['X-Account-Context']).toBeUndefined();
  });

  it('throws locally while blocked, except for requests from the transition overlay', async () => {
    applyBootstrapIdentity(A);
    applyBootstrapIdentity(B);
    const fetchMock = vi.spyOn(globalThis, 'fetch');
    expect(() => withAccountContext({}, { method: 'GET' })).toThrow(AccountContextBlockedError);
    await expect(apiFetch('/api/v1/events')).rejects.toBeInstanceOf(AccountContextBlockedError);
    await expect(apiFetch('/api/v1/me', { method: 'PATCH', body: {} })).rejects.toBeInstanceOf(
      AccountContextBlockedError,
    );
    expect(fetchMock).not.toHaveBeenCalled();
    expect(withAccountContext({}, { method: 'POST', overlay: true })).toMatchObject({
      headers: { 'X-Account-Context': B },
      sentContext: B,
    });
  });
});

describe('pre-bootstrap GETs and the X-Account-Resolved echo', () => {
  it('MA-T3-19: discards an answer given for another identity and sends the GET once more', async () => {
    expectAccountIdentity();
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (_input, init) => {
      if (fetchMock.mock.calls.length === 1) {
        // The first bootstrap lands while the header-less GET is in flight.
        applyBootstrapIdentity(A);
        return new Response(JSON.stringify({ owner: 'B' }), {
          status: 200,
          headers: { 'X-Account-Resolved': B },
        });
      }
      expect(headerOf(init, 'X-Account-Context')).toBe(A);
      return new Response(JSON.stringify({ owner: 'A' }), { status: 200 });
    });

    await expect(apiFetch<{ owner: string }>('/api/v1/me/registrations')).resolves.toEqual({ owner: 'A' });
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(headerOf(fetchMock.mock.calls[0][1], 'X-Account-Context')).toBeNull();
  });

  it('MA-T3-19: accepts a matching echo and an answer without the echo (older API)', async () => {
    expectAccountIdentity();
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockImplementationOnce(async () => {
        applyBootstrapIdentity(A);
        return new Response(JSON.stringify({ n: 1 }), { status: 200, headers: { 'X-Account-Resolved': A } });
      });
    await expect(apiFetch('/api/v1/events')).resolves.toEqual({ n: 1 });
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // A fresh page against an API without the echo.
    resetAccountContextForTests();
    expectAccountIdentity();
    fetchMock.mockImplementationOnce(async () => {
      applyBootstrapIdentity(A);
      return new Response(JSON.stringify({ n: 2 }), { status: 200 });
    });
    await expect(apiFetch('/api/v1/events')).resolves.toEqual({ n: 2 });
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('MA-T3-19: a failed first bootstrap releases the answer into the session-error state', async () => {
    expectAccountIdentity();
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementationOnce(async () => {
      releaseAccountIdentityWaiters();
      return new Response(JSON.stringify({ n: 3 }), { status: 200, headers: { 'X-Account-Resolved': B } });
    });
    await expect(apiFetch('/api/v1/events')).resolves.toEqual({ n: 3 });
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('MA-T3-20: the legacy bootstrap fallback sends no header and never waits for the identity', async () => {
    expectAccountIdentity();
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response('Not Found', { status: 404 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ csrf_token: 'p.legacy' }), { status: 200 }));

    const result = await bootstrapAuth({ retryOptions: { initialBackoffMs: 1, jitterMaxMs: 0 } });
    expect(result).toMatchObject({ authenticated: false, fromLegacyFallback: true });
    expect(result.multi_account).toBeUndefined();
    expect(fetchMock.mock.calls.map((call) => urlOf(call[0]))).toEqual([
      '/api/v1/auth/bootstrap',
      '/api/v1/me',
      '/api/v1/auth/csrf',
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(headerOf(init, 'X-Account-Context')).toBeNull();
    }
  });
});

describe('MA-T3-13: answers 409 account_context_mismatch', () => {
  it('a GET answered signed_in follows the identity in place and is sent once more', async () => {
    applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT);
    const handler = vi.fn(async (): Promise<AccountTransitionOutcome> => applyBootstrapIdentity(A));
    setTransitionHandler(handler);
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({ error: 'account_context_mismatch', errors: { reason: 'signed_in' } }),
          { status: 409 },
        ),
      )
      .mockResolvedValueOnce(new Response(JSON.stringify({ ok: true }), { status: 200 }));

    await expect(apiFetch('/api/v1/me/registrations')).resolves.toEqual({ ok: true });
    expect(handler).toHaveBeenCalledTimes(1);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(headerOf(fetchMock.mock.calls[0][1], 'X-Account-Context')).toBe('anonymous');
    expect(headerOf(fetchMock.mock.calls[1][1], 'X-Account-Context')).toBe(A);
  });

  it('a GET answered signed_out is sent once more as anonymous, never twice', async () => {
    applyBootstrapIdentity(A);
    setTransitionHandler(async () => applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT));
    const mismatch = () =>
      new Response(JSON.stringify({ error: 'account_context_mismatch', errors: { reason: 'signed_out' } }), {
        status: 409,
      });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => mismatch());

    await expect(apiFetch('/api/v1/events')).rejects.toMatchObject({
      status: 409,
      code: 'account_context_mismatch',
    });
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(headerOf(fetchMock.mock.calls[1][1], 'X-Account-Context')).toBe('anonymous');
  });

  it('a mutation answered identity_changed is never sent again and the tab reloads', async () => {
    applyBootstrapIdentity(A);
    const handler = vi.fn(async (): Promise<AccountTransitionOutcome> => applyBootstrapIdentity(B));
    setTransitionHandler(handler);
    setCsrfToken('a.token-a');
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({ error: 'account_context_mismatch', errors: { reason: 'identity_changed' } }),
        { status: 409 },
      ),
    );

    await expect(apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'X' } })).rejects.toMatchObject({
      status: 409,
      code: 'account_context_mismatch',
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(headerOf(fetchMock.mock.calls[0][1], 'X-Account-Context')).toBe(A);
    expect(handler).toHaveBeenCalledWith('account_context_mismatch');
  });
});

describe('mayRetryAfterCsrfInvalid', () => {
  it('MA-T3-09: refuses the retry and starts the transition when the forced bootstrap shows another user', async () => {
    expectAccountIdentity();
    applyBootstrapIdentity(A);
    const handler = vi.fn(async (): Promise<AccountTransitionOutcome> => 'reload');
    setTransitionHandler(handler);
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response(JSON.stringify(bootstrapBody(B, 'a.session-b')), { status: 200 }));

    await expect(mayRetryAfterCsrfInvalid(A)).resolves.toBe(false);
    expect(urlOf(fetchMock.mock.calls[0][0])).toBe('/api/v1/auth/bootstrap');
    expect(handler).toHaveBeenCalledWith('csrf_identity_changed');
  });

  it('allows one retry for the same identity with the token of the forced bootstrap', async () => {
    expectAccountIdentity();
    applyBootstrapIdentity(A);
    const handler = vi.fn(async (): Promise<AccountTransitionOutcome> => 'in_place');
    setTransitionHandler(handler);
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify(bootstrapBody(A, 'a.fresh-a')), { status: 200 }),
    );

    await expect(mayRetryAfterCsrfInvalid(A)).resolves.toBe(true);
    expect(getCachedCsrfToken()).toBe('a.fresh-a');
    expect(handler).not.toHaveBeenCalled();
  });

  it('shares one forced bootstrap between concurrent csrf failures', async () => {
    expectAccountIdentity();
    applyBootstrapIdentity(A);
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValue(new Response(JSON.stringify(bootstrapBody(A, 'a.shared')), { status: 200 }));
    await expect(Promise.all([mayRetryAfterCsrfInvalid(A), mayRetryAfterCsrfInvalid(A)])).resolves.toEqual([
      true,
      true,
    ]);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('never retries a request sent before the identity was known, nor when the probe fails', async () => {
    expectAccountIdentity();
    vi.spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response(JSON.stringify(bootstrapBody(A)), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify({ error: 'bad_request' }), { status: 400 }));
    setTransitionHandler(async () => 'in_place');
    await expect(mayRetryAfterCsrfInvalid(null)).resolves.toBe(false);
    await expect(mayRetryAfterCsrfInvalid(A)).resolves.toBe(false);
  });

  it('pages without a tracked identity refresh the token as before', async () => {
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response(JSON.stringify({ csrf_token: 'p.refreshed' }), { status: 200 }));
    await expect(mayRetryAfterCsrfInvalid(null)).resolves.toBe(true);
    expect(urlOf(fetchMock.mock.calls[0][0])).toBe('/api/v1/auth/csrf');
    expect(getCachedCsrfToken()).toBe('p.refreshed');
  });
});

describe('reportAccountContextMismatch', () => {
  it('starts the transition for a context mismatch and a session 401 only', () => {
    const handler = vi.fn(async (): Promise<AccountTransitionOutcome> => 'in_place');
    setTransitionHandler(handler);
    expect(reportAccountContextMismatch(401, { error: 'invalid_credentials' })).toBe(false);
    expect(reportAccountContextMismatch(401, { error: 'invalid_mfa_code' })).toBe(false);
    expect(reportAccountContextMismatch(403, { error: 'forbidden' })).toBe(false);
    expect(reportAccountContextMismatch(409, { error: 'account_group_changed' })).toBe(false);
    expect(handler).not.toHaveBeenCalled();
    expect(reportAccountContextMismatch(401, { error: 'unauthorized' })).toBe(true);
    expect(reportAccountContextMismatch(409, { error: 'account_context_mismatch' })).toBe(true);
    expect(handler).toHaveBeenCalledTimes(1);
  });
});

describe('requestTransition', () => {
  it('is single-flight and runs again after the previous run finished', async () => {
    let release!: (value: AccountTransitionOutcome) => void;
    const handler = vi.fn(
      () =>
        new Promise<AccountTransitionOutcome>((resolve) => {
          release = resolve;
        }),
    );
    setTransitionHandler(handler);
    const first = requestTransition('broadcast');
    const second = requestTransition('unauthorized');
    expect(second).toBe(first);
    await Promise.resolve();
    expect(handler).toHaveBeenCalledTimes(1);
    release('in_place');
    await expect(first).resolves.toBe('in_place');
    await Promise.resolve();

    const third = requestTransition('focus');
    expect(third).not.toBe(first);
    await Promise.resolve();
    release('reload');
    await expect(third).resolves.toBe('reload');
    expect(handler).toHaveBeenCalledTimes(2);
  });

  it('reports unhandled without a handler and failed when the handler throws', async () => {
    await expect(requestTransition('broadcast')).resolves.toBe('unhandled');
    setTransitionHandler(async () => {
      throw new Error('boom');
    });
    await expect(requestTransition('broadcast')).resolves.toBe('failed');
  });
});

describe('in-flight request registry', () => {
  it('aborts in-flight GETs only and marks them as aborted by the transition', () => {
    const read = trackRequest('GET');
    const write = trackRequest('POST');
    abortInFlightGets();
    expect(read.signal.aborted).toBe(true);
    expect(read.abortedForTransition).toBe(true);
    expect(write.signal.aborted).toBe(false);
    read.release();
    write.release();
  });

  it('follows the caller signal', () => {
    const caller = new AbortController();
    const tracked = trackRequest('GET', caller.signal);
    caller.abort();
    expect(tracked.signal.aborted).toBe(true);
    expect(tracked.abortedForTransition).toBe(false);
    tracked.release();
  });

  it('waits for in-flight mutations, with a timeout', async () => {
    await expect(waitForInFlightMutations(10)).resolves.toBe(true);
    const write = trackRequest('PUT');
    const waiting = waitForInFlightMutations(1_000);
    write.release();
    await expect(waiting).resolves.toBe(true);

    const stuck = trackRequest('DELETE');
    await expect(waitForInFlightMutations(5)).resolves.toBe(false);
    stuck.release();
  });
});

describe('session-end handlers (D12)', () => {
  it('runs every registered handler and swallows failures', async () => {
    const first = vi.fn();
    const failing = vi.fn(async () => {
      throw new Error('storage blocked');
    });
    const unregisterFirst = registerSessionEndHandler(first);
    const unregisterFailing = registerSessionEndHandler(failing);
    await runSessionEndHandlers({ reason: 'signed_out', userId: A });
    expect(first).toHaveBeenCalledWith({ reason: 'signed_out', userId: A });
    expect(failing).toHaveBeenCalledTimes(1);
    unregisterFirst();
    unregisterFailing();
    await runSessionEndHandlers({ reason: 'session_ended', userId: null });
    expect(first).toHaveBeenCalledTimes(1);
  });
});
