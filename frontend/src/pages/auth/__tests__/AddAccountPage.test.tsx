import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../../context/AuthContext';
import * as accountContext from '../../../lib/accountContext';
import { resetAccountsApiForTests } from '../../../lib/accountsApi';
import { clearCsrfToken } from '../../../lib/csrf';
import { eventStreamManager } from '../../../lib/eventStream';
import { readGoogleReauthTarget, rememberGoogleReauthTarget } from '../../../lib/googleReauthTarget';
import {
  installBroadcastChannel,
  installFakeBrowser,
  makeUser,
  memberId,
  type FakeBrowser,
  type FakeMember,
} from '../../../test/multiAccountServer';
import { AddAccountPage } from '../AddAccountPage';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com', { role: 'admin' });
const userE = makeUser('9f4a6b1c-5e07-4c4d-9a5d-7b8e9f0a1b05', 'Võ Thị Em', 'em@example.com');

const memberA: FakeMember = { id: memberId(1), user: userA };
const memberB: FakeMember = { id: memberId(2), user: userB, state: 'reauth_required', reason: 'privileged', privileged: true };

let navigate: Mock<(url: string) => void>;
let broadcast: ReturnType<typeof installBroadcastChannel>;

function SiteLocation() {
  const { pathname, search } = useLocation();
  return <output aria-label="Current path">{`${pathname}${search}`}</output>;
}

function renderPage(url: string) {
  return render(
    <MemoryRouter initialEntries={[url]}>
      <AuthProvider>
        <Routes>
          <Route path="/accounts/add" element={<AddAccountPage />} />
        </Routes>
        <SiteLocation />
      </AuthProvider>
    </MemoryRouter>,
  );
}

function signedInGroup(browser: FakeBrowser, ...list: FakeMember[]) {
  browser.members = list;
  browser.activeMemberId = list[0].id;
  browser.active = list[0].user;
}

async function submitPassword(email: string) {
  fireEvent.change(await screen.findByLabelText(/^Email/), { target: { value: email } });
  fireEvent.change(screen.getByLabelText(/^Password/), { target: { value: 'Password123!' } });
  fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
}

beforeEach(() => {
  clearCsrfToken();
  sessionStorage.clear();
  broadcast = installBroadcastChannel();
  navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  broadcast.restore();
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  sessionStorage.clear();
  resetAccountsApiForTests();
});

describe('AddAccountPage', () => {
  it('adds an account in add mode and reloads the tab as that account', async () => {
    const browser = installFakeBrowser({ users: [userE] });
    signedInGroup(browser, memberA);
    renderPage('/accounts/add?next=%2Fevents');
    expect(await screen.findByRole('heading', { name: 'Add another account' })).toBeInTheDocument();
    expect(await screen.findByText(/You stay signed in as Nguyễn Văn An/)).toBeInTheDocument();

    await submitPassword(userE.email);
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/events'));
    const logins = browser.calls('POST', '/api/v1/auth/login');
    expect(logins).toHaveLength(1);
    expect(logins[0].body).toEqual({ email: userE.email, password: 'Password123!', intent: 'add_account' });
    expect(broadcast.messages).toContainEqual({ type: 'account_switched', userId: userE.id });
  });

  it.each([
    ['without the multi_account block (older API)', { blockMissing: true }],
    ['with multi-account turned off', { enabled: false }],
  ])('A14: refuses to send add-mode credentials %s', async (_label, flags) => {
    const browser = installFakeBrowser({ users: [userE], ...flags });
    signedInGroup(browser, memberA);
    renderPage('/accounts/add');
    await screen.findByRole('heading', { name: 'Add another account' });
    const bootstraps = () => browser.calls('GET', '/api/v1/auth/bootstrap').length;
    await waitFor(() => expect(bootstraps()).toBeGreaterThan(0));
    const before = bootstraps();

    await submitPassword(userE.email);
    expect(
      await screen.findByText('Adding accounts is turned off on this site, so this sign-in was not sent.'),
    ).toBeInTheDocument();
    // A fresh bootstrap decided it, right before the submit.
    expect(bootstraps()).toBe(before + 1);
    expect(browser.calls('POST', '/api/v1/auth/login')).toHaveLength(0);
    expect(navigate).not.toHaveBeenCalled();
  });

  it('Google MFA landing (?mfa=pending): the second factor repeats the re-auth target and lands on next', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    browser.on('POST /api/v1/auth/login/mfa', () => {
      browser.active = userB;
      browser.activeMemberId = memberB.id;
      return Response.json({ user: userB, csrf_token: `a.${userB.id}`, expires_in: 3600 });
    });
    rememberGoogleReauthTarget(memberB.id);
    renderPage('/accounts/add?mfa=pending&next=%2Fevents');

    expect(await screen.findByRole('heading', { name: 'Two-factor authentication (2FA)' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByLabelText('Current path')).toHaveTextContent('/accounts/add?next=%2Fevents'));
    expect(readGoogleReauthTarget()).toBeNull();

    fireEvent.change(screen.getByLabelText(/^6-digit verification code/), { target: { value: '123456' } });
    fireEvent.click(screen.getByRole('button', { name: 'Verify and sign in' }));
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/events'));
    const steps = browser.calls('POST', '/api/v1/auth/login/mfa');
    expect(steps).toHaveLength(1);
    expect(steps[0].body).toEqual({
      code: '123456',
      recovery_code: null,
      intent: 'add_account',
      reauth_account_id: memberB.id,
    });
  });

  it('A4: ?oauth_error=account_reauth_required&account_id= opens "Verify it\'s you" for that account', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    renderPage(`/accounts/add?oauth_error=account_reauth_required&account_id=${memberB.id}`);

    const dialog = await screen.findByRole('dialog', { name: "Verify it's you" });
    expect(within(dialog).getByLabelText(/^Email/)).toHaveValue(userB.email);
    expect(within(dialog).getByText(/needs a full sign-in each time you switch to it/)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByLabelText('Current path')).toHaveTextContent(/^\/accounts\/add$/));
  });

  it('MA-T9-09 (V part): ?oauth_error=account_group_changed retries once, then offers a new account list', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    let listBroken = true;
    browser.on('GET /api/v1/auth/accounts', () =>
      listBroken ? Response.json({ error: 'account_group_changed' }, { status: 409 }) : undefined,
    );
    browser.on('POST /api/v1/auth/accounts/regroup', () => {
      listBroken = false;
      browser.members = [];
      browser.activeMemberId = null;
      return Response.json({ regrouped: true });
    });
    renderPage('/accounts/add?oauth_error=account_group_changed');

    const notice = await screen.findByText('Your account list on this browser is out of sync');
    expect(browser.calls('GET', '/api/v1/auth/accounts').length % 2).toBe(0);
    const regroup = screen.getByRole('button', { name: 'Start a new account list on this browser' });
    fireEvent.click(regroup);
    await waitFor(() => expect(screen.queryByText('Your account list on this browser is out of sync')).toBeNull());
    expect(browser.calls('POST', '/api/v1/auth/accounts/regroup')).toHaveLength(1);
    expect(notice).not.toBeInTheDocument();
  });

  it('A11: a full account list shows the limit and offers "Sign in again" on the other accounts', async () => {
    const browser = installFakeBrowser({ users: [userE] });
    const others = [2, 3, 4, 5].map((seq) => ({
      id: memberId(seq),
      user: makeUser(`user-${seq}`, `Member ${seq}`, `m${seq}@example.com`),
      ...(seq === 5 ? { state: 'unavailable' as const, reason: 'suspended' as const } : {}),
    }));
    signedInGroup(browser, memberA, ...others);
    renderPage('/accounts/add');
    await screen.findByRole('heading', { name: 'Add another account' });

    await submitPassword(userE.email);
    expect(await screen.findByText(/already holds the most accounts it can \(5\)/)).toBeInTheDocument();
    const section = await screen.findByRole('heading', { name: 'Accounts on this browser' });
    const list = section.parentElement!;
    await waitFor(() => expect(within(list).getAllByRole('listitem')).toHaveLength(4));
    expect(within(list).queryByText(userA.name)).toBeNull();
    // A suspended account cannot sign in again.
    expect(within(list).getAllByRole('button', { name: /^Sign in again as/ })).toHaveLength(3);

    fireEvent.click(within(list).getByRole('button', { name: 'Sign in again as Member 2' }));
    const dialog = await screen.findByRole('dialog', { name: 'Sign in again' });
    expect(within(dialog).getByLabelText(/^Email/)).toHaveValue('m2@example.com');
    expect(navigate).not.toHaveBeenCalled();
  });
});
