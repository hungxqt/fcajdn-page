import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider, useAuth } from '../AuthContext';
import { RequireAdmin, RequireAuth } from '../../components/layout/Guards';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../../lib/csrf';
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
    mfa_enabled: false,
    mfa_enabled_at: null,
    headline: null,
    default_speaker_bio: null,
    github_url: null,
    linkedin_url: null,
    website_url: null,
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

function AuthProbe() {
  const { user, status, loading, login, logout, logoutAll, refreshUser } = useAuth();
  return (
    <div>
      <div data-testid="auth-status">{status}</div>
      <div data-testid="auth-loading">{String(loading)}</div>
      <div data-testid="auth-user">{user ? `${user.email}:${user.role}` : 'none'}</div>
      <button type="button" onClick={() => void login('member@example.com', 'Password123!')}>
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

describe('AuthProvider, Guards & multi-tab BroadcastChannel sync', () => {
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

  it('keeps RequireAuth in loading state until /api/v1/me settles, then allows authenticated or redirects unauthenticated', async () => {
    let resolveMe!: (res: Response) => void;
    vi.spyOn(globalThis, 'fetch').mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveMe = resolve;
        }),
    );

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
      resolveMe(
        new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 }),
      );
    });

    expect(await screen.findByTestId('login-screen')).toBeInTheDocument();
  });

  it('waits for RequireAdmin and renders admin content or access denied based on server /me', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response(JSON.stringify(makeUser({ role: 'user' })), { status: 200 }),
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

    expect(await screen.findByText(/The admin area is only available to admin accounts/i)).toBeInTheDocument();
    expect(screen.queryByTestId('admin-area')).not.toBeInTheDocument();
  });

  it('retains existing authenticated user on transient 5xx revalidation errors and offers Retry on initial failure', async () => {
    let call = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        call += 1;
        if (call === 1) {
          return new Response(JSON.stringify({ error: 'service_unavailable', description: 'DB down' }), {
            status: 503,
          });
        }
        if (call === 2) {
          return new Response(JSON.stringify(makeUser()), { status: 200 });
        }
        return new Response(JSON.stringify({ error: 'service_unavailable', description: 'Outage' }), {
          status: 503,
        });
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

    // Initial 503 stays off /login and shows Retry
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

  it('broadcasts login and logout across tabs via BroadcastChannel without passing secrets or touching Web Storage', async () => {
    const observerMessages: unknown[] = [];
    const peerChannel = new BroadcastChannel('eventhub-auth');
    peerChannel.addEventListener('message', (evt: MessageEvent) => {
      observerMessages.push(evt.data);
    });

    const requests: Array<{ url: string; method: string }> = [];
    let meAuthed = false;
    const member = makeUser({ id: 'user-77', email: 'multi@example.com' });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      requests.push({ url, method });
      if (url === '/api/v1/me') {
        return meAuthed
          ? new Response(JSON.stringify(member), { status: 200 })
          : new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 });
      }
      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.pre-token' }), { status: 200 });
      }
      if (url === '/api/v1/auth/login') {
        meAuthed = true;
        return new Response(JSON.stringify({ csrf_token: 'a.session-csrf', user: member }), {
          status: 200,
        });
      }
      if (url === '/api/v1/auth/logout' || url === '/api/v1/auth/logout-all') {
        meAuthed = false;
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

    // Another tab logs out -> peerChannel broadcasts logout -> this tab clears state immediately
    act(() => {
      peerChannel.postMessage({ type: 'logout' });
    });
    expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
    expect(getCachedCsrfToken()).toBeNull();

    // Another tab logs in -> peerChannel broadcasts login -> this tab clears CSRF & calls /me
    meAuthed = true;
    setCsrfToken('stale-csrf');
    act(() => {
      peerChannel.postMessage({ type: 'login', userId: 'user-77' });
    });
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('authenticated');
    });
    expect(getCachedCsrfToken()).toBeNull();

    // Local logoutAll revokes via backend and broadcasts logout
    setCsrfToken('a.session-csrf');
    fireEvent.click(screen.getByRole('button', { name: 'DoLogoutAll' }));
    await waitFor(() => {
      expect(screen.getByTestId('auth-status')).toHaveTextContent('unauthenticated');
    });
    expect(requests.some((r) => r.url === '/api/v1/auth/logout-all' && r.method === 'POST')).toBe(true);
    expect(observerMessages.at(-1)).toEqual({ type: 'logout' });
    expect(getCachedCsrfToken()).toBeNull();
    peerChannel.close();
  });
});
