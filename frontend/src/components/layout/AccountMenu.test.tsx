import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '@/context/AuthContext';
import * as accountContext from '@/lib/accountContext';
import { resetAccountsApiForTests } from '@/lib/accountsApi';
import { clearCsrfToken } from '@/lib/csrf';
import { eventStreamManager } from '@/lib/eventStream';
import { resetThemeStoreForTests } from '@/lib/theme/themeStore';
import { AccountChooserPage } from '@/pages/auth/AccountChooserPage';
import {
  installBroadcastChannel,
  installFakeBrowser,
  makeUser,
  memberId,
  type FakeBrowser,
  type FakeMember,
} from '@/test/multiAccountServer';
import { RequireAccountsContext } from './Guards';
import { TopNav } from './TopNav';

const userA = makeUser('0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01', 'Nguyễn Văn An', 'an@example.com', {
  role: 'admin',
  mfa_enabled: true,
  avatar: {
    id: 'avatar-a',
    url: '/api/v1/users/0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01/avatar?v=1',
    content_type: 'image/webp',
    width: 256,
    height: 256,
    size_bytes: 1024,
    updated_at: '2026-12-01T00:00:00Z',
  },
});
const userB = makeUser('6c1d3e8f-2b74-4f19-8d2a-4e5b6c7d8e02', 'Trần Thị Bình', 'binh@example.com');
const userC = makeUser('7d2e4f9a-3c85-4a2b-9e3b-5f6c7d8e9f03', 'Lê Minh Châu', 'chau@example.com');
const userD = makeUser('8e3f5a0b-4d96-4b3c-8f4c-6a7d8e9f0a04', 'Phạm Quốc Dũng', 'dung@example.com');

const memberA: FakeMember = { id: memberId(1), user: userA };
const memberB: FakeMember = { id: memberId(2), user: userB };
const memberC: FakeMember = { id: memberId(3), user: userC, state: 'reauth_required', reason: 'privileged', privileged: true };
const memberD: FakeMember = { id: memberId(4), user: userD, state: 'unavailable', reason: 'suspended' };

const root = document.documentElement;
let navigate: Mock<(url: string) => void>;
let broadcast: ReturnType<typeof installBroadcastChannel>;

function SiteLocation() {
  const { pathname, search } = useLocation();
  return <output aria-label="Current path">{`${pathname}${search}`}</output>;
}

function renderNav(path = '/events') {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AuthProvider>
        <TopNav />
        <SiteLocation />
        <Routes>
          <Route
            path="/accounts/choose"
            element={
              <RequireAccountsContext>
                <AccountChooserPage />
              </RequireAccountsContext>
            }
          />
          <Route path="*" element={null} />
        </Routes>
      </AuthProvider>
    </MemoryRouter>,
  );
}

function signedInGroup(browser: FakeBrowser, ...list: FakeMember[]) {
  browser.members = list;
  browser.activeMemberId = list[0].id;
  browser.active = list[0].user;
}

async function openMenu(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole('button', { name: 'Open account menu' }));
  return screen.findByRole('menu');
}

beforeEach(() => {
  clearCsrfToken();
  localStorage.clear();
  resetThemeStoreForTests();
  root.setAttribute('data-ink-theme', 'enabled');
  broadcast = installBroadcastChannel();
  navigate = vi.spyOn(accountContext, 'hardNavigate').mockImplementation(() => undefined);
});

afterEach(() => {
  cleanup();
  broadcast.restore();
  vi.restoreAllMocks();
  eventStreamManager.reset();
  clearCsrfToken();
  localStorage.clear();
  resetThemeStoreForTests();
  root.removeAttribute('data-ink-theme');
  root.removeAttribute('data-theme');
  resetAccountsApiForTests();
});

describe('account menu with multi-account off (D7)', () => {
  it('renders today\'s items and labels and never asks for the account list', async () => {
    const browser = installFakeBrowser({ enabled: false });
    signedInGroup(browser, memberA);
    const user = userEvent.setup();
    renderNav();

    const menu = await openMenu(user);
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent?.trim())).toEqual([
      'Profile',
      'My events',
      'Community hub',
      'Staff events',
      'Admin',
      'Sign out',
    ]);
    expect(within(menu).queryByText('Add another account')).toBeNull();
    expect(within(menu).getByRole('group', { name: 'Theme' })).toBeInTheDocument();
    expect(browser.calls('GET', '/api/v1/auth/accounts')).toHaveLength(0);
  });

  it('MA-T14-06: an API that answers 404 on the list keeps today\'s menu', async () => {
    const browser = installFakeBrowser({ listUnsupported: true });
    signedInGroup(browser, memberA, memberB);
    const user = userEvent.setup();
    renderNav();

    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    expect(within(menu).getByRole('menuitem', { name: 'Profile' })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: 'Add another account' })).toBeNull();
    expect(within(menu).queryByRole('menuitem', { name: 'Sign out of all accounts on this browser' })).toBeNull();
  });
});

describe('account menu with multi-account on (spec 3.7, ADR 3.9.5)', () => {
  it('MA-T4-08: shows the current account, the other accounts with their state (initials only), and the menu entries', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB, memberC, memberD);
    const user = userEvent.setup();
    renderNav('/events?tab=cfp');

    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    expect(await within(menu).findByText(userA.email)).toBeInTheDocument();
    expect(within(menu).getByText(userA.name)).toBeInTheDocument();
    expect(within(menu).getByText('Active')).toBeInTheDocument();
    expect(within(menu).getAllByText('Admin').length).toBeGreaterThanOrEqual(1);

    const others = await within(menu).findByRole('group', { name: 'Other accounts on this browser' });
    const items = within(others).getAllByRole('menuitem');
    expect(items.map((item) => item.textContent)).toEqual([
      expect.stringContaining(userB.name),
      expect.stringContaining(userC.name),
      expect.stringContaining(userD.name),
    ]);
    expect(items[0]).not.toHaveAttribute('aria-disabled');
    expect(items[1]).toHaveTextContent("Verify it's you");
    expect(items[2]).toHaveTextContent('Suspended');
    expect(items[2]).toHaveAttribute('aria-disabled', 'true');
    // MA-T4-08: the other accounts show initials; no avatar request is made for them.
    expect(within(items[0]).getByText('TB')).toBeInTheDocument();
    const avatarRequests = browser.requests.filter((r) => r.path.includes('/avatar'));
    expect(avatarRequests.every((r) => r.path.includes(userA.id))).toBe(true);
    for (const other of [userB, userC, userD]) {
      expect(browser.requests.some((r) => r.url.includes(other.id))).toBe(false);
    }

    expect(within(menu).getByRole('menuitem', { name: 'Add another account' })).toHaveAttribute(
      'href',
      '/accounts/add?next=%2Fevents%3Ftab%3Dcfp',
    );
    expect(within(menu).getByRole('menuitem', { name: 'Manage accounts' })).toHaveAttribute('href', '/accounts');
    expect(within(menu).getByRole('menuitem', { name: 'Account settings' })).toHaveAttribute('href', '/me/profile');
    for (const name of ['My events', 'Community hub', 'Staff events', 'Admin', 'Sign out', 'Sign out of all accounts on this browser']) {
      expect(within(menu).getByRole('menuitem', { name })).toBeInTheDocument();
    }
    expect(within(menu).queryByRole('menuitem', { name: 'Profile' })).toBeNull();
    // The theme radio group keeps its place before Sign out.
    const theme = within(menu).getByRole('group', { name: 'Theme' });
    expect(within(theme).getAllByRole('menuitemradio').map((item) => item.textContent)).toEqual(['System', 'Light', 'Ink']);
    const signOut = within(menu).getByRole('menuitem', { name: 'Sign out' });
    expect(theme.compareDocumentPosition(signOut) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('MA-T4-12: an active session outside a full group says "Remove an account to switch"', async () => {
    const browser = installFakeBrowser();
    const five = [memberB, memberC, memberD, { id: memberId(5), user: makeUser('u-5', 'Võ Thị Em', 'em@example.com') }, {
      id: memberId(6),
      user: makeUser('u-6', 'Đỗ Văn Phúc', 'phuc@example.com'),
    }];
    browser.members = five;
    browser.active = userA;
    browser.activeMemberId = null;
    const user = userEvent.setup();
    renderNav();

    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    expect(await within(menu).findByText(/Remove an account to switch\./)).toBeInTheDocument();
    const others = within(menu).getByRole('group', { name: 'Other accounts on this browser' });
    for (const item of within(others).getAllByRole('menuitem')) {
      expect(item).toHaveAttribute('aria-disabled', 'true');
    }
  });

  it('works from the keyboard: Enter opens, Enter on another account switches; Escape returns focus', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    const user = userEvent.setup();
    renderNav('/events');

    const trigger = await screen.findByRole('button', { name: 'Open account menu' });
    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    trigger.focus();
    await user.keyboard('{Enter}');
    const menu = await screen.findByRole('menu');
    await waitFor(() => expect(within(menu).getByRole('menuitem', { name: new RegExp(userB.name) })).toHaveFocus());
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    expect(trigger).toHaveFocus();

    await user.keyboard('{Enter}');
    const reopened = await screen.findByRole('menu');
    await waitFor(() => expect(within(reopened).getByRole('menuitem', { name: new RegExp(userB.name) })).toHaveFocus());
    await user.keyboard('{Enter}');
    await waitFor(() => expect(navigate).toHaveBeenCalledWith('/events'));
    expect(browser.calls('POST', '/api/v1/auth/accounts/switch').map((r) => r.body)).toEqual([{ account_id: memberB.id }]);
  });

  it('MA-T4-09 (V part): Sign out with other accounts left opens the chooser, which no longer lists the signed-out account', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB, memberC);
    const user = userEvent.setup();
    renderNav('/events');

    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    await user.click(within(menu).getByRole('menuitem', { name: 'Sign out' }));
    await waitFor(() =>
      expect(screen.getByLabelText('Current path')).toHaveTextContent('/accounts/choose?next=%2Fevents'),
    );
    const list = await screen.findByRole('list', { name: 'Accounts on this browser' });
    await waitFor(() => expect(within(list).getAllByRole('listitem')).toHaveLength(2));
    expect(list).not.toHaveTextContent(userA.name);
    expect(list).toHaveTextContent(userB.name);
    expect(list).toHaveTextContent(userC.name);
    expect(browser.calls('POST', '/api/v1/auth/logout')).toHaveLength(1);
    expect(navigate).not.toHaveBeenCalled();
  });

  it('keeps every Ink control: quick toggle, menu radio group and the Site menu selector', async () => {
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    const user = userEvent.setup();
    renderNav('/events');

    const toggle = await screen.findByRole('button', { name: 'Ink theme' });
    expect(toggle).toHaveClass('hidden', 'lg:inline-flex');
    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    await within(menu).findByRole('menuitem', { name: 'Add another account' });
    const group = within(menu).getByRole('group', { name: 'Theme' });
    await user.click(within(group).getByRole('menuitemradio', { name: 'Ink' }));
    expect(root.getAttribute('data-theme')).toBe('ink');
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

    await user.click(screen.getByRole('button', { name: 'Site menu' }));
    const sheet = await screen.findByRole('dialog', { name: 'Site menu' });
    const selector = within(sheet).getByRole('radiogroup', { name: 'Theme' });
    expect(within(selector).getByRole('radio', { name: 'Ink' })).toHaveAttribute('aria-checked', 'true');
    const accounts = within(sheet).getByRole('region', { name: 'Accounts on this browser' });
    expect(within(accounts).getByRole('button', { name: new RegExp(userB.name) })).toBeInTheDocument();
    expect(within(accounts).getByRole('link', { name: 'Add another account' })).toHaveAttribute('href', '/accounts/add?next=%2Fevents');
    expect(within(accounts).getByRole('link', { name: 'Manage accounts' })).toHaveAttribute('href', '/accounts');
    expect(within(sheet).getByRole('link', { name: 'Account settings' })).toHaveAttribute('href', '/me/profile');
    const signOut = within(sheet).getByRole('button', { name: 'Sign out' });
    expect(selector.compareDocumentPosition(signOut) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(within(sheet).getByRole('button', { name: 'Sign out of all accounts on this browser' })).toBeInTheDocument();
  });

  it('hides the Ink controls when ink_theme_enabled is off, with multi-account on', async () => {
    root.removeAttribute('data-ink-theme');
    const browser = installFakeBrowser();
    signedInGroup(browser, memberA, memberB);
    const user = userEvent.setup();
    renderNav('/events');

    await waitFor(() => expect(browser.calls('GET', '/api/v1/auth/accounts').length).toBeGreaterThan(0));
    const menu = await openMenu(user);
    await within(menu).findByRole('menuitem', { name: 'Add another account' });
    expect(within(menu).queryAllByRole('menuitemradio')).toHaveLength(0);
    expect(screen.queryByRole('button', { name: 'Ink theme' })).toBeNull();
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: 'Site menu' }));
    const sheet = await screen.findByRole('dialog', { name: 'Site menu' });
    expect(within(sheet).queryByRole('radiogroup')).toBeNull();
  });
});
