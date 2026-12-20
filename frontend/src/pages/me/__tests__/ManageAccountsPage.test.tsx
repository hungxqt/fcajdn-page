import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../../context/AuthContext';
import * as accountContext from '../../../lib/accountContext';
import { resetAccountsApiForTests } from '../../../lib/accountsApi';
import { clearCsrfToken } from '../../../lib/csrf';
import { eventStreamManager } from '../../../lib/eventStream';
import {
  collectToasts,
  installBroadcastChannel,
  installFakeBrowser,
  makeUser,
  memberId,
  type FakeBrowser,
  type FakeMember,
} from '../../../test/multiAccountServer';
import { ManageAccountsPage } from '../ManageAccountsPage';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com');
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com');
const userC = makeUser('7d2e4f9a-3c85-4a2b-9e3b-5f6c7d8e9f03', 'Lê Minh Châu', 'chau@example.com');
const memberA: FakeMember = { id: memberId(1), user: userA };
const memberB: FakeMember = { id: memberId(2), user: userB };
const memberC: FakeMember = { id: memberId(3), user: userC, state: 'reauth_required', reason: 'privileged', privileged: true };

let broadcast: ReturnType<typeof installBroadcastChannel>;
let toasts: ReturnType<typeof collectToasts>;

function SiteLocation() {
  const { pathname } = useLocation();
  return <output aria-label="Current path">{pathname}</output>;
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/accounts']}>
      <AuthProvider>
        <Routes>
          <Route path="/accounts" element={<ManageAccountsPage />} />
          <Route path="*" element={null} />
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

function rows() {
  return within(screen.getByRole('list', { name: 'Accounts on this browser' })).getAllByRole('listitem');
}

beforeEach(() => {
  clearCsrfToken();
  broadcast = installBroadcastChannel();
  toasts = collectToasts();
  vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  toasts.stop();
  broadcast.restore();
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  resetAccountsApiForTests();
});

describe('ManageAccountsPage', () => {
  it('lists the accounts with their actions and removes one after a confirmation', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB, memberC);
    renderPage();

    await waitFor(() => expect(rows()).toHaveLength(3));
    const [a, b, c] = rows();
    expect(a).toHaveTextContent(userA.name);
    expect(a).toHaveTextContent('Active');
    expect(within(a).queryByRole('button', { name: /^Switch to/ })).toBeNull();
    expect(within(b).getByRole('button', { name: `Switch to ${userB.name}` })).toBeEnabled();
    expect(within(c).getByRole('button', { name: `Verify it's you: ${userC.name}` })).toBeInTheDocument();

    fireEvent.click(within(b).getByRole('button', { name: `Remove ${userB.name}` }));
    const confirm = await screen.findByRole('dialog', { name: `Remove ${userB.name} from this browser?` });
    fireEvent.click(within(confirm).getByRole('button', { name: 'Keep' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(browser.calls('POST', '/api/v1/auth/accounts/remove')).toHaveLength(0);

    fireEvent.click(within(rows()[1]).getByRole('button', { name: `Remove ${userB.name}` }));
    fireEvent.click(
      within(await screen.findByRole('dialog', { name: `Remove ${userB.name} from this browser?` })).getByRole('button', {
        name: 'Remove',
      }),
    );
    await waitFor(() => expect(rows()).toHaveLength(2));
    expect(browser.calls('POST', '/api/v1/auth/accounts/remove').map((r) => r.body)).toEqual([
      { account_id: memberB.id },
    ]);
    expect(toasts.messages).toContain(`${userB.name} was removed from this browser.`);
    expect(broadcast.messages).toContainEqual({ type: 'accounts_changed' });
    expect(screen.getByRole('list', { name: 'Accounts on this browser' })).not.toHaveTextContent(userB.name);
  });

  it('"Sign out of all accounts on this browser" signs everyone out and goes to the events page', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    renderPage();
    await waitFor(() => expect(rows()).toHaveLength(2));

    fireEvent.click(screen.getByRole('button', { name: 'Sign out of all accounts on this browser' }));
    await waitFor(() => expect(screen.getByLabelText('Current path')).toHaveTextContent('/events'));
    expect(browser.calls('POST', '/api/v1/auth/accounts/logout-all')).toHaveLength(1);
    expect(browser.members).toEqual([]);
    expect(broadcast.messages).toContainEqual({ type: 'accounts_changed' });
  });

  it('MA-T7-11 (V part): a list that answers 409 twice offers "Start a new account list on this browser"', async () => {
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
    renderPage();

    expect(await screen.findByText('Your account list on this browser is out of sync')).toBeInTheDocument();
    expect(screen.getByText(/A new list keeps you signed in as Nguyễn Văn An/)).toBeInTheDocument();
    // The notice is the only message: no error alert, and no claim that nobody is signed in.
    expect(screen.queryByText('That did not work')).toBeNull();
    expect(screen.queryByText('No accounts are signed in on this browser.')).toBeNull();
    expect(screen.getByText('The accounts on this browser could not be listed.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Start a new account list on this browser' }));
    await waitFor(() => expect(screen.queryByText('Your account list on this browser is out of sync')).toBeNull());
    expect(browser.calls('POST', '/api/v1/auth/accounts/regroup')).toHaveLength(1);
    // The browser keeps the current account, now outside any group.
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(rows()[0]).toHaveTextContent(userA.name);
    expect(within(rows()[0]).queryByRole('button', { name: /^Remove/ })).toBeNull();
  });
});
