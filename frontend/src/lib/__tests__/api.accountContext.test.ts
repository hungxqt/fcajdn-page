import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { applyBootstrapIdentity, expectAccountIdentity } from '../accountContext';
import {
  apiFetch,
  conditionalApiFetch,
  downloadApiFile,
  fetchDraftBannerBlobUrl,
  notifyUnauthorized,
  uploadAvatarFile,
  uploadEventBanner,
} from '../api';
import { acquireAvatarBlobUrl, clearAvatarCache, setAvatarAuthUser } from '../avatarCache';
import { downloadEventIcs } from '../calendarIcs';
import { clearCsrfToken, getCachedCsrfToken, getCsrfEpoch, setCsrfToken } from '../csrf';
import {
  setTransitionHandler,
  type AccountTransitionOutcome,
  type AccountTransitionReason,
} from '../requestIdentity';

const A = '0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01';
const B = '6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02';

interface XhrRecord {
  method: string;
  url: string;
  headers: Record<string, string>;
  xhr: FakeXhr;
}

/** Minimal XMLHttpRequest stand-in for the avatar upload helper. */
class FakeXhr {
  static instances: XhrRecord[] = [];
  static respond: ((record: XhrRecord) => void) | null = null;

  status = 0;
  withCredentials = false;
  responseText = '';
  upload = { onprogress: null as unknown, onload: null as unknown };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  ontimeout: (() => void) | null = null;
  onabort: (() => void) | null = null;
  private record: XhrRecord | null = null;

  open(method: string, url: string) {
    this.record = { method, url, headers: {}, xhr: this };
  }

  setRequestHeader(name: string, value: string) {
    if (this.record) this.record.headers[name] = value;
  }

  getResponseHeader(): string | null {
    return null;
  }

  send() {
    if (!this.record) return;
    FakeXhr.instances.push(this.record);
    FakeXhr.respond?.(this.record);
  }

  abort() {
    this.onabort?.();
  }

  answer(status: number, body: unknown) {
    this.status = status;
    this.responseText = JSON.stringify(body);
    this.onload?.();
  }
}

const originalXhr = globalThis.XMLHttpRequest;
const originalCreateObjectURL = URL.createObjectURL;
const originalRevokeObjectURL = URL.revokeObjectURL;

function urlOf(input: RequestInfo | URL): string {
  return typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
}

function contextHeader(init: RequestInit | undefined): string | null {
  return new Headers(init?.headers).get('X-Account-Context');
}

function bootstrapAs(userId: string): Response {
  return new Response(
    JSON.stringify({
      authenticated: true,
      user: { id: userId, name: 'Someone', role: 'user', status: 'active' },
      csrf_token: `a.${userId.slice(0, 4)}`,
      multi_account: { enabled: true, account_count: 2 },
    }),
    { status: 200 },
  );
}

beforeEach(() => {
  clearCsrfToken();
  clearAvatarCache();
  setTransitionHandler(null);
  FakeXhr.instances = [];
  FakeXhr.respond = null;
  globalThis.XMLHttpRequest = FakeXhr as unknown as typeof XMLHttpRequest;
  URL.createObjectURL = vi.fn(() => 'blob:test');
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => {
  vi.restoreAllMocks();
  setTransitionHandler(null);
  clearCsrfToken();
  clearAvatarCache();
  globalThis.XMLHttpRequest = originalXhr;
  URL.createObjectURL = originalCreateObjectURL;
  URL.revokeObjectURL = originalRevokeObjectURL;
});

// Image bodies are strings: the jsdom Blob has no stream(), so Node 22's Response rejects it.
describe('MA-T3-10: every request path carries X-Account-Context after the first bootstrap', () => {
  beforeEach(() => {
    expectAccountIdentity();
    applyBootstrapIdentity(A);
    setCsrfToken('a.token-a');
  });

  it('apiFetch GETs and mutations', async () => {
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockImplementation(async () => new Response(JSON.stringify({ ok: true }), { status: 200 }));
    await apiFetch('/api/v1/events');
    await apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'A' } });
    expect(fetchMock.mock.calls.map(([, init]) => contextHeader(init))).toEqual([A, A]);
  });

  it('conditional GET, banner, file download and calendar ICS', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = urlOf(input);
      if (url.endsWith('.ics')) {
        return new Response('BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n', {
          status: 200,
          headers: { 'Content-Type': 'text/calendar' },
        });
      }
      if (url.includes('/banner')) {
        return new Response('img', { status: 200, headers: { 'Content-Type': 'image/webp' } });
      }
      if (url.includes('/export')) {
        return new Response('a,b\n', { status: 200, headers: { 'Content-Type': 'text/csv' } });
      }
      return new Response(JSON.stringify({ items: [] }), { status: 200, headers: { ETag: '"1"' } });
    });
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);

    await conditionalApiFetch('/api/v1/events/ev-1/live-polls');
    await fetchDraftBannerBlobUrl('/api/v1/admin/events/ev-1/banner/draft');
    await downloadApiFile('/api/v1/admin/events/ev-1/registrations/export', 'roster.csv');
    await downloadEventIcs('ev-1');

    expect(fetchMock).toHaveBeenCalledTimes(4);
    for (const [, init] of fetchMock.mock.calls) {
      expect(contextHeader(init)).toBe(A);
    }
  });

  it('avatar cache fetches', async () => {
    setAvatarAuthUser(A);
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response('png', {
        status: 200,
        headers: { 'Content-Type': 'image/png' },
      }),
    );
    const { promise } = acquireAvatarBlobUrl({ id: 'av-1', url: `/api/v1/users/${A}/avatar/av-1` });
    await expect(promise).resolves.toBe('blob:test');
    expect(contextHeader(fetchMock.mock.calls[0][1])).toBe(A);
  });

  it('avatar upload (XMLHttpRequest) and multipart uploads', async () => {
    FakeXhr.respond = ({ xhr }) => xhr.answer(200, { id: A, avatar: null });
    await uploadAvatarFile({
      file: new File(['img'], 'a.png', { type: 'image/png' }),
      avatarVersion: '1',
      attemptId: '11111111-1111-4111-8111-111111111111',
    });
    expect(FakeXhr.instances[0].headers['X-Account-Context']).toBe(A);

    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValue(new Response(JSON.stringify({ id: 'ev-1' }), { status: 200 }));
    await uploadEventBanner({
      eventId: 'ev-1',
      file: new File(['img'], 'cover.png', { type: 'image/png' }),
      bannerVersion: '0',
      attemptId: 'attempt-1',
    });
    expect(contextHeader(fetchMock.mock.calls[0][1])).toBe(A);
  });
});

describe('MA-T3-09: no CSRF retry across an identity change', () => {
  let onTransition: Mock<(reason: AccountTransitionReason) => Promise<AccountTransitionOutcome>>;

  beforeEach(() => {
    expectAccountIdentity();
    applyBootstrapIdentity(A);
    setCsrfToken('a.token-a');
    onTransition = vi.fn(async (): Promise<AccountTransitionOutcome> => 'reload');
    setTransitionHandler(onTransition);
  });

  function mockCsrfInvalidThenBootstrapAs(userId: string) {
    return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (urlOf(input) === '/api/v1/auth/bootstrap') return bootstrapAs(userId);
      return new Response(JSON.stringify({ error: 'csrf_invalid' }), { status: 403 });
    });
  }

  it('apiFetch: the mutation is not sent again and the transition starts', async () => {
    const fetchMock = mockCsrfInvalidThenBootstrapAs(B);
    await expect(apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'A' } })).rejects.toMatchObject({
      code: 'csrf_invalid',
    });
    const urls = fetchMock.mock.calls.map(([input]) => urlOf(input));
    expect(urls).toEqual(['/api/v1/me', '/api/v1/auth/bootstrap']);
    expect(onTransition).toHaveBeenCalledWith('csrf_identity_changed');
  });

  it('uploadMultipartFormData: the upload is not sent again and the transition starts', async () => {
    const fetchMock = mockCsrfInvalidThenBootstrapAs(B);
    await expect(
      uploadEventBanner({
        eventId: 'ev-1',
        file: new File(['img'], 'cover.png', { type: 'image/png' }),
        bannerVersion: '0',
        attemptId: 'attempt-1',
      }),
    ).rejects.toMatchObject({ code: 'csrf_invalid' });
    const urls = fetchMock.mock.calls.map(([input]) => urlOf(input));
    expect(urls).toEqual(['/api/v1/admin/events/ev-1/banner', '/api/v1/auth/bootstrap']);
    expect(onTransition).toHaveBeenCalledWith('csrf_identity_changed');
  });

  it('uploadAvatarFile: the XHR is not sent again and the transition starts', async () => {
    const fetchMock = mockCsrfInvalidThenBootstrapAs(B);
    FakeXhr.respond = ({ xhr }) => xhr.answer(403, { error: 'csrf_invalid' });
    const outcome = await uploadAvatarFile({
      file: new File(['img'], 'a.png', { type: 'image/png' }),
      avatarVersion: '1',
      attemptId: '11111111-1111-4111-8111-111111111111',
    });
    expect(outcome).toMatchObject({ kind: 'forbidden', error: { code: 'csrf_invalid' } });
    expect(FakeXhr.instances).toHaveLength(1);
    expect(fetchMock.mock.calls.map(([input]) => urlOf(input))).toEqual(['/api/v1/auth/bootstrap']);
    expect(onTransition).toHaveBeenCalledWith('csrf_identity_changed');
  });

  it('the same identity gets one retry with the token of the forced bootstrap', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      if (urlOf(input) === '/api/v1/auth/bootstrap') return bootstrapAs(A);
      if (new Headers(init?.headers).get('X-CSRF-Token') === 'a.0b2f') {
        return new Response(JSON.stringify({ saved: true }), { status: 200 });
      }
      return new Response(JSON.stringify({ error: 'csrf_invalid' }), { status: 403 });
    });
    await expect(apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'A' } })).resolves.toEqual({
      saved: true,
    });
    expect(fetchMock.mock.calls.map(([input]) => urlOf(input))).toEqual([
      '/api/v1/me',
      '/api/v1/auth/bootstrap',
      '/api/v1/me',
    ]);
    expect(onTransition).not.toHaveBeenCalled();
  });
});

describe('unauthorized answers and the new account endpoints', () => {
  it('a 401 clears only the CSRF cache before the transition', async () => {
    applyBootstrapIdentity(A);
    setCsrfToken('a.token-a');
    window.sessionStorage.setItem('eventhub_access_token', 'legacy');
    const onTransition = vi.fn(async (): Promise<AccountTransitionOutcome> => 'in_place');
    setTransitionHandler(onTransition);
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }),
    );
    await expect(apiFetch('/api/v1/me')).rejects.toMatchObject({ status: 401 });
    expect(getCachedCsrfToken()).toBeNull();
    expect(onTransition).toHaveBeenCalledWith('unauthorized');
    // Local cleanup is the transition handler's decision, after its bootstrap.
    expect(window.sessionStorage.getItem('eventhub_access_token')).toBe('legacy');
    window.sessionStorage.removeItem('eventhub_access_token');

    onTransition.mockClear();
    setCsrfToken('a.again');
    notifyUnauthorized();
    expect(getCachedCsrfToken()).toBeNull();
    expect(onTransition).toHaveBeenCalledWith('unauthorized');
  });

  it.each([
    '/api/v1/auth/accounts/switch',
    '/api/v1/auth/accounts/remove',
    '/api/v1/auth/accounts/logout-all',
    '/api/v1/auth/accounts/regroup',
    '/api/v1/me/offline-check-ins/discards',
  ])('never retries POST %s', async (path) => {
    setCsrfToken('a.token');
    const fetchMock = vi
      .spyOn(globalThis, 'fetch')
      .mockResolvedValue(new Response(JSON.stringify({ error: 'service_unavailable' }), { status: 503 }));
    await expect(
      apiFetch(path, { method: 'POST', body: {}, retryOnTransient: true, maxAttempts: 3 }),
    ).rejects.toMatchObject({ status: 503 });
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('the switch answer promotes its session-bound CSRF token', async () => {
    setCsrfToken('a.token-a');
    const epoch = getCsrfEpoch();
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ csrf_token: 'a.token-b', user: { id: B } }), { status: 200 }),
    );
    await apiFetch('/api/v1/auth/accounts/switch', { method: 'POST', body: { account_id: B } });
    expect(getCachedCsrfToken()).toBe('a.token-b');
    expect(getCsrfEpoch()).toBeGreaterThan(epoch);
  });
});

/** Files allowed to call `fetch(`, `new XMLHttpRequest` or `new EventSource` (ADR-multi-account 3.9.2). */
const RAW_REQUEST_ALLOWLIST = new Set([
  '/src/lib/api.ts',
  '/src/lib/avatarCache.ts',
  '/src/lib/calendarIcs.ts',
  '/src/lib/eventStream.ts',
  '/src/lib/csrf.ts',
  '/src/lib/httpRetry.ts',
  '/src/components/submissions/SlideUploader.tsx',
]);

const RAW_REQUEST_PATTERNS = [
  /(^|[^\w$.])fetch\(/m,
  /\b(?:window|globalThis|self)\.fetch\(/,
  /\bnew\s+XMLHttpRequest\b/,
  /\bnew\s+EventSource\b/,
];

function findRawRequestCallSites(sources: Record<string, string>): string[] {
  return Object.entries(sources)
    .filter(([path]) => !/\/__tests__\/|\.test\.tsx?$|\.spec\.tsx?$|^\/src\/test\//.test(path))
    .filter(([path]) => !RAW_REQUEST_ALLOWLIST.has(path))
    .filter(([, source]) => RAW_REQUEST_PATTERNS.some((pattern) => pattern.test(source)))
    .map(([path]) => path)
    .sort();
}

describe('MA-T3-10: call-site scan', () => {
  it('finds no raw fetch, XMLHttpRequest or EventSource outside the identity-bound call sites', () => {
    const sources = import.meta.glob<string>('/src/**/*.{ts,tsx}', {
      query: '?raw',
      import: 'default',
      eager: true,
    });
    expect(Object.keys(sources).length).toBeGreaterThan(100);
    expect(sources['/src/lib/api.ts']).toContain('withAccountContext');
    expect(findRawRequestCallSites(sources)).toEqual([]);
  });

  it('the scan flags a new raw call site', () => {
    expect(
      findRawRequestCallSites({
        '/src/lib/newClient.ts': "export const load = () => fetch('/api/v1/me');",
        '/src/lib/other.ts': "const x = new EventSource('/api/v1/events/stream');",
        '/src/lib/xhr.ts': 'const x = new XMLHttpRequest();',
        '/src/lib/windowFetch.ts': "await window.fetch('/api/v1/me');",
        '/src/lib/refetching.ts': 'const r = refetch(); const s = client.fetch(1); // nothing to fetch (yet)',
        '/src/lib/__tests__/x.test.ts': "fetch('/api/v1/me')",
      }),
    ).toEqual(['/src/lib/newClient.ts', '/src/lib/other.ts', '/src/lib/windowFetch.ts', '/src/lib/xhr.ts']);
  });
});
