import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { StickyRegisterBar } from '@/components/events/StickyRegisterBar';
import { AuthProvider } from '@/context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import { resetThemeStoreForTests } from '@/lib/theme/themeStore';
import { AppShell } from './AppShell';

function renderShell(pathname = '/events', content: ReactNode = <button type="button">Content</button>) {
  function SiteLocation() {
    const { pathname } = useLocation();
    return <output aria-label="Current path">{pathname}</output>;
  }
  return render(
    <MemoryRouter initialEntries={[pathname]}>
      <AuthProvider>
        <AppShell>{content}<SiteLocation /></AppShell>
      </AuthProvider>
    </MemoryRouter>,
  );
}

describe('Phase 3 application shell', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it('places the skip link first and replaces the EventHub brand with the FCAJ logo', () => {
    renderShell();

    const focusable = document.querySelectorAll('a[href], button:not([disabled])');
    expect(focusable[0]).toBe(screen.getByRole('link', { name: 'Skip to main content' }));
    expect(screen.getByRole('link', { name: 'FCAJ home' })).toHaveAttribute(
      'href',
      '/',
    );
    expect(screen.getByRole('img', { name: 'AWS First Cloud AI Journey Da Nang' })).toBeInTheDocument();
    expect(screen.queryByText('EventHub')).not.toBeInTheDocument();
  });

  it('renders the resolved public navigation and hides FAQ while no FAQ content exists', () => {
    renderShell();

    expect(screen.queryByRole('navigation', { name: 'Main navigation' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Submit a talk' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'FAQ' })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Sign in' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Create account' })).toBeInTheDocument();
  });

  it('uses exact bottom-navigation matching and guest login destinations', () => {
    renderShell('/me');

    const quickNav = screen.getByRole('navigation', { name: 'Quick navigation' });
    expect(quickNav).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'My events' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: 'My events' })).toHaveAttribute(
      'href',
      '/login?next=%2Fme',
    );
    expect(screen.getByRole('link', { name: 'Profile' })).not.toHaveAttribute(
      'aria-current',
    );
    expect(screen.getByRole('link', { name: 'Profile' })).toHaveAttribute(
      'href',
      '/login?next=%2Fme%2Fprofile',
    );
  });

  it('keeps the bottom navigation and its content padding on the event view /me/events/:id (UX-11)', () => {
    renderShell('/me/events/event-1');
    expect(screen.getByRole('navigation', { name: 'Quick navigation' })).toBeInTheDocument();
    expect(document.getElementById('main-content')).toHaveClass('shell-main-with-bottom-nav');
  });

  it('Vòng 2 #3: marks My events as the current page on /me/events/:id', () => {
    renderShell('/me/events/event-1');
    const quickNav = screen.getByRole('navigation', { name: 'Quick navigation' });
    expect(within(quickNav).getByRole('link', { name: 'My events' })).toHaveAttribute('aria-current', 'page');
    expect(within(quickNav).getByRole('link', { name: 'Home' })).not.toHaveAttribute('aria-current');
    expect(within(quickNav).getByRole('link', { name: 'Profile' })).not.toHaveAttribute('aria-current');
  });

  it.each(['/events/event-1', '/events/event-1/apply', '/admin/events', '/me/events/event-1/extra', '/me/participations/p-1/ticket'])(
    'hides the bottom navigation on %s',
    (pathname) => {
      renderShell(pathname);
      expect(screen.queryByRole('navigation', { name: 'Quick navigation' })).not.toBeInTheDocument();
    },
  );

  it('opens the mobile Sheet with the keyboard, closes on Escape, and restores focus', async () => {
    const user = userEvent.setup();
    renderShell();
    const trigger = screen.getByRole('button', { name: 'Site menu' });

    trigger.focus();
    await user.keyboard('{Enter}');
    const dialog = await screen.findByRole('dialog', { name: 'Site menu' });
    const close = within(dialog).getByRole('button', { name: 'Close panel' });
    close.focus();
    await user.tab();
    expect(within(dialog).getByRole('link', { name: 'Events' })).toHaveFocus();
    await user.tab({ shift: true });
    expect(close).toHaveFocus();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });

  it('lists the current destinations in the mobile menu and no longer offers the talk link', async () => {
    setCsrfToken('csrf-menu');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/auth/csrf') {
        return new Response('{}', { status: 404 });
      }
      return new Response(
        JSON.stringify({
          id: 'user-9', email: 'm@example.com', name: 'Menu Member', role: 'user', status: 'active',
          email_verified: true, created_at: '2026-11-01T00:00:00Z', avatar: null,
        }),
        { status: 200 },
      );
    });
    const user = userEvent.setup();
    renderShell();
    await user.click(await screen.findByRole('button', { name: 'Site menu' }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => expect(within(dialog).getByRole('link', { name: 'Profile' })).toHaveAttribute('href', '/me/profile'));
    expect(within(dialog).getByRole('link', { name: 'Events' })).toHaveAttribute('href', '/events');
    expect(within(dialog).getByRole('link', { name: 'My events' })).toHaveAttribute('href', '/me');
    expect(within(dialog).getByRole('button', { name: 'Sign out' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('link', { name: 'Submit a talk' })).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('link', { name: 'Admin' })).not.toBeInTheDocument();
    expect(within(dialog).getByText('Go to events, your events, and your account.')).toBeInTheDocument();
    expect(within(dialog).queryByText(/tickets/i)).not.toBeInTheDocument();
  });

  it('does not expose admin chrome to a non-admin on an admin URL', async () => {
    setCsrfToken('csrf-user');
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({
          id: 'user-1',
          email: 'user@example.com',
          name: 'Thành viên',
          role: 'user',
          status: 'active',
          email_verified: true,
          created_at: '2026-11-01T00:00:00Z',
          avatar: null,
        }),
        { status: 200 },
      ),
    );

    renderShell('/admin/users');
    await waitFor(() => expect(globalThis.fetch).toHaveBeenCalled());

    expect(screen.queryByRole('complementary', { name: 'Admin navigation' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open admin navigation' })).not.toBeInTheDocument();
  });

  it('keeps My events in the account menu and marks the bottom My events link on its routes', async () => {
    setCsrfToken('csrf-user');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/auth/csrf') {
        return new Response('{}', { status: 404 });
      }
      return new Response(
        JSON.stringify({
          id: 'user-1',
          email: 'user@example.com',
          name: 'Thành viên',
          role: 'user',
          status: 'active',
          email_verified: true,
          created_at: '2026-11-01T00:00:00Z',
          avatar: null,
        }),
        { status: 200 },
      );
    });

    renderShell('/me');
    expect(await screen.findByRole('button', { name: 'Open account menu' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'My tickets' })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'My events' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: 'My events' })).toHaveAttribute('href', '/me');
  });

  it('shows the QR shortcut in the admin mobile header', async () => {
    setCsrfToken('csrf-admin');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/auth/csrf') {
        return new Response('{}', { status: 404 });
      }
      return new Response(
        JSON.stringify({
          id: 'admin-1',
          email: 'admin@example.com',
          name: 'Quản trị viên',
          role: 'admin',
          status: 'active',
          email_verified: true,
          created_at: '2026-11-01T00:00:00Z',
          avatar: null,
        }),
        { status: 200 },
      );
    });

    renderShell('/admin/events');

    expect(await screen.findByRole('link', { name: 'Scan QR code' })).toHaveAttribute(
      'href',
      '/admin/check-in',
    );
  });

  it.each([
    ['admin', '/admin/topic-bank'],
    ['admin', '/topic-bank'],
    ['user', '/admin/topic-bank'],
  ])('gives %s the public site destinations on %s', async (role, pathname) => {
    setCsrfToken('csrf-navigation');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (String(input) !== '/api/v1/me') return new Response('{}', { status: 404 });
      return Response.json({
        id: 'nav-user',
        email: 'nav@example.test',
        name: 'Navigation user',
        role,
        status: 'active',
        email_verified: true,
        created_at: '2026-11-01T00:00:00Z',
        avatar: null,
      });
    });

    renderShell(pathname);
    await screen.findByRole('button', { name: 'Open account menu' });

    const primary = screen.getByRole('navigation', { name: 'Primary' });
    const topicBank = within(primary).getByRole('link', { name: 'Topic bank' });
    expect(topicBank).toHaveAttribute('href', '/topic-bank');
    expect(within(primary).getByRole('link', { name: 'Series' })).toHaveAttribute('href', '/series');
    expect(within(primary).getByRole('link', { name: 'Resources' })).toHaveAttribute('href', '/resources');
    if (pathname === '/topic-bank') {
      expect(topicBank).toHaveAttribute('aria-current', 'page');
    }

    await userEvent.click(screen.getByRole('button', { name: 'Site menu' }));
    const mobile = screen.getByRole('navigation', { name: 'Site navigation' });
    expect(within(mobile).getByRole('link', { name: 'Topic bank' })).toHaveAttribute('href', '/topic-bank');
    expect(within(mobile).getByRole('link', { name: 'Series' })).toHaveAttribute('href', '/series');
    expect(within(mobile).getByRole('link', { name: 'Resources' })).toHaveAttribute('href', '/resources');
    expect(within(mobile).getByRole('link', { name: 'Community hub' })).toHaveAttribute('href', '/me/engagement');
    await userEvent.click(within(mobile).getByRole('link', { name: 'Resources' }));
    expect(screen.getByLabelText('Current path')).toHaveTextContent('/resources');
  });

  it('marks the active desktop primary navigation link with aria-current="page" and opts out of legacy inline reverts', () => {
    renderShell('/series');

    const desktopNav = screen.getByRole('navigation', { name: 'Primary' });
    const seriesLink = screen.getByRole('link', { name: 'Series' });
    const topicBankLink = screen.getByRole('link', { name: 'Topic bank' });

    expect(desktopNav).toContainElement(seriesLink);
    expect(desktopNav).toContainElement(topicBankLink);
    expect(seriesLink).toHaveAttribute('aria-current', 'page');
    expect(seriesLink).toHaveAttribute('data-slot', 'topnav-link');
    expect(topicBankLink).not.toHaveAttribute('aria-current');
  });

  it('puts the mobile participation bar after the footer and outside main content', async () => {
    const onApply = vi.fn();
    renderShell('/events/event-1', (
      <StickyRegisterBar reviewNotice="Your application is subject to review.">
        <button type="button" onClick={onApply}>Apply to attend</button>
      </StickyRegisterBar>
    ));

    const footer = screen.getByRole('contentinfo');
    const bar = screen.getByRole('region', { name: 'Participation actions' });
    expect(footer.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole('main')).not.toContainElement(bar);
    await userEvent.click(within(bar).getByRole('button', { name: 'Apply to attend' }));
    expect(onApply).toHaveBeenCalledTimes(1);
  });

  it('renders public Privacy Policy and Terms of Service links in the footer', () => {
    renderShell('/events');

    const footer = screen.getByRole('contentinfo');
    expect(within(footer).getByRole('link', { name: 'Privacy Policy' })).toHaveAttribute(
      'href',
      '/privacy',
    );
    expect(within(footer).getByRole('link', { name: 'Terms of Service' })).toHaveAttribute(
      'href',
      '/terms',
    );
  });
});

describe('theme controls in the shell', () => {
  const root = document.documentElement;

  function mockSignedIn() {
    setCsrfToken('csrf-theme');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/auth/csrf') {
        return new Response('{}', { status: 404 });
      }
      return Response.json({
        id: 'user-theme', email: 'theme@example.com', name: 'Theme Member', role: 'user', status: 'active',
        email_verified: true, created_at: '2026-11-01T00:00:00Z', avatar: null,
      });
    });
  }

  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
    resetThemeStoreForTests();
    window.localStorage.clear();
    root.setAttribute('data-ink-theme', 'enabled');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    resetThemeStoreForTests();
    root.removeAttribute('data-ink-theme');
    root.removeAttribute('data-theme');
    window.localStorage.clear();
  });

  it('offers the theme in the account menu, the Site menu sheet and the lg quick toggle when signed in', async () => {
    mockSignedIn();
    const user = userEvent.setup();
    renderShell('/events');

    const toggle = await screen.findByRole('button', { name: 'Ink theme' });
    expect(toggle).toHaveClass('hidden', 'lg:inline-flex');
    const bell = screen.getByRole('button', { name: /notification/i });
    expect(toggle.compareDocumentPosition(bell) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Open account menu' }));
    const menu = await screen.findByRole('menu');
    const group = within(menu).getByRole('group', { name: 'Theme' });
    expect(within(group).getAllByRole('menuitemradio').map((item) => item.textContent)).toEqual(['System', 'Light', 'Ink']);
    expect(within(group).getByRole('menuitemradio', { name: 'System' })).toHaveAttribute('aria-checked', 'true');
    expect(within(menu).getAllByRole('separator')).toHaveLength(3);

    await user.click(within(group).getByRole('menuitemradio', { name: 'Ink' }));
    // The menu stays open, so the ink visibly spreads from the chosen item.
    expect(within(screen.getByRole('menu')).getByRole('menuitemradio', { name: 'Ink' })).toHaveAttribute('aria-checked', 'true');
    expect(root.getAttribute('data-theme')).toBe('ink');
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: 'Site menu' }));
    const dialog = await screen.findByRole('dialog', { name: 'Site menu' });
    const selector = within(dialog).getByRole('radiogroup', { name: 'Theme' });
    expect(within(selector).getByRole('radio', { name: 'Ink' })).toHaveAttribute('aria-checked', 'true');
    const signOut = within(dialog).getByRole('button', { name: 'Sign out' });
    expect(selector.compareDocumentPosition(signOut) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('gives guests the quick toggle and the Site menu selector', async () => {
    const user = userEvent.setup();
    renderShell('/events');
    const toggle = screen.getByRole('button', { name: 'Ink theme' });
    expect(toggle).toHaveClass('hidden', 'lg:inline-flex');
    const signIn = screen.getAllByRole('link', { name: 'Sign in' })[0];
    expect(toggle.compareDocumentPosition(signIn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Site menu' }));
    const dialog = await screen.findByRole('dialog', { name: 'Site menu' });
    const selector = within(dialog).getByRole('radiogroup', { name: 'Theme' });
    const sheetSignIn = within(dialog).getByRole('link', { name: 'Sign in' });
    expect(selector.compareDocumentPosition(sheetSignIn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await user.click(within(selector).getByRole('radio', { name: 'Light' }));
    expect(window.localStorage.getItem('fcaj:theme')).toBe('light');
    expect(screen.getByRole('dialog', { name: 'Site menu' })).toBeInTheDocument();
  });

  it.each([['disabled'], [null]])('hides every theme control when data-ink-theme is %s', async (flag) => {
    if (flag) root.setAttribute('data-ink-theme', flag);
    else root.removeAttribute('data-ink-theme');
    window.localStorage.setItem('fcaj:theme', 'ink');
    mockSignedIn();
    const user = userEvent.setup();
    renderShell('/events');

    await user.click(await screen.findByRole('button', { name: 'Open account menu' }));
    const menu = await screen.findByRole('menu');
    expect(within(menu).queryAllByRole('menuitemradio')).toHaveLength(0);
    expect(within(menu).getAllByRole('separator')).toHaveLength(2);
    expect(screen.queryByRole('button', { name: 'Ink theme' })).not.toBeInTheDocument();
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: 'Site menu' }));
    const dialog = await screen.findByRole('dialog', { name: 'Site menu' });
    expect(within(dialog).queryByRole('radiogroup')).not.toBeInTheDocument();
    expect(window.localStorage.getItem('fcaj:theme')).toBe('ink');
  });
});
