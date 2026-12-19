import { StrictMode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider, useAuth } from '../AuthContext';
import { RequireAdmin, RequireAuth } from '../../components/layout/Guards';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../../lib/csrf';
import { getPendingTransition } from '../../lib/requestIdentity';
import type { UserView } from '../../types/api';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'member@example.com',
    name: 'Nguyễn Văn An',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
    has_password: true,
    mfa_enabled: false,
    mfa_enabled_at: null,
    headline: null,
    default_speaker_bio: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
    technical_interests: [],
    personalization_enabled: true,
    profile: {
      occupation_status: null,
      school_name: null,
      cloud_experience_band: null,
      job_title: null,
      company_name: null,
      linkedin_url: null,
      facebook_url: null,
      complete: true,
      missing_fields: [],
    },
    ...overrides,
  };
}

class MockBroadcastChannel {
  static channels = new Map<string, Set<MockBroadcastChannel>>();
  readonly name: string;
  private listeners = new Set<(event: MessageEvent) => void>();

  constructor(name: string) {
    this.name = name;
    let group = MockBroadcastChannel.channels.get(name);
    if (!group) {
      group = new Set();
      MockBroadcastChannel.channels.set(name, group);
    }
    group.add(this);
  }

  addEventListener(type: string, cb: (event: MessageEvent) => void) {
    if (type === 'message') this.listeners.add(cb);
  }

  removeEventListener(type: string, cb: (event: MessageEvent) => void) {
    if (type === 'message') this.listeners.delete(cb);
  }

  postMessage(data: unknown) {
    const group = MockBroadcastChannel.channels.get(this.name);
    if (!group) return;
    for (const target of group) {
      if (target === this) continue;
      const evt = new MessageEvent('message', { data });
      for (const listener of target.listeners) {
        listener(evt);
      }
    }
  }

  close() {
    MockBroadcastChannel.channels.get(this.name)?.delete(this);
    this.listeners.clear();
  }
}

const originalBroadcastChannel = globalThis.BroadcastChannel;

function AuthProbe({ onOutcome }: { onOutcome?: (value: unknown) => void }) {
  const { user, status, authPhase, loading, login, logout, logoutAll, refreshUser } = useAuth();
  return (
    <div>
      <div data-testid="auth-status">{status}</div>
      <div data-testid="auth-phase">{authPhase}</div>
      <div data-testid="auth-loading">{String(loading)}</div>
      <div data-testid="auth-user">{user ? `${user.email}:${user.role}` : 'none'}</div>
      <button
        type="button"
        onClick={() => {
          login('member@example.com', 'Password123!').then(
            (res) => onOutcome?.(res),
            (err) => onOutcome?.(err),
          );
        }}
      >
        DoLogin
      </button>
      <button type="button" onClick={() => void logout()}>
        DoLogout
      </button>
      <button type="button" onClick={() => void logoutAll()}>
        DoLogoutAll
      </button>
      <button type="button" onClick={() => void refreshUser()}>
        DoRefresh
      </button>
    </div>
  );
}

describe('AuthProvider, bootstrap, recovery & multi-tab BroadcastChannel sync', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
    MockBroadcastChannel.channels.clear();
    globalThis.BroadcastChannel = MockBroadcastChannel as unknown as typeof BroadcastChannel;
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
    MockBroadcastChannel.channels.clear();
    globalThis.BroadcastChannel = originalBroadcastChannel;
    vi.restoreAllMocks();
  });

  it('initializes with a single GET /api/v1/auth/bootstrap under StrictMode and completes login in 2 requests', async () => {
    const member = makeUser();
    const calls: Array<{ url: string; method: string; attemptId: string | null }> = [];
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      const attemptId = new Headers(init?.headers).get('X-Login-Attempt-Id');
      calls.push({ url, method, attemptId });

      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot-token' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        expect(new Headers(init?.headers).get('X-CSRF-Token')).toBe('p.boot-token');
        expect(attemptId).toBeTruthy();
        return new Response(
          JSON.stringify({ csrf_token: 'a.session-token', user: member }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <StrictMode>
        <MemoryRouter>
          <AuthProvider>
            <AuthProbe />
          </AuthProvider>
        </MemoryRouter>
      </StrictMode>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('auth-phase')).toHaveTextContent('guest');
    });
    expect(getCachedCsrfToken()).toBe('p.boot-token');

    fireEvent.click(screen.getByRole('button', { name: 'DoLogin' }));
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });

    expect(calls.map((c) => c.url)).toEqual(['/api/v1/auth/bootstrap', '/api/v1/auth/login']);
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(getCachedCsrfToken()).toBe('a.session-token');
    expect(localStorage.length).toBe(0);
    expect(sessionStorage.length).toBe(0);
  });

  it('reconciles ambiguous login network error using X-Login-Attempt-Id and completes only when attempt_matched is true', async () => {
    const member = makeUser({ id: 'user-rec', email: 'recovered@example.com' });
    let capturedAttemptId: string | null = null;
    let outcome: unknown = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const attemptId = new Headers(init?.headers).get('X-Login-Attempt-Id');
      if (url === '/api/v1/auth/bootstrap' && !attemptId) {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        capturedAttemptId = attemptId;
        throw new TypeError('Failed to fetch');
      }
      if (url === '/api/v1/auth/bootstrap' && attemptId) {
        expect(attemptId).toBe(capturedAttemptId);
        return new Response(
          JSON.stringify({
            authenticated: true,
            user: member,
            csrf_token: 'a.recovered-csrf',
            attempt_matched: true,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <AuthProbe onOutcome={(res) => { outcome = res; }} />
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('auth-phase')).toHaveTextContent('guest');
    });

    fireEvent.click(screen.getByRole('button', { name: 'DoLogin' }));

    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });
    expect(screen.getByTestId('auth-user')).toHaveTextContent('recovered@example.com:user');
    expect(getCachedCsrfToken()).toBe('a.recovered-csrf');
    expect(outcome).toMatchObject({ status: 'authenticated', user: { id: 'user-rec' } });
  });

  it('refuses auto-completing when attempt_matched is false or mfa_pending is true after dropped login response', async () => {
    let scenario: 'stale_session' | 'mfa_pending' = 'stale_session';
    let outcome: unknown = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const attemptId = new Headers(init?.headers).get('X-Login-Attempt-Id');
      if (url === '/api/v1/auth/bootstrap' && !attemptId) {
        return new Response(
          JSON.stringify({ authenticated: false, user: null, csrf_token: 'p.boot' }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        throw new TypeError('network reset');
      }
      if (url === '/api/v1/auth/bootstrap' && attemptId) {
        if (scenario === 'stale_session') {
          return new Response(
            JSON.stringify({
              authenticated: true,
              user: makeUser({ email: 'other-tab@example.com' }),
              csrf_token: 'a.other',
              attempt_matched: false,
            }),
            { status: 200 },
          );
        }
        return new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.still-preauth',
            attempt_matched: false,
            mfa_pending: true,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <AuthProbe onOutcome={(res) => { outcome = res; }} />
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('auth-phase')).toHaveTextContent('guest');
    });

    fireEvent.click(screen.getByRole('button', { name: 'DoLogin' }));
    await waitFor(() => {
      expect(outcome).toMatchObject({ code: 'auth_outcome_uncertain' });
    });
    expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');

    scenario = 'mfa_pending';
    outcome = null;
    fireEvent.click(screen.getByRole('button', { name: 'DoLogin' }));
    await waitFor(() => {
      expect(outcome).toMatchObject({ code: 'auth_outcome_uncertain' });
    });
    expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
  });

  it('keeps RequireAuth in loading state until fallback /api/v1/me settles, then allows authenticated or redirects unauthenticated', async () => {
    let resolveMe!: (res: Response) => void;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response('Not Found', { status: 404 });
      }
      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.fallback' }), { status: 200 });
      }
      return new Promise<Response>((resolve) => {
        resolveMe = resolve;
      });
    });

    render(
      <MemoryRouter initialEntries={['/me']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/me"
              element={
                <RequireAuth>
                  <div data-testid="protected-area">Secret</div>
                </RequireAuth>
              }
            />
            <Route path="/login" element={<div data-testid="login-screen">Login</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(screen.getByText(/Checking your session/)).toBeInTheDocument();
    expect(screen.queryByTestId('login-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('protected-area')).not.toBeInTheDocument();

    await waitFor(() => {
      expect(resolveMe).toBeTypeOf('function');
    });

    await act(async () => {
      resolveMe(new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }));
    });

    expect(await screen.findByTestId('login-screen')).toBeInTheDocument();
  });

  it('waits for RequireAdmin and renders admin content or access denied based on server state', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          authenticated: true,
          user: makeUser({ role: 'user' }),
          csrf_token: 'a.user-token',
        }),
        { status: 200 },
      ),
    );

    render(
      <MemoryRouter initialEntries={['/admin']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/admin"
              element={
                <RequireAdmin>
                  <div data-testid="admin-area">Admin</div>
                </RequireAdmin>
              }
            />
            <Route path="/login" element={<div data-testid="login-screen">Login</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText(/The admin area is only available to admin accounts/i),
    ).toBeInTheDocument();
    expect(screen.queryByTestId('admin-area')).not.toBeInTheDocument();
  });

  it('retains existing authenticated user on transient 5xx revalidation errors and offers Retry on initial failure', async () => {
    let call = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        call += 1;
        if (call <= 3) {
          return new Response(
            JSON.stringify({ error: 'service_unavailable', description: 'DB down' }),
            { status: 503, headers: { 'Retry-After': '0' } },
          );
        }
        if (call === 4) {
          return new Response(
            JSON.stringify({
              authenticated: true,
              user: makeUser(),
              csrf_token: 'a.boot-ok',
            }),
            { status: 200 },
          );
        }
        return new Response(
          JSON.stringify({ error: 'service_unavailable', description: 'Outage' }),
          { status: 503, headers: { 'Retry-After': '0' } },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/me"
              element={
                <RequireAuth>
                  <AuthProbe />
                </RequireAuth>
              }
            />
            <Route path="/login" element={<div data-testid="login-screen">Login</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    // Initial bounded retry exhaustion stays off /login and shows Retry
    expect(await screen.findByText(/Could not verify session/i)).toBeInTheDocument();
    expect(screen.queryByTestId('login-screen')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });

    // Subsequent transient 503 during refresh preserves signed-in state
    fireEvent.click(screen.getByRole('button', { name: 'DoRefresh' }));
    await act(async () => {});
    expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    expect(screen.getByTestId('auth-user')).toHaveTextContent('member@example.com:user');
  });

  it('broadcasts login and logout only after the server confirmed them; received messages only trigger a bootstrap (ADR-multi-account 3.9.4)', async () => {
    const observerMessages: unknown[] = [];
    const peerChannel = new BroadcastChannel('eventhub-auth');
    peerChannel.addEventListener('message', (evt: MessageEvent) => {
      observerMessages.push(evt.data);
    });

    const requests: Array<{ url: string; method: string }> = [];
    let authed = false;
    const member = makeUser({ id: 'user-77', email: 'multi@example.com' });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      requests.push({ url, method });
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({
            authenticated: authed,
            user: authed ? member : null,
            csrf_token: authed ? 'a.boot-session' : 'p.pre-token',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login') {
        authed = true;
        return new Response(JSON.stringify({ csrf_token: 'a.session-csrf', user: member }), {
          status: 200,
        });
      }
      if (url === '/api/v1/auth/logout' || url === '/api/v1/auth/logout-all') {
        authed = false;
        return new Response(null, { status: 204 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <AuthProbe />
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
    });

    fireEvent.click(screen.getByRole('button', { name: 'DoLogin' }));
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });
    expect(getCachedCsrfToken()).toBe('a.session-csrf');
    expect(observerMessages).toEqual([{ type: 'login', userId: 'user-77' }]);
    expect(sessionStorage.length).toBe(0);
    expect(localStorage.length).toBe(0);

    // Superseded behavior (PLAN.md D11): a message alone clears nothing. While the server still
    // holds the session, a `logout` message only makes this tab check, and it stays signed in.
    const bootstrapCount = () => requests.filter((r) => r.url === '/api/v1/auth/bootstrap').length;
    const before = bootstrapCount();
    act(() => {
      peerChannel.postMessage({ type: 'logout' });
    });
    await waitFor(() => {
      expect(bootstrapCount()).toBe(before + 1);
    });
    await waitFor(() => expect(getPendingTransition()).toBeNull());
    expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    expect(getCachedCsrfToken()).toBe('a.boot-session');

    // Another tab signed out on the server -> its message makes this tab check -> signed out.
    authed = false;
    act(() => {
      peerChannel.postMessage({ type: 'logout' });
    });
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
    });
    await waitFor(() => expect(getPendingTransition()).toBeNull());
    expect(getCachedCsrfToken()).toBe('p.pre-token');

    // Another tab logs in -> peerChannel broadcasts login -> this tab refreshes via /bootstrap
    authed = true;
    setCsrfToken('p.stale-csrf');
    act(() => {
      peerChannel.postMessage({ type: 'login', userId: 'user-77' });
    });
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });
    await waitFor(() => expect(getPendingTransition()).toBeNull());
    expect(getCachedCsrfToken()).toBe('a.boot-session');

    // Local logoutAll revokes via backend, then clears and broadcasts
    fireEvent.click(screen.getByRole('button', { name: 'DoLogoutAll' }));
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
    });
    expect(requests.some((r) => r.url === '/api/v1/auth/logout-all' && r.method === 'POST')).toBe(
      true,
    );
    expect(observerMessages.slice(-2)).toEqual([
      { type: 'signed_out', userId: 'user-77' },
      { type: 'logout' },
    ]);
    expect(getCachedCsrfToken()).toBeNull();
    peerChannel.close();
  });
});
