import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider, useAuth } from '../AuthContext';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import * as accountContext from '../../lib/accountContext';
import { apiFetch } from '../../lib/api';
import { clearCsrfToken } from '../../lib/csrf';
import { eventStreamManager } from '../../lib/eventStream';
import { loadRegistrationDraft, saveRegistrationDraft } from '../../lib/registrationDraft';
import {
  AccountContextBlockedError,
  getPendingTransition,
  registerSessionEndHandler,
} from '../../lib/requestIdentity';
import type { UserView } from '../../types/api';

const A_ID = '0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01';
const B_ID = '6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02';
const OVERLAY_TITLE = 'This browser switched to another account';

function makeUser(id: string, name: string, email: string): UserView {
  return {
    id,
    email,
    name,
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
  };
}

const userA = makeUser(A_ID, 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser(B_ID, 'Trần Thị Bình', 'binh@example.com');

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
    for (const target of MockBroadcastChannel.channels.get(this.name) ?? []) {
      if (target === this) continue;
      const evt = new MessageEvent('message', { data });
      for (const listener of target.listeners) listener(evt);
    }
  }

  close() {
    MockBroadcastChannel.channels.get(this.name)?.delete(this);
    this.listeners.clear();
  }
}

const originalBroadcastChannel = globalThis.BroadcastChannel;

type Responder = (url: string, init: RequestInit | undefined) => Response | Promise<Response> | undefined;

/** A browser's cookie jar and the server behind it, as far as these flows need. */
interface FakeServer {
  cookieUser: UserView | null;
  multiAccount: { enabled: boolean; account_count?: number };
  bootstraps: number;
  logoutPosts: Headers[];
  logoutResponder: ((headers: Headers) => Response | Promise<Response>) | null;
  extra: Responder | null;
}

function installServer(initial: UserView | null): FakeServer {
  const server: FakeServer = {
    cookieUser: initial,
    multiAccount: { enabled: false },
    bootstraps: 0,
    logoutPosts: [],
    logoutResponder: null,
    extra: null,
  };
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    const method = init?.method ?? 'GET';
    const headers = new Headers(init?.headers);
    const extra = server.extra?.(url, init);
    if (extra) return extra;
    const current = server.cookieUser;
    if (url === '/api/v1/auth/bootstrap') {
      server.bootstraps += 1;
      return Response.json({
        authenticated: Boolean(current),
        user: current,
        csrf_token: current ? `a.${current.id}` : 'p.guest',
        multi_account: server.multiAccount,
        ...(current ? { session_expires_in: 3600 } : {}),
      });
    }
    if (url === '/api/v1/auth/csrf') {
      return Response.json({ csrf_token: current ? `a.${current.id}` : 'p.guest' });
    }
    if (url === '/api/v1/auth/logout' && method === 'POST') {
      server.logoutPosts.push(headers);
      if (server.logoutResponder) return server.logoutResponder(headers);
      // CSRF first (the `a.*` token is bound to the cookie session), then the session guard.
      if (current && headers.get('X-CSRF-Token') !== `a.${current.id}`) {
        return Response.json({ error: 'csrf_invalid' }, { status: 403 });
      }
      const declared = headers.get('X-Account-Context');
      if (current && declared && declared !== current.id) {
        return Response.json(
          { error: 'account_context_mismatch', errors: { reason: 'identity_changed' } },
          { status: 409 },
        );
      }
      server.cookieUser = null;
      return new Response(null, { status: 204 });
    }
    return Response.json({ error: 'not_found' }, { status: 404 });
  });
  return server;
}

let outcomes: string[] = [];
let channels: MockBroadcastChannel[] = [];
let navigate: Mock<(url: string) => void>;

function Probe() {
  const { user, status, logout, login, multiAccount, sessionExpiresIn } = useAuth();
  return (
    <div>
      <span data-testid="who">{user ? user.name : status}</span>
      <span data-testid="multi-account">{multiAccount ? JSON.stringify(multiAccount) : 'none'}</span>
      <span data-testid="expires-in">{sessionExpiresIn ?? 'none'}</span>
      <button
        type="button"
        onClick={() => {
          logout().then(
            (result) => outcomes.push(result),
            (err: { code?: string; description?: string }) =>
              outcomes.push(`error:${err.code}:${err.description}`),
          );
        }}
      >
        Sign out
      </button>
      <button type="button" onClick={() => void login('binh@example.com', 'Password123!').catch(() => undefined)}>
        Sign in as B
      </button>
    </div>
  );
}

function DirtyForm() {
  const { dialog } = useUnsavedChangesGuard(true);
  return (
    <>
      <label>
        Talk title
        <input defaultValue="Unsaved title" />
      </label>
      {dialog}
    </>
  );
}

function renderTab(extra?: ReactNode) {
  return render(
    <MemoryRouter>
      <AuthProvider>
        <Probe />
        {extra}
      </AuthProvider>
    </MemoryRouter>,
  );
}

function channel(): MockBroadcastChannel {
  const ch = new MockBroadcastChannel('eventhub-auth');
  channels.push(ch);
  return ch;
}

function observeBroadcasts(): unknown[] {
  const messages: unknown[] = [];
  channel().addEventListener('message', (event) => messages.push(event.data));
  return messages;
}

async function signedInAs(user: UserView) {
  await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent(user.name));
}

async function transitionSettled() {
  await waitFor(() => expect(getPendingTransition()).toBeNull());
}

beforeEach(() => {
  outcomes = [];
  channels = [];
  clearCsrfToken();
  sessionStorage.clear();
  MockBroadcastChannel.channels.clear();
  globalThis.BroadcastChannel = MockBroadcastChannel as unknown as typeof BroadcastChannel;
  navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  for (const ch of channels) ch.close();
  MockBroadcastChannel.channels.clear();
  globalThis.BroadcastChannel = originalBroadcastChannel;
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  sessionStorage.clear();
});

describe('MA-T3-15: sign-out from a tab whose browser now holds another account', () => {
  it('answered 403 csrf_invalid with B in the cookie: nothing is cleared or broadcast, and the tab reloads as B', async () => {
    const server = installServer(userA);
    const messages = observeBroadcasts();
    saveRegistrationDraft(A_ID, 'ev-1', { reason: 'A draft', answers: {} });
    renderTab();
    await signedInAs(userA);

    // Another tab switched this browser to B; its broadcast never arrived.
    server.cookieUser = userB;
    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));

    await waitFor(() => expect(outcomes).toEqual(['superseded']));
    expect(server.logoutPosts).toHaveLength(1);
    expect(server.logoutPosts[0].get('X-Account-Context')).toBe(A_ID);
    expect(server.cookieUser).toBe(userB);
    expect(messages).toEqual([]);
    expect(loadRegistrationDraft(A_ID, 'ev-1')).not.toBeNull();
    expect(navigate).toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: OVERLAY_TITLE })).toBeInTheDocument();
    expect(screen.queryByTestId('who')).toBeNull();
  });

  it('answered 409 account_context_mismatch: the transition runs, the request is not re-sent, nothing is cleared', async () => {
    const server = installServer(userA);
    const messages = observeBroadcasts();
    saveRegistrationDraft(A_ID, 'ev-1', { reason: 'A draft', answers: {} });
    renderTab();
    await signedInAs(userA);

    server.cookieUser = userB;
    server.logoutResponder = () =>
      Response.json(
        { error: 'account_context_mismatch', errors: { reason: 'identity_changed' } },
        { status: 409 },
      );
    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));

    await waitFor(() => expect(outcomes).toEqual(['superseded']));
    expect(server.logoutPosts).toHaveLength(1);
    expect(server.cookieUser).toBe(userB);
    expect(messages).toEqual([]);
    expect(loadRegistrationDraft(A_ID, 'ev-1')).not.toBeNull();
    expect(navigate).toHaveBeenCalled();
  });

  it('answered 401 while this session already ended: the forced bootstrap confirms the sign-out', async () => {
    const server = installServer(userA);
    const messages = observeBroadcasts();
    renderTab();
    await signedInAs(userA);

    server.logoutResponder = () => {
      server.cookieUser = null;
      return Response.json({ error: 'unauthorized' }, { status: 401 });
    };
    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));

    await waitFor(() => expect(outcomes).toEqual(['signed_out']));
    expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated');
    expect(messages).toEqual([{ type: 'signed_out', userId: A_ID }, { type: 'logout' }]);
    expect(navigate).not.toHaveBeenCalled();
  });
});

describe('sign-out confirmation', () => {
  it('clears this tab only after the server answered, removes that user\'s drafts only, then broadcasts', async () => {
    const server = installServer(userA);
    // B is signed in on this browser too, so the bootstrap keeps B's draft.
    server.multiAccount = { enabled: true, account_count: 2 };
    const messages = observeBroadcasts();
    const ended = vi.fn();
    const unregister = registerSessionEndHandler(ended);
    saveRegistrationDraft(A_ID, 'ev-1', { reason: 'A draft', answers: {} });
    saveRegistrationDraft(B_ID, 'ev-1', { reason: 'B draft', answers: {} });
    let release: (() => void) | null = null;
    server.logoutResponder = () =>
      new Promise<Response>((resolve) => {
        release = () => {
          server.cookieUser = null;
          resolve(new Response(null, { status: 204 }));
        };
      });
    renderTab();
    await signedInAs(userA);
    ended.mockClear();

    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));
    await waitFor(() => expect(release).not.toBeNull());
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(messages).toEqual([]);
    expect(ended).not.toHaveBeenCalled();

    await act(async () => {
      release?.();
    });
    await waitFor(() => expect(outcomes).toEqual(['signed_out']));
    expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated');
    expect(messages).toEqual([{ type: 'signed_out', userId: A_ID }, { type: 'logout' }]);
    expect(loadRegistrationDraft(A_ID, 'ev-1')).toBeNull();
    expect(loadRegistrationDraft(B_ID, 'ev-1')).not.toBeNull();
    expect(ended).toHaveBeenCalledWith({ reason: 'signed_out', userId: A_ID });
    expect(server.logoutPosts[0].get('X-Account-Context')).toBe(A_ID);
    expect(navigate).not.toHaveBeenCalled();
    unregister();
  });

  it('a 5xx or a network error keeps the user signed in and reports "Sign-out failed, you are still signed in"', async () => {
    const server = installServer(userA);
    const messages = observeBroadcasts();
    saveRegistrationDraft(A_ID, 'ev-1', { reason: 'A draft', answers: {} });
    renderTab();
    await signedInAs(userA);
    const bootstraps = server.bootstraps;

    server.logoutResponder = () => Response.json({ error: 'service_unavailable' }, { status: 503 });
    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));
    await waitFor(() =>
      expect(outcomes).toEqual(['error:sign_out_failed:Sign-out failed, you are still signed in.']),
    );

    server.logoutResponder = () => {
      throw new TypeError('Failed to fetch');
    };
    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));
    await waitFor(() => expect(outcomes).toHaveLength(2));
    expect(outcomes[1]).toBe('error:sign_out_failed:Sign-out failed, you are still signed in.');

    expect(server.logoutPosts).toHaveLength(2);
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(messages).toEqual([]);
    expect(loadRegistrationDraft(A_ID, 'ev-1')).not.toBeNull();
    expect(server.bootstraps).toBe(bootstraps);
  });
});

describe('MA-T3-16: broadcast messages', () => {
  it('every valid message (new or legacy) only triggers a forced bootstrap; nothing is cleared because of it', async () => {
    const server = installServer(userA);
    saveRegistrationDraft(A_ID, 'ev-1', { reason: 'A draft', answers: {} });
    renderTab();
    await signedInAs(userA);
    const peer = channel();

    for (const message of [
      { type: 'logout' },
      { type: 'login', userId: B_ID },
      { type: 'signed_out', userId: B_ID },
      { type: 'signed_out', userId: A_ID },
      { type: 'account_switched', userId: B_ID },
      { type: 'accounts_changed' },
    ]) {
      const before = server.bootstraps;
      act(() => peer.postMessage(message));
      await waitFor(() => expect(server.bootstraps).toBe(before + 1));
      await transitionSettled();
      expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    }
    expect(loadRegistrationDraft(A_ID, 'ev-1')).not.toBeNull();
    expect(navigate).not.toHaveBeenCalled();

    const before = server.bootstraps;
    for (const malformed of [
      null,
      'logout',
      42,
      {},
      { type: 'unknown' },
      { type: 'login', userId: 7 },
      { type: 'signed_out', userId: { id: A_ID } },
    ]) {
      act(() => peer.postMessage(malformed));
    }
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(server.bootstraps).toBe(before);
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
  });

  it('a bootstrap that finds the session ended signs the tab out in place after the session-end handlers', async () => {
    const server = installServer(userA);
    const ended = vi.fn();
    const unregister = registerSessionEndHandler(ended);
    renderTab();
    await signedInAs(userA);
    ended.mockClear();

    server.cookieUser = null;
    act(() => channel().postMessage({ type: 'logout' }));
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated'));
    expect(ended).toHaveBeenCalledWith({ reason: 'session_ended', userId: A_ID });
    expect(navigate).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog', { name: OVERLAY_TITLE })).toBeNull();
    unregister();
  });
});

describe('transition to another account (ADR-multi-account 3.9.3)', () => {
  it('covers the page at once, aborts in-flight GETs, suspends the stream and reloads the same path', async () => {
    const server = installServer(userA);
    let readSignal: AbortSignal | null = null;
    server.extra = (url, init) => {
      if (url !== '/api/v1/me/registrations') return undefined;
      return new Promise<Response>((_resolve, reject) => {
        readSignal = init?.signal ?? null;
        init?.signal?.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')));
      });
    };
    const suspend = vi.spyOn(eventStreamManager, 'suspend');
    renderTab();
    await signedInAs(userA);

    const pendingRead = apiFetch('/api/v1/me/registrations', { retryOnTransient: false }).catch(
      (err: unknown) => err,
    );
    await waitFor(() => expect(readSignal).not.toBeNull());

    server.cookieUser = userB;
    act(() => channel().postMessage({ type: 'account_switched', userId: B_ID }));

    const overlay = await screen.findByRole('dialog', { name: OVERLAY_TITLE });
    expect(overlay).toHaveAttribute('aria-busy', 'true');
    expect(overlay).toHaveAccessibleDescription(/now signed in as Trần Thị Bình/);
    expect(screen.queryByTestId('who')).toBeNull();
    expect(screen.queryByText(userA.name)).toBeNull();
    expect(navigate).toHaveBeenCalledWith(accountContext.currentDocumentPath());
    expect(suspend).toHaveBeenCalled();
    expect(eventStreamManager.isSuspended()).toBe(true);
    expect(await pendingRead).toBeInstanceOf(AccountContextBlockedError);

    // Requests started while blocked fail locally, without reaching the network.
    const fetchMock = globalThis.fetch as unknown as Mock;
    const calls = fetchMock.mock.calls.length;
    await expect(apiFetch('/api/v1/events')).rejects.toBeInstanceOf(AccountContextBlockedError);
    await expect(apiFetch('/api/v1/me', { method: 'PATCH', body: {} })).rejects.toBeInstanceOf(
      AccountContextBlockedError,
    );
    expect(fetchMock.mock.calls.length).toBe(calls);
  });

  it('MA-T3-17 (V part): with unsaved changes it does not reload, and returns to A in place with the form intact', async () => {
    const server = installServer(userA);
    const resume = vi.spyOn(eventStreamManager, 'resume');
    renderTab(<DirtyForm />);
    await signedInAs(userA);
    fireEvent.change(screen.getByLabelText('Talk title'), { target: { value: 'My edited title' } });

    server.cookieUser = userB;
    act(() => channel().postMessage({ type: 'account_switched', userId: B_ID }));
    const overlay = await screen.findByRole('dialog', { name: OVERLAY_TITLE });
    expect(overlay).toHaveAttribute('aria-busy', 'false');
    expect(screen.getByRole('button', { name: 'Reload as Trần Thị Bình' })).toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();
    expect(screen.getByLabelText('Talk title')).toHaveValue('My edited title');
    await transitionSettled();

    // The browser is back on A (for example "Switch back" in another tab): unblock in place.
    server.cookieUser = userA;
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => expect(screen.queryByRole('dialog', { name: OVERLAY_TITLE })).toBeNull());
    expect(screen.getByLabelText('Talk title')).toHaveValue('My edited title');
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(resume).toHaveBeenCalled();
    expect(navigate).not.toHaveBeenCalled();
  });

  it('MA-T3-14: a tab that rendered A and signed out in place reloads before it renders B', async () => {
    const server = installServer(userA);
    server.extra = (url, init) => {
      if (url !== '/api/v1/auth/login' || init?.method !== 'POST') return undefined;
      server.cookieUser = userB;
      return Response.json({ csrf_token: `a.${B_ID}`, user: userB });
    };
    renderTab();
    await signedInAs(userA);

    fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));
    await waitFor(() => expect(outcomes).toEqual(['signed_out']));
    expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated');

    fireEvent.click(screen.getByRole('button', { name: 'Sign in as B' }));
    await screen.findByRole('dialog', { name: OVERLAY_TITLE });
    expect(navigate).toHaveBeenCalled();
    expect(screen.queryByTestId('who')).toBeNull();
    expect(screen.queryByText(userB.email)).toBeNull();
  });

  it('a page that never rendered a user follows a sign-in in place', async () => {
    const server = installServer(null);
    server.extra = (url, init) => {
      if (url !== '/api/v1/auth/login' || init?.method !== 'POST') return undefined;
      server.cookieUser = userB;
      return Response.json({ csrf_token: `a.${B_ID}`, user: userB });
    };
    renderTab();
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated'));
    fireEvent.click(screen.getByRole('button', { name: 'Sign in as B' }));
    await signedInAs(userB);
    expect(navigate).not.toHaveBeenCalled();
  });
});

describe('bootstrap fields', () => {
  it('exposes the multi_account block and session_expires_in', async () => {
    installServer(userA);
    renderTab();
    await signedInAs(userA);
    expect(screen.getByTestId('multi-account')).toHaveTextContent('{"enabled":false}');
    expect(screen.getByTestId('expires-in')).toHaveTextContent('3600');
  });
});
