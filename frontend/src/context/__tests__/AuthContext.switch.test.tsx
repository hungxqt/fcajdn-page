import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider, useAuth, type AccountSwitchOutcome } from '../AuthContext';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import * as accountContext from '../../lib/accountContext';
import { resetAccountsApiForTests } from '../../lib/accountsApi';
import { apiFetch } from '../../lib/api';
import { clearCsrfToken } from '../../lib/csrf';
import { eventStreamManager } from '../../lib/eventStream';
import { peekRememberedAuthReturnPath, rememberAuthReturnPath } from '../../lib/redirect';
import { loadRegistrationDraft, saveRegistrationDraft } from '../../lib/registrationDraft';
import {
  collectToasts,
  installBroadcastChannel,
  installFakeBrowser,
  makeUser,
  memberId,
  memberView,
  MockBroadcastChannel,
  type FakeBrowser,
  type FakeMember,
} from '../../test/multiAccountServer';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com');
const adminA = { ...userA, role: 'admin' as const, mfa_enabled: true };

let outcomes: string[];
let navigate: Mock<(url: string) => void>;
let broadcast: ReturnType<typeof installBroadcastChannel>;
let toasts: ReturnType<typeof collectToasts>;

function members(a = userA): { a: FakeMember; b: FakeMember } {
  return { a: { id: memberId(1), user: a }, b: { id: memberId(2), user: userB } };
}

function Probe({ target, fromPath }: { target: FakeMember; fromPath?: string }) {
  const { user, status, switchAccount, logoutAllAccounts, switchingAccountId } = useAuth();
  const view = memberView(target, false);
  const record = (p: Promise<AccountSwitchOutcome | string>) =>
    p.then(
      (result) => outcomes.push(result),
      (err: { code?: string }) => outcomes.push(`error:${err.code}`),
    );
  return (
    <div>
      <span data-testid="who">{user ? user.name : status}</span>
      <span data-testid="switching">{switchingAccountId ?? 'none'}</span>
      <button type="button" onClick={() => void record(switchAccount(view, { fromPath }))}>
        Switch
      </button>
      <button type="button" onClick={() => void record(logoutAllAccounts())}>
        Sign out of all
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

function renderTab(target: FakeMember, extra?: ReactNode, fromPath?: string) {
  return render(
    <MemoryRouter>
      <AuthProvider>
        <Probe target={target} fromPath={fromPath} />
        {extra}
      </AuthProvider>
    </MemoryRouter>,
  );
}

async function signedInAs(name: string) {
  await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent(name));
}

function groupOf(browser: FakeBrowser, ...list: FakeMember[]) {
  browser.members = list;
  browser.activeMemberId = list[0].id;
  browser.active = list[0].user;
}

beforeEach(() => {
  outcomes = [];
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
  broadcast = installBroadcastChannel();
  toasts = collectToasts();
  navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  toasts.stop();
  broadcast.restore();
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
  resetAccountsApiForTests();
  Reflect.deleteProperty(navigator, 'locks');
});

describe('switch (ADR-multi-account 3.9.4)', () => {
  it('switches, tells the other tabs, covers the page and reloads at the landing', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    renderTab(b, null, '/me/events/ev-1');
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    await waitFor(() => expect(outcomes).toEqual(['switched']));
    const posts = browser.calls('POST', '/api/v1/auth/accounts/switch');
    expect(posts).toHaveLength(1);
    expect(posts[0].body).toEqual({ account_id: b.id });
    expect(posts[0].headers.get('X-Account-Context')).toBe(userA.id);
    expect(broadcast.messages).toEqual([
      { type: 'account_switched', userId: userB.id },
      { type: 'login', userId: userB.id },
    ]);
    expect(navigate).toHaveBeenCalledWith('/me/events/ev-1');
    expect(screen.getByRole('dialog', { name: `Switching to ${userB.name}` })).toHaveAttribute('aria-busy', 'true');
    // The previous account's page is gone before the reload.
    expect(screen.queryByTestId('who')).toBeNull();
  });

  it('MA-T3-18: with unsaved changes it asks first; Cancel sends nothing', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    renderTab(b, <DirtyForm />);
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    const confirm = await screen.findByRole('dialog', { name: 'Switch account without saving?' });
    expect(confirm).toHaveTextContent(`Switching to ${userB.name} reloads the page and discards them.`);
    fireEvent.click(within(confirm).getByRole('button', { name: 'Stay on page' }));
    await waitFor(() => expect(outcomes).toEqual(['cancelled']));
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(0);
    expect(screen.getByLabelText('Talk title')).toHaveValue('Unsaved title');

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    fireEvent.click(
      within(await screen.findByRole('dialog', { name: 'Switch account without saving?' })).getByRole('button', {
        name: 'Switch account',
      }),
    );
    await waitFor(() => expect(outcomes).toEqual(['cancelled', 'switched']));
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(1);
  });

  it('MA-T7-09: one request per tab, serialized across tabs by the Web Lock', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    // Another tab holds the lock until `release` runs.
    let release: (() => void) | null = null;
    const request = vi.fn((_name: string, callback: () => Promise<unknown>) =>
      new Promise((resolve, reject) => {
        release = () => {
          callback().then(resolve, reject);
        };
      }),
    );
    Object.defineProperty(navigator, 'locks', { configurable: true, value: { request } });
    renderTab(b);
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    await waitFor(() => expect(request).toHaveBeenCalledTimes(1));
    expect(request.mock.calls[0][0]).toBe('fcaj-account-switch');
    expect(outcomes).toEqual(['busy']);
    expect(screen.getByTestId('switching')).toHaveTextContent(b.id);
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(0);

    await act(async () => {
      release?.();
    });
    await waitFor(() => expect(outcomes).toEqual(['busy', 'switched']));
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(1);
  });

  it('waits for the tab\'s in-flight change first ("Finishing your last change")', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    let finishSave: (() => void) | null = null;
    browser.on('PATCH /api/v1/me', () =>
      new Promise<Response>((resolve) => {
        finishSave = () => resolve(Response.json({ ok: true }));
      }),
    );
    renderTab(b);
    await signedInAs(userA.name);

    const save = apiFetch('/api/v1/me', { method: 'PATCH', body: { name: 'An' } });
    await waitFor(() => expect(finishSave).not.toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    expect(await screen.findByText('Finishing your last change…')).toBeInTheDocument();
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(0);

    await act(async () => {
      finishSave?.();
      await save;
    });
    await waitFor(() => expect(outcomes).toEqual(['switched']));
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch')).toHaveLength(1);
  });

  it('a failed switch shows a toast and keeps the current account after a confirming bootstrap', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    browser.on('POST /api/v1/auth/accounts/switch', () =>
      Response.json({ error: 'internal_error', description: 'boom' }, { status: 500 }),
    );
    renderTab(b);
    await signedInAs(userA.name);
    const bootstraps = browser.calls('GET', '/api/v1/auth/bootstrap').length;

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    await waitFor(() => expect(outcomes).toEqual(['failed']));
    expect(toasts.messages.some((m) => m.startsWith(`Could not switch to ${userB.name}.`))).toBe(true);
    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/bootstrap').length).toBe(bootstraps + 1));
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(screen.getByTestId('switching')).toHaveTextContent('none');
    expect(navigate).not.toHaveBeenCalled();
    expect(broadcast.messages).toEqual([]);
  });

  it('403 account_reauth_required opens "Sign in again" for that member and sends nothing else', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    b.state = 'reauth_required';
    b.reason = 'session_ended';
    groupOf(browser, a, b);
    renderTab({ ...b, state: 'ready' });
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    await waitFor(() => expect(outcomes).toEqual(['reauth_required']));
    const dialog = await screen.findByRole('dialog', { name: 'Sign in again' });
    expect(within(dialog).getByLabelText(/^Email/)).toHaveValue(userB.email);
    expect(within(dialog).getByLabelText(/^Email/)).toHaveAttribute('readonly');
    // allowed_methods of the 403 is ['password']: no Google or passkey option.
    expect(within(dialog).queryByRole('button', { name: 'Continue with Google' })).toBeNull();
    expect(navigate).not.toHaveBeenCalled();
  });

  it('MA-T4-07: an admin on an admin page who switches to an ordinary account lands on / and forgets the remembered path', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members(adminA);
    groupOf(browser, a, b);
    rememberAuthReturnPath('/admin/users');
    expect(peekRememberedAuthReturnPath()).toBe('/admin/users');
    renderTab(b, null, '/admin/events/ev-1/edit');
    await signedInAs(adminA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Switch' }));
    await waitFor(() => expect(outcomes).toEqual(['switched']));
    expect(navigate).toHaveBeenCalledWith('/');
    expect(peekRememberedAuthReturnPath()).toBeNull();
  });
});

describe('MA-T3-17 (V part): "Switch back to <A>" from the overlay', () => {
  it('returns to A in place with the form intact', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    renderTab(b, <DirtyForm />);
    await signedInAs(userA.name);
    fireEvent.change(screen.getByLabelText('Talk title'), { target: { value: 'My edited title' } });

    // Another tab switches this browser to B.
    browser.active = userB;
    browser.activeMemberId = b.id;
    const peer = new MockBroadcastChannel('eventhub-auth');
    act(() => peer.postMessage({ type: 'account_switched', userId: userB.id }));
    await screen.findByRole('dialog', { name: 'This browser switched to another account' });
    const back = await screen.findByRole('button', { name: `Switch back to ${userA.name}` });
    expect(screen.getByRole('button', { name: `Reload as ${userB.name}` })).toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();

    fireEvent.click(back);
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'This browser switched to another account' })).toBeNull(),
    );
    const posts = browser.calls('POST', '/api/v1/auth/accounts/switch');
    expect(posts).toHaveLength(1);
    expect(posts[0].body).toEqual({ account_id: a.id });
    // Sent from the overlay: it speaks for the browser's current identity.
    expect(posts[0].headers.get('X-Account-Context')).toBe(userB.id);
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(screen.getByLabelText('Talk title')).toHaveValue('My edited title');
    expect(navigate).not.toHaveBeenCalled();
    peer.close();
  });
});

describe('Sign out of all accounts on this browser', () => {
  it('MA-T8-13: repeats once when the group was not verified and bootstrap still reports accounts', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    saveRegistrationDraft(userA.id, 'ev-1', { reason: 'A draft', answers: {} });
    saveRegistrationDraft(userB.id, 'ev-1', { reason: 'B draft', answers: {} });
    let calls = 0;
    browser.on('POST /api/v1/auth/accounts/logout-all', () => {
      calls += 1;
      if (calls > 1) return undefined;
      // A stale token: only this session ends, the group stays.
      browser.members = browser.members.filter((m) => m.id !== a.id);
      browser.active = null;
      browser.activeMemberId = null;
      return Response.json({ signed_out: true, remaining: null });
    });
    renderTab(b);
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Sign out of all' }));
    await waitFor(() => expect(outcomes).toEqual(['signed_out']));
    expect(browser.calls('POST', '/api/v1/auth/accounts/logout-all')).toHaveLength(2);
    expect(browser.members).toEqual([]);
    expect(screen.getByTestId('who')).toHaveTextContent('unauthenticated');
    expect(loadRegistrationDraft(userA.id, 'ev-1')).toBeNull();
    expect(loadRegistrationDraft(userB.id, 'ev-1')).toBeNull();
    expect(broadcast.messages).toEqual([
      { type: 'signed_out', userId: userA.id },
      { type: 'logout' },
      { type: 'accounts_changed' },
    ]);
  });

  it('a network error keeps everyone signed in', async () => {
    const browser = installFakeBrowser();
    const { a, b } = members();
    groupOf(browser, a, b);
    browser.on('POST /api/v1/auth/accounts/logout-all', () => {
      throw new TypeError('Failed to fetch');
    });
    renderTab(b);
    await signedInAs(userA.name);

    fireEvent.click(screen.getByRole('button', { name: 'Sign out of all' }));
    await waitFor(() => expect(outcomes).toEqual(['error:sign_out_failed']));
    expect(screen.getByTestId('who')).toHaveTextContent(userA.name);
    expect(broadcast.messages).toEqual([]);
  });
});
